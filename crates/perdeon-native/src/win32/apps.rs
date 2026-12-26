//! Programs the user sees, for a list to choose from.

use std::collections::BTreeSet;

use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
};

/// Whether Windows shows its own texts in Turkish.
#[allow(unsafe_code)]
pub fn system_is_turkish() -> bool {
    const LANG_TURKISH: u16 = 0x1f;
    let language = unsafe { GetUserDefaultUILanguage() };
    language & 0x3ff == LANG_TURKISH
}

/// File names of the running programs that have a visible window with a title.
#[allow(unsafe_code)]
pub fn programs_with_windows() -> Vec<String> {
    let mut pids: BTreeSet<u32> = BTreeSet::new();
    // SAFETY: the callback runs only during this call, while `pids` is alive.
    let _ = unsafe { EnumWindows(Some(collect_pid), LPARAM(&mut pids as *mut _ as isize)) };
    pids.remove(&std::process::id());

    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let mut names = BTreeSet::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        if pids.contains(&entry.th32ProcessID) {
            let len = entry.szExeFile.iter().position(|&c| c == 0);
            names.insert(String::from_utf16_lossy(
                &entry.szExeFile[..len.unwrap_or(entry.szExeFile.len())],
            ));
        }
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    let _ = unsafe { CloseHandle(snapshot) };
    names.into_iter().filter(|n| !n.is_empty()).collect()
}

#[allow(unsafe_code)]
unsafe extern "system" fn collect_pid(window: HWND, pids: LPARAM) -> BOOL {
    if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        (*(pids.0 as *mut BTreeSet<u32>)).insert(pid);
    }
    true.into()
}
