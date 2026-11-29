// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer and Concat contributors

//! The montage: a writer reads the cut and edits it.
//!
//! The cut is told to the writer in words - every clip with its lane, its
//! file and its span, the words heard and when, and where each sound goes
//! quiet - and the writer answers with edits in a small vocabulary: a span
//! cut out of every lane at once, a clip taken off, a volume, a fade, a
//! transition, a slow push in. Each is turned into the editor's own
//! commands and laid down through [`Cutting`], so the whole montage is the
//! one undo step its caller folds it into. Nothing is drawn or spoken:
//! one call, the price of a few thousand words.
//!
//! Every time the writer gives is one of the cut as it was told. Edits
//! that change no timing go first, and cuts after them latest first, so a
//! cut never moves a moment another edit still has to find.

use std::collections::HashSet;
use std::sync::Arc;

use concat_project::Command;
use concat_project::commands::{ClipMove, ClipPatch, TrimEdge};
use concat_project::model::{
    Clip, ClipKind, KeyEase, KeyProperty, MediaItem, Timeline, Transition,
};
use serde_json::{Value, json};

use crate::plan::Editing;

/// The transitions the engine draws; any other name is passed over.
pub const TRANSITIONS: [&str; 7] = [
    "cross-fade",
    "fade-black",
    "fade-white",
    "push",
    "zoom",
    "wipe-left",
    "wipe-right",
];

/// The shortest cut worth making: less is a frame or two nobody misses.
const LEAST_CUT: f64 = 0.1;
/// The shortest stretch of quiet worth telling the writer of.
pub const LEAST_QUIET: f64 = 0.4;
/// How much of a cut the writer may take out unasked: half. Asked in
/// words, it may take what it was asked to.
const MOST_CUT_UNASKED: f64 = 0.5;
/// How long the music fades out where the cut now ends.
const MUSIC_FADE: f64 = 1.5;
/// Two times this close are the same time.
const EPSILON: f64 = 1e-3;
/// The most of the cut's description sent: a long film's words are cut
/// short rather than refused.
const MOST_WORDS: usize = 60_000;

/// One line heard in the cut, in timeline seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// When it starts.
    pub start: f64,
    /// When it ends.
    pub end: f64,
    /// What is said.
    pub text: String,
}

/// A stretch where one clip's sound is quiet, in timeline seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Quiet {
    /// The clip.
    pub clip: String,
    /// When the quiet starts.
    pub start: f64,
    /// When it ends.
    pub end: f64,
}

/// What the writer is given: the cut, and what is known of its sound.
#[derive(Clone, Debug, Default)]
pub struct Reading {
    /// The words heard, in order; empty when none are known.
    pub heard: Vec<Heard>,
    /// Where the sound goes quiet.
    pub quiet: Vec<Quiet>,
    /// What the person asked for, in their words; empty for a montage
    /// unasked.
    pub ask: String,
    /// The cut is a Short: a minute or so, for a phone.
    pub short: bool,
}

/// One edit, in the writer's vocabulary.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// The span taken out of every lane but the music's, and everything
    /// after it closed up.
    Cut {
        /// From, in seconds of the cut as told.
        from: f64,
        /// To.
        to: f64,
    },
    /// A clip taken off, its place left empty: a title, a sticker, a
    /// sound. A shot is taken out with a cut.
    Remove {
        /// The clip.
        clip: String,
    },
    /// A clip's loudness, 1 as it is.
    Volume {
        /// The clip.
        clip: String,
        /// The new gain, 0 to 2.
        volume: f64,
    },
    /// Fades on a clip's ends.
    Fade {
        /// The clip.
        clip: String,
        /// Seconds of fade in.
        fade_in: f64,
        /// Seconds of fade out.
        fade_out: f64,
    },
    /// A transition into a clip.
    Transition {
        /// The clip.
        clip: String,
        /// One of [`TRANSITIONS`].
        kind: String,
        /// Seconds it covers.
        seconds: f64,
    },
    /// A slow push in or pull out over a picture's length.
    Zoom {
        /// The clip.
        clip: String,
        /// The scale it starts at.
        from: f64,
        /// The scale it ends at.
        to: f64,
    },
    /// A clip moved in time on its own lane: a title to the words it
    /// shows.
    Move {
        /// The clip.
        clip: String,
        /// Its new start, in seconds of the cut as told.
        start: f64,
    },
}

