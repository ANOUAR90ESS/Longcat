// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer and Concat contributors

//! The storyboard: what the video says and shows, scene by scene.
//!
//! It is plain JSON in the job's folder, `storyboard.json`, so it can be
//! written by the writer, by hand, or by the writer and then by hand:
//!
//! ```json
//! {
//!   "title": "...", "language": "ar", "aspect": "16:9",
//!   "style": {"visual": "cinematic, 35mm, warm light", "voice": "calm"},
//!   "chapters": [{"title": "...", "summary": "...", "mood": "cold dawn blues",
//!     "scenes": [
//!     {"id": "c01s01", "narration": "...", "voice": "hushed, curious",
//!      "onScreenText": null, "seconds": 8, "shots": [
//!        {"kind": "video", "prompt": "what the camera sees",
//!         "motion": "slow push in", "seconds": 5},
//!        {"kind": "image", "prompt": "...", "seconds": 3}]}
//!   ]}]
//! }
//! ```
//!
//! Every scene carries the three things a generator is asked for: its
//! narration and how it is said (the voice), and its shots, each a still
//! (an image prompt) or a clip (the same picture, and how it moves). A
//! scene lasts as long as its narration takes to say, and its shots share
//! that time. The film's visual style is appended to every shot's prompt
//! and the chapter's mood after it, so a hundred shots generated one at a
//! time look like one film without every chapter looking the same.

use serde::{Deserialize, Serialize};

/// The frames a storyboard can be made for, and their size.
pub const ASPECTS: [(&str, u32, u32); 4] = [
    ("16:9", 1920, 1080),
    ("9:16", 1080, 1920),
    ("1:1", 1080, 1080),
    ("4:5", 1080, 1350),
];

/// A whole video.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Storyboard {
    /// The video's title; the timeline is named after it.
    pub title: String,
    /// The narration's language, as a code or a name.
    pub language: String,
    /// One of [`ASPECTS`].
    pub aspect: String,
    /// The look and the voice shared by every scene.
    pub style: Style,
    /// The video, chapter by chapter.
    pub chapters: Vec<Chapter>,
    /// Where the facts came from, when the writer researched on the web
    /// first: listed in the YouTube description.
    pub sources: Vec<Source>,
    /// What deeper analysis worked out before writing and found after:
    /// none for a video written without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editorial: Option<crate::editorial::Editorial>,
    /// Each shot follows on from the one before: one object built a part
    /// at a time ("What are we building?"). Its pictures are made in
    /// order, each by editing the one before where the picture maker can,
    /// and each clip runs from the shot before's picture to its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chained: bool,
    /// Written as a tale: each recurring character's portrait is drawn
    /// first, and every shot that names one is drawn from it, so they look
    /// the same from the first picture to the last.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub portraits: bool,
}

/// A page the writer's research read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Source {
    /// The page's title.
    pub title: String,
    /// Its address.
    pub url: String,
}

/// What every scene shares.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Style {
    /// One line appended to every shot prompt: medium, lens, light, grade.
    pub visual: String,
    /// How the narrator sounds.
    pub voice: String,
    /// The recurring characters, each drawn the same wherever a shot's
    /// prompt names them.
    pub cast: Vec<Character>,
    /// The places a tale comes back to, each drawn once and every shot
    /// that names one drawn from it, so the hero's house is the same
    /// house in the first chapter and the last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
}

/// A recurring place: the name shot prompts call it by, and how it looks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Place {
    /// A word or two, in English.
    pub name: String,
    /// Its size, shape, materials, colours, light and the things in it.
    pub look: String,
}

/// A recurring character: the name shot prompts call them by, and how they
/// look, held to in every picture of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Character {
    /// One word, in English.
    pub name: String,
    /// Age, build, face, hair, clothes and their colours.
    pub look: String,
}

/// One chapter: a title over its first scene, and its scenes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Chapter {
    /// The chapter's name.
    pub title: String,
    /// What it covers, in a sentence: what the chapters after it are told,
    /// so none of them says it again.
    pub summary: String,
    /// Its own light and palette inside the film's style - "cold dawn
    /// blues", "dusty noon gold" - so a long video moves between looks
    /// rather than holding one for an hour. Empty is the film's look alone.
    pub mood: String,
    /// Its scenes, in order.
    pub scenes: Vec<Scene>,
}

