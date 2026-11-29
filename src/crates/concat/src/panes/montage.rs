// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer and Concat contributors

//! Smart edit: the writer edits the cut on the timeline.
//!
//! The tray's Smart edit tool opens a sheet with one box - what the
//! person wants, in their words, or nothing for a montage as a good editor
//! would cut it - and one button. The active timeline is read on a worker
//! (where each sound goes quiet, from the waveforms the timeline already
//! draws) and told to the writer the Long video sheet uses, with its key;
//! its edits come back as a list, each with why, to read before anything
//! changes. Apply lays them down as one undo step. A timeline changed in
//! between is not edited: the times the writer gave are of the cut as it
//! was, so the sheet asks for another read instead.
//!
//! The Long video sheet runs the same montage on its own, after the cut,
//! when its switch says to: then the edits are laid down as soon as they
//! come back, and the export waits for them.

use std::collections::HashSet;
use std::sync::Arc;

use concat_generate::montage::{self, Cutting, Heard, Montage, Quiet, Reading};
use concat_generate::plan::Editing;
use concat_project::Command;
use concat_project::model::{Clip, ClipKind, MediaItem, Timeline};
use slint::{ModelRc, SharedString, VecModel};

use crate::host::spawn_in_project;
use crate::i18n::{t, tf};
use crate::panes::Msg;
use crate::studio::Studio;
use crate::ui::MontageSheetData;

/// A cut this long or shorter, and taller than wide, is a Short.
const SHORT_SECONDS: f64 = 90.0;

/// Everything that can happen to the Smart edit sheet.
pub enum MontageMsg {
    /// The tray's Smart edit tool.
    Open,
    Close,
    /// What the person asks for, as typed.
    AskEdited(String),
    /// Read the cut and ask the writer.
    Begin,
    /// The writer's montage, of the cut as it was read; or why not.
    Planned(Box<Result<Planned, String>>),
    /// Lay the montage down.
    Apply,
    /// Put the montage aside, unmade.
    Discard,
    /// The Long video sheet's cut is on the timeline: edit it now, and
    /// export after, when `export` names the folder and the title.
    AfterCut {
        /// The words the narration says, in timeline seconds.
        heard: Vec<Heard>,
        /// Where to export to, and under what name, once edited.
        export: Option<(std::path::PathBuf, String)>,
    },
}

impl std::fmt::Debug for MontageMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open => write!(f, "Open"),
            Self::Close => write!(f, "Close"),
            // Typed words are never quoted in the log.
            Self::AskEdited(_) => write!(f, "AskEdited"),
            Self::Begin => write!(f, "Begin"),
            Self::Planned(result) => match result.as_ref() {
                Ok(planned) => write!(f, "Planned({} edits)", planned.montage.edits.len()),
                Err(error) => write!(f, "Planned(error {error:?})"),
            },
            Self::Apply => write!(f, "Apply"),
            Self::Discard => write!(f, "Discard"),
            Self::AfterCut { heard, .. } => write!(f, "AfterCut({} lines)", heard.len()),
        }
    }
}

/// A montage, with the cut it was made for.
pub struct Planned {
    /// The writer's edits.
    pub montage: Montage,
    /// The timeline as it was told.
    pub timeline: Arc<Timeline>,
    /// Its music clips, which cuts leave whole.
    pub music: HashSet<String>,
    /// The person asked for something.
    pub asked: bool,
}

/// The run after a Long video's cut, while it runs.
struct Auto {
    export: Option<(std::path::PathBuf, String)>,
}

/// The Smart edit sheet's state.
#[derive(Default)]
pub struct MontagePane {
    pub open: bool,
    /// What the person asks for.
    pub ask: String,
    pub running: bool,
    /// Why the last run failed, when it did.
    pub message: String,
    /// The montage read and waiting to be applied.
    planned: Option<Planned>,
    /// Set while the run after a Long video's cut is under way.
    auto: Option<Auto>,
}