/// The writer's montage: what it did, and why.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Montage {
    /// One sentence on the montage as a whole.
    pub summary: String,
    /// The clips that are music: kept whole by a cut, and shortened to
    /// the cut's new end.
    pub music: Vec<String>,
    /// The edits, each with why, in the order given.
    pub edits: Vec<(Edit, String)>,
}

/// What laying a montage down did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    /// Edits made.
    pub made: usize,
    /// Edits passed over: a clip gone, a time outside the cut.
    pub passed: usize,
    /// Seconds the cuts took out.
    pub cut: f64,
}

/// The window's session as the montage needs it: the editor's commands,
/// and the active timeline's clips as they are after the last one.
pub trait Cutting: Editing {
    /// The active timeline's clips, now.
    fn clips(&self) -> Vec<Arc<Clip>>;
}

/// Where in the file each clip's sound is quiet, in timeline seconds:
/// `levels` is the file's loudness, `per_second` buckets a second, and a
/// stretch of at least `least` seconds below a floor set by the clip's
/// own loudest moment counts. The clip plays the file from `source` at
/// `speed` for `duration` seconds from `start`.
pub fn quiet_in(levels: &[f32], per_second: f32, clip: &Clip, least: f64) -> Vec<(f64, f64)> {
    if levels.is_empty() || per_second <= 0.0 || clip.speed <= 0.0 {
        return Vec::new();
    }
    let rate = f64::from(per_second);
    let from = (clip.source_start * rate).floor().max(0.0) as usize;
    let to = (((clip.source_start + clip.duration * clip.speed) * rate).ceil() as usize)
        .min(levels.len());
    if from >= to {
        return Vec::new();
    }
    let window = &levels[from..to];
    let loudest = window.iter().copied().fold(0.0f32, f32::max);
    if loudest <= 0.0 {
        return Vec::new();
    }
    // Speech peaks near the top and breathes a twentieth of that; a room's
    // hiss sits under a hundredth of full scale.
    let floor = (loudest * 0.06).max(0.008);
    let at = |bucket: usize| {
        let source = bucket as f64 / rate;
        clip.start + (source - clip.source_start) / clip.speed
    };
    let mut spans = Vec::new();
    let mut began: Option<usize> = None;
    for (n, level) in window.iter().enumerate() {
        let bucket = from + n;
        match (level.abs() < floor, began) {
            (true, None) => began = Some(bucket),
            (false, Some(start)) => {
                spans.push((at(start), at(bucket)));
                began = None;
            }
            _ => {}
        }
    }
    if let Some(start) = began {
        spans.push((at(start), at(to)));
    }
    spans
        .into_iter()
        .map(|(a, b)| (a.max(clip.start), b.min(clip.start + clip.duration)))
        .filter(|(a, b)| b - a >= least)
        .collect()
}

/// The cut, told in words.
pub fn describe(timeline: &Timeline, media: &[MediaItem], reading: &Reading) -> String {
    let mut text = String::new();
    let video = &timeline.video;
    text += &format!(
        "Frame: {}x{}, {} fps. Length: {:.2} s.\n",
        video.width,
        video.height,
        video.rate_num as f64 / video.rate_den.max(1) as f64,
        length(&timeline.clips, &HashSet::new()),
    );
    text += "Lanes, bottom first: ";
    text += &timeline
        .tracks
        .iter()
        .map(|track| track.id.clone())
        .collect::<Vec<_>>()
        .join(", ");
    text += "\n\nClips, by start:\n";
    let mut clips: Vec<&Arc<Clip>> = timeline.clips.iter().collect();
    clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    for clip in clips {
        text += &clip_line(clip, media);
        text += "\n";
    }
    if reading.heard.is_empty() {
        text += "\nWords heard: not known.\n";
    } else {
        text += "\nWords heard (timeline seconds):\n";
        for heard in &reading.heard {
            text += &format!(
                "[{:.2}-{:.2}] {}\n",
                heard.start,
                heard.end,
                heard.text.trim()
            );
        }
    }
    if !reading.quiet.is_empty() {
        text += &format!(
            "\nWhere the sound goes quiet for {LEAST_QUIET} s or more (timeline seconds):\n"
        );
        for quiet in &reading.quiet {
            text += &format!("{} {:.2}-{:.2}\n", quiet.clip, quiet.start, quiet.end);
        }
    }
    if text.len() > MOST_WORDS {
        let mut end = MOST_WORDS;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text += "\n(the rest is left out: too long to send)\n";
    }
    text
}