/// The id of a video's opening scene, when it has one written for it:
/// the hook, a few seconds at the very start, before the channel's own
/// opening. Its files are named from it like any scene's.
pub const HOOK: &str = "hook";

/// One scene: a stretch of narration and the shots under it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scene {
    /// "c01s01": chapter and scene, filled in when absent. Every file made
    /// for the scene is named from it.
    pub id: String,
    /// What the voice says over the scene.
    pub narration: String,
    /// How it is said: pace, feeling, emphasis. A direction for the reader,
    /// never read aloud.
    pub voice: String,
    /// A title over the scene's start, if any.
    pub on_screen_text: Option<String>,
    /// A number, date or comparison the scene turns on, drawn large over
    /// its pictures by the app - image models cannot write text.
    pub card: Option<Card>,
    /// How long the scene was written to last; its narration decides in
    /// the end, and this is the length of a scene with none.
    pub seconds: f64,
    /// What the camera sees, one shot after another.
    pub shots: Vec<Shot>,
    /// The words of the narration the eye should land on, as written in
    /// it: each caption that holds one shows it in colour.
    pub keywords: Vec<String>,
    /// A short punchy phrase of the narration's - "Fined on the spot!" -
    /// stuck over the pictures as a tilted label while it is said; None
    /// for most scenes.
    pub sticker: Option<String>,
    /// The narration as the voice is to read it, where the words shown
    /// would be misread: in Arabic, every word with its vowel marks, which
    /// the captions do without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reading: Option<Reading>,
}

/// A scene's narration written out for the voice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reading {
    /// The words to read.
    pub text: String,
    /// The narration they were made from: once the narration is edited,
    /// they are not read.
    pub of: String,
}

impl Scene {
    /// What the voice reads: the reading made for the narration as it
    /// stands, or the narration itself.
    pub fn spoken(&self) -> &str {
        match &self.reading {
            Some(reading)
                if reading.of.trim() == self.narration.trim()
                    && !reading.text.trim().is_empty() =>
            {
                reading.text.trim()
            }
            _ => self.narration.trim(),
        }
    }
}

/// `text` without its Arabic vowel marks and the tatweel: the same letters
/// a reading of it must keep.
pub fn without_marks(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}' | '\u{06D6}'..='\u{06ED}')
        })
        .collect()
}

/// A data card: a figure in large type, and what it counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Card {
    /// "$1.2 trillion", "1999", "3x".
    pub figure: String,
    /// What it is, in a few words of the narration's language.
    pub label: String,
}

/// One shot: a picture, still or moving.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shot {
    /// A still from an image model, or a clip from a video model.
    pub kind: ShotKind,
    /// What the camera sees, in English: the image prompt, and for a clip
    /// the picture it starts from.
    pub prompt: String,
    /// For a clip, how it moves: the camera and what moves in the frame.
    /// Empty on a still.
    pub motion: String,
    /// How long the shot was planned to hold; 0 shares the scene evenly.
    pub seconds: f64,
    /// For a motion card, what it shows: drawn and moved by the app, not
    /// made by a model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graphic: Option<Graphic>,
    /// For an explainer, the animation the writer directed. Until it is
    /// directed, the prompt says what it is to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explainer: Option<crate::explainer::Explainer>,
    /// What the shot must make the viewer understand of its narration:
    /// what a picture check holds it to. Empty in older scripts.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub idea: String,
    /// The things and actions it must show for that.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<String>,
}

impl Shot {
    /// A card with nothing to draw made a still of its prompt, and a still
    /// or clip given a card keeps it only as a card.
    pub fn settle(&mut self) {
        let card = self
            .graphic
            .as_ref()
            .is_some_and(|graphic| !graphic.is_empty());
        if self.kind == ShotKind::Motion && !card {
            self.kind = ShotKind::Image;
            self.graphic = None;
        } else if self.kind != ShotKind::Motion {
            self.graphic = None;
        }
        if self.kind != ShotKind::Explainer {
            self.explainer = None;
        }
    }

    /// What the shot is made as: an explainer not directed yet is made as
    /// a still of its prompt.
    pub fn made_as(&self) -> ShotKind {
        match self.kind {
            ShotKind::Explainer if self.explainer.is_none() => ShotKind::Image,
            kind => kind,
        }
    }

    /// Whether the shot has what it is made from: a prompt for a model, or
    /// a card to draw.
    pub fn is_whole(&self) -> bool {
        match self.kind {
            ShotKind::Motion => self.graphic.as_ref().is_some_and(|g| !g.is_empty()),
            ShotKind::Explainer => self.explainer.is_some() || !self.prompt.trim().is_empty(),
            _ => !self.prompt.trim().is_empty(),
        }
    }
}

