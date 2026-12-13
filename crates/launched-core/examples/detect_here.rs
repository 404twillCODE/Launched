//! Developer tool: run the quick scan against this machine and print what it finds.
use launched_core::detect::{quick_scan, DetectOptions};

fn main() {
    let t = std::time::Instant::now();
    let found = quick_scan(&DetectOptions::default(), &|s| eprintln!("  scanning: {s}"));
    println!("{} discoveries in {:.2?}", found.len(), t.elapsed());
    let mut found = found;
    found.sort_by(|a, b| {
        (a.platform, a.title.to_lowercase()).cmp(&(b.platform, b.title.to_lowercase()))
    });
    for d in &found {
        println!(
            "{:<11} {:>4.2} {:<45} {}",
            d.platform.label(),
            d.confidence,
            d.title,
            d.install_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
    }
}