impl MontagePane {
    /// Applies one message.
    pub fn update(&mut self, msg: MontageMsg, studio: &mut Studio) {
        match msg {
            MontageMsg::Open => {
                self.open = true;
                if !self.running {
                    self.message.clear();
                }
            }
            MontageMsg::Close => {
                if !self.running {
                    self.open = false;
                }
            }
            MontageMsg::AskEdited(text) => self.ask = text,
            MontageMsg::Begin => {
                let ask = self.ask.clone();
                self.begin(studio, Vec::new(), ask);
            }
            MontageMsg::AfterCut { heard, export } => {
                if self.running {
                    // A run the person started is under way: the cut is
                    // left as it is, and exported as it is.
                    if let Some((folder, title)) = export {
                        crate::panes::generate::export(folder, &title);
                    }
                    return;
                }
                self.auto = Some(Auto { export });
                self.begin(studio, heard, String::new());
                studio.notify(&t("montage.working"), false);
            }
            MontageMsg::Planned(result) => {
                self.running = false;
                match *result {
                    Ok(planned) => {
                        self.message.clear();
                        if planned.montage.edits.is_empty() {
                            self.planned = None;
                            let said = match planned.montage.summary.is_empty() {
                                true => t("montage.nothing"),
                                false => planned.montage.summary.clone(),
                            };
                            studio.notify(&said, false);
                            self.message = said;
                            self.finish_auto(studio);
                            return;
                        }
                        self.planned = Some(planned);
                        if self.auto.is_some() {
                            self.apply(studio);
                            self.finish_auto(studio);
                        }
                    }
                    Err(error) => {
                        log::warn!("montage: {error}");
                        self.message = error.clone();
                        if self.auto.is_some() {
                            studio.notify(&tf("montage.failed", &[&error]), true);
                            self.finish_auto(studio);
                        }
                    }
                }
            }
            MontageMsg::Apply => self.apply(studio),
            MontageMsg::Discard => {
                self.planned = None;
                self.message.clear();
            }
        }
    }

    /// Reads the active timeline and asks the writer, on a worker.
    fn begin(&mut self, studio: &mut Studio, heard: Vec<Heard>, ask: String) {
        if self.running {
            return;
        }
        let (key, model) = studio.prefs.generate.writer();
        if key.trim().is_empty() {
            self.message = match studio.prefs.generate.writer {
                1 => t("generate.needOpenAiWriterKey"),
                _ => t("generate.needAnthropicKey"),
            };
            if self.auto.is_some() {
                studio.notify(&self.message, true);
                self.finish_auto(studio);
            }
            return;
        }
        let timeline = Arc::new(studio.timeline().clone());
        if timeline.clips.is_empty() {
            self.message = t("montage.empty");
            self.finish_auto(studio);
            return;
        }
        let media = studio.project().media.clone();
        let project = studio
            .session
            .as_ref()
            .map(|session| session.path().to_owned());
        let language = crate::i18n::current();
        self.planned = None;
        self.message.clear();
        self.running = true;
        spawn_in_project(
            move || {
                read_and_plan(
                    timeline, media, project, heard, ask, &language, &key, &model,
                )
            },
            |studio, _, _, result| {
                studio.handle(Msg::Montage(MontageMsg::Planned(Box::new(result))));
            },
        );
    }

    /// Lays the montage waiting down, as one undo step, when the timeline
    /// is still the one it was made for.
    fn apply(&mut self, studio: &mut Studio) {
        let Some(planned) = self.planned.take() else {
            return;
        };
        if *studio.timeline() != *planned.timeline {
            self.message = t("montage.changed");
            return;
        }
        if let Some(session) = studio.session.as_mut() {
            session.end_gesture();
        }
        let laid = studio.batch(|studio| {
            montage::lay(
                &mut Montaging(studio),
                &planned.timeline,
                &planned.montage,
                &planned.music,
                planned.asked,
            )
        });
        if let Some(session) = studio.session.as_mut() {
            session.end_gesture();
        }
        log::info!(
            "montage: {} edits made, {} passed over, {:.1}s cut",
            laid.made,
            laid.passed,
            laid.cut
        );
        let mut said = tf("montage.done", &[&laid.made, &format!("{:.1}", laid.cut)]);
        if !planned.montage.summary.is_empty() {
            said = format!("{} {said}", planned.montage.summary);
        }
        studio.notify(&said, false);
        self.message.clear();
        self.open = false;
    }

