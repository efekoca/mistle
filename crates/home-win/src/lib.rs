//! Windows WebView2 host for Mistle Home.
//!
//! Pure protocol, path, IPC state-machine, image, and video-validation modules build and test on
//! every host (macOS and Windows); Win32, WebView2, and Media Foundation modules are `cfg(windows)`.

pub mod args;
pub mod bridge;
pub mod client;
pub mod paths;
#[cfg(windows)]
pub mod pipe_client;
pub mod protocol;
pub mod video;
pub mod wake;
pub mod webview;
pub mod window;
pub mod words;