/// An animated card: words, figures and bars the app draws over a backdrop
/// in the chapter's colour, for what needs no picture - a number, a
/// comparison, dates, a list, a definition.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Graphic {
    /// Which card.
    pub kind: GraphicKind,
    /// Its heading, in the narration's language; for a quote, the quote.
    pub title: String,
    /// What it lists: one figure, two to four things compared, dates, or
    /// points, each a label with a value.
    pub items: Vec<GraphicItem>,
    /// The card's colour, `#rrggbb`; the backdrop is a deep shade of it.
    pub accent: String,
}

/// A card's colour when it names none: a calm blue.
pub const DEFAULT_ACCENT: [u8; 3] = [0x3B, 0x82, 0xF6];

/// One line of a card: what it is, and its figure or date.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GraphicItem {
    /// In the narration's language.
    pub label: String,
    /// "4,500", "1969", "38%"; empty for a point in a list.
    pub value: String,
}

/// The cards there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphicKind {
    /// A heading, large, with a line under it.
    #[default]
    Title,
    /// One figure counting up to its value, its label under it.
    Number,
    /// Two to four things side by side, as bars to their values.
    Compare,
    /// Dates along a line, one after another.
    Timeline,
    /// Points that come up one by one.
    List,
    /// A quote or a definition, and who said it.
    Quote,
}

impl Graphic {
    /// The accent as channels, or [`DEFAULT_ACCENT`] for one that is not a
    /// colour.
    pub fn rgb(&self) -> [u8; 3] {
        let hex = self.accent.trim().trim_start_matches('#');
        let channel = |i: usize| {
            hex.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        };
        match (hex.len(), channel(0), channel(2), channel(4)) {
            (6, Some(r), Some(g), Some(b)) => [r, g, b],
            _ => DEFAULT_ACCENT,
        }
    }

    /// Whether there is something to draw.
    pub fn is_empty(&self) -> bool {
        self.title.trim().is_empty() && self.items.iter().all(|item| item.label.trim().is_empty())
    }
}

/// What a shot is made as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShotKind {
    /// A still, moved over by the cut.
    #[default]
    Image,
    /// A clip.
    Video,
    /// An animated card the app draws: no model, no cost.
    Motion,
    /// An animated explainer the writer directs and the app draws: shapes,
    /// icons, arrows and words moving with the narration.
    Explainer,
}