    /// Ends the run after a Long video's cut: the export it held back.
    fn finish_auto(&mut self, _studio: &mut Studio) {
        if let Some(Auto {
            export: Some((folder, title)),
        }) = self.auto.take()
        {
            crate::panes::generate::export(folder, &title);
        }
    }

    /// The sheet, as the window shows it.
    pub fn data(&self) -> MontageSheetData {
        let (summary, lines) = match &self.planned {
            Some(planned) => (
                planned.montage.summary.clone(),
                montage::lines(&planned.montage),
            ),
            None => (String::new(), Vec::new()),
        };
        MontageSheetData {
            open: self.open,
            ask: self.ask.clone().into(),
            running: self.running,
            message: self.message.clone().into(),
            summary: summary.into(),
            ready: self.planned.is_some(),
            lines: ModelRc::new(VecModel::from(
                lines
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            )),
        }
    }
}

/// Where the cut's sounds go quiet, then the writer's montage of it.
#[allow(clippy::too_many_arguments)]
fn read_and_plan(
    timeline: Arc<Timeline>,
    media: Vec<MediaItem>,
    project: Option<String>,
    heard: Vec<Heard>,
    ask: String,
    language: &str,
    key: &str,
    model: &str,
) -> Result<Planned, String> {
    let quiet = quiet_of(&timeline, &media, project.as_deref());
    let (width, height) = (timeline.video.width, timeline.video.height);
    let length = timeline
        .clips
        .iter()
        .map(|clip| clip.start + clip.duration)
        .fold(0.0, f64::max);
    let reading = Reading {
        heard,
        quiet,
        ask: ask.trim().to_owned(),
        short: height > width && length <= SHORT_SECONDS,
    };
    let planned = montage::plan(&timeline, &media, &reading, language, key, model)?;
    let music = montage::music_of(&timeline, &media, &planned);
    Ok(Planned {
        montage: planned,
        timeline,
        music,
        asked: !reading.ask.is_empty(),
    })
}

/// Where each clip that is heard goes quiet, from its file's waveform -
/// the one the timeline draws, cached beside the project.
fn quiet_of(timeline: &Timeline, media: &[MediaItem], project: Option<&str>) -> Vec<Quiet> {
    let mut quiet = Vec::new();
    for clip in &timeline.clips {
        if !heard(clip, media) {
            continue;
        }
        let Some(item) = media.iter().find(|item| item.id == clip.media_id) else {
            continue;
        };
        let peaks = match concat_host::media::peaks(&item.path, clip.audio_stream, project) {
            Ok(peaks) => peaks,
            Err(error) => {
                log::warn!("montage: no waveform for {}: {error}", item.name);
                continue;
            }
        };
        let levels: Vec<f32> = peaks
            .min
            .iter()
            .zip(&peaks.max)
            .map(|(low, high)| high.max(-low))
            .collect();
        for (start, end) in montage::quiet_in(
            &levels,
            peaks.buckets_per_second,
            clip,
            montage::LEAST_QUIET,
        ) {
            quiet.push(Quiet {
                clip: clip.id.clone(),
                start,
                end,
            });
        }
    }
    quiet.sort_by(|a, b| a.start.total_cmp(&b.start));
    quiet
}

/// Whether a clip's sound is heard: a video or a sound, not muted, of a
/// file with sound.
fn heard(clip: &Clip, media: &[MediaItem]) -> bool {
    matches!(clip.kind, ClipKind::Video | ClipKind::Audio)
        && clip.muted != Some(true)
        && clip.volume > 0.0
        && media
            .iter()
            .any(|item| item.id == clip.media_id && item.has_audio)
}

/// The window's session as the montage lays itself down through it: every
/// command folded into one undo step.
struct Montaging<'a>(&'a mut Studio);

impl Editing for Montaging<'_> {
    fn apply(&mut self, command: Command) -> Option<String> {
        self.0.apply_gesture("montage", command)
    }

    fn lanes(&self) -> Vec<String> {
        self.0
            .timeline()
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect()
    }

    fn media_of(&self, path: &str) -> Option<String> {
        self.0
            .project()
            .media
            .iter()
            .find(|item| item.path == path)
            .map(|item| item.id.clone())
    }
}

impl Cutting for Montaging<'_> {
    fn clips(&self) -> Vec<Arc<Clip>> {
        self.0.timeline().clips.clone()
    }
}
