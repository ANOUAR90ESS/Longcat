// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer and Concat contributors

//! Where the shots and the narration come from.
//!
//! Every provider writes one file to a path it is given and nothing else,
//! so any of them can be swapped for another, or for a file made by hand,
//! without the cut noticing. A file already there is never made twice:
//! generation is resumable, and a shot replaced by hand stays.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use serde_json::{Value, json};

use crate::plan::Word;
use crate::writer::message_of;

/// What a shot file may be.
pub const SHOT_EXTENSIONS: [&str; 8] = ["mp4", "mov", "webm", "mkv", "png", "jpg", "jpeg", "webp"];
/// What a narration file may be.
pub const VOICE_EXTENSIONS: [&str; 5] = ["wav", "mp3", "m4a", "flac", "ogg"];

/// Where shots come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Shots {
    /// Colour cards: a draft cut, to judge the pacing before paying for a
    /// single shot. The cut moves over them slowly, as it does any still.
    Draft,
    /// Made by hand from the prompt sheet and saved in the job's `shots/`.
    Folder,
    /// Made by models, as the script says: a still from a text-to-image
    /// model, which the cut moves over, or a clip from a video model. A
    /// model that takes a picture to start from is sent a still made first
    /// from the shot's own prompt, so a clip keeps the film's look rather
    /// than the video model's; one that takes words alone is sent those.
    /// Each kind from the maker the person chose; see `makers`.
    Models {
        /// Who makes the pictures.
        pictures: crate::makers::Pictures,
        /// Who makes the clips; None for stills only.
        clips: Option<crate::makers::Clips>,
        /// The Replicate token, when there is one: the music is made on
        /// Replicate. Empty for none.
        replicate: String,
        /// The still a clip starts from looked at before the clip is
        /// made, and drawn again when it fails; None not to look.
        frame_check: Option<Box<crate::visual::FrameCheck>>,
    },
}

/// The text-to-image model a Replicate job uses when none is named: fast,
/// cheap, and it takes an aspect ratio.
pub const DEFAULT_IMAGE_MODEL: &str = "black-forest-labs/flux-schnell";

/// The video model offered when none is named: image-to-video, fast and at
/// the cheap end, so a clip moves a still the image model made.
pub const DEFAULT_VIDEO_MODEL: &str = "wan-video/wan-2.2-i2v-fast";

/// The music model: MusicGen, which takes words and a length and plays
/// them, without a voice.
pub const DEFAULT_MUSIC_MODEL: &str = "meta/musicgen";

/// How many times a call to a service is made before it is given up on:
/// a long video is hundreds of calls, and one busy minute on the far side
/// must not end an unattended run.
pub const ATTEMPTS: u32 = 3;

/// The longest one shot may take to make before it is given up on, so an
/// unattended run never waits forever on a prediction that is stuck.
const SHOT_DEADLINE: Duration = Duration::from_secs(15 * 60);

/// `work` until it succeeds, at most [`ATTEMPTS`] times, waiting longer
/// between each: the last failure if none does.
pub fn retry<T>(mut work: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(5 * u64::from(attempt * attempt)));
        }
        match work() {
            Ok(value) => return Ok(value),
            // A request the service refused as it stands - a bad key, no
            // credit, an input it does not take - fails the same way
            // again: only a busy or broken moment is worth waiting out.
            Err(error) if refused_for_good(&error) => return Err(error),
            // A picture its safety filter refused is refused again for the
            // same words, and every try is paid for.
            Err(error) if refused_for_content(&error) => return Err(error),
            Err(error) => {
                log::warn!("attempt {} of {ATTEMPTS} failed: {error}", attempt + 1);
                last = error;
            }
        }
    }
    Err(last)
}

/// Where the narration comes from, besides the window's own voices.
#[derive(Clone, Debug, PartialEq)]
pub enum Voice {
    /// No narration: each scene lasts its written seconds.
    None,
    /// Read by the window's own text to speech; the caller speaks.
    BuiltIn,
    /// ElevenLabs, which reads most languages, Arabic among them.
    ElevenLabs {
        /// The account's API key.
        key: String,
        /// The voice to read with.
        voice_id: String,
        /// The model to read with; empty for [`VOICE_MODEL`].
        model: String,
        /// Words the voice says wrong, each with how to write it so it is
        /// said right: as [`lexicon`] reads them.
        lexicon: Vec<(String, String)>,
    },
}

/// The ElevenLabs model narration is read with unless another is chosen:
/// it reads a line in the light of the lines either side.
pub const VOICE_MODEL: &str = "eleven_multilingual_v2";

/// ElevenLabs' most expressive model, offered as a choice: it does not
/// take the lines either side, and a request it refuses is read again
/// with [`VOICE_MODEL`].
pub const EXPRESSIVE_VOICE_MODEL: &str = "eleven_v3";

/// A pronunciation list as typed: entries separated by new lines or
/// semicolons (Arabic's too), each a word, `=`, and how to write it so it
/// is said right. Entries without both halves are passed over.
pub fn lexicon(typed: &str) -> Vec<(String, String)> {
    typed
        .split(['\n', ';', '؛'])
        .filter_map(|entry| {
            let (word, said) = entry.split_once('=')?;
            let (word, said) = (word.trim(), said.trim());
            (!word.is_empty() && !said.is_empty()).then(|| (word.to_owned(), said.to_owned()))
        })
        .collect()
}

/// `text` with each word the `lexicon` lists written as it is to be said.
/// A word matches whole, whatever its vowel marks and whatever punctuation
/// is round it, which stays.
pub fn pronounced(text: &str, lexicon: &[(String, String)]) -> String {
    if lexicon.is_empty() {
        return text.to_owned();
    }
    let plain = |word: &str| crate::storyboard::without_marks(word).to_lowercase();
    let wanted: Vec<(String, &str)> = lexicon
        .iter()
        .map(|(word, said)| (plain(word), said.as_str()))
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let space = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..space]);
        rest = &rest[space..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let token = &rest[..end];
        rest = &rest[end..];
        let start = token
            .find(|c: char| c.is_alphanumeric())
            .unwrap_or(token.len());
        let stop = token
            .rfind(|c: char| c.is_alphanumeric())
            .map_or(start, |at| {
                at + token[at..].chars().next().map_or(0, char::len_utf8)
            });
        // Vowel marks after the last letter belong to the word.
        let stop = stop
            + token[stop..]
                .chars()
                .take_while(|c| crate::storyboard::without_marks(&c.to_string()).is_empty())
                .map(char::len_utf8)
                .sum::<usize>();
        let word = &token[start..stop.max(start)];
        match wanted
            .iter()
            .find(|(key, _)| !word.is_empty() && *key == plain(word))
        {
            Some((_, said)) => {
                out.push_str(&token[..start]);
                out.push_str(said);
                out.push_str(&token[stop.max(start)..]);
            }
            None => out.push_str(token),
        }
    }
    out
}