impl Storyboard {
    /// Reads `storyboard.json`, filling in what may be left out.
    pub fn read(path: &std::path::Path) -> Result<Storyboard, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut board: Storyboard =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        board.tidy()?;
        Ok(board)
    }

    /// Writes it, pretty, for a person to read and edit.
    pub fn write(&self, path: &std::path::Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        std::fs::write(path, text + "\n").map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Fills in scene ids and the aspect, and refuses a storyboard the later
    /// steps could not use: no scenes, a scene without a shot, an id twice.
    pub fn tidy(&mut self) -> Result<(), String> {
        if self.aspect.is_empty() {
            self.aspect = "16:9".to_owned();
        }
        if !ASPECTS.iter().any(|(name, ..)| *name == self.aspect) {
            return Err(format!("unknown aspect {}", self.aspect));
        }
        let mut seen = std::collections::HashSet::new();
        for (c, chapter) in self.chapters.iter_mut().enumerate() {
            for (s, scene) in chapter.scenes.iter_mut().enumerate() {
                if scene.id.is_empty() {
                    scene.id = format!("c{:02}s{:02}", c + 1, s + 1);
                }
                if !seen.insert(scene.id.clone()) {
                    return Err(format!("scene {} is named twice", scene.id));
                }
                for shot in &mut scene.shots {
                    shot.settle();
                }
                scene.shots.retain(Shot::is_whole);
                if scene.shots.is_empty() {
                    return Err(format!("scene {} has no shots", scene.id));
                }
                if !scene.seconds.is_finite() || scene.seconds < 0.0 {
                    scene.seconds = 0.0;
                }
            }
        }
        if seen.is_empty() {
            return Err("the storyboard has no scenes".to_owned());
        }
        Ok(())
    }

    /// Whether the video opens on a hook; see [`HOOK`].
    pub fn hooked(&self) -> bool {
        self.scenes().next().is_some_and(|scene| scene.id == HOOK)
    }

    /// Every scene in order.
    pub fn scenes(&self) -> impl Iterator<Item = &Scene> {
        self.chapters
            .iter()
            .flat_map(|chapter| chapter.scenes.iter())
    }

    /// Where the scene with `id` is: its chapter and its place in it, each
    /// from 0.
    pub fn position_of(&self, id: &str) -> Option<(usize, usize)> {
        self.chapters.iter().enumerate().find_map(|(c, chapter)| {
            chapter
                .scenes
                .iter()
                .position(|scene| scene.id == id)
                .map(|s| (c, s))
        })
    }

    /// How many shots the whole video has.
    pub fn shot_count(&self) -> usize {
        self.scenes().map(|scene| scene.shots.len()).sum()
    }

    /// The length the writer aimed for, in seconds.
    pub fn seconds(&self) -> f64 {
        self.scenes().map(|scene| scene.seconds).sum()
    }

    /// The frame, width by height.
    pub fn frame(&self) -> (u32, u32) {
        ASPECTS
            .iter()
            .find(|(name, ..)| *name == self.aspect)
            .map(|(_, width, height)| (*width, *height))
            .unwrap_or((1920, 1080))
    }

    /// How many shots are clips, and how many stills; animated cards are
    /// neither.
    pub fn kinds(&self) -> (usize, usize) {
        let count = |kind: ShotKind| {
            self.scenes()
                .flat_map(|scene| scene.shots.iter())
                .filter(|shot| shot.made_as() == kind)
                .count()
        };
        (count(ShotKind::Video), count(ShotKind::Image))
    }

    /// How many shots are animated cards.
    pub fn motion_count(&self) -> usize {
        self.scenes()
            .flat_map(|scene| scene.shots.iter())
            .filter(|shot| shot.kind == ShotKind::Motion)
            .count()
    }

    /// How many words the narration has, all told.
    pub fn words(&self) -> usize {
        self.scenes()
            .map(|scene| scene.narration.split_whitespace().count())
            .sum()
    }

    /// The image prompt: the shot, then the film's look, then the
    /// chapter's mood.
    pub fn prompt(&self, chapter: &Chapter, shot: &Shot) -> String {
        let mut parts = vec![shot.prompt.trim().trim_end_matches('.').to_owned()];
        // Each recurring character the shot names, as they always look.
        for one in &self.style.cast {
            if names(&shot.prompt, &one.name) {
                parts.push(format!(
                    "{}: {}",
                    one.name,
                    one.look.trim().trim_end_matches('.')
                ));
            }
        }
        for extra in [self.style.visual.trim(), chapter.mood.trim()] {
            if !extra.is_empty() {
                parts.push(extra.trim_end_matches('.').to_owned());
            }
        }
        parts.join(". ")
    }

    /// The first recurring character `shot` names: the one whose portrait
    /// its picture is drawn from.
    pub fn first_cast(&self, shot: &Shot) -> Option<&Character> {
        self.style
            .cast
            .iter()
            .filter(|one| !one.name.trim().is_empty())
            .find(|one| names(&shot.prompt, &one.name))
    }

    /// Every recurring character `shot` names, in the cast's order: the
    /// ones whose sheets its picture is drawn from.
    pub fn cast_in(&self, shot: &Shot) -> Vec<&Character> {
        self.style
            .cast
            .iter()
            .filter(|one| !one.name.trim().is_empty())
            .filter(|one| names(&shot.prompt, &one.name))
            .collect()
    }

    /// The recurring places `shot` names, in the board's order.
    pub fn places_in(&self, shot: &Shot) -> Vec<&Place> {
        self.style
            .places
            .iter()
            .filter(|one| !one.name.trim().is_empty())
            .filter(|one| names_phrase(&shot.prompt, &one.name))
            .collect()
    }

    /// What a place's picture is drawn from: the whole place, empty, in
    /// the film's style.
    pub fn place_prompt(&self, place: &Place) -> String {
        let mut prompt = format!(
            "{}: {}. A wide establishing view of this one place, empty of people and \
             animals, the whole of it seen clearly in even daylight, no text, no labels",
            place.name.trim(),
            place.look.trim().trim_end_matches('.')
        );
        let visual = self.style.visual.trim();
        if !visual.is_empty() {
            prompt += &format!(". {}", visual.trim_end_matches('.'));
        }
        prompt
    }

    /// What a character's sheet is drawn from: how they look, from several
    /// sides, whole and clear on a plain ground, in the film's style. One
    /// face seen from the front kept a character's face but not their
    /// back, side or clothes as they turned; a sheet holds all of them
    /// (the owner's MagicLight, 7 Dec).
    pub fn portrait_prompt(&self, one: &Character) -> String {
        sheet_prompt(one, &self.style.visual)
    }

    /// The video prompt: the picture, how it moves, then the look.
    pub fn video_prompt(&self, chapter: &Chapter, shot: &Shot) -> String {
        let motion = shot.motion.trim().trim_end_matches('.');
        if motion.is_empty() {
            return self.prompt(chapter, shot);
        }
        let mut with_motion = shot.clone();
        with_motion.prompt = format!("{}. {motion}", shot.prompt.trim().trim_end_matches('.'));
        self.prompt(chapter, &with_motion)
    }

    /// Pairs of shots whose pictures are near enough alike to read as the
    /// same shot twice, by their ids ("c01s02_1"). A long video written a
    /// chapter at a time drifts back to the shots it has already used; this
    /// is how that is caught.
    pub fn repeats(&self) -> Vec<(String, String)> {
        let shots: Vec<(String, std::collections::HashSet<String>)> = self
            .scenes()
            .flat_map(|scene| {
                scene
                    .shots
                    .iter()
                    .enumerate()
                    // A card or an explainer is drawn, not a picture a model
                    // could repeat.
                    .filter(|(_, shot)| matches!(shot.made_as(), ShotKind::Image | ShotKind::Video))
                    .map(|(n, shot)| (shot_stem(&scene.id, n), content_words(&shot.prompt)))
            })
            .collect();
        let mut pairs = Vec::new();
        for (i, (a, words_a)) in shots.iter().enumerate() {
            for (b, words_b) in &shots[i + 1..] {
                if alike(words_a, words_b) {
                    pairs.push((a.clone(), b.clone()));
                }
            }
        }
        pairs
    }

    /// Markdown: every shot's prompt under its scene, with the name its file
    /// is looked for under, for making shots by hand in any tool.
    pub fn prompt_sheet(&self) -> String {
        let mut out = format!(
            "# {}\n\nAspect {}. Save each shot under the name given, in this folder's \
             `shots/`, as .mp4, .mov, .webm, .png or .jpg.\n",
            self.title, self.aspect
        );
        for chapter in &self.chapters {
            out += &format!("\n## {}\n", chapter.title);
            for scene in &chapter.scenes {
                out += &format!("\n### {} ({} s)\n\n", scene.id, scene.seconds);
                if !scene.narration.is_empty() {
                    out += &format!("> {}\n\n", scene.narration);
                }
                if !scene.voice.trim().is_empty() {
                    out += &format!("Voice: {}\n\n", scene.voice.trim());
                }
                for (n, shot) in scene.shots.iter().enumerate() {
                    let stem = shot_stem(&scene.id, n);
                    out += &match shot.kind {
                        ShotKind::Image => {
                            format!("- `{stem}` image: {}\n", self.prompt(chapter, shot))
                        }
                        ShotKind::Video => {
                            format!("- `{stem}` video: {}\n", self.video_prompt(chapter, shot))
                        }
                        ShotKind::Motion => {
                            format!("- `{stem}` animated card, drawn by the app\n")
                        }
                        ShotKind::Explainer => format!(
                            "- `{stem}` animated explainer, drawn by the app: {}\n",
                            shot.prompt.trim()
                        ),
                    };
                }
            }
        }
        out
    }
}

