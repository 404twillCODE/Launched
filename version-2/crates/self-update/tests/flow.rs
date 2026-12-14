//! A whole update against a local release feed: check, download, verify, swap.

use self_update::{apply_update, check_feed, download_for, Feed};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

type Files = Arc<Mutex<HashMap<String, Vec<u8>>>>;

/// Serves the files in the table over plain HTTP until the test process ends.
fn serve() -> (String, Files) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files: Files = Arc::default();
    let table = files.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let table = table.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    return;
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                        break;
                    }
                }
                let path = request.split_whitespace().nth(1).unwrap_or("");
                let body = table.lock().unwrap().get(path).cloned();
                let mut stream = stream;
                let _ = match body {
                    Some(body) => stream
                        .write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .and_then(|_| stream.write_all(&body)),
                    None => stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ),
                };
            });
        }
    });
    (base, files)
}

/// A local release `v2.0.0` carrying `exe`, with `listed` as the checksum file's entry name.
fn release(exe: &[u8], listed: &str) -> Feed {
    let (base, files) = serve();
    let (tag, name) = ("v2.0.0", "launched-2.0.0-x64.exe");
    let sums = format!(
        "{:x}  Launched-2.0.0-portable-x64.zip\r\n{:x}  Launched-2.0.0-setup-x64.exe\r\n{:x}  {listed}\r\n",
        Sha256::digest(b"zip"),
        Sha256::digest(b"setup"),
        Sha256::digest(exe)
    );
    let latest = serde_json::json!({
        "tag_name": tag, "draft": false, "prerelease": false,
        "assets": [
            {"name": "Launched-2.0.0-setup-x64.exe", "size": 5,
             "browser_download_url": format!("{base}/dl/{tag}/Launched-2.0.0-setup-x64.exe")},
            {"name": name, "size": exe.len(),
             "browser_download_url": format!("{base}/dl/{tag}/{name}")},
            {"name": "SHA256SUMS.txt", "size": sums.len(),
             "browser_download_url": format!("{base}/dl/{tag}/SHA256SUMS.txt")}
        ]
    });
    let mut table = files.lock().unwrap();
    table.insert("/latest".into(), latest.to_string().into_bytes());
    table.insert(format!("/dl/{tag}/{name}"), exe.to_vec());
    table.insert(format!("/dl/{tag}/SHA256SUMS.txt"), sums.into_bytes());
    Feed {
        latest: format!("{base}/latest"),
        downloads: format!("{base}/dl/"),
        pages: format!("{base}/tag/"),
    }
}

fn exited_pid() -> u32 {
    let mut child = std::process::Command::new("cmd")
        .args(["/c", "exit"])
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

/// The plan names the process that staged it (this test); point it at one that has exited.
fn set_parent(plan: &Path, pid: u32) {
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(plan).unwrap()).unwrap();
    v["parent_pid"] = pid.into();
    fs::write(plan, v.to_string()).unwrap();
}

#[test]
fn installed_and_portable_copies_update_in_place() {
    let new_exe = b"MZ launched 2.0.0 executable".repeat(5000);
    let feed = release(&new_exe, "launched-2.0.0-x64.exe");
    for portable in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Launched");
        fs::create_dir_all(&app).unwrap();
        let target = app.join("launched.exe");
        fs::write(&target, b"MZ launched 2.0.0-alpha.1").unwrap();
        let data = if portable {
            fs::write(app.join("portable.flag"), b"").unwrap();
            app.join("data")
        } else {
            dir.path().join("LocalAppData").join("Launched").join("v2")
        };
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("launched-v2.db"), b"library").unwrap();

        let found = check_feed(&feed, "2.0.0-alpha.1").unwrap().unwrap();
        assert_eq!(found.version.to_string(), "2.0.0");
        assert!(check_feed(&feed, "2.0.0").unwrap().is_none());

        let seen = std::cell::Cell::new(0);
        let staged = download_for(&found, &data, &target, |got, total| {
            assert_eq!(total, new_exe.len() as u64);
            seen.set(got);
        })
        .unwrap();
        assert_eq!(seen.get(), new_exe.len() as u64);
        assert!(staged.helper.starts_with(data.join("updates")));
        assert_eq!(
            fs::read(&staged.helper).unwrap(),
            b"MZ launched 2.0.0-alpha.1"
        );

        set_parent(&staged.plan, exited_pid());
        apply_update(&staged.plan, false).unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_exe);
        assert_eq!(fs::read(data.join("launched-v2.db")).unwrap(), b"library");
        assert_eq!(app.join("portable.flag").is_file(), portable);
        let beside: Vec<_> = fs::read_dir(&app)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".update-"))
            .collect();
        assert!(beside.is_empty(), "left behind: {beside:?}");
        assert!(!staged.plan.exists());
    }
}

#[test]
fn a_restart_starts_the_new_executable() {
    // Any small program that exits by itself stands in for the new version.
    let stand_in = fs::read(r"C:\Windows\System32\whoami.exe").unwrap();
    let feed = release(&stand_in, "launched-2.0.0-x64.exe");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("launched.exe");
    fs::write(&target, b"MZ old").unwrap();
    let data = dir.path().join("data");
    let found = check_feed(&feed, "0.1.27").unwrap().unwrap();
    let staged = download_for(&found, &data, &target, |_, _| {}).unwrap();
    set_parent(&staged.plan, exited_pid());
    apply_update(&staged.plan, true).unwrap();
    assert_eq!(fs::read(&target).unwrap(), stand_in);
}

#[test]
fn a_wrong_checksum_downloads_nothing_and_keeps_the_app() {
    let feed = release(b"MZ new", "launched-2.0.1-x64.exe");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("launched.exe");
    fs::write(&target, b"MZ old").unwrap();
    let data = dir.path().join("data");
    let found = check_feed(&feed, "2.0.0-alpha.1").unwrap().unwrap();
    assert!(download_for(&found, &data, &target, |_, _| {}).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"MZ old");
    let left = fs::read_dir(data.join("updates")).map_or(0, |d| d.count());
    assert_eq!(left, 0);
}
