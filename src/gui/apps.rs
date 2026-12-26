//! Names people know for the programs that Perdeon watches.

use std::collections::BTreeMap;

use crate::gui::i18n::Lang;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct App {
    pub name: String,
    /// What the automation compares with the running programs.
    pub process: String,
}

/// Programs people often present or connect with: process, Turkish name, English name.
#[cfg(target_os = "windows")]
const KNOWN: &[(&str, &str, &str)] = &[
    ("POWERPNT.EXE", "PowerPoint", "PowerPoint"),
    (
        "mstsc.exe",
        "Uzak Masaüstü Bağlantısı",
        "Remote Desktop Connection",
    ),
    ("Zoom.exe", "Zoom", "Zoom"),
    ("ms-teams.exe", "Microsoft Teams", "Microsoft Teams"),
    ("vlc.exe", "VLC", "VLC"),
    ("AnyDesk.exe", "AnyDesk", "AnyDesk"),
    ("RustDesk.exe", "RustDesk", "RustDesk"),
];

#[cfg(target_os = "macos")]
const KNOWN: &[(&str, &str, &str)] = &[
    ("Keynote", "Keynote", "Keynote"),
    ("Microsoft PowerPoint", "PowerPoint", "PowerPoint"),
    ("Windows App", "Windows App", "Windows App"),
    ("zoom.us", "Zoom", "Zoom"),
    ("MSTeams", "Microsoft Teams", "Microsoft Teams"),
    ("VLC", "VLC", "VLC"),
    ("AnyDesk", "AnyDesk", "AnyDesk"),
    ("RustDesk", "RustDesk", "RustDesk"),
];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const KNOWN: &[(&str, &str, &str)] = &[
    ("soffice.bin", "LibreOffice", "LibreOffice"),
    ("remmina", "Remmina", "Remmina"),
    ("xfreerdp3", "FreeRDP 3", "FreeRDP 3"),
    ("xfreerdp", "FreeRDP", "FreeRDP"),
    ("wlfreerdp", "FreeRDP (Wayland)", "FreeRDP (Wayland)"),
    ("vncviewer", "VNC görüntüleyici", "VNC viewer"),
    ("zoom", "Zoom", "Zoom"),
    ("vlc", "VLC", "VLC"),
    ("mpv", "mpv", "mpv"),
    ("anydesk", "AnyDesk", "AnyDesk"),
    ("rustdesk", "RustDesk", "RustDesk"),
];

/// What the app picker offers.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub running: Vec<App>,
    pub suggested: Vec<App>,
    names: BTreeMap<String, String>,
}

impl Catalog {
    /// Reads the installed and running programs. Slow enough to keep off the UI thread, except on
    /// macOS where AppKit answers at once.
    pub fn load(lang: Lang) -> Self {
        #[allow(unused_mut)]
        let mut names = installed_names(lang);
        let running = running_apps(&names, lang);
        for app in &running {
            names
                .entry(app.process.to_lowercase())
                .or_insert_with(|| app.name.clone());
        }
        let suggested = KNOWN
            .iter()
            .filter(|(process, ..)| is_installed(process, &names))
            .filter(|(process, ..)| !running.iter().any(|a| same(&a.process, process)))
            .map(|(process, tr, en)| App {
                name: pick(lang, tr, en).to_owned(),
                process: (*process).to_owned(),
            })
            .collect();
        Self {
            running,
            suggested,
            names,
        }
    }

    pub fn name_of(&self, process: &str, lang: Lang) -> String {
        known_name(process, lang)
            .or_else(|| self.names.get(&process.to_lowercase()).cloned())
            .unwrap_or_else(|| readable(process))
    }
}

fn pick(lang: Lang, tr: &'static str, en: &'static str) -> &'static str {
    lang.t(tr, en)
}

pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn known_name(process: &str, lang: Lang) -> Option<String> {
    KNOWN
        .iter()
        .find(|(known, ..)| same(known, process))
        .map(|(_, tr, en)| pick(lang, tr, en).to_owned())
}

/// `chrome.exe` becomes `Chrome`.
fn readable(process: &str) -> String {
    let stem = match process.len().checked_sub(4) {
        Some(at) if process.is_char_boundary(at) && process[at..].eq_ignore_ascii_case(".exe") => {
            &process[..at]
        }
        _ => process,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => process.to_owned(),
    }
}

#[cfg(target_os = "windows")]
fn installed_names(_lang: Lang) -> BTreeMap<String, String> {
    BTreeMap::new()
}

/// Windows has no quick answer, so everything known is offered.
#[cfg(target_os = "windows")]
fn is_installed(_process: &str, _names: &BTreeMap<String, String>) -> bool {
    true
}

