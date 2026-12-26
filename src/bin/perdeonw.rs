#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

//! Windowed (no-console) launcher binary for Windows Start Menu and HKCU\Run autostart.
//! Shares the exact same CLI/GUI/daemon implementation as `perdeon`.

fn main() {
    perdeon::cli::run_binary_entry();
}
