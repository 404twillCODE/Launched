//! Players against a running server:
//! `TOGETHER_SERVER=ws://127.0.0.1:8787 cargo test --test room -- --ignored`

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use serde_json::json;
use together::protocol::Phase;
use together::{Action, Client, LocalGame, Mode, View};

fn join(server: &str, mode: Mode, name: &str) -> (Client, Receiver<View>) {
    let (tx, rx) = channel();
    let client = Client::connect(server, mode, name, json!({ "hat": name }), move |v| {
        let _ = tx.send(v);
    })
    .expect("connect");
    (client, rx)
}

fn until(rx: &Receiver<View>, what: impl Fn(&View) -> bool) -> View {
    loop {
        let v = rx.recv_timeout(Duration::from_secs(10)).expect("a view");
        if what(&v) {
            return v;
        }
    }
}

fn games(base: i64, titles: &[&str], secs: u64) -> Vec<LocalGame> {
    titles
        .iter()
        .enumerate()
        .map(|(i, t)| LocalGame {
            id: base + i as i64,
            title: t.to_string(),
            secs,
            ..LocalGame::default()
        })
        .collect()
}

#[test]
#[ignore = "needs a server"]
fn a_group_from_start_to_close() {
    let server = std::env::var("TOGETHER_SERVER").expect("TOGETHER_SERVER");
    let (a, ra) = join(&server, Mode::Create, "Ann");
    let code = until(&ra, |v| v.players.len() == 1).code;
    assert_eq!(code.len(), 8);
    let spaced = format!("{}-{}", &code[..4], &code[4..]).to_lowercase();
    let (b, rb) = join(&server, Mode::Join(spaced), "Bob");
    let (c, rc) = join(&server, Mode::Join(code.clone()), "Cat");
    let v = until(&ra, |v| v.players.len() == 3);
    assert!(v.host && v.players.iter().any(|p| p.look["hat"] == "Cat"));

    let all = ["Alpha", "Bravo", "Charlie", "Delta", "Echo"];
    a.set_games(games(100, &all, 3600), true);
    b.set_games(games(200, &all[..4], 7200), true);
    c.set_games(games(300, &all[..3], 60), true);
    let ready = |v: &View| v.players.iter().filter(|p| p.ready).count() == 3;
    assert_eq!(until(&ra, ready).shared.len(), 3);

    // anyone may change their look, and the others see it
    b.set_look(json!({ "hat": "crown" }));
    until(&ra, |v| v.players.iter().any(|p| p.look["hat"] == "crown"));

    // only the host may start
    b.act(Action::Start);
    until(&rb, |v| v.error.is_some());

    a.act(Action::Start);
    let picked = |v: &View| v.phase == Phase::Picked;
    let (va, vb, vc) = (until(&ra, picked), until(&rb, picked), until(&rc, picked));
    let first = va.pick.expect("a pick");
    for v in [&vb, &vc] {
        let p = v.pick.as_ref().unwrap();
        assert_eq!((&p.game.key, p.index, p.total), (&first.game.key, 1, 3));
    }
    assert_eq!(first.game.secs.len(), 3);
    assert!(vc.pick.unwrap().game.mine.is_some_and(|id| id >= 300));

    // rerolls walk the same order, for everyone, without repeats
    let mut seen = vec![first.game.key.clone()];
    for index in 2..=3 {
        a.act(Action::Reroll);
        let at = |v: &View| v.pick.as_ref().is_some_and(|p| p.index == index);
        let key = until(&ra, at).pick.unwrap().game.key;
        assert_eq!(until(&rb, at).pick.unwrap().game.key, key);
        assert!(!seen.contains(&key));
        seen.push(key);
    }

    // someone leaving does not move the pick
    drop(c);
    let v = until(&rb, |v| v.players.iter().any(|p| !p.here));
    assert_eq!(v.pick.unwrap().game.key, seen[2]);

    a.act(Action::Lock);
    until(&rb, |v| v.phase == Phase::Locked);
    a.act(Action::Close);
    let end = until(&rb, |v| !v.open);
    assert_eq!(end.why.as_deref(), Some("The host closed the group."));
    until(&ra, |v| !v.open);
    std::thread::sleep(Duration::from_millis(500));
    assert!(a.ended() && b.ended());

    // the room is gone
    let gone = Client::connect(&server, Mode::Join(code), "Dan", json!({}), |_| {});
    assert_eq!(gone.err().as_deref(), Some("No group has that code."));
}

#[test]
#[ignore = "needs a server"]
fn an_emptied_group_is_deleted() {
    let server = std::env::var("TOGETHER_SERVER").expect("TOGETHER_SERVER");
    let (a, ra) = join(&server, Mode::Create, "Ann");
    let code = until(&ra, |v| v.players.len() == 1).code;
    let (b, rb) = join(&server, Mode::Join(code.clone()), "Bob");
    until(&rb, |v| v.players.len() == 2);
    // a host who drops out hands the lobby on
    drop(a);
    assert!(until(&rb, |v| v.players.len() == 1).host);
    drop(b);
    std::thread::sleep(Duration::from_millis(1000));
    let gone = Client::connect(&server, Mode::Join(code), "Dan", json!({}), |_| {});
    assert_eq!(gone.err().as_deref(), Some("No group has that code."));
}
