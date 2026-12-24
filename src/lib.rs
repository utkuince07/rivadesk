//! Riva Desk: AnyDesk benzeri uzak masaüstü. Modül haritası README.md içinde.
#[cfg(target_os = "android")]
pub mod android;
pub mod clip;
pub mod crypto;
pub mod p2p;
pub mod proto;
pub mod relay;
pub mod video;
pub mod viewer;

#[cfg(not(target_os = "android"))]
mod desktop {
    pub mod capture;
    pub mod config;
    pub mod files;
    pub mod gui;
    pub mod host;
    pub mod input;
    pub mod pace;
    #[cfg(windows)]
    pub mod dxgi;
    pub mod platform;
    #[cfg(target_os = "linux")]
    pub mod wayland;
    #[cfg(target_os = "linux")]
    pub mod x11;
}
#[cfg(not(target_os = "android"))]
pub use desktop::*;
