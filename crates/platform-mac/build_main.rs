#[cfg(target_os = "macos")]
#[path = "build.rs"]
mod mac;

fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        mac::run();
    }
}