/// The file `stem` already has in `dir` under one of `extensions`.
pub fn existing(dir: &Path, stem: &str, extensions: &[&str]) -> Option<PathBuf> {
    extensions
        .iter()
        .map(|extension| dir.join(format!("{stem}.{extension}")))
        .find(|path| path.metadata().is_ok_and(|meta| meta.len() > 0))
}

/// What a shot file holds, read from its first bytes rather than its name:
/// the extension it ought to have, or None for anything not known here.
pub fn sniffed_extension(path: &Path) -> Option<&'static str> {
    let mut head = [0u8; 12];
    let read = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    let head = &head[..read];
    if head.starts_with(b"\x89PNG") {
        Some("png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if head.len() == 12 && head.starts_with(b"RIFF") && &head[8..] == b"WEBP" {
        Some("webp")
    } else if head.len() >= 8 && &head[4..8] == b"ftyp" {
        Some(match head.get(8..12) {
            Some(b"M4A ") => "m4a",
            Some(brand) if brand.starts_with(b"qt") => "mov",
            _ => "mp4",
        })
    } else if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("webm")
    } else if head.starts_with(b"ID3") || head.starts_with(&[0xFF, 0xFB]) {
        Some("mp3")
    } else if head.len() == 12 && head.starts_with(b"RIFF") && &head[8..] == b"WAVE" {
        Some("wav")
    } else if head.starts_with(b"fLaC") {
        Some("flac")
    } else if head.starts_with(b"OggS") {
        Some("ogg")
    } else {
        None
    }
}

/// Which of a picture, a recording and a clip an extension names: what
/// [`true_name`] holds a file's bytes to.
fn kind_of(extension: &str) -> u8 {
    match extension {
        "png" | "jpg" | "jpeg" | "webp" => 0,
        "mp3" | "wav" | "m4a" | "flac" | "ogg" => 1,
        _ => 2,
    }
}

/// `path` under the extension its bytes call for, renamed there when its
/// own says another kind - a picture named as a clip, a recording as a
/// clip - and where it now is. A file of the right kind keeps its name.
///
/// A service's address need not end in a file type, and one that did not
/// was saved as `.mp4`: a picture then went on the timeline as a clip one
/// frame long, shown only in the cross-fade into it and black after.
pub fn true_name(path: &Path) -> PathBuf {
    let Some(sniffed) = sniffed_extension(path) else {
        return path.to_owned();
    };
    let own = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if kind_of(&own) == kind_of(sniffed) {
        return path.to_owned();
    }
    let renamed = path.with_extension(sniffed);
    if renamed.exists() || std::fs::rename(path, &renamed).is_err() {
        return path.to_owned();
    }
    log::info!("generate: {} holds a {sniffed}; renamed", path.display());
    renamed
}

pub(crate) fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(300))
        .build()
}

pub(crate) fn refused(service: &str, error: ureq::Error) -> String {
    match error {
        ureq::Error::Status(code, response) => {
            let body = response.into_string().unwrap_or_default();
            format!("{service} answered {code}: {}", message_of(&body))
        }
        error => format!("{service} did not answer: {error}"),
    }
}

