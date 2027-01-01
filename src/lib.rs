#![forbid(unsafe_code)]

pub mod cli;
pub mod config;
pub mod core;
pub mod daemon;
#[cfg(target_os = "linux")]
pub mod dbus;
#[cfg(feature = "gui")]
pub mod gui;
pub mod install;
pub mod ipc;
#[cfg(target_os = "linux")]
pub mod jail;
pub mod mcp;
pub mod modes;
pub mod notify;
pub mod platform;
pub mod poster;
pub mod presets;
pub mod service;
#[cfg(target_os = "linux")]
pub mod sleep;
pub mod state;
pub mod triggers;
#[cfg(feature = "gui")]
mod updates;
pub mod video;
mod watchdog;
#[cfg(target_os = "linux")]
pub mod x11;
