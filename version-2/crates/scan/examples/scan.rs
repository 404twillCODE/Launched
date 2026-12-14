//! Scans this PC and prints what it finds.
//!
//! cargo run --release --example scan -- [--deep] [--json] [--no-sizes] [--cache FILE]
//!                                        [--folder DIR]... [--drive D:\]... [--threads N]
//!
//! `--json` prints the installs as JSON on stdout; the summary always goes to stderr.
//! `--cache FILE` loads the cache from FILE (if present) and writes the new one back, so a
//! second run shows how much an incremental scan saves.

use launched_scan::{scan_with, Env, LaunchKind, ScanCache, ScanControl, ScanOptions};
use std::path::PathBuf;

fn human(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < units.len() {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", units[i])
}

fn main() {
    let mut opts = ScanOptions::default();
    let mut json = false;
    let mut cache_file: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--deep" => opts.deep = true,
            "--json" => json = true,
            "--no-sizes" => opts.measure_sizes = false,
            "--foreground" => opts.background = false,
            "--cache" => cache_file = args.next().map(PathBuf::from),
            "--folder" => opts.folders.extend(args.next().map(PathBuf::from)),
            "--drive" => opts.drives.extend(args.next().map(PathBuf::from)),
            "--threads" => opts.threads = args.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "-h" | "--help" => {
                eprintln!("usage: scan [--deep] [--json] [--no-sizes] [--foreground] [--cache FILE] [--folder DIR]... [--drive D:\\]... [--threads N]");
                return;
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    let cache = cache_file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| ScanCache::from_json(&s))
        .unwrap_or_default();

    let control = ScanControl::new();
    let report = scan_with(&Env::system(), &opts, cache, &control);

    if let Some(f) = &cache_file {
        if let Err(e) = std::fs::write(f, report.cache.to_json()) {
            eprintln!("could not write the cache: {e}");
        }
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report.installs).expect("serialisable")
        );
    } else {
        for i in &report.installs {
            let size = i.size_bytes.map(human).unwrap_or_else(|| "-".into());
            let launch = match i.launch.kind {
                LaunchKind::Uri => i.launch.target.clone(),
                LaunchKind::Exe if i.launch.args.is_empty() => i.launch.target.clone(),
                LaunchKind::Exe => format!("{} {}", i.launch.target, i.launch.args),
            };
            println!(
                "{:<10} {:<4.2} {:>10}  {}  [{}]\n{:>29}{}",
                i.platform.id(),
                i.confidence,
                size,
                i.title,
                i.install_dir
                    .as_deref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default(),
                "",
                launch
            );
        }
    }
    let s = &report.stats;
    eprintln!();
    eprintln!(
        "{} installs in {} ms{}",
        report.installs.len(),
        s.millis,
        if report.cancelled { " (cancelled)" } else { "" }
    );
    for d in &s.detectors {
        eprintln!(
            "  {:<10} {:>4} found {:>7} ms{}",
            d.name,
            d.found,
            d.millis,
            if d.failed { "  FAILED" } else { "" }
        );
    }
    eprintln!(
        "  folders walked {}, verdicts reused {}, sizes measured {} / reused {}, duplicates merged {}",
        s.dirs_visited, s.verdicts_reused, s.sizes_measured, s.sizes_reused, s.duplicates_merged
    );
}
