//! `mistle-home [--tour]`

#[cfg(target_os = "linux")]
fn main() {
    std::process::exit(home_linux::qt::run(
        home_win::args::LaunchArgs::from_env().tour,
    ));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("mistle-home runs on Linux only.");
    std::process::exit(1);
}
