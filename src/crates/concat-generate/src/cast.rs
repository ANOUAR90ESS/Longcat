// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer and Concat contributors

//! The character library: a tale's characters kept beyond the tale.
//!
//! A channel of tales has heroes that come back, and a hero drawn anew
//! for every tale is a stranger in each (the owner's MagicLight, 7 Dec).
//! A character saved here keeps their name, how they look, their sheet
//! and their voice, in a folder of their own under the app's data: a tale
//! told with them uses them as they are - their look given to the writer
//! word for word, their sheet not drawn again, their voice the same.
//!
//! A character can also start from a picture of the person's own: the
//! writer describes who it shows, and the sheet is drawn from it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::job::Job;
use crate::storyboard::Character;

/// What a saved character keeps beside their sheet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    /// Their name and look, as a tale's cast holds them.
    pub character: Character,
    /// The voice they speak in, by its ElevenLabs id; empty for none yet.
    pub voice: String,
    /// Their sheet, once the folder is read; not written.
    #[serde(skip)]
    pub sheet: PathBuf,
}

/// The file a character's folder keeps them in, beside `sheet.png`.
const ABOUT: &str = "character.json";
/// The sheet's file name in a character's folder, its extension the
/// picture's own.
const SHEET: &str = "sheet";

/// The folder a character called `name` is kept in, under `library`.
pub fn folder(library: &Path, name: &str) -> PathBuf {
    library.join(crate::job::portrait_stem(name))
}

/// Every character in `library` that has a sheet, by name.
pub fn list(library: &Path) -> Vec<Saved> {
    let Ok(entries) = std::fs::read_dir(library) else {
        return Vec::new();
    };
    let mut saved: Vec<Saved> = entries
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            let bytes = std::fs::read(dir.join(ABOUT)).ok()?;
            let mut one: Saved = serde_json::from_slice(&bytes).ok()?;
            one.sheet =
                crate::providers::existing(&dir, SHEET, &crate::providers::SHOT_EXTENSIONS)?;
            (!one.character.name.trim().is_empty()).then_some(one)
        })
        .collect();
    saved.sort_by_key(|one| one.character.name.to_lowercase());
    saved
}

/// Keeps `character`, their sheet at `sheet` and their voice in
/// `library`, over whoever of the same name was there.
pub fn save(
    library: &Path,
    character: &Character,
    sheet: &Path,
    voice: &str,
) -> Result<(), String> {
    let name = character.name.trim();
    if name.is_empty() {
        return Err("a character needs a name".to_owned());
    }
    let dir = folder(library, name);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let extension = sheet
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("png");
    // The old sheet goes, whatever its extension: one sheet a character.
    while let Some(old) =
        crate::providers::existing(&dir, SHEET, &crate::providers::SHOT_EXTENSIONS)
    {
        if old == sheet || std::fs::remove_file(&old).is_err() {
            break;
        }
    }
    let kept = dir.join(format!("{SHEET}.{extension}"));
    if kept != sheet {
        std::fs::copy(sheet, &kept).map_err(|error| format!("{}: {error}", kept.display()))?;
    }
    let about = Saved {
        character: Character {
            name: name.to_owned(),
            look: character.look.trim().to_owned(),
        },
        voice: voice.trim().to_owned(),
        sheet: PathBuf::new(),
    };
    let bytes = serde_json::to_vec_pretty(&about).map_err(|error| error.to_string())?;
    std::fs::write(dir.join(ABOUT), bytes).map_err(|error| format!("{}: {error}", dir.display()))
}

/// Takes the character called `name` out of `library`.
pub fn remove(library: &Path, name: &str) -> Result<(), String> {
    let dir = folder(library, name);
    std::fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))
}

/// A new character called `name` from the picture at `photo`: the writer
/// says how they look, their sheet is drawn from the picture, and both are
/// kept in `library`. A still's price is spent on the sheet.
pub fn from_picture(
    library: &Path,
    name: &str,
    photo: &Path,
    pictures: &crate::makers::Pictures,
    key: &str,
    model: &str,
) -> Result<Saved, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a character needs a name".to_owned());
    }
    let look = crate::writer::describe_character(photo, name, key, model)?;
    let character = Character {
        name: name.to_owned(),
        look,
    };
    let dir = folder(library, name);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let prompt = crate::storyboard::sheet_prompt(&character, "");
    let sheet = crate::providers::retry(|| pictures.from_photo(photo, &prompt, &dir, SHEET))?;
    save(library, &character, &sheet, "")?;
    list(library)
        .into_iter()
        .find(|one| one.character.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| "the character could not be kept".to_owned())
}

/// Keeps every character of `job`'s tale that has a sheet in `library`,
/// with the voice the tale gave them. How many were kept.
pub fn save_tale(library: &Path, job: &Job, cast: &[Character]) -> Result<usize, String> {
    let voices = job.kept_voices();
    let mut kept = 0;
    for one in cast.iter().filter(|one| !one.name.trim().is_empty()) {
        let Some(sheet) = job.portrait_of(&one.name) else {
            continue;
        };
        let voice = voices
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(one.name.trim()))
            .map_or("", |(_, voice)| voice.as_str());
        save(library, one, &sheet, voice)?;
        kept += 1;
    }
    Ok(kept)
}