#[cfg(target_os = "windows")]
fn running_apps(_names: &BTreeMap<String, String>, lang: Lang) -> Vec<App> {
    const SYSTEM: &[&str] = &[
        "explorer.exe",
        "applicationframehost.exe",
        "textinputhost.exe",
        "systemsettings.exe",
        "perdeon.exe",
        "perdeonw.exe",
    ];
    let mut apps: Vec<App> = perdeon_native::win32::programs_with_windows()
        .into_iter()
        .filter(|process| !SYSTEM.contains(&process.to_lowercase().as_str()))
        .map(|process| App {
            name: known_name(&process, lang).unwrap_or_else(|| readable(&process)),
            process,
        })
        .collect();
    apps.sort();
    apps
}

#[cfg(target_os = "macos")]
fn installed_names(_lang: Lang) -> BTreeMap<String, String> {
    BTreeMap::new()
}

#[cfg(target_os = "macos")]
fn is_installed(process: &str, _names: &BTreeMap<String, String>) -> bool {
    let bundle = match process {
        "MSTeams" => "Microsoft Teams",
        other => other,
    };
    ["/Applications", "/System/Applications"].iter().any(|dir| {
        std::path::Path::new(dir)
            .join(format!("{bundle}.app/Contents/MacOS/{process}"))
            .is_file()
    })
}

#[cfg(target_os = "macos")]
fn running_apps(_names: &BTreeMap<String, String>, _lang: Lang) -> Vec<App> {
    let mut apps: Vec<App> = perdeon_native::macos::running_apps()
        .into_iter()
        .map(|(process, name)| App { name, process })
        .collect();
    apps.sort();
    apps
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn installed_names(lang: Lang) -> BTreeMap<String, String> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".local/share"))
        });
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let mut names = BTreeMap::new();
    for dir in home
        .into_iter()
        .chain(system.split(':').map(std::path::PathBuf::from))
    {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map_or(true, |ext| ext != "desktop") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some((process, name)) = desktop_app(&text, lang) {
                names.entry(process.to_lowercase()).or_insert(name);
            }
        }
    }
    names
}

/// Program file and shown name from a `.desktop` file, unless menus hide it.
#[cfg(any(test, not(any(target_os = "windows", target_os = "macos"))))]
fn desktop_app(text: &str, lang: Lang) -> Option<(String, String)> {
    /// They run something else, so their name says nothing about the program.
    const WRAPPERS: &[&str] = &["env", "sh", "bash", "flatpak", "python3", "gjs", "pkexec"];
    let mut name = None;
    let mut local_name = None;
    let mut exec = None;
    let mut in_entry = false;
    for line in text.lines() {
        if line.starts_with('[') {
            in_entry = line.trim() == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match (key.trim(), value.trim()) {
            ("NoDisplay" | "Hidden", "true") => return None,
            ("Name", value) => name = Some(value.to_owned()),
            ("Name[tr]", value) if lang == Lang::Tr => local_name = Some(value.to_owned()),
            ("Exec", value) => exec = Some(value.to_owned()),
            _ => {}
        }
    }
    let exec = exec?;
    let program = match exec.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => exec.split_whitespace().next()?,
    };
    let process = program.rsplit('/').next()?.to_owned();
    if process.is_empty() || WRAPPERS.contains(&process.as_str()) || process == "perdeon" {
        return None;
    }
    Some((process, local_name.or(name)?))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn is_installed(process: &str, names: &BTreeMap<String, String>) -> bool {
    if process == "soffice.bin" {
        return ["libreoffice", "soffice", "libreoffice-impress"]
            .iter()
            .any(|p| names.contains_key(*p));
    }
    names.contains_key(process)
        || std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(process).is_file()))
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn running_apps(names: &BTreeMap<String, String>, lang: Lang) -> Vec<App> {
    let mut apps: Vec<App> = crate::platform::list_running_processes_platform()
        .into_iter()
        .filter_map(|process| {
            let name = known_name(&process, lang)
                .or_else(|| names.get(&process.to_lowercase()).cloned())?;
            Some(App { name, process })
        })
        .collect();
    apps.sort();
    apps.dedup();
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_file_becomes_a_readable_name() {
        assert_eq!(readable("chrome.exe"), "Chrome");
        assert_eq!(readable("ACRORD32.EXE"), "ACRORD32");
        assert_eq!(readable("Pages"), "Pages");
        assert_eq!(readable(".exe"), ".exe");
        assert_eq!(readable("şıı"), "Şıı");
    }

    #[test]
    fn a_menu_entry_gives_the_program_and_its_local_name() {
        let entry = "[Desktop Entry]\nName=Document Viewer\nName[tr]=Belge Görüntüleyici\nExec=/usr/bin/evince %U\n[Desktop Action new]\nName=New\nExec=evince -w\n";
        assert_eq!(
            desktop_app(entry, Lang::Tr),
            Some(("evince".into(), "Belge Görüntüleyici".into()))
        );
        assert_eq!(
            desktop_app(entry, Lang::En),
            Some(("evince".into(), "Document Viewer".into()))
        );
        assert_eq!(
            desktop_app(
                "[Desktop Entry]\nName=A\nExec=a\nNoDisplay=true\n",
                Lang::En
            ),
            None
        );
        assert_eq!(
            desktop_app("[Desktop Entry]\nName=B\nExec=flatpak run b\n", Lang::En),
            None
        );
    }
}
