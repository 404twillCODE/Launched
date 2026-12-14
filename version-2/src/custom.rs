//! What the user changes about a game in Launched 2 itself: its name, artwork, launch
//! options, tags and collections.
//!
//! Every change is kept in the game's `user_*` columns, apart from what Launched 1 and the
//! launchers report, so importing again or finding the game again never undoes it. Artwork
//! the user picks is copied into Launched's own data folder, so it stays even if the
//! original file is moved or deleted.

use crate::store::Store;
use rusqlite::{params, OptionalExtension};
use std::path::{Path, PathBuf};

/// Which picture of a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtKind {
    Cover,
    Background,
    Logo,
}

impl ArtKind {
    pub fn parse(s: &str) -> Option<ArtKind> {
        Some(match s {
            "cover" => ArtKind::Cover,
            "background" => ArtKind::Background,
            "logo" => ArtKind::Logo,
            _ => return None,
        })
    }

    fn column(self) -> &'static str {
        match self {
            ArtKind::Cover => "user_cover",
            ArtKind::Background => "user_background",
            ArtKind::Logo => "user_logo",
        }
    }

    fn name(self) -> &'static str {
        match self {
            ArtKind::Cover => "cover",
            ArtKind::Background => "background",
            ArtKind::Logo => "logo",
        }
    }
}

/// Image types the artwork pipeline can read.
pub const IMAGE_TYPES: &[&str] = &["png", "jpg", "jpeg", "webp"];
/// Pictures larger than this are refused before they are read.
const MAX_IMAGE: u64 = 64 << 20;
const MAX_TITLE: usize = 200;
const MAX_ARGS: usize = 2000;
const MAX_LABEL: usize = 40;
const MAX_LABELS: usize = 50;

/// Where copies of the user's own artwork are kept.
pub fn art_dir(root: &Path) -> PathBuf {
    root.join("custom")
}

fn gone() -> String {
    crate::GONE.to_string()
}

