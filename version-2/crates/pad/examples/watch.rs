//! Prints Guide and Start presses for 30 seconds: `cargo run --example watch`.

fn main() {
    let Some(w) = launched_pad::watch(|b| println!("{b:?}")) else {
        eprintln!("XInput is not available on this PC.");
        return;
    };
    println!("Press Guide or Start on a controller (30 seconds)...");
    std::thread::sleep(std::time::Duration::from_secs(30));
    w.stop();
}