/// Words too common to tell two pictures apart.
const COMMON: &[&str] = &[
    "a", "an", "the", "of", "in", "on", "at", "to", "and", "with", "from", "by", "over", "under",
    "into", "its", "his", "her", "their", "is", "are", "shot", "camera", "frame", "framing",
    "light", "lit", "wide", "medium", "close", "closeup", "up", "view", "angle", "slow",
];

/// A prompt's telling words: lower case, no punctuation, no [`COMMON`].
fn content_words(prompt: &str) -> std::collections::HashSet<String> {
    prompt
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| word.len() > 2 && !COMMON.contains(&word.as_str()))
        .collect()
}

/// Two pictures alike: most of the smaller one's telling words are the
/// other's too. Prompts too short to judge never match.
fn alike(a: &std::collections::HashSet<String>, b: &std::collections::HashSet<String>) -> bool {
    let smaller = a.len().min(b.len());
    if smaller < 4 {
        return false;
    }
    let shared = a.intersection(b).count();
    shared as f64 / smaller as f64 >= 0.75
}

/// The name, without extension, a scene's `n`th shot (from 0) is saved as.
pub fn shot_stem(scene: &str, n: usize) -> String {
    format!("{scene}_{}", n + 1)
}

/// What a character's sheet is drawn from - how they look, from several
/// sides, whole and clear on a plain ground - in the look `visual`, or in
/// a picture's own when it is empty.
pub fn sheet_prompt(one: &Character, visual: &str) -> String {
    let mut prompt = format!(
        "{}: {}. A character reference sheet of this one character: the same person \
             shown four times side by side - full length from the front, full length from \
             the side, full length from the back, and a close-up of the face - with exactly \
             the same face, hair, build, clothes and colours in every view, standing in a \
             neutral pose, a plain light grey background, soft even light, no text, no labels",
        one.name.trim(),
        one.look.trim().trim_end_matches('.')
    );
    if !visual.trim().is_empty() {
        prompt += &format!(". {}", visual.trim().trim_end_matches('.'));
    }
    prompt
}

