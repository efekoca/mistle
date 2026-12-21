#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let args = home_win::args::LaunchArgs::from_env();
    let code = home_win::window::run(args);
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    let _ = home_win::args::LaunchArgs::from_env();
    eprintln!("home-win runs on Windows only.");
    std::process::exit(1);
}