/// Puts `saved` into `job` before its pictures are drawn: each sheet as
/// the tale's own, so it is not drawn again, and each voice beside the
/// voices the tale picks for the rest.
pub fn seed(job: &Job, saved: &[Saved]) -> Result<(), String> {
    if saved.is_empty() {
        return Ok(());
    }
    let dir = job.characters_dir();
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    for one in saved {
        if job.portrait_of(&one.character.name).is_some() {
            continue;
        }
        let extension = one
            .sheet
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("png");
        let out = dir.join(format!(
            "{}.{extension}",
            crate::job::portrait_stem(&one.character.name)
        ));
        std::fs::copy(&one.sheet, &out).map_err(|error| format!("{}: {error}", out.display()))?;
    }
    let voices: Vec<(String, String)> = saved
        .iter()
        .filter(|one| !one.voice.trim().is_empty())
        .map(|one| {
            (
                one.character.name.trim().to_owned(),
                one.voice.trim().to_owned(),
            )
        })
        .collect();
    job.add_voices(&voices)
}

/// `cast` as a tale told with `saved` has it: a saved character the
/// writer named keeps their saved look word for word, and one it left
/// out is added, four at most in all.
pub fn with_saved(mut cast: Vec<Character>, saved: &[Character]) -> Vec<Character> {
    for one in saved.iter().filter(|one| !one.name.trim().is_empty()) {
        match cast
            .iter_mut()
            .find(|named| named.name.trim().eq_ignore_ascii_case(one.name.trim()))
        {
            Some(named) => named.look = one.look.clone(),
            None => cast.insert(0, one.clone()),
        }
    }
    cast.truncate(4);
    cast
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cast-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A character saved is listed with their look, voice and sheet, kept
    /// over by a second save of the same name, and taken out by name.
    #[test]
    fn a_character_is_saved_listed_and_removed() {
        let root = temp("library");
        let library = root.join("characters");
        let sheet = root.join("pip.png");
        std::fs::write(&sheet, b"png").unwrap();
        let pip = Character {
            name: "Pip".into(),
            look: "a small round robot, blue paint".into(),
        };
        save(&library, &pip, &sheet, "voice-1").unwrap();
        let listed = list(&library);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].character, pip);
        assert_eq!(listed[0].voice, "voice-1");
        assert!(listed[0].sheet.ends_with("pip/sheet.png"));
        let jpeg = root.join("pip.jpg");
        std::fs::write(&jpeg, b"jpg").unwrap();
        save(&library, &pip, &jpeg, "").unwrap();
        let listed = list(&library);
        assert!(
            listed[0].sheet.ends_with("pip/sheet.jpg"),
            "one sheet a character"
        );
        assert!(listed[0].voice.is_empty());
        remove(&library, "PIP").unwrap();
        assert!(list(&library).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A saved character keeps their look in the writer's cast, and one
    /// the writer left out leads it.
    #[test]
    fn a_saved_character_keeps_their_look() {
        let written = vec![
            Character {
                name: "pip".into(),
                look: "a robot".into(),
            },
            Character {
                name: "Mo".into(),
                look: "a cat".into(),
            },
        ];
        let saved = vec![
            Character {
                name: "Pip".into(),
                look: "a small round robot, blue paint".into(),
            },
            Character {
                name: "Zed".into(),
                look: "a tall heron".into(),
            },
        ];
        let cast = with_saved(written, &saved);
        let looks: Vec<(&str, &str)> = cast
            .iter()
            .map(|one| (one.name.as_str(), one.look.as_str()))
            .collect();
        assert_eq!(
            looks,
            [
                ("Zed", "a tall heron"),
                ("pip", "a small round robot, blue paint"),
                ("Mo", "a cat"),
            ]
        );
    }

    /// A tale told with saved characters has their sheets as its own and
    /// their voices kept, and saving the tale keeps them back.
    #[test]
    fn a_tale_is_seeded_and_saved_back() {
        let root = temp("seed");
        let library = root.join("characters");
        let sheet = root.join("in.png");
        std::fs::write(&sheet, b"png").unwrap();
        let pip = Character {
            name: "Pip".into(),
            look: "a robot".into(),
        };
        save(&library, &pip, &sheet, "voice-1").unwrap();
        let job = Job::new(&root.join("project"), "tale");
        seed(&job, &list(&library)).unwrap();
        assert!(job.portrait_of("Pip").is_some());
        assert_eq!(
            job.kept_voices(),
            [("Pip".to_owned(), "voice-1".to_owned())]
        );
        let other = root.join("other");
        assert_eq!(
            save_tale(&other, &job, std::slice::from_ref(&pip)).unwrap(),
            1
        );
        assert_eq!(list(&other)[0].voice, "voice-1");
        let _ = std::fs::remove_dir_all(&root);
    }
}