/// One clip, as the writer reads it.
fn clip_line(clip: &Clip, media: &[MediaItem]) -> String {
    let kind = match clip.kind {
        ClipKind::Video => "video",
        ClipKind::Audio => "audio",
        ClipKind::Image => "still",
        ClipKind::Text => "title",
        ClipKind::Layer => "layer",
        ClipKind::Shape => "shape",
    };
    let what = match (
        &clip.text,
        media.iter().find(|item| item.id == clip.media_id),
    ) {
        (Some(style), _) => format!("\"{}\"", one_line(&style.content, 80)),
        (None, Some(item)) => format!("\"{}\"", one_line(&item.name, 60)),
        (None, None) => format!("\"{}\"", one_line(&clip.name, 60)),
    };
    let mut line = format!(
        "{} {kind} {what} lane {} at {:.2}-{:.2}",
        clip.id,
        clip.track_id,
        clip.start,
        clip.start + clip.duration
    );
    if matches!(clip.kind, ClipKind::Video | ClipKind::Audio) {
        line += &format!(", volume {:.2}", clip.volume);
        if clip.muted == Some(true) {
            line += ", muted";
        }
    }
    if (clip.speed - 1.0).abs() > EPSILON {
        line += &format!(", speed {:.2}", clip.speed);
    }
    if clip.fade_in > 0.0 || clip.fade_out > 0.0 {
        line += &format!(", fades {:.2}/{:.2}", clip.fade_in, clip.fade_out);
    }
    if let Some(transition) = &clip.transition_in {
        line += &format!(
            ", transition in {} {:.2}",
            transition.id, transition.duration
        );
    }
    if clip
        .keys
        .iter()
        .any(|key| key.property == KeyProperty::Scale)
    {
        line += ", zooms";
    }
    line
}

/// `text` on one line, at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.chars().count() > most {
        true => format!("{}…", line.chars().take(most).collect::<String>()),
        false => line,
    }
}

/// Where the last clip but the music ends.
fn length(clips: &[Arc<Clip>], music: &HashSet<String>) -> f64 {
    clips
        .iter()
        .filter(|clip| !music.contains(&clip.id))
        .map(|clip| clip.start + clip.duration)
        .fold(0.0, f64::max)
}

/// The writer's standing brief for a montage.
const SYSTEM: &str = "You are a film editor who cuts for YouTube and TikTok. You are handed a \
cut that is already assembled, told in words: every clip on every lane with its span, the words \
heard and when, and where the sound goes quiet. You cannot see it, so you edit from what you \
are told and never guess at what a picture shows beyond its name.

You edit for pace and clarity: a viewer who is bored for two seconds leaves. Take out dead air - \
the quiet between sentences longer than a breath, false starts, a sentence said twice, a long \
silent opening - leaving about 0.15 s of breath either side of the words, so speech never sounds \
chopped. Never cut into a word. Keep music under speech low (0.15 to 0.3) and let it rise where \
nobody speaks. A transition is for a change of place or time, not every cut: most cuts stay \
plain. A slow push in (1.0 to 1.1) gives a still life. Fades are short: half a second.

Do only what makes the film better. A cut that is already good gets few edits, and saying so is \
a good answer. When the producer asks for something, do that above all.";

/// The montage's answer, as the writer fills it in.
fn tool() -> Value {
    json!({
        "name": "montage",
        "description": "The edits to make to the cut, in seconds of the cut as it was told.",
        "input_schema": {
            "type": "object",
            "properties": {
                "summary": {"type": "string",
                    "description": "One sentence, in the producer's language, on what the montage does."},
                "music": {"type": "array", "items": {"type": "string"},
                    "description": "The ids of the clips that are music or a bed of sound: cuts leave them whole."},
                "edits": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "action": {"type": "string",
                                "enum": ["cut", "remove", "volume", "fade", "transition", "zoom", "move"],
                                "description": "cut: take out from..to on every lane but the music and close up. remove: take one clip off (titles, stickers, sounds - a shot is taken out with cut). volume: set volume. fade: set fade_in and fade_out. transition: set the transition into the clip. zoom: scale from..to over the clip. move: start the clip at start."},
                            "clip": {"type": "string"},
                            "from": {"type": "number"},
                            "to": {"type": "number"},
                            "volume": {"type": "number", "description": "0 to 2; 1 is as it is."},
                            "fade_in": {"type": "number"},
                            "fade_out": {"type": "number"},
                            "transition": {"type": "string",
                                "enum": ["cross-fade", "fade-black", "fade-white", "push", "zoom", "wipe-left", "wipe-right", "none"]},
                            "seconds": {"type": "number"},
                            "start": {"type": "number"},
                            "why": {"type": "string",
                                "description": "A few words, in the producer's language, on why."}
                        },
                        "required": ["action", "why"]
                    }
                }
            },
            "required": ["summary", "edits"]
        }
    })
}

