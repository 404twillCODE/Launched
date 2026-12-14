//! End-to-end checks against the fixture launcher folders in `tests/fixtures`.

use history::{
    import, match_library, merge, summarize, sync_at, LastPlayedFrom, LibraryGame, Locations,
    MatchedBy, Observation, Origin, Platform, Status,
};
use std::path::{Path, PathBuf};

const NOW: i64 = 1_750_000_000;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

/// Builds the SQLite fixtures from their SQL text into `dir`.
fn build_db(sql: &Path, dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(&std::fs::read_to_string(sql).unwrap())
        .unwrap();
    path
}

fn locations(temp: &Path) -> Locations {
    let f = fixtures();
    Locations {
        steam_root: Some(f.join("steam")),
        epic_root: Some(f.join("epic")),
        xbox_db: Some(build_db(
            &f.join("xbox/AsyncCache.sql"),
            temp,
            "AsyncCache.db",
        )),
        gog_db: Some(build_db(
            &f.join("gog/galaxy-2.0.sql"),
            temp,
            "galaxy-2.0.db",
        )),
    }
}

fn find<'a>(list: &'a [Observation], p: Platform, id: &str) -> &'a Observation {
    list.iter()
        .find(|o| o.platform == p && o.external_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("{p:?} {id} missing"))
}

#[test]
fn sync_reads_every_launcher_fixture() {
    let temp = tempfile::tempdir().unwrap();
    let result = sync_at(&locations(temp.path()), NOW);
    for l in &result.launchers {
        assert!(matches!(l.status, Status::Read { .. }), "{l:?}");
    }
    let obs = &result.observations;

    // Steam: minutes to seconds, larger total across accounts, latest date incl. manifest
    let a = find(obs, Platform::Steam, "10");
    assert_eq!(a.title, "Example Quest");
    assert_eq!(a.seconds, Some(120 * 60));
    assert_eq!(a.last_played, Some(1_710_000_000));
    let b = find(obs, Platform::Steam, "20");
    assert_eq!((b.seconds, b.last_played), (None, Some(1_690_000_000)));
    assert_eq!(find(obs, Platform::Steam, "30").seconds, Some(0));
    assert!(!obs.iter().any(|o| o.external_id.as_deref() == Some("40")));
    assert!(!obs
        .iter()
        .any(|o| o.external_id.as_deref() == Some("not-an-app")));

    // Epic: newest account only, seconds as given, no last-played date
    let e = find(obs, Platform::Epic, "ExampleArtifact");
    assert_eq!(e.title, "Sample Odyssey");
    assert_eq!(e.seconds, Some(7200));
    assert_eq!(e.last_played, None);
    assert_eq!(e.observed_at, 1_700_000_000);
    assert_eq!(
        find(obs, Platform::Epic, "UnlistedArtifact").seconds,
        Some(60)
    );
    assert!(!obs
        .iter()
        .any(|o| o.external_id.as_deref() == Some("NoTime")));

    // Xbox: signed-in user only, minutes to seconds, titles with no stat stay out
    let x = find(obs, Platform::Xbox, "111");
    assert_eq!(x.seconds, Some(5400));
    assert_eq!(x.title, "Sample Racer");
    assert!(x
        .aliases
        .contains(&"Fixture.SampleRacer_abc123".to_string()));
    assert_eq!(
        obs.iter().filter(|o| o.platform == Platform::Xbox).count(),
        1
    );

    // GOG Galaxy: minutes, dates, titles, other integrations keep their platform
    let g = find(obs, Platform::Gog, "1001");
    assert_eq!(g.title, "Sample Castle");
    assert_eq!(g.seconds, Some(9000));
    assert_eq!(g.last_played, Some(1_700_000_000));
    let only_date = find(obs, Platform::Gog, "1003");
    assert_eq!(
        (only_date.seconds, only_date.title.as_str()),
        (None, "Sample Garden")
    );
    assert_eq!(find(obs, Platform::Steam, "10").origin, Origin::Launcher);
    assert!(obs
        .iter()
        .any(|o| o.platform == Platform::Steam && o.seconds == Some(12_000)));
    assert!(!obs.iter().any(|o| o.external_id.as_deref() == Some("1002")));
}

