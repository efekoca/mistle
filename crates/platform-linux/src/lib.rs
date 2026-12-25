//! The agent's Linux system layer. Modules that only shape data build on every host, so their
//! tests run on the Mac too; modules that call the system are `cfg(target_os = "linux")`.

pub mod kwin;
#[cfg(target_os = "linux")]
pub mod overlay;
pub mod shaders;
#[cfg(target_os = "linux")]
pub mod vulkan;