fn db(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Updates one `user_*` column of a game still in the library.
fn set_column(store: &Store, id: i64, column: &str, value: Option<&str>) -> Result<(), String> {
    // `column` is always one of the fixed names in this module, never user input
    let n = store
        .conn
        .execute(
            &format!("UPDATE games SET {column}=?2 WHERE id=?1 AND removed=0"),
            params![id, value],
        )
        .map_err(db)?;
    if n == 0 {
        return Err(gone());
    }
    Ok(())
}

fn user_art(store: &Store, id: i64, kind: ArtKind) -> Result<Option<String>, String> {
    store
        .conn
        .query_row(
            &format!(
                "SELECT {} FROM games WHERE id=?1 AND removed=0",
                kind.column()
            ),
            [id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(db)?
        .ok_or_else(gone)
}

/// Deletes a copy of the user's artwork, but only one Launched made in its own folder.
fn forget_copy(root: &Path, file: Option<String>) {
    let Some(file) = file.map(PathBuf::from) else {
        return;
    };
    if file.parent() == Some(art_dir(root).as_path()) {
        let _ = std::fs::remove_file(file);
    }
}

/// Uses a picture the user chose as a game's cover, background or logo. The picture is
/// checked, copied into Launched's data folder under a new name (so the window and the
/// artwork cache see a new picture) and the copy it replaces is deleted.
#[cfg(test)]
pub fn set_art(
    store: &Store,
    root: &Path,
    id: i64,
    kind: ArtKind,
    source: &Path,
) -> Result<PathBuf, String> {
    let copy = copy_art(root, id, kind, source)?;
    use_art(store, root, id, kind, &copy)?;
    Ok(copy)
}

/// Checks the picture and copies it into Launched's data folder. Needs no lock on the
/// library, so a large picture never holds anything else up.
pub fn copy_art(root: &Path, id: i64, kind: ArtKind, source: &Path) -> Result<PathBuf, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| IMAGE_TYPES.contains(&e.as_str()))
        .ok_or("Choose a PNG, JPEG or WebP picture.")?;
    let len = std::fs::metadata(source)
        .map_err(|e| format!("That picture could not be read: {e}"))?
        .len();
    if len > MAX_IMAGE {
        return Err("That picture is too large (over 64 MB).".into());
    }
    crate::art::check_image(source)
        .map_err(|_| "That file is not a picture Launched can show.".to_string())?;
    let dir = art_dir(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let copy = dir.join(format!("{id}-{}-{stamp:x}.{ext}", kind.name()));
    std::fs::copy(source, &copy).map_err(|e| format!("The picture could not be copied: {e}"))?;
    Ok(copy)
}

/// Makes a copy from [`copy_art`] the game's artwork, deleting the copy it replaces. On
/// failure the new copy is deleted instead.
pub fn use_art(
    store: &Store,
    root: &Path,
    id: i64,
    kind: ArtKind,
    copy: &Path,
) -> Result<(), String> {
    let old = match user_art(store, id, kind) {
        Ok(old) => old,
        Err(e) => {
            let _ = std::fs::remove_file(copy);
            return Err(e);
        }
    };
    if let Err(e) = set_column(store, id, kind.column(), Some(&copy.to_string_lossy())) {
        let _ = std::fs::remove_file(copy);
        return Err(e);
    }
    forget_copy(root, old);
    Ok(())
}

/// Goes back to the artwork Launched 1 or the launcher has for the game.
pub fn reset_art(store: &Store, root: &Path, id: i64, kind: ArtKind) -> Result<(), String> {
    let old = user_art(store, id, kind)?;
    set_column(store, id, kind.column(), None)?;
    forget_copy(root, old);
    Ok(())
}

/// Gives a game the user's own name. An empty name, or the original one, goes back to the
/// name Launched 1 or the launcher uses.
pub fn rename(store: &Store, id: i64, title: Option<&str>) -> Result<(), String> {
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    if let Some(t) = title {
        if t.chars().count() > MAX_TITLE {
            return Err("That name is too long.".into());
        }
        if t.chars().any(char::is_control) {
            return Err("A name cannot contain line breaks or control characters.".into());
        }
    }
    let original: String = store
        .conn
        .query_row(
            "SELECT title FROM games WHERE id=?1 AND removed=0",
            [id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db)?
        .ok_or_else(gone)?;
    set_column(store, id, "user_title", title.filter(|t| *t != original))
}

/// Saves launch options for a game started from its own program. `None` goes back to the
/// options Launched 1 or the launcher has. The start folder must be a folder on a local
/// drive; an empty one means the game's own folder.
pub fn set_launch(store: &Store, id: i64, options: Option<(&str, &str)>) -> Result<(), String> {
    let Some((args, wd)) = options else {
        set_column(store, id, "user_args", None)?;
        return set_column(store, id, "user_wd", None);
    };
    let (kind, target): (String, String) = store
        .conn
        .query_row(
            "SELECT launch_kind,launch_target FROM games WHERE id=?1 AND removed=0",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db)?
        .ok_or_else(gone)?;
    if !takes_options(&kind, &target) {
        return Err(
            "This game is started through its launcher, so set its launch options there.".into(),
        );
    }
    let args = args.trim();
    if args.chars().count() > MAX_ARGS || args.chars().any(char::is_control) {
        return Err("Those arguments cannot be used.".into());
    }
    let wd = wd.trim();
    if !wd.is_empty() {
        let p = Path::new(wd);
        if !crate::paths::is_drive_path(p) {
            return Err("The start folder must be a full path on a local drive.".into());
        }
        if !p.is_dir() {
            return Err(format!("{wd} is not a folder on this PC."));
        }
    }
    set_column(store, id, "user_args", Some(args))?;
    set_column(store, id, "user_wd", Some(wd))
}

/// Whether Launched passes launch options to a game itself: only for a game started from
/// its own program (launcher links and shortcuts carry their own).
pub fn takes_options(kind: &str, target: &str) -> bool {
    kind == "exe"
        && Path::new(target)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
}

/// Cleans up tag or collection names typed by the user: trimmed, no `|` (the separator),
/// no repeats, and within sensible lengths.
pub fn clean_labels(labels: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for l in labels {
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        if l.contains('|') || l.chars().any(char::is_control) {
            return Err(format!("\"{l}\" cannot be used as a name."));
        }
        if l.chars().count() > MAX_LABEL {
            return Err(format!("\"{l}\" is too long."));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(l)) {
            out.push(l.to_string());
        }
    }
    if out.len() > MAX_LABELS {
        return Err("That is too many.".into());
    }
    Ok(out)
}

/// Sets a game's tags (`collections` false) or collections, replacing what Launched 1 has.
pub fn set_labels(
    store: &Store,
    id: i64,
    collections: bool,
    labels: &[String],
) -> Result<Vec<String>, String> {
    let labels = clean_labels(labels)?;
    let column = if collections {
        "user_cols"
    } else {
        "user_tags"
    };
    set_column(store, id, column, Some(&labels.join("|")))?;
    Ok(labels)
}

/// A program file of the game that can lend its icon to a shortcut.
pub fn icon_source(store: &Store, id: i64) -> Option<PathBuf> {
    store
        .conn
        .query_row(
            "SELECT exe FROM installs WHERE game_id=?1 AND gone=0 AND exe IS NOT NULL
             ORDER BY available DESC, is_default DESC, id LIMIT 1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(PathBuf::from)
        .filter(|p| crate::paths::is_drive_path(p) && p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with_game() -> (Store, i64) {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO games(source,title,platform,launch_kind,launch_target,tags,collections,
                    cover,launch_args)
                 VALUES('v1:a','Made-Up Orbit','standalone','exe','C:/Games/Orbit/orbit.exe',
                    'cozy','Weekend','C:/art/orbit.jpg','-fps 60')",
                [],
            )
            .unwrap();
        let id = store.conn.last_insert_rowid();
        (store, id)
    }

    fn png(path: &Path) {
        let img = image::RgbImage::from_pixel(4, 6, image::Rgb([200, 40, 90]));
        img.save(path).unwrap();
    }

    #[test]
    fn artwork_is_copied_in_and_replaced_copies_are_deleted() {
        let (store, id) = store_with_game();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("home");
        let pic = dir.path().join("Picked Cover.PNG");
        png(&pic);

        let original = store.games(false).unwrap()[0].av.clone();
        let first = set_art(&store, &root, id, ArtKind::Cover, &pic).unwrap();
        assert!(first.starts_with(art_dir(&root)) && first.is_file());
        let row = store
            .art()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap();
        assert_eq!(row.cover.as_deref(), Some(first.as_path()));
        let av = store.games(false).unwrap()[0].av.clone();
        assert!(!av.is_empty());

        // the picture the user picked can go away; the copy stays
        std::fs::remove_file(&pic).unwrap();
        assert!(first.is_file());

        let again = dir.path().join("other.png");
        png(&again);
        let second = set_art(&store, &root, id, ArtKind::Cover, &again).unwrap();
        assert_ne!(first, second);
        assert!(!first.exists(), "the replaced copy is deleted");
        assert_ne!(store.games(false).unwrap()[0].av, av);

        reset_art(&store, &root, id, ArtKind::Cover).unwrap();
        assert!(!second.exists());
        let row = store
            .art()
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap();
        assert_eq!(row.cover, Some(PathBuf::from("C:/art/orbit.jpg")));
        // back to the original picture's stamp, so the window shows it again
        assert_eq!(store.games(false).unwrap()[0].av, original);
    }

    #[test]
    fn files_that_are_not_pictures_are_refused() {
        let (store, id) = store_with_game();
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.png");
        std::fs::write(&fake, b"not really a picture").unwrap();
        assert!(set_art(&store, dir.path(), id, ArtKind::Logo, &fake).is_err());
        let txt = dir.path().join("notes.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert!(set_art(&store, dir.path(), id, ArtKind::Logo, &txt).is_err());
        assert!(
            !art_dir(dir.path()).exists()
                || std::fs::read_dir(art_dir(dir.path()))
                    .unwrap()
                    .next()
                    .is_none()
        );
        assert!(set_art(&store, dir.path(), 999, ArtKind::Logo, &txt).is_err());
    }

    #[test]
    fn rename_and_reset() {
        let (store, id) = store_with_game();
        rename(&store, id, Some("  Orbit: My Way ")).unwrap();
        assert_eq!(store.games(false).unwrap()[0].title, "Orbit: My Way");
        assert_eq!(
            store.launch_info(id).unwrap().unwrap().title,
            "Orbit: My Way"
        );
        let d = store.details(id).unwrap().unwrap();
        assert!(d.custom.title);
        assert_eq!(d.source_title, "Made-Up Orbit");
        assert!(rename(&store, id, Some("bad\nname")).is_err());
        // naming it back to the original is the same as resetting
        rename(&store, id, Some("Made-Up Orbit")).unwrap();
        assert!(!store.details(id).unwrap().unwrap().custom.title);
        rename(&store, id, Some("Again")).unwrap();
        rename(&store, id, None).unwrap();
        assert_eq!(store.games(false).unwrap()[0].title, "Made-Up Orbit");
    }

    #[test]
    fn launch_options_are_checked_and_used() {
        let (store, id) = store_with_game();
        let dir = tempfile::tempdir().unwrap();
        let wd = dir.path().to_string_lossy().into_owned();
        set_launch(&store, id, Some(("-windowed -novid", &wd))).unwrap();
        let info = store.launch_info(id).unwrap().unwrap();
        assert_eq!(info.args, "-windowed -novid");
        assert_eq!(info.working_dir.as_deref(), Some(wd.as_str()));
        assert!(store.details(id).unwrap().unwrap().custom.launch);

        // an empty start folder means the game's own folder
        set_launch(&store, id, Some(("", ""))).unwrap();
        let info = store.launch_info(id).unwrap().unwrap();
        assert_eq!((info.args.as_str(), info.working_dir), ("", None));

        assert!(set_launch(&store, id, Some(("", "\\\\server\\share"))).is_err());
        assert!(set_launch(&store, id, Some(("", "C:/no/such/folder/here"))).is_err());
        assert!(set_launch(&store, id, Some(("a\u{0}b", ""))).is_err());

        set_launch(&store, id, None).unwrap();
        assert_eq!(store.launch_info(id).unwrap().unwrap().args, "-fps 60");

        store
            .conn
            .execute(
                "UPDATE games SET launch_kind='uri', launch_target='steam://rungameid/5' WHERE id=?1",
                [id],
            )
            .unwrap();
        assert!(set_launch(&store, id, Some(("-x", ""))).is_err());
        assert!(takes_options("exe", "C:/a/b.EXE"));
        assert!(!takes_options("exe", "C:/a/b.lnk"));
    }

    #[test]
    fn tags_and_collections_are_cleaned() {
        let (store, id) = store_with_game();
        let tags = set_labels(
            &store,
            id,
            false,
            &[" co-op ".into(), "Co-op".into(), "".into(), "retro".into()],
        )
        .unwrap();
        assert_eq!(tags, ["co-op", "retro"]);
        set_labels(&store, id, true, &[]).unwrap();
        let g = &store.games(false).unwrap()[0];
        assert_eq!((g.tags.as_str(), g.cols.as_str()), ("co-op|retro", ""));
        assert!(set_labels(&store, id, false, &["a|b".into()]).is_err());
        assert!(set_labels(&store, 999, false, &[]).is_err());
    }
}