#[test]
fn missing_launchers_are_reported_not_invented() {
    let temp = tempfile::tempdir().unwrap();
    let nowhere = temp.path().join("nowhere");
    let result = sync_at(
        &Locations {
            steam_root: Some(nowhere.clone()),
            epic_root: Some(nowhere.clone()),
            xbox_db: Some(nowhere.join("a.db")),
            gog_db: None,
        },
        NOW,
    );
    assert!(result.observations.is_empty());
    assert!(result
        .launchers
        .iter()
        .all(|l| l.status == Status::NotFound));

    // an empty but valid Xbox cache is "no data", not zero hours
    let db = temp.path().join("empty.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TABLE AsyncCache(scope TEXT, scopeVersion INTEGER, key TEXT, value TEXT);",
        )
        .unwrap();
    let result = sync_at(
        &Locations {
            xbox_db: Some(db),
            ..Default::default()
        },
        NOW,
    );
    let xbox = result
        .launchers
        .iter()
        .find(|l| l.platform == Platform::Xbox)
        .unwrap();
    assert_eq!(xbox.status, Status::NoData);
}

#[test]
fn files_import_and_everything_merges_once() {
    let temp = tempfile::tempdir().unwrap();
    let f = fixtures();
    let mut obs = sync_at(&locations(temp.path()), NOW).observations;
    let csv = import::read_file(&f.join("import/history.csv"), NOW).unwrap();
    let json = import::read_file(&f.join("import/history.json"), NOW).unwrap();
    assert_eq!(csv.len(), 2);
    assert_eq!(csv[1].platform, Platform::BattleNet);
    assert_eq!(csv[1].seconds, Some(44_100));
    assert_eq!(json.len(), 2);
    obs.extend(csv);
    obs.extend(json);

    let library = vec![
        LibraryGame {
            id: 1,
            titles: vec!["Example Quest".into()],
            ids: vec![(Platform::Steam, "10".into())],
        },
        LibraryGame {
            id: 2,
            titles: vec!["Sample Odyssey".into()],
            ids: vec![(Platform::Epic, "ExampleArtifact".into())],
        },
        LibraryGame {
            id: 3,
            titles: vec!["Sample Racer".into()],
            ids: vec![(Platform::Xbox, "Fixture.SampleRacer_abc123".into())],
        },
        LibraryGame {
            id: 4,
            titles: vec!["Sample Castle".into()],
            ids: vec![],
        },
    ];
    let report = match_library(&library, obs);
    let castle: Vec<_> = report.matched.iter().filter(|m| m.game_id == 4).collect();
    // The game has no GOG install id: the launcher record (with a title) matches by title,
    // and the title-less file row stays unmatched rather than being guessed.
    assert_eq!(castle.len(), 1);
    assert_eq!(castle[0].by, MatchedBy::Title);

    let rows = merge(&[], &report.matched);
    assert!(
        merge(&rows, &report.matched).is_empty(),
        "re-sync adds nothing"
    );

    let quest: Vec<_> = rows.iter().filter(|r| r.game_id == 1).cloned().collect();
    let h = summarize(&quest, 1800, Some(1_720_000_000));
    // Steam's own 120 min and GOG Galaxy's view of the same Steam game (200 min) share a row:
    // the larger wins, nothing is added.
    assert_eq!(h.sources.len(), 1);
    assert_eq!(h.launcher_secs, Some(12_000));
    assert_eq!(h.recorded_secs, 1800);
    assert_eq!(h.last_played, Some(1_720_000_000));
    assert_eq!(h.last_played_from, Some(LastPlayedFrom::Recorded));

    let odyssey: Vec<_> = rows.iter().filter(|r| r.game_id == 2).cloned().collect();
    let h = summarize(&odyssey, 0, None);
    assert_eq!(
        h.sources.len(),
        2,
        "launcher and file rows are shown separately"
    );
    assert_eq!(h.sources[0].origin, Origin::File);
    assert_eq!(h.sources[0].seconds, Some(9000));
    assert_eq!(h.sources[1].seconds, Some(7200));
    assert_eq!(h.launcher_secs, Some(9000));
    assert_eq!(
        h.last_played_from,
        Some(LastPlayedFrom::Source {
            platform: Platform::Epic,
            origin: Origin::File
        })
    );

    let racer: Vec<_> = rows.iter().filter(|r| r.game_id == 3).cloned().collect();
    assert_eq!(summarize(&racer, 0, None).sources.len(), 2);
    assert!(report
        .unmatched
        .iter()
        .any(|o| o.platform == Platform::BattleNet));
}
