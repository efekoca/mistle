#[cfg(target_os = "macos")]
#[path = "still.rs"]
mod mac;

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
}