/// What the writer is asked.
pub fn prompt(
    timeline: &Timeline,
    media: &[MediaItem],
    reading: &Reading,
    language: &str,
) -> String {
    let mut prompt = String::new();
    if reading.short {
        prompt += "This is a Short for a phone: vertical, a minute or less. The first two \
                   seconds decide whether it is watched: no quiet, no slow start.\n";
    }
    match reading.ask.trim() {
        "" => {
            prompt += "Nobody asked for anything in particular: make it tighter and better \
                       paced, as a good editor would.\n"
        }
        ask => prompt += &format!("The producer asks: {ask}\n"),
    }
    if !language.trim().is_empty() {
        prompt += &format!(
            "Write the summary and every why in the language with the code \"{}\".\n",
            language.trim()
        );
    }
    prompt += "\n";
    prompt += &describe(timeline, media, reading);
    prompt
}

/// Asks the writer for a montage of the timeline.
pub fn plan(
    timeline: &Timeline,
    media: &[MediaItem],
    reading: &Reading,
    language: &str,
    key: &str,
    model: &str,
) -> Result<Montage, String> {
    if key.trim().is_empty() {
        return Err(crate::writer::needs_key(model, "edit the video"));
    }
    if timeline.clips.is_empty() {
        return Err("the timeline is empty: there is nothing to edit".to_owned());
    }
    let prompt = prompt(timeline, media, reading, language);
    let tool = tool();
    let got = crate::providers::retry(|| {
        crate::writer::call_as(key, model, SYSTEM, &[], &tool, &prompt, &[])
    })?;
    Ok(read(&got))
}

/// The writer's answer as a montage; an edit it got wrong is left out.
pub fn read(got: &Value) -> Montage {
    let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_owned();
    let number = |value: &Value| value.as_f64().filter(|n| n.is_finite());
    let edits = got["edits"]
        .as_array()
        .map(|edits| {
            edits
                .iter()
                .filter_map(|one| {
                    let clip = text(&one["clip"]);
                    let named = !clip.is_empty();
                    let edit = match text(&one["action"]).as_str() {
                        "cut" => Edit::Cut {
                            from: number(&one["from"])?,
                            to: number(&one["to"])?,
                        },
                        "remove" if named => Edit::Remove { clip },
                        "volume" if named => Edit::Volume {
                            clip,
                            volume: number(&one["volume"])?.clamp(0.0, 2.0),
                        },
                        "fade" if named => Edit::Fade {
                            clip,
                            fade_in: number(&one["fade_in"]).unwrap_or(0.0).clamp(0.0, 5.0),
                            fade_out: number(&one["fade_out"]).unwrap_or(0.0).clamp(0.0, 5.0),
                        },
                        "transition" if named => {
                            let kind = text(&one["transition"]);
                            if kind != "none" && !TRANSITIONS.contains(&kind.as_str()) {
                                return None;
                            }
                            Edit::Transition {
                                clip,
                                kind,
                                seconds: number(&one["seconds"]).unwrap_or(0.5).clamp(0.1, 3.0),
                            }
                        }
                        "zoom" if named => Edit::Zoom {
                            clip,
                            from: number(&one["from"]).unwrap_or(1.0).clamp(0.5, 2.0),
                            to: number(&one["to"])?.clamp(0.5, 2.0),
                        },
                        "move" if named => Edit::Move {
                            clip,
                            start: number(&one["start"])?.max(0.0),
                        },
                        _ => return None,
                    };
                    Some((edit, text(&one["why"])))
                })
                .collect()
        })
        .unwrap_or_default();
    Montage {
        summary: text(&got["summary"]),
        music: got["music"]
            .as_array()
            .map(|ids| ids.iter().map(text).filter(|id| !id.is_empty()).collect())
            .unwrap_or_default(),
        edits,
    }
}

/// The clips that are music: the writer's, and any audio clip whose file
/// is named so.
pub fn music_of(timeline: &Timeline, media: &[MediaItem], montage: &Montage) -> HashSet<String> {
    let mut music: HashSet<String> = montage.music.iter().cloned().collect();
    for clip in &timeline.clips {
        if clip.kind != ClipKind::Audio {
            continue;
        }
        let name = media
            .iter()
            .find(|item| item.id == clip.media_id)
            .map(|item| item.name.to_lowercase())
            .unwrap_or_default();
        if ["music", "música", "musique", "موسيقى"]
            .iter()
            .any(|word| name.contains(word))
        {
            music.insert(clip.id.clone());
        }
    }
    music.retain(|id| timeline.clips.iter().any(|clip| &clip.id == id));
    music
}

