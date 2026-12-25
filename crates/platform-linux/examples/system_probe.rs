//! Prints what the desktop says about power, motion and the lock screen, for `<seconds>`.

#[cfg(target_os = "linux")]
fn main() {
    let secs = std::env::args().nth(1).and_then(|s| s.parse().ok());
    platform_linux::system::follow(|change| println!("{change:?}"));
    std::thread::sleep(std::time::Duration::from_secs(secs.unwrap_or(10)));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("system_probe runs on Linux.");
}