/// A colour card for scene `n`: a diagonal wash between two hues, written
/// as a PNG of the frame's size.
pub fn draft(out: &Path, width: u32, height: u32, n: usize) -> Result<(), String> {
    let hue = (n as f32 * 137.5) % 360.0;
    let (a, b) = (rgb(hue, 0.55, 0.35), rgb((hue + 40.0) % 360.0, 0.6, 0.6));
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    let span = (width + height) as f32;
    for y in 0..height {
        for x in 0..width {
            let t = (x + y) as f32 / span;
            for channel in 0..3 {
                pixels.push((a[channel] + (b[channel] - a[channel]) * t).round() as u8);
            }
        }
    }
    let file = std::fs::File::create(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .map_err(|error| format!("{}: {error}", out.display()))
}

/// An animated card's backdrop: a deep shade of `accent`, lighter at the
/// middle where the words sit and darker to the corners, with a faint
/// diagonal sheen - written as a PNG of the frame's size.
pub fn backdrop(out: &Path, width: u32, height: u32, accent: [u8; 3]) -> Result<(), String> {
    let accent = accent.map(f32::from);
    let shade = |amount: f32| accent.map(|c| c * amount);
    let (middle, edge) = (shade(0.42), shade(0.10));
    let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
    let reach = (cx * cx + cy * cy).sqrt();
    let span = (width + height) as f32;
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let t = ((dx * dx + dy * dy).sqrt() / reach).min(1.0);
            let t = t * t * (3.0 - 2.0 * t);
            let sheen = 1.0 + 0.08 * (1.0 - (x + y) as f32 / span);
            for channel in 0..3 {
                let value = (middle[channel] + (edge[channel] - middle[channel]) * t) * sheen;
                pixels.push(value.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    let file = std::fs::File::create(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .map_err(|error| format!("{}: {error}", out.display()))
}

/// HSL to 0..=255 channels.
fn rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let h = hue / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = lightness - c / 2.0;
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

/// Whether a service's answer says the request itself is wrong: a 4xx
/// other than 408 (timeout) and 429 (too many requests) - or no key at
/// all.
pub fn refused_for_good(error: &str) -> bool {
    // No key at all is the same every time.
    error.contains("needs an API")
        || error
            .split("answered ")
            .nth(1)
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse::<u16>().ok())
            .is_some_and(|code| (400..500).contains(&code) && code != 408 && code != 429)
}

/// Whether a model's safety filter refused what it was asked to make: the
/// same words are refused again, other words may not be.
pub fn refused_for_content(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "nsfw",
        "safety",
        "sensitive",
        "flagged",
        "content policy",
        "moderation",
    ]
    .iter()
    .any(|word| error.contains(word))
}

/// `prompt` asked for again more gently, after a safety filter refused it:
/// the same subject, shown calmly and without anything graphic.
pub fn softened(prompt: &str) -> String {
    format!(
        "A calm, tasteful documentary illustration, suitable for all ages, nothing graphic: {}",
        prompt.trim()
    )
}

/// What a Replicate model takes, read from the model's own description,
/// so one input fits any of them: the field the starting picture goes in
/// is called `image` on one model and `start_image` on the next, and a
/// clip's length is seconds on one and frames on another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelInputs {
    /// The inputs, by name.
    properties: serde_json::Map<String, Value>,
    /// The schemas they refer to for their choices.
    schemas: Value,
}

/// The names a model's starting picture goes by, likeliest first.
const IMAGE_FIELDS: [&str; 7] = [
    "image",
    "start_image",
    "first_frame_image",
    "input_image",
    "first_frame",
    "image_url",
    "start_frame",
];

/// Words in a picture input's name that say it is not the starting one.
const NOT_THE_START: [&str; 7] = [
    "end",
    "last",
    "tail",
    "mask",
    "reference",
    "ref_",
    "negative",
];

impl ModelInputs {
    /// The inputs an OpenAPI description of a model names.
    pub fn from_schema(schema: &Value) -> ModelInputs {
        let schemas = schema["components"]["schemas"].clone();
        ModelInputs {
            properties: schemas["Input"]["properties"]
                .as_object()
                .cloned()
                .unwrap_or_default(),
            schemas,
        }
    }

    /// The input the starting picture goes in; None for a model that takes
    /// words alone.
    pub fn image_field(&self) -> Option<String> {
        IMAGE_FIELDS
            .iter()
            .find(|name| self.properties.contains_key(**name))
            .map(|name| (*name).to_owned())
            .or_else(|| {
                self.properties
                    .keys()
                    .find(|name| {
                        let name = name.to_lowercase();
                        name.contains("image")
                            && !NOT_THE_START.iter().any(|word| name.contains(word))
                    })
                    .cloned()
            })
    }

    /// The choices an input allows, its own or the schema's it refers to.
    fn choices(&self, name: &str) -> Vec<Value> {
        let Some(property) = self.properties.get(name) else {
            return Vec::new();
        };
        if let Some(choices) = property["enum"].as_array() {
            return choices.clone();
        }
        property["allOf"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(std::iter::once(property))
            .filter_map(|part| part["$ref"].as_str())
            .filter_map(|reference| reference.rsplit('/').next())
            .find_map(|schema| self.schemas[schema]["enum"].as_array().cloned())
            .unwrap_or_default()
    }

    /// The input for one clip: the prompt, the starting picture when the
    /// model takes one, as near `seconds` as the model allows, and the
    /// frame when it is one the model offers. Everything else is left to
    /// the model's defaults.
    pub fn clip(&self, prompt: &str, seconds: f64, aspect: &str, image: Option<&str>) -> Value {
        let mut input = serde_json::Map::new();
        input.insert("prompt".to_owned(), json!(prompt));
        if let (Some(url), Some(field)) = (image, self.image_field()) {
            input.insert(field, json!(url));
        }
        if self.properties.contains_key("duration") {
            if let Some(duration) = self.nearest("duration", seconds) {
                input.insert("duration".to_owned(), duration);
            }
        } else if self.properties.contains_key("num_frames") {
            let fps = ["frames_per_second", "fps"]
                .iter()
                .find_map(|name| self.properties.get(*name)?["default"].as_f64())
                .unwrap_or(16.0);
            if let Some(frames) = self.nearest("num_frames", seconds * fps) {
                input.insert("num_frames".to_owned(), frames);
            }
        }
        if self
            .choices("aspect_ratio")
            .iter()
            .any(|choice| choice.as_str() == Some(aspect))
        {
            input.insert("aspect_ratio".to_owned(), json!(aspect));
        }
        Value::Object(input)
    }

    /// The value of `name` nearest `wanted`: the nearest of its choices,
    /// or `wanted` within its bounds; None when it says neither, so the
    /// model's default stands.
    fn nearest(&self, name: &str, wanted: f64) -> Option<Value> {
        let number = |value: &Value| {
            value.as_f64().or_else(|| {
                value
                    .as_str()?
                    .trim_end_matches(|c: char| !c.is_ascii_digit())
                    .parse()
                    .ok()
            })
        };
        let choices = self.choices(name);
        if !choices.is_empty() {
            return choices
                .into_iter()
                .filter_map(|choice| Some((number(&choice)?, choice)))
                .min_by(|(a, _), (b, _)| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
                .map(|(_, choice)| choice);
        }
        let property = self.properties.get(name)?;
        let (low, high) = (property["minimum"].as_f64()?, property["maximum"].as_f64()?);
        let value = wanted.round().clamp(low, high);
        Some(if property["type"] == "integer" {
            json!(value as i64)
        } else {
            json!(value)
        })
    }
}

/// What `model` takes, from Replicate's description of it.
pub fn replicate_inputs(token: &str, model: &str) -> Result<ModelInputs, String> {
    let model_info: Value = agent()
        .get(&format!(
            "https://api.replicate.com/v1/models/{}",
            model.trim()
        ))
        .set("authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(|error| refused("Replicate", error))?
        .into_json()
        .map_err(|error| error.to_string())?;
    let schema = &model_info["latest_version"]["openapi_schema"];
    if schema.is_null() {
        return Err(format!("Replicate does not describe {model}'s inputs"));
    }
    Ok(ModelInputs::from_schema(schema))
}

/// One clip from a Replicate video model, sent `input`, saved as
/// `dir`/`stem`.<its extension>.
pub fn replicate_clip(
    token: &str,
    model: &str,
    input: Value,
    dir: &Path,
    stem: &str,
) -> Result<PathBuf, String> {
    replicate(token, model, input, dir, stem)
}

/// The input `template` makes for one clip, for a model whose own
/// description could not be read.
pub fn templated_clip(
    template: &str,
    prompt: &str,
    seconds: f64,
    aspect: &str,
) -> Result<Value, String> {
    let template: Value = serde_json::from_str(template)
        .map_err(|error| format!("the model's input is not JSON: {error}"))?;
    Ok(fill(&template, prompt, seconds, aspect))
}

/// Puts the picture at `path` where a Replicate model can read it, and
/// says where: uploaded to the account's files, or, failing that, the
/// picture itself written into the address.
pub fn replicate_upload(token: &str, path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("frame.png");
    let boundary = format!("longcut-{:x}", bytes.len() as u64 ^ 0x5eed_cafe_f00d);
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"content\"; filename=\"{name}\"\r\n\
         Content-Type: {mime}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let uploaded = agent()
        .post("https://api.replicate.com/v1/files")
        .set("authorization", &format!("Bearer {}", token.trim()))
        .set(
            "content-type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
        .map_err(|error| refused("Replicate", error))
        .and_then(|response| {
            response
                .into_json::<Value>()
                .map_err(|error| error.to_string())
        });
    match uploaded {
        Ok(file) => match file["urls"]["get"].as_str() {
            Some(url) => Ok(url.to_owned()),
            None => Err("Replicate kept the picture but gave no address for it".to_owned()),
        },
        Err(error) if refused_for_good(&error) && error.contains("401") => Err(error),
        Err(error) => {
            log::warn!(
                "uploading {} failed, sending it inline: {error}",
                path.display()
            );
            Ok(format!("data:{mime};base64,{}", base64(&bytes)))
        }
    }
}

/// Standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// One still from a Replicate text-to-image model of the FLUX family's
/// inputs, framed for `aspect` and saved as `dir`/`stem`.png.
pub fn replicate_image(
    token: &str,
    model: &str,
    prompt: &str,
    aspect: &str,
    dir: &Path,
    stem: &str,
) -> Result<PathBuf, String> {
    let model = if model.trim().is_empty() {
        DEFAULT_IMAGE_MODEL
    } else {
        model
    };
    let input = json!({"prompt": prompt, "aspect_ratio": aspect, "output_format": "png"});
    replicate(token, model, input, dir, stem)
}

/// Runs one prediction on `model` with `input` and saves what it made as
/// `dir`/`stem`.<the file's extension>.
fn replicate(
    token: &str,
    model: &str,
    input: Value,
    dir: &Path,
    stem: &str,
) -> Result<PathBuf, String> {
    if token.trim().is_empty() || model.trim().is_empty() {
        return Err("Replicate needs an API token and a model".to_owned());
    }
    let started = std::time::Instant::now();
    let agent = agent();
    let auth = format!("Bearer {}", token.trim());
    // A shot asked for by a run that ended before it came back - the app
    // closed, the project changed - is paid for already: follow that one
    // rather than asking, and paying, again.
    let pending = pending(dir, stem);
    let resumed = std::fs::read_to_string(&pending)
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| url.starts_with("https://"))
        .and_then(|url| {
            agent
                .get(&url)
                .set("authorization", &auth)
                .call()
                .ok()?
                .into_json::<Value>()
                .ok()
        })
        .filter(|prediction| {
            !matches!(
                prediction["status"].as_str().unwrap_or_default(),
                "failed" | "canceled"
            )
        });
    let mut prediction: Value = match resumed {
        Some(prediction) => prediction,
        None => {
            let prediction = start_prediction(&agent, &auth, model.trim(), &input)?;
            if let Some(url) = prediction["urls"]["get"].as_str() {
                let _ = std::fs::write(&pending, url);
            }
            prediction
        }
    };
    // A video takes minutes; ask every five seconds until it says.
    loop {
        match prediction["status"].as_str().unwrap_or_default() {
            "succeeded" => break,
            "failed" | "canceled" => {
                let _ = std::fs::remove_file(&pending);
                return Err(format!(
                    "Replicate could not make {stem}: {}",
                    prediction["error"].as_str().unwrap_or("no reason given")
                ));
            }
            _ if started.elapsed() > SHOT_DEADLINE => {
                return Err(format!("Replicate took too long to make {stem}"));
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_secs(5));
        let url = prediction["urls"]["get"]
            .as_str()
            .ok_or("Replicate gave no address to follow the shot at")?
            .to_owned();
        prediction = agent
            .get(&url)
            .set("authorization", &auth)
            .call()
            .map_err(|error| refused("Replicate", error))?
            .into_json()
            .map_err(|error| error.to_string())?;
    }
    let output = &prediction["output"];
    let url = output
        .as_str()
        .or_else(|| output.get(0).and_then(Value::as_str))
        .ok_or("Replicate made the shot but gave no file")?;
    let extension = Path::new(url.split('?').next().unwrap_or(url))
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("mp4");
    let out = dir.join(format!("{stem}.{extension}"));
    // Replicate keeps what it made for an hour: one gone by now is asked
    // for again on the next try.
    fetch(&agent, url, &out).inspect_err(|_| {
        let _ = std::fs::remove_file(&pending);
    })?;
    let _ = std::fs::remove_file(&pending);
    Ok(true_name(&out))
}

/// Asks `model` for one prediction. An official model is run by its name;
/// any other - MusicGen is one - only by a version, so where the name is
/// refused the model's latest version is looked up and run.
fn start_prediction(
    agent: &ureq::Agent,
    auth: &str,
    model: &str,
    input: &Value,
) -> Result<Value, String> {
    let by_name = agent
        .post(&format!(
            "https://api.replicate.com/v1/models/{model}/predictions"
        ))
        .set("authorization", auth)
        .send_json(json!({ "input": input }));
    let response = match by_name {
        Err(ureq::Error::Status(404, _)) => {
            let described: Value = agent
                .get(&format!("https://api.replicate.com/v1/models/{model}"))
                .set("authorization", auth)
                .call()
                .map_err(|error| refused("Replicate", error))?
                .into_json()
                .map_err(|error| error.to_string())?;
            let version = described["latest_version"]["id"]
                .as_str()
                .ok_or_else(|| format!("Replicate has no version of {model} to run"))?;
            agent
                .post("https://api.replicate.com/v1/predictions")
                .set("authorization", auth)
                .send_json(json!({ "version": version, "input": input }))
                .map_err(|error| refused("Replicate", error))?
        }
        other => other.map_err(|error| refused("Replicate", error))?,
    };
    response.into_json().map_err(|error| error.to_string())
}

/// A music bed for a whole video, `seconds` long, made by MusicGen from
/// `prompt` and saved as `dir`/`stem`.<its type>. The cut loops it under
/// the video, fading out at the end.
pub fn replicate_music(
    token: &str,
    prompt: &str,
    seconds: u32,
    dir: &Path,
    stem: &str,
) -> Result<PathBuf, String> {
    let input = json!({
        "prompt": prompt,
        "duration": seconds,
        "model_version": "stereo-large",
        "output_format": "mp3",
        "normalization_strategy": "loudness",
    });
    replicate(token, DEFAULT_MUSIC_MODEL, input, dir, stem)
}

/// Where the address of a shot asked for but not yet saved is kept, so a
/// run that ends before it comes back follows it instead of paying again.
pub fn pending(dir: &Path, stem: &str) -> PathBuf {
    dir.join(format!("{stem}.pending"))
}

/// The template with `{prompt}`, `{seconds}` and `{aspect}` filled in. A
/// string that is `{seconds}` alone becomes the number, which is what
/// most models take.
fn fill(value: &Value, prompt: &str, seconds: f64, aspect: &str) -> Value {
    match value {
        Value::String(text) if text == "{seconds}" => json!(seconds.round() as i64),
        Value::String(text) => Value::String(
            text.replace("{prompt}", prompt)
                .replace("{seconds}", &format!("{}", seconds.round() as i64))
                .replace("{aspect}", aspect),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|v| fill(v, prompt, seconds, aspect))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), fill(v, prompt, seconds, aspect)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The narration for one scene from ElevenLabs, as an MP3, and when each
/// of its words is said. `before` and `after` are the scenes' narration
/// either side, which ElevenLabs reads the line in the light of - so one
/// paragraph runs on from the last in the same voice, rather than each
/// starting afresh - and does not read aloud.
#[allow(clippy::too_many_arguments)]
pub fn elevenlabs(
    key: &str,
    voice_id: &str,
    model: &str,
    text: &str,
    before: &str,
    after: &str,
    speed: f64,
    out: &Path,
) -> Result<Vec<Word>, String> {
    if key.trim().is_empty() || voice_id.trim().is_empty() {
        return Err("ElevenLabs needs an API key and a voice id".to_owned());
    }
    let model = match model.trim() {
        "" => VOICE_MODEL,
        model => model,
    };
    let mut body = json!({"text": text, "model_id": model});
    // A Short is read a little faster; ElevenLabs takes 0.7 to 1.2.
    if (speed - 1.0).abs() > 0.01 {
        body["voice_settings"] = json!({"speed": speed.clamp(0.7, 1.2)});
    }
    // The expressive model reads each line on its own.
    if model != EXPRESSIVE_VOICE_MODEL {
        if !before.trim().is_empty() {
            body["previous_text"] = json!(before.trim());
        }
        if !after.trim().is_empty() {
            body["next_text"] = json!(after.trim());
        }
    }
    let answer: Value = agent()
        .post(&format!(
            "https://api.elevenlabs.io/v1/text-to-speech/{}/with-timestamps?output_format=mp3_44100_128",
            voice_id.trim()
        ))
        .set("xi-api-key", key.trim())
        .send_json(body)
        .map_err(|error| refused("ElevenLabs", error))?
        .into_json()
        .map_err(|error| format!("ElevenLabs: {error}"))?;
    let audio = base64::engine::general_purpose::STANDARD
        .decode(answer["audio_base64"].as_str().unwrap_or_default())
        .map_err(|error| format!("ElevenLabs: the audio: {error}"))?;
    if audio.is_empty() {
        return Err("ElevenLabs sent no audio".to_owned());
    }
    let partial = out.with_extension("partial");
    std::fs::write(&partial, audio).map_err(|error| format!("{}: {error}", partial.display()))?;
    std::fs::rename(&partial, out).map_err(|error| format!("{}: {error}", out.display()))?;
    Ok(words_of(&answer["alignment"]))
}

/// One of the account's ElevenLabs voices, as its list describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceInfo {
    /// What a request names it by.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// "male", "female", or empty.
    pub gender: String,
    /// "young", "middle_aged", "old", or empty.
    pub age: String,
}

/// The voices the ElevenLabs account `key` can read with: its own and the
/// library's defaults.
pub fn elevenlabs_voices(key: &str) -> Result<Vec<VoiceInfo>, String> {
    if key.trim().is_empty() {
        return Err("ElevenLabs needs an API key".to_owned());
    }
    let answer: Value = agent()
        .get("https://api.elevenlabs.io/v1/voices")
        .set("xi-api-key", key.trim())
        .call()
        .map_err(|error| refused("ElevenLabs", error))?
        .into_json()
        .map_err(|error| format!("ElevenLabs: {error}"))?;
    Ok(voices_of(&answer))
}

/// The voices in ElevenLabs' answer to the list of voices.
pub fn voices_of(answer: &Value) -> Vec<VoiceInfo> {
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_lowercase();
    answer["voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            let id = voice["voice_id"].as_str()?.trim().to_owned();
            (!id.is_empty()).then(|| VoiceInfo {
                id,
                name: voice["name"].as_str().unwrap_or_default().trim().to_owned(),
                gender: text(&voice["labels"]["gender"]),
                age: text(&voice["labels"]["age"]).replace(' ', "_"),
            })
        })
        .collect()
}

/// A voice for each of a tale's characters, `(name, look)`, from
/// `voices`, never the narrator's: a woman's for a woman, a young one for
/// a child, an old one for the old, and a different voice for each while
/// there are enough. A character whose look says neither gets the next
/// voice not taken. None when there are no voices.
pub fn pick_voices(
    cast: &[(String, String)],
    voices: &[VoiceInfo],
    narrator: &str,
) -> Vec<(String, String)> {
    const FEMALE: [&str; 14] = [
        "girl",
        "woman",
        "she",
        "her",
        "lady",
        "mother",
        "mum",
        "mom",
        "grandmother",
        "granny",
        "queen",
        "princess",
        "aunt",
        "sister",
    ];
    const MALE: [&str; 14] = [
        "boy",
        "man",
        "he",
        "his",
        "gentleman",
        "father",
        "dad",
        "grandfather",
        "grandpa",
        "king",
        "prince",
        "uncle",
        "brother",
        "son",
    ];
    const YOUNG: [&str; 8] = [
        "girl", "boy", "child", "kid", "little", "young", "baby", "teenage",
    ];
    const OLD: [&str; 6] = [
        "old",
        "elderly",
        "grandmother",
        "grandfather",
        "granny",
        "grandpa",
    ];
    let free: Vec<&VoiceInfo> = voices
        .iter()
        .filter(|voice| voice.id != narrator.trim())
        .collect();
    if free.is_empty() {
        return Vec::new();
    }
    let mut taken: Vec<&str> = Vec::new();
    cast.iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .map(|(name, look)| {
            let words: Vec<String> = look
                .to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect();
            let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
            let gender = match (has(&FEMALE), has(&MALE)) {
                (true, false) => "female",
                (false, true) => "male",
                _ => "",
            };
            let age = if has(&YOUNG) {
                "young"
            } else if has(&OLD) {
                "old"
            } else {
                ""
            };
            let score = |voice: &VoiceInfo| {
                let mut score = 0;
                if !gender.is_empty() && voice.gender == gender {
                    score += 4;
                } else if !gender.is_empty() && !voice.gender.is_empty() {
                    score -= 4;
                }
                if !age.is_empty() && voice.age == age {
                    score += 2;
                }
                if !taken.contains(&voice.id.as_str()) {
                    score += 3;
                }
                score
            };
            let best = free
                .iter()
                .copied()
                .enumerate()
                .max_by_key(|(at, voice)| (score(voice), std::cmp::Reverse(*at)))
                .map(|(_, voice)| voice)
                .expect("free is not empty");
            taken.push(&best.id);
            (name.trim().to_owned(), best.id.clone())
        })
        .collect()
}

/// A scene's narration in the parts its voices read: the narrator's, and
/// each line in quotation marks spoken by the character named in the
/// sentence around it - after the line ("...", said Pip), else before it
/// (Pip said, "...") - or by the narrator when none is. Parts of the same
/// voice running on are one; the quotation marks are not read.
pub fn dialogue_parts(text: &str, names: &[String]) -> Vec<(Option<String>, String)> {
    let named = |around: &str| -> Option<String> {
        let words: Vec<String> = around
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        names
            .iter()
            .find(|name| {
                let name = name.trim().to_lowercase();
                !name.is_empty() && words.contains(&name)
            })
            .cloned()
    };
    let chars: Vec<char> = text.chars().collect();
    let opens = |c: char| matches!(c, '"' | '\u{201c}' | '\u{ab}');
    let closes = |open: char, c: char| match open {
        '\u{201c}' => c == '\u{201d}',
        '\u{ab}' => c == '\u{bb}',
        _ => c == '"',
    };
    // Each quoted line: where it opens and closes.
    let mut quotes: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if opens(chars[at])
            && let Some(end) = (at + 1..chars.len()).find(|&j| closes(chars[at], chars[j]))
        {
            quotes.push((at, end));
            at = end + 1;
            continue;
        }
        at += 1;
    }
    let ends_sentence = |c: char| matches!(c, '.' | '!' | '?' | '\n');
    let slice = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    let mut parts: Vec<(Option<String>, String)> = Vec::new();
    let mut push = |who: Option<String>, said: String| {
        let said = said.trim().to_owned();
        if said.is_empty() || said.chars().all(|c| !c.is_alphanumeric()) {
            return;
        }
        match parts.last_mut() {
            Some((last, kept)) if *last == who => {
                kept.push(' ');
                kept.push_str(&said);
            }
            _ => parts.push((who, said)),
        }
    };
    let mut from = 0;
    for (index, &(open, close)) in quotes.iter().enumerate() {
        push(None, slice(from, open));
        // The sentence after the line, up to the next line or its end.
        let next_open = quotes.get(index + 1).map_or(chars.len(), |&(next, _)| next);
        let after_end = (close + 1..next_open)
            .find(|&j| ends_sentence(chars[j]))
            .map_or(next_open, |j| j + 1);
        let before_start = (from..open)
            .rev()
            .find(|&j| ends_sentence(chars[j]))
            .map_or(from, |j| j + 1);
        let who = named(&slice(close + 1, after_end)).or_else(|| named(&slice(before_start, open)));
        push(who, slice(open + 1, close));
        from = close + 1;
    }
    push(None, slice(from, chars.len()));
    parts
}

/// Seconds an ElevenLabs MP3 of `bytes` lasts: it is read at a constant
/// 128 kbit/s.
fn mp3_seconds(bytes: usize) -> f64 {
    bytes as f64 * 8.0 / 128_000.0
}

/// One scene read in several voices: each of `parts`, `(voice, text)`,
/// read in turn and joined into one MP3 at `out`, its words timed from
/// the start of the whole.
pub fn elevenlabs_parts(
    key: &str,
    model: &str,
    parts: &[(String, String)],
    speed: f64,
    out: &Path,
) -> Result<Vec<Word>, String> {
    let mut audio: Vec<u8> = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    for (n, (voice, text)) in parts.iter().enumerate() {
        let piece = out.with_extension(format!("part{n}.mp3"));
        let before = n
            .checked_sub(1)
            .and_then(|n| parts.get(n))
            .map_or("", |part| part.1.as_str());
        let after = parts.get(n + 1).map_or("", |part| part.1.as_str());
        let read = elevenlabs(key, voice, model, text, before, after, speed, &piece);
        let bytes = read.as_ref().ok().and_then(|_| std::fs::read(&piece).ok());
        let _ = std::fs::remove_file(&piece);
        let (read, bytes) = match (read, bytes) {
            (Ok(read), Some(bytes)) => (read, bytes),
            (Err(error), _) => return Err(error),
            (Ok(_), None) => return Err(format!("{}: not saved", piece.display())),
        };
        let offset = mp3_seconds(audio.len());
        words.extend(read.into_iter().map(|word| Word {
            start: word.start + offset,
            end: word.end + offset,
            ..word
        }));
        audio.extend_from_slice(&bytes);
    }
    let partial = out.with_extension("partial");
    std::fs::write(&partial, audio).map_err(|error| format!("{}: {error}", partial.display()))?;
    std::fs::rename(&partial, out).map_err(|error| format!("{}: {error}", out.display()))?;
    Ok(words)
}

/// The words of an ElevenLabs alignment - each character with when it
/// starts and ends - with when each is said: a word runs from its first
/// character's start to its last's end, and ends at a space.
pub fn words_of(alignment: &Value) -> Vec<Word> {
    let list = |name: &str| alignment[name].as_array().cloned().unwrap_or_default();
    let (characters, starts, ends) = (
        list("characters"),
        list("character_start_times_seconds"),
        list("character_end_times_seconds"),
    );
    let mut words = Vec::new();
    let mut current: Option<Word> = None;
    for ((character, start), end) in characters.iter().zip(&starts).zip(&ends) {
        let (Some(character), Some(start), Some(end)) =
            (character.as_str(), start.as_f64(), end.as_f64())
        else {
            continue;
        };
        if character.trim().is_empty() {
            words.extend(current.take());
            continue;
        }
        match current.as_mut() {
            Some(word) => {
                word.text.push_str(character);
                word.end = end;
            }
            None => {
                current = Some(Word {
                    text: character.to_owned(),
                    start,
                    end,
                })
            }
        }
    }
    words.extend(current);
    words
}

pub(crate) fn fetch(agent: &ureq::Agent, url: &str, out: &Path) -> Result<(), String> {
    let response = agent
        .get(url)
        .call()
        .map_err(|error| refused("the download", error))?;
    save(response, out)
}

/// Writes a response's body, through a partial file so an interrupted
/// download is never taken for a finished one.
fn save(response: ureq::Response, out: &Path) -> Result<(), String> {
    let partial = out.with_extension("partial");
    let mut bytes = Vec::new();
    response
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    std::fs::write(&partial, bytes).map_err(|error| format!("{}: {error}", partial.display()))?;
    std::fs::rename(&partial, out).map_err(|error| format!("{}: {error}", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tale's lines are read by the character named around them, after
    /// or before; a line nobody is named for, and the rest, by the narrator.
    #[test]
    fn each_line_is_read_by_its_character() {
        let names = vec!["Pip".to_owned(), "Mo".to_owned()];
        let parts = dialogue_parts(
            "The rain fell. \"Wait!\" said Pip. Mo said, \u{201c}Never.\u{201d} \"Who's there?\"",
            &names,
        );
        assert_eq!(
            parts,
            vec![
                (None, "The rain fell.".to_owned()),
                (Some("Pip".to_owned()), "Wait!".to_owned()),
                (None, "said Pip. Mo said,".to_owned()),
                (Some("Mo".to_owned()), "Never.".to_owned()),
                (None, "Who's there?".to_owned()),
            ]
        );
        // Spanish quotation marks; nobody named, one narrator part.
        let es = dialogue_parts("\u{ab}\u{a1}Corre!\u{bb}, grit\u{f3} Pip.", &names);
        assert_eq!(es[0], (Some("Pip".to_owned()), "\u{a1}Corre!".to_owned()));
        assert_eq!(
            dialogue_parts("No one spoke.", &names),
            vec![(None, "No one spoke.".to_owned())]
        );
    }

    /// A voice by how a character looks: a girl's for a girl, an old man's
    /// for an old man, never the narrator's, a new one for each while there
    /// are enough.
    #[test]
    fn each_character_gets_a_voice_of_their_own() {
        let voice = |id: &str, gender: &str, age: &str| VoiceInfo {
            id: id.into(),
            name: id.into(),
            gender: gender.into(),
            age: age.into(),
        };
        let voices = vec![
            voice("narrator", "male", "middle_aged"),
            voice("man", "male", "middle_aged"),
            voice("girl", "female", "young"),
            voice("old", "male", "old"),
            voice("woman", "female", "middle_aged"),
        ];
        let cast = vec![
            (
                "Lia".to_owned(),
                "a little girl of seven in a yellow coat".to_owned(),
            ),
            ("Abu".to_owned(), "an old man with a white beard".to_owned()),
            ("Pip".to_owned(), "a small round robot".to_owned()),
        ];
        let picked = pick_voices(&cast, &voices, "narrator");
        assert_eq!(picked[0], ("Lia".to_owned(), "girl".to_owned()));
        assert_eq!(picked[1], ("Abu".to_owned(), "old".to_owned()));
        assert_eq!(picked[2], ("Pip".to_owned(), "man".to_owned()));
        assert!(picked.iter().all(|(_, id)| id != "narrator"));
        assert!(pick_voices(&cast, &[voice("narrator", "", "")], "narrator").is_empty());
        let listed = voices_of(&json!({"voices": [
            {"voice_id": "abc", "name": "Rachel", "labels": {"gender": "Female", "age": "middle aged"}},
            {"voice_id": "", "name": "none"}
        ]}));
        assert_eq!(
            listed,
            vec![VoiceInfo {
                id: "abc".into(),
                name: "Rachel".into(),
                gender: "female".into(),
                age: "middle_aged".into(),
            }]
        );
    }

    /// A pronunciation list is read from what was typed, and a listed word
    /// is written as it is said wherever it stands whole - vowel marks,
    /// case and punctuation aside, punctuation kept.
    #[test]
    fn listed_words_are_written_as_they_are_said() {
        let list = lexicon("هاتفك = هاتِفَك ؛ GIF=jif\n bad entry ; =x;");
        assert_eq!(
            list,
            [
                ("هاتفك".to_owned(), "هاتِفَك".to_owned()),
                ("GIF".to_owned(), "jif".to_owned())
            ]
        );
        assert_eq!(
            pronounced("سلّم هاتِفك، الآن. A gif! gifted", &list),
            "سلّم هاتِفَك، الآن. A jif! gifted"
        );
        assert_eq!(pronounced("  two  spaces ", &list), "  two  spaces ");
        assert_eq!(pronounced("هاتفك", &[]), "هاتفك");
    }

    /// A picture a safety filter refused is not asked for again in the
    /// same words, each try being paid for; it is asked for gently.
    #[test]
    fn a_picture_refused_for_its_content_is_not_tried_again_as_it_stood() {
        let mut calls = 0;
        let refused: Result<(), String> = retry(|| {
            calls += 1;
            Err("Replicate could not make c01s02_1: NSFW content detected".to_owned())
        });
        assert!(refused.is_err());
        assert_eq!(calls, 1);
        assert!(refused_for_content(
            "Replicate could not make x: Flagged by safety filter"
        ));
        assert!(!refused_for_content("Replicate took too long to make x"));
        assert!(softened(" a mushroom cloud ").ends_with(": a mushroom cloud"));
    }

    #[test]
    fn only_a_passing_failure_is_tried_again() {
        let mut calls = 0;
        let refused: Result<(), String> = retry(|| {
            calls += 1;
            Err("Replicate answered 401: invalid token".to_owned())
        });
        assert!(refused.is_err());
        assert_eq!(calls, 1);
        assert!(!refused_for_good("Replicate answered 429: slow down"));
        assert!(!refused_for_good("Replicate answered 503: busy"));
        assert!(!refused_for_good("Replicate did not answer: timed out"));
        let mut tries = 0;
        let healed = retry(|| {
            tries += 1;
            if tries < 2 {
                Err("Replicate answered 502: bad gateway".to_owned())
            } else {
                Ok(tries)
            }
        });
        assert_eq!(healed, Ok(2));
    }

    #[test]
    fn the_template_is_filled_with_types_kept() {
        let template = json!({"prompt": "{prompt}", "duration": "{seconds}", "aspect_ratio": "{aspect}",
                              "note": "{seconds}s", "fps": 24});
        let filled = fill(&template, "a dune", 5.4, "9:16");
        assert_eq!(
            filled,
            json!({"prompt": "a dune", "duration": 5, "aspect_ratio": "9:16",
                                  "note": "5s", "fps": 24})
        );
    }

    #[test]
    fn a_clip_is_fitted_to_what_the_model_takes() {
        // Kling's shape: the picture in start_image, the length a choice of
        // seconds kept in a schema of its own.
        let kling = ModelInputs::from_schema(&json!({"components": {"schemas": {
            "Input": {"properties": {
                "prompt": {"type": "string"},
                "start_image": {"type": "string", "format": "uri"},
                "end_image": {"type": "string", "format": "uri"},
                "duration": {"allOf": [{"$ref": "#/components/schemas/duration"}]},
                "aspect_ratio": {"allOf": [{"$ref": "#/components/schemas/aspect_ratio"}]}
            }},
            "duration": {"type": "integer", "enum": [5, 10]},
            "aspect_ratio": {"type": "string", "enum": ["16:9", "9:16", "1:1"]}
        }}}));
        assert_eq!(kling.image_field().as_deref(), Some("start_image"));
        assert_eq!(
            kling.clip("waves", 6.2, "9:16", Some("https://x/f.png")),
            json!({"prompt": "waves", "start_image": "https://x/f.png", "duration": 5,
                   "aspect_ratio": "9:16"})
        );
        // Wan's shape: the length in frames, at the model's own rate.
        let wan =
            ModelInputs::from_schema(&json!({"components": {"schemas": {"Input": {"properties": {
                "prompt": {"type": "string"},
                "image": {"type": "string", "format": "uri"},
                "num_frames": {"type": "integer", "minimum": 81, "maximum": 121},
                "frames_per_second": {"type": "integer", "default": 16}
            }}}}}));
        assert_eq!(
            wan.clip("a dune", 6.0, "16:9", Some("data:x")),
            json!({"prompt": "a dune", "image": "data:x", "num_frames": 96})
        );
        // Words alone: no picture to send, and a length it does not bound
        // is left to its default.
        let words =
            ModelInputs::from_schema(&json!({"components": {"schemas": {"Input": {"properties": {
                "prompt": {"type": "string"},
                "reference_image": {"type": "string"},
                "duration": {"type": "string", "enum": ["4s", "8s"]}
            }}}}}));
        assert_eq!(words.image_field(), None);
        assert_eq!(
            words.clip("rain", 7.0, "1:1", None),
            json!({"prompt": "rain", "duration": "8s"})
        );
    }

    #[test]
    fn a_picture_is_written_as_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn a_picture_saved_as_a_clip_is_named_for_what_it_holds() {
        let dir = std::env::temp_dir().join(format!("concat-sniff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A picture under a clip's name is renamed for what it is.
        let picture = dir.join("c01s01_1.mp4");
        draft(&picture, 8, 8, 1).unwrap();
        assert_eq!(sniffed_extension(&picture), Some("png"));
        let renamed = true_name(&picture);
        assert_eq!(renamed, dir.join("c01s01_1.png"));
        assert!(renamed.exists() && !picture.exists());
        // A clip keeps its own name, and so does a picture already named
        // as one, of whichever kind.
        let clip = dir.join("c01s01_2.mov");
        std::fs::write(&clip, b"\0\0\0\x20ftypisom\0\0\0\0").unwrap();
        assert_eq!(sniffed_extension(&clip), Some("mp4"));
        assert_eq!(true_name(&clip), clip);
        let jpeg = dir.join("c01s01_3.png");
        std::fs::write(&jpeg, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]).unwrap();
        assert_eq!(true_name(&jpeg), jpeg);
        // A recording saved as a clip, as MusicGen's answer would be.
        let music = dir.join("music.mp4");
        std::fs::write(&music, b"ID3\x04\0\0\0\0\0\0").unwrap();
        assert_eq!(true_name(&music), dir.join("music.mp3"));
        // Nothing known: left be.
        let other = dir.join("c01s01_4.mp4");
        std::fs::write(&other, b"hello").unwrap();
        assert_eq!(true_name(&other), other);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_draft_card_is_a_png_of_the_frame() {
        let dir =
            std::env::temp_dir().join(format!("concat-generate-draft-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("c01s01_1.png");
        draft(&out, 64, 36, 3).unwrap();
        let decoder = png::Decoder::new(std::fs::File::open(&out).unwrap());
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (64, 36));
        assert_eq!(existing(&dir, "c01s01_1", &SHOT_EXTENSIONS), Some(out));
        assert_eq!(existing(&dir, "c01s01_2", &SHOT_EXTENSIONS), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn elevenlabs_letters_are_gathered_into_words() {
        let alignment = json!({
            "characters": ["ك", "ا", "ن", " ", "ا", "ل", "ع", "ا", "ل", "م", "."],
            "character_start_times_seconds": [0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3],
            "character_end_times_seconds": [0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.35]
        });
        let words = words_of(&alignment);
        assert_eq!(
            words,
            [
                Word {
                    text: "كان".to_owned(),
                    start: 0.3,
                    end: 0.6
                },
                Word {
                    text: "العالم.".to_owned(),
                    start: 0.7,
                    end: 1.35
                }
            ]
        );
    }
}