/// Whether `prompt` names `name` as a word of its own, in any case.
fn names(prompt: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    !name.is_empty()
        && prompt
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == name)
}

/// Whether `prompt` names `name`, a word or a few, as words of their own.
fn names_phrase(prompt: &str, name: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let wanted = words(name);
    !wanted.is_empty() && words(prompt).windows(wanted.len()).any(|run| run == wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board is chained only when written so; one that is not says
    /// nothing of it, so older boards read and write as they did.
    #[test]
    fn a_board_is_chained_only_when_written_so() {
        let plain = Storyboard::default();
        assert!(!serde_json::to_string(&plain).unwrap().contains("chained"));
        let chained = Storyboard {
            chained: true,
            ..Storyboard::default()
        };
        let text = serde_json::to_string(&chained).unwrap();
        assert!(text.contains("\"chained\":true"));
        let read: Storyboard = serde_json::from_str(&text).unwrap();
        assert!(read.chained);
        let old: Storyboard = serde_json::from_str("{\"title\":\"x\"}").unwrap();
        assert!(!old.chained);
    }

    /// A tale's shot is drawn from the first character it names; a shot
    /// naming none has no portrait; a portrait is the character whole, on a
    /// plain ground, in the film's style.
    #[test]
    fn a_shot_finds_the_places_it_names() {
        let mut board = Storyboard::default();
        board.style.places = vec![
            Place {
                name: "Old Mill".into(),
                look: "a stone mill by a river".into(),
            },
            Place {
                name: "Market".into(),
                look: "a crowded square".into(),
            },
        ];
        let shot = Shot {
            prompt: "Pip runs past the old mill at dusk".into(),
            ..Shot::default()
        };
        let found: Vec<&str> = board
            .places_in(&shot)
            .iter()
            .map(|one| one.name.as_str())
            .collect();
        assert_eq!(found, ["Old Mill"]);
        assert!(
            board
                .place_prompt(&board.style.places[0])
                .contains("empty of people")
        );
        // A board with no places writes as it did.
        assert!(
            !serde_json::to_string(&Storyboard::default())
                .unwrap()
                .contains("places")
        );
    }

    #[test]
    fn a_tale_draws_its_characters_from_their_portraits() {
        let mut board = board();
        board.portraits = true;
        board.style.visual = "3D cartoon".into();
        board.style.cast = vec![
            Character {
                name: "Pip".into(),
                look: "a small round robot, blue paint, one antenna.".into(),
            },
            Character {
                name: "Mo".into(),
                look: "a grey cat with a white chest".into(),
            },
        ];
        let mut shot = board.chapters[0].scenes[0].shots[0].clone();
        shot.prompt = "Mo watches Pip from a rainy windowsill".into();
        assert_eq!(
            board.first_cast(&shot).map(|one| one.name.as_str()),
            Some("Pip")
        );
        shot.prompt = "an empty street at night".into();
        assert!(board.first_cast(&shot).is_none());
        let portrait = board.portrait_prompt(&board.style.cast[0]);
        assert!(portrait.starts_with("Pip: a small round robot, blue paint, one antenna. "));
        assert!(portrait.contains("plain light grey background"));
        assert!(portrait.contains("reference sheet"));
        shot.prompt = "Mo watches Pip from a rainy windowsill".into();
        let named: Vec<&str> = board
            .cast_in(&shot)
            .iter()
            .map(|one| one.name.as_str())
            .collect();
        assert_eq!(named, ["Pip", "Mo"], "every one named, in the cast's order");
        assert!(portrait.ends_with("3D cartoon"));
        assert!(
            serde_json::to_string(&board)
                .unwrap()
                .contains("\"portraits\":true")
        );
    }

    /// A recurring character a shot names is described in its prompt as
    /// they always look; one it does not name is not.
    #[test]
    fn a_named_character_is_drawn_as_they_always_look() {
        let mut board = board();
        board.style.cast = vec![Character {
            name: "Omar".into(),
            look: "a boy of ten in a red cap.".into(),
        }];
        let chapter = board.chapters[0].clone();
        let mut shot = chapter.scenes[0].shots[0].clone();
        shot.prompt = "omar looks up at the night sky".into();
        assert!(
            board
                .prompt(&chapter, &shot)
                .contains("Omar: a boy of ten in a red cap")
        );
        shot.prompt = "Omaria street at dusk".into();
        assert!(!board.prompt(&chapter, &shot).contains("red cap"));
    }

    fn board() -> Storyboard {
        serde_json::from_str(
            r#"{"title":"T","style":{"visual":"warm light"},"chapters":[{"title":"A","scenes":[
                {"narration":"n","seconds":6,"shots":[{"prompt":"a dune."},{"prompt":"b"}]},
                {"narration":"","seconds":2,"shots":[{"prompt":"c"}]}]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn ids_and_the_aspect_are_filled_in() {
        let mut board = board();
        board.tidy().unwrap();
        let ids: Vec<_> = board.scenes().map(|scene| scene.id.as_str()).collect();
        assert_eq!(ids, ["c01s01", "c01s02"]);
        assert_eq!(board.frame(), (1920, 1080));
        assert_eq!(board.shot_count(), 3);
    }

    #[test]
    fn the_style_and_the_mood_ride_on_every_prompt() {
        let mut board = board();
        let chapter = board.chapters[0].clone();
        let shot = &chapter.scenes[0].shots[0];
        assert_eq!(board.prompt(&chapter, shot), "a dune. warm light");
        board.chapters[0].mood = "dusk violet".into();
        board.chapters[0].scenes[0].shots[0].kind = ShotKind::Video;
        board.chapters[0].scenes[0].shots[0].motion = "slow push in.".into();
        let chapter = board.chapters[0].clone();
        let shot = &chapter.scenes[0].shots[0];
        assert_eq!(
            board.video_prompt(&chapter, shot),
            "a dune. slow push in. warm light. dusk violet"
        );
        board.tidy().unwrap();
        let sheet = board.prompt_sheet();
        assert!(
            sheet.contains("`c01s01_1` video: a dune. slow push in."),
            "{sheet}"
        );
        assert!(
            sheet.contains("`c01s01_2` image: b. warm light. dusk violet"),
            "{sheet}"
        );
        assert_eq!(board.kinds(), (1, 2));
    }

    #[test]
    fn an_old_storyboard_reads_as_stills() {
        let board = board();
        let shot = &board.chapters[0].scenes[0].shots[0];
        assert_eq!(shot.kind, ShotKind::Image);
        assert!(shot.motion.is_empty());
        assert!(board.chapters[0].scenes[0].voice.is_empty());
    }

    #[test]
    fn a_shot_written_twice_is_caught() {
        let mut board = board();
        board.chapters[0].scenes[0].shots[0].prompt =
            "aerial view of red sandstone ruins at the edge of a dry riverbed".into();
        board.chapters[0].scenes[1].shots[0].prompt =
            "wide aerial shot over red sandstone ruins beside a dry riverbed".into();
        board.chapters[0].scenes[0].shots[1].prompt =
            "a merchant's hands weighing saffron on a brass scale".into();
        board.tidy().unwrap();
        assert_eq!(
            board.repeats(),
            vec![("c01s01_1".to_owned(), "c01s02_1".to_owned())]
        );
    }

    #[test]
    fn a_scene_without_shots_is_refused() {
        let mut board = board();
        board.chapters[0].scenes[1].shots[0].prompt = "  ".to_owned();
        assert!(board.tidy().is_err());
        let mut empty = Storyboard::default();
        assert!(empty.tidy().is_err());
    }
}
