//! Scans a synthetic Steam folder with two libraries.

use std::fs;
use std::path::{Path, PathBuf};

use launched_updates::steam::scan_steam;
use launched_updates::{GameUpdate, HandOffEffect, HandOffTarget, PlatformStatus, UpdateState};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

/// Copies the fixtures to a fresh folder and writes a `libraryfolders.vdf`
/// that points at both libraries by absolute path, as Steam does.
fn setup(name: &str, list_second_library: bool) -> PathBuf {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&base);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/steam");
    copy_dir(&src, &base);
    let main = base.join("main");
    let second = base.join("second");
    let esc = |p: &Path| p.to_string_lossy().replace('\\', "\\\\");
    let mut vdf = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n",
        esc(&main)
    );
    if list_second_library {
        vdf.push_str(&format!(
            "\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n",
            esc(&second)
        ));
    }
    vdf.push_str("}\n");
    fs::write(main.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
    main
}

fn games(status: &PlatformStatus) -> &[GameUpdate] {
    match status {
        PlatformStatus::Checked { games, .. } => games,
        other => panic!("expected Checked, got {other:?}"),
    }
}

fn find<'a>(games: &'a [GameUpdate], id: &str) -> &'a GameUpdate {
    games.iter().find(|g| g.id == id).unwrap()
}

#[test]
fn finds_exactly_the_flagged_games_across_libraries() {
    let root = setup("two_libraries", true);
    let status = scan_steam(&root, Some(false));
    let games = games(&status);

    let mut pending: Vec<&str> = games
        .iter()
        .filter(|g| g.is_pending())
        .map(|g| g.id.as_str())
        .collect();
    pending.sort();
    assert_eq!(pending, ["900001", "900003", "900005"]);

    // Every manifest file is accounted for once; the duplicate app id in the
    // second library is dropped in favour of the first.
    assert_eq!(games.len(), 7);
    assert_eq!(find(games, "900001").name, "Alpha Sample");

    assert_eq!(find(games, "900002").state, UpdateState::NoneKnown);
    assert_eq!(find(games, "900006").state, UpdateState::NoneKnown);
    assert_eq!(find(games, "900007").state, UpdateState::InstallIncomplete);
    assert!(matches!(
        find(games, "900004").state,
        UpdateState::CannotCheck { .. }
    ));
}

#[test]
fn pending_details_and_hand_off() {
    let root = setup("details", true);
    let status = scan_steam(&root, None);
    let games = games(&status);

    let alpha = find(games, "900001");
    let UpdateState::Pending(p) = &alpha.state else {
        panic!("expected pending");
    };
    assert_eq!(p.installed_build, Some(1000));
    assert_eq!(p.target_build, Some(2000));
    assert_eq!(p.download_bytes, Some(31_687_824));
    assert!(p.scheduled_for.is_some());
    assert!(p.recorded_at.is_some());
    assert_eq!(
        alpha.install_dir.as_deref(),
        Some(root.join("steamapps/common/Alpha Sample").as_path())
    );
    let hand_off = alpha.hand_off.as_ref().unwrap();
    assert_eq!(hand_off.effect, HandOffEffect::OpensGamePage);
    assert_eq!(
        hand_off.target,
        HandOffTarget::Uri("steam://nav/games/details/900001".into())
    );

    // Lower target build is still pending, with no scheduled time recorded.
    let UpdateState::Pending(p) = &find(games, "900005").state else {
        panic!("expected pending");
    };
    assert_eq!(p.target_build, Some(4500));
    assert_eq!(p.scheduled_for, None);

    // Nothing that is not pending carries an update hand-off.
    assert!(games
        .iter()
        .filter(|g| !g.is_pending())
        .all(|g| g.hand_off.is_none()));
}

#[test]
fn records_freshness_from_the_content_log() {
    let root = setup("freshness", true);
    let log_time = fs::metadata(root.join("logs/content_log.txt"))
        .unwrap()
        .modified()
        .unwrap();
    match scan_steam(&root, Some(true)) {
        PlatformStatus::Checked {
            as_of,
            launcher_running,
            ..
        } => {
            assert_eq!(as_of, Some(log_time));
            assert_eq!(launcher_running, Some(true));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn update_passed_over_by_steam_is_marked_overdue() {
    let root = setup("overdue", true);
    let status = scan_steam(&root, Some(false));
    let PlatformStatus::Checked { as_of, games, .. } = &status else {
        panic!("expected Checked");
    };
    let overdue = |id: &str| match &find(games, id).state {
        UpdateState::Pending(p) => p.overdue(*as_of),
        other => panic!("expected pending, got {other:?}"),
    };
    // Scheduled in 2023, before the log was last written: Steam held it.
    assert!(overdue("900003"));
    // Scheduled far ahead, or not scheduled at all: not overdue.
    assert!(!overdue("900001"));
    assert!(!overdue("900005"));
    // Without a record time nothing can be called overdue.
    let UpdateState::Pending(p) = &find(games, "900003").state else {
        unreachable!()
    };
    assert!(!p.overdue(None));
    assert!(!find(games, "900003").hand_off.as_ref().unwrap().verified);
}

#[test]
fn unlisted_library_is_not_read() {
    let root = setup("one_library", false);
    let status = scan_steam(&root, None);
    let ids: Vec<&str> = games(&status).iter().map(|g| g.id.as_str()).collect();
    assert!(!ids.contains(&"900005"));
    assert_eq!(ids.len(), 4);
}

#[test]
fn missing_steam_folder_is_cannot_check_not_an_empty_list() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("does_not_exist");
    assert!(matches!(
        scan_steam(&root, None),
        PlatformStatus::CannotCheck { .. }
    ));
}