/// The cuts to make: inside the cut, longer than a frame or two, apart,
/// and latest first. Unasked, they take out no more than half the cut;
/// past that, the rest are passed over.
fn cuts_of(montage: &Montage, length: f64, asked: bool) -> (Vec<(f64, f64)>, usize) {
    let mut spans: Vec<(f64, f64)> = montage
        .edits
        .iter()
        .filter_map(|(edit, _)| match edit {
            Edit::Cut { from, to } => Some((from.max(0.0), to.min(length))),
            _ => None,
        })
        .collect();
    let asked_for = spans.len();
    spans.retain(|(a, b)| b - a >= LEAST_CUT);
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in spans {
        match merged.last_mut() {
            Some(last) if a <= last.1 + EPSILON => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    if !asked {
        let mut total = 0.0;
        merged.retain(|(a, b)| {
            total += b - a;
            total <= length * MOST_CUT_UNASKED
        });
    }
    merged.reverse();
    let passed = asked_for - merged.len().min(asked_for);
    (merged, passed)
}

/// Lays the montage down through `editor`. Every time in it is one of
/// `timeline`, the cut as it was told; the edits that change no timing
/// are made first, and the cuts after them, latest first.
pub fn lay(
    editor: &mut dyn Cutting,
    timeline: &Timeline,
    montage: &Montage,
    music: &HashSet<String>,
    asked: bool,
) -> Laid {
    let mut laid = Laid::default();
    let known = |id: &str| timeline.clips.iter().find(|clip| clip.id == id).cloned();
    for (edit, _) in &montage.edits {
        let command = match edit {
            Edit::Cut { .. } => continue,
            Edit::Remove { clip } if known(clip).is_some() => Command::RemoveClips {
                clip_ids: vec![clip.clone()],
                ripple: false,
            },
            Edit::Volume { clip, volume } if known(clip).is_some() => Command::UpdateClip {
                clip_id: clip.clone(),
                patch: ClipPatch {
                    volume: Some(*volume),
                    ..ClipPatch::default()
                },
            },
            Edit::Fade {
                clip,
                fade_in,
                fade_out,
            } => match known(clip) {
                Some(found) => {
                    let most = found.duration / 2.0;
                    Command::UpdateClip {
                        clip_id: clip.clone(),
                        patch: ClipPatch {
                            fade_in: Some(fade_in.min(most)),
                            fade_out: Some(fade_out.min(most)),
                            ..ClipPatch::default()
                        },
                    }
                }
                None => {
                    laid.passed += 1;
                    continue;
                }
            },
            Edit::Transition {
                clip,
                kind,
                seconds,
            } if known(clip).is_some() => Command::UpdateClip {
                clip_id: clip.clone(),
                patch: ClipPatch {
                    transition_in: Some((kind != "none").then(|| Transition {
                        id: kind.clone(),
                        duration: *seconds,
                    })),
                    ..ClipPatch::default()
                },
            },
            Edit::Zoom { clip, from, to } => match known(clip) {
                Some(found) if found.kind.is_visual() => {
                    let made = [(0.0, *from), (1.0, *to)]
                        .into_iter()
                        .map(|(at, value)| {
                            editor.apply(Command::SetClipKey {
                                clip_id: clip.clone(),
                                property: KeyProperty::Scale,
                                at,
                                value: found.scale * value,
                                ease: KeyEase::default(),
                            })
                        })
                        .count();
                    laid.made += usize::from(made > 0);
                    continue;
                }
                _ => {
                    laid.passed += 1;
                    continue;
                }
            },
            Edit::Move { clip, start } => match known(clip) {
                Some(found) => Command::MoveClips {
                    moves: vec![ClipMove {
                        clip_id: clip.clone(),
                        start: *start,
                        track_id: found.track_id.clone(),
                    }],
                },
                None => {
                    laid.passed += 1;
                    continue;
                }
            },
            _ => {
                laid.passed += 1;
                continue;
            }
        };
        editor.apply(command);
        laid.made += 1;
    }
    let (cuts, passed) = cuts_of(montage, length(&timeline.clips, music), asked);
    laid.passed += passed;
    for (from, to) in cuts {
        cut(editor, from, to, music);
        laid.made += 1;
        laid.cut += to - from;
    }
    if laid.cut > 0.0 {
        end_music(editor, music);
    }
    laid
}

/// Takes `from..to` out of every lane but the music's and closes up: a
/// clip inside it goes, one across an edge is trimmed to it, one across
/// both is split at its end and trimmed to its start, and everything
/// after it moves back by its length.
fn cut(editor: &mut dyn Cutting, from: f64, to: f64, music: &HashSet<String>) {
    let span = to - from;
    let mut gone = Vec::new();
    let mut back = Vec::new();
    for clip in editor.clips() {
        let start = clip.start;
        let end = clip.start + clip.duration;
        if end <= from + EPSILON {
            continue;
        }
        if start >= to - EPSILON {
            back.push((clip.id.clone(), clip.track_id.clone(), start - span));
            continue;
        }
        if music.contains(&clip.id) {
            continue;
        }
        match (start >= from - EPSILON, end <= to + EPSILON) {
            (true, true) => gone.push(clip.id.clone()),
            (false, true) => {
                editor.apply(Command::TrimClip {
                    clip_id: clip.id.clone(),
                    edge: TrimEdge::End,
                    delta: from - end,
                    ripple: false,
                });
            }
            (true, false) => {
                editor.apply(Command::TrimClip {
                    clip_id: clip.id.clone(),
                    edge: TrimEdge::Start,
                    delta: to - start,
                    ripple: false,
                });
                back.push((clip.id.clone(), clip.track_id.clone(), from));
            }
            (false, false) => {
                let tail = editor.apply(Command::SplitClips {
                    clip_ids: vec![clip.id.clone()],
                    time: to,
                });
                editor.apply(Command::TrimClip {
                    clip_id: clip.id.clone(),
                    edge: TrimEdge::End,
                    delta: -span,
                    ripple: false,
                });
                if let Some(tail) = tail {
                    back.push((tail, clip.track_id.clone(), from));
                }
            }
        }
    }
    if !gone.is_empty() {
        editor.apply(Command::RemoveClips {
            clip_ids: gone,
            ripple: false,
        });
    }
    if !back.is_empty() {
        editor.apply(Command::MoveClips {
            moves: back
                .into_iter()
                .map(|(clip_id, track_id, start)| ClipMove {
                    clip_id,
                    start: start.max(0.0),
                    track_id,
                })
                .collect(),
        });
    }
}

/// Shortens each music clip that now runs past the cut's end to it, with
/// a fade out.
fn end_music(editor: &mut dyn Cutting, music: &HashSet<String>) {
    let clips = editor.clips();
    let end = length(&clips, music);
    if end <= 0.0 {
        return;
    }
    for clip in clips.iter().filter(|clip| music.contains(&clip.id)) {
        let over = clip.start + clip.duration - end;
        if over <= EPSILON || clip.start >= end {
            continue;
        }
        editor.apply(Command::TrimClip {
            clip_id: clip.id.clone(),
            edge: TrimEdge::End,
            delta: -over,
            ripple: false,
        });
        editor.apply(Command::UpdateClip {
            clip_id: clip.id.clone(),
            patch: ClipPatch {
                fade_out: Some(MUSIC_FADE.min((end - clip.start) / 2.0)),
                ..ClipPatch::default()
            },
        });
    }
}

/// The edits, one line each, as the person reads them before they are
/// made.
pub fn lines(montage: &Montage) -> Vec<String> {
    montage
        .edits
        .iter()
        .map(|(edit, why)| {
            let what = match edit {
                Edit::Cut { from, to } => format!("✂ {from:.1}–{to:.1}s"),
                Edit::Remove { clip } => format!("🗑 {clip}"),
                Edit::Volume { clip, volume } => format!("🔊 {clip} {:.0}%", volume * 100.0),
                Edit::Fade {
                    clip,
                    fade_in,
                    fade_out,
                } => format!("◐ {clip} {fade_in:.1}/{fade_out:.1}s"),
                Edit::Transition { clip, kind, .. } => format!("⇄ {clip} {kind}"),
                Edit::Zoom { clip, from, to } => format!("🔍 {clip} {from:.2}→{to:.2}"),
                Edit::Move { clip, start } => format!("↔ {clip} {start:.1}s"),
            };
            match why.is_empty() {
                true => what,
                false => format!("{what} — {why}"),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use concat_project::commands::NewMedia;
    use concat_project::editor::Editor;
    use concat_project::model::MediaKind;

    struct Bare(Editor);

    impl Editing for Bare {
        fn apply(&mut self, command: Command) -> Option<String> {
            self.0
                .apply(command)
                .ok()
                .and_then(|outcome| outcome.created_id)
        }
        fn lanes(&self) -> Vec<String> {
            self.0
                .project()
                .active()
                .tracks
                .iter()
                .map(|t| t.id.clone())
                .collect()
        }
        fn media_of(&self, path: &str) -> Option<String> {
            self.0
                .project()
                .media
                .iter()
                .find(|m| m.path == path)
                .map(|m| m.id.clone())
        }
    }

    impl Cutting for Bare {
        fn clips(&self) -> Vec<Arc<Clip>> {
            self.0.project().active().clips.clone()
        }
    }

    fn probed(path: &str, kind: MediaKind, duration: f64) -> NewMedia {
        NewMedia {
            path: path.to_owned(),
            name: path.trim_start_matches('/').to_owned(),
            duration: Some(duration),
            kind,
            width: (kind != MediaKind::Audio).then_some(1080),
            height: (kind != MediaKind::Audio).then_some(1920),
            frame_rate: (kind == MediaKind::Video).then_some(30.0),
            frame_rate_fraction: None,
            video_codec: None,
            audio_codec: None,
            has_audio: kind != MediaKind::Image,
            audio_tracks: Vec::new(),
            origin: None,
            color_space: Default::default(),
        }
    }

    /// A talk: one 20 s video on the bottom lane, a 30 s song on the
    /// next, a title over 5..7 s.
    fn talk() -> (Bare, String, String, String) {
        let mut bare = Bare(Editor::new());
        let video = bare
            .apply(Command::AddMedia {
                item: probed("/talk.mp4", MediaKind::Video, 20.0),
            })
            .unwrap();
        let song = bare
            .apply(Command::AddMedia {
                item: probed("/music.mp3", MediaKind::Audio, 30.0),
            })
            .unwrap();
        let lanes = bare.lanes();
        let shot = bare
            .apply(Command::AddClip {
                media_id: video,
                track_id: lanes[0].clone(),
                start: 0.0,
                ripple: false,
            })
            .unwrap();
        let music = bare
            .apply(Command::AddClip {
                media_id: song,
                track_id: lanes[1].clone(),
                start: 0.0,
                ripple: false,
            })
            .unwrap();
        let title = bare
            .apply(Command::AddTextClip {
                track_id: Some(lanes[2].clone()),
                above: false,
                start: 5.0,
                style: Some(concat_project::model::TextStyle {
                    content: "Hello".to_owned(),
                    ..Default::default()
                }),
                duration: Some(2.0),
                offset_y: None,
            })
            .unwrap();
        (bare, shot, music, title)
    }

    fn span(bare: &Bare, id: &str) -> (f64, f64) {
        let clip = bare.clips().into_iter().find(|clip| clip.id == id).unwrap();
        (clip.start, clip.start + clip.duration)
    }

    #[test]
    fn a_cut_closes_every_lane_but_the_music() {
        let (mut bare, shot, music, title) = talk();
        let timeline = bare.0.project().active().clone();
        let montage = Montage {
            summary: String::new(),
            music: vec![music.clone()],
            edits: vec![(Edit::Cut { from: 2.0, to: 4.0 }, "a pause".to_owned())],
        };
        let set = music_of(&timeline, &bare.0.project().media.clone(), &montage);
        let laid = lay(&mut bare, &timeline, &montage, &set, false);
        assert_eq!(laid.made, 1);
        assert!((laid.cut - 2.0).abs() < 1e-9);
        // The shot is split: 0..2, then the rest from 2 on.
        let shots: Vec<(f64, f64)> = bare
            .clips()
            .iter()
            .filter(|clip| clip.kind == ClipKind::Video)
            .map(|clip| (clip.start, clip.start + clip.duration))
            .collect();
        assert_eq!(shots.len(), 2);
        assert!(
            shots
                .iter()
                .any(|s| (s.0 - 0.0).abs() < 1e-6 && (s.1 - 2.0).abs() < 1e-6)
        );
        assert!(
            shots
                .iter()
                .any(|s| (s.0 - 2.0).abs() < 1e-6 && (s.1 - 18.0).abs() < 1e-6)
        );
        assert_eq!(span(&bare, &shot), (0.0, 2.0));
        // The title moves back with the words it was over.
        let (a, b) = span(&bare, &title);
        assert!((a - 3.0).abs() < 1e-6 && (b - 5.0).abs() < 1e-6);
        // The music plays on whole, and ends where the cut now does.
        let (a, b) = span(&bare, &music);
        assert!(a.abs() < 1e-6 && (b - 18.0).abs() < 1e-6, "{a}..{b}");
    }

    #[test]
    fn edits_that_keep_time_find_their_clips_before_the_cuts() {
        let (mut bare, shot, music, title) = talk();
        let timeline = bare.0.project().active().clone();
        let montage = read(&json!({
            "summary": "tighter",
            "music": [music],
            "edits": [
                {"action": "cut", "from": 0.0, "to": 1.0, "why": "slow start"},
                {"action": "volume", "clip": music, "volume": 0.2, "why": "under the words"},
                {"action": "transition", "clip": title, "transition": "cross-fade", "seconds": 0.5, "why": ""},
                {"action": "zoom", "clip": shot, "from": 1.0, "to": 1.1, "why": "life"},
                {"action": "transition", "clip": title, "transition": "spin", "why": "unknown"},
                {"action": "volume", "clip": "c999", "volume": 1.0, "why": "gone"}
            ]
        }));
        assert_eq!(montage.edits.len(), 5, "the unknown transition is left out");
        let set = music_of(&timeline, &bare.0.project().media.clone(), &montage);
        let laid = lay(&mut bare, &timeline, &montage, &set, false);
        assert_eq!(laid.made, 4);
        assert_eq!(laid.passed, 1);
        let clips = bare.clips();
        let song = clips.iter().find(|clip| clip.id == music).unwrap();
        assert!((song.volume - 0.2).abs() < 1e-9);
        let words = clips.iter().find(|clip| clip.id == title).unwrap();
        assert_eq!(words.transition_in.as_ref().unwrap().id, "cross-fade");
        assert!((words.start - 4.0).abs() < 1e-6);
        let picture = clips
            .iter()
            .find(|clip| clip.kind == ClipKind::Video)
            .unwrap();
        assert!(
            picture
                .keys
                .iter()
                .any(|key| key.property == KeyProperty::Scale)
        );
    }

    #[test]
    fn unasked_a_montage_takes_out_no_more_than_half() {
        let montage = Montage {
            edits: vec![
                (Edit::Cut { from: 0.0, to: 4.0 }, String::new()),
                (Edit::Cut { from: 5.0, to: 9.0 }, String::new()),
                (
                    Edit::Cut {
                        from: 10.0,
                        to: 10.05,
                    },
                    String::new(),
                ),
            ],
            ..Montage::default()
        };
        let (cuts, passed) = cuts_of(&montage, 10.0, false);
        assert_eq!(cuts, vec![(0.0, 4.0)]);
        assert_eq!(passed, 2);
        let (cuts, _) = cuts_of(&montage, 10.0, true);
        assert_eq!(cuts, vec![(5.0, 9.0), (0.0, 4.0)], "latest first");
    }

    #[test]
    fn the_quiet_is_found_in_timeline_seconds() {
        // Ten buckets a second: loud for a second, quiet for a second,
        // loud again.
        let mut levels = vec![0.8f32; 10];
        levels.extend(vec![0.001; 10]);
        levels.extend(vec![0.7; 10]);
        let clip = Clip {
            start: 5.0,
            duration: 3.0,
            source_start: 0.0,
            speed: 1.0,
            ..Clip::default()
        };
        let quiet = quiet_in(&levels, 10.0, &clip, 0.4);
        assert_eq!(quiet.len(), 1);
        assert!((quiet[0].0 - 6.0).abs() < 1e-9 && (quiet[0].1 - 7.0).abs() < 1e-9);
    }

    #[test]
    fn the_writer_reads_every_clip_and_the_words() {
        let (bare, shot, _, _) = talk();
        let timeline = bare.0.project().active().clone();
        let reading = Reading {
            heard: vec![Heard {
                start: 0.5,
                end: 1.5,
                text: "Hello there".to_owned(),
            }],
            quiet: vec![Quiet {
                clip: shot.clone(),
                start: 2.0,
                end: 4.0,
            }],
            ask: "make it faster".to_owned(),
            short: true,
        };
        let asked = prompt(&timeline, &bare.0.project().media, &reading, "ar");
        assert!(asked.contains("The producer asks: make it faster"));
        assert!(asked.contains(&format!("{shot} video \"talk.mp4\"")));
        assert!(asked.contains("[0.50-1.50] Hello there"));
        assert!(asked.contains(&format!("{shot} 2.00-4.00")));
        assert!(asked.contains("\"Hello\""));
    }
}
