//! Makes sure no other perdeon is active before a stage may touch the displays.

use anyhow::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// How the process list was obtained; recorded in the report.
    pub method: &'static str,
    pub other_running: bool,
}

/// Looks for perdeon processes of any user and for a live perdeon control endpoint.
/// An error means "cannot prove it is safe" and must be treated as a refusal.
pub fn scan() -> Result<Scan> {
    let (method, names) = process_names()?;
    let other_running = names.iter().any(|n| is_perdeon(n)) || endpoint_alive();
    Ok(Scan {
        method,
        other_running,
    })
}

/// Exact program names only: this harness (`perdeon-qa`) is not a perdeon instance.
fn is_perdeon(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).trim();
    ["perdeon", "perdeonw", "perdeon.exe", "perdeonw.exe"]
        .iter()
        .any(|known| base.eq_ignore_ascii_case(known))
}

#[cfg(target_os = "linux")]
fn process_names() -> Result<(&'static str, Vec<String>)> {
    use anyhow::Context;
    // Debug builds only: lets the integration tests run on a machine where perdeon is in use.
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("PERDEON_QA_TEST_PROC_ROOT") {
        return Ok((
            "test-root",
            names_from_proc(root.as_ref()).context("read test root")?,
        ));
    }
    let names = names_from_proc("/proc".as_ref()).context("read process list")?;
    Ok(("procfs", names))
}

#[cfg(target_os = "linux")]
fn names_from_proc(root: &std::path::Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root)?.flatten() {
        let is_pid = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        // A process may vanish between listing and reading; that is not an error.
        let Some(stat) = is_pid
            .then(|| std::fs::read_to_string(entry.path().join("stat")).ok())
            .flatten()
        else {
            continue;
        };
        names.extend(name_from_stat(&stat));
    }
    Ok(names)
}

/// Program name from `/proc/<pid>/stat` (`42 (name) S ...`), ignoring zombies.
#[cfg(target_os = "linux")]
fn name_from_stat(stat: &str) -> Option<String> {
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let state = stat[close + 1..].trim_start().chars().next()?;
    (state != 'Z').then(|| stat[open + 1..close].to_string())
}

#[cfg(target_os = "macos")]
fn process_names() -> Result<(&'static str, Vec<String>)> {
    let mut cmd = std::process::Command::new("/bin/ps");
    cmd.args(["-axo", "stat=,comm="]);
    Ok(("ps", names_from_ps(&listing(cmd)?)))
}

#[cfg(windows)]
fn process_names() -> Result<(&'static str, Vec<String>)> {
    let mut cmd = std::process::Command::new("tasklist.exe");
    cmd.args(["/FO", "CSV", "/NH"]);
    Ok(("tasklist", names_from_tasklist(&listing(cmd)?)))
}

#[cfg(not(target_os = "linux"))]
fn listing(cmd: std::process::Command) -> Result<String> {
    let out = crate::subprocess::run(cmd, None, std::time::Duration::from_secs(30))?;
    anyhow::ensure!(
        out.ok() && !out.stdout.trim().is_empty(),
        "process list unavailable ({})",
        out.ending()
    );
    Ok(out.stdout)
}

/// `ps -axo stat=,comm=`: a state column, then the executable path, which may contain spaces.
#[cfg(any(test, target_os = "macos"))]
fn names_from_ps(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim_start().split_once(char::is_whitespace))
        .filter(|(state, _)| !state.starts_with('Z'))
        .map(|(_, path)| path.trim().to_string())
        .collect()
}

/// `tasklist /FO CSV /NH`: the image name is the first quoted field.
#[cfg(any(test, windows))]
fn names_from_tasklist(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix('"')?.split_once('"'))
        .map(|(name, _)| name.to_string())
        .collect()
}

/// A listening control socket of the current user, even if the process has an unexpected name.
#[cfg(unix)]
fn endpoint_alive() -> bool {
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    let dir = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let state = if cfg!(target_os = "macos") {
        dir("HOME").map(|h| h.join("Library/Application Support/Perdeon/state"))
    } else {
        dir("XDG_STATE_HOME")
            .or_else(|| Some(dir("HOME")?.join(".local/state")))
            .map(|s| s.join("perdeon"))
    };
    [
        dir("PERDEON_IPC_ENDPOINT"),
        dir("PERDEON_STATE_DIR").map(|d| d.join("perdeon.sock")),
        dir("XDG_RUNTIME_DIR").map(|d| d.join("perdeon.sock")),
        state.map(|d| d.join("perdeon.sock")),
    ]
    .into_iter()
    .flatten()
    .any(|path| UnixStream::connect(path).is_ok())
}

/// Lists named pipes instead of opening one, which would occupy a server instance.
#[cfg(windows)]
fn endpoint_alive() -> bool {
    std::fs::read_dir(r"\\.\pipe\").is_ok_and(|pipes| {
        pipes.flatten().any(|p| {
            p.file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("perdeon-control")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_perdeon_programs_match() {
        assert!(is_perdeon("perdeon"));
        assert!(is_perdeon("PerdeonW.exe"));
        assert!(is_perdeon(
            "/Applications/Perdeon.app/Contents/MacOS/perdeon"
        ));
        assert!(!is_perdeon("perdeon-qa"));
        assert!(!is_perdeon("perdeon-qa.exe"));
        assert!(!is_perdeon("vim perdeon.toml"));
    }

    #[test]
    fn ps_output_keeps_paths_with_spaces_and_drops_zombies() {
        let names =
            names_from_ps("Ss   /sbin/launchd\nS+   /Volumes/My Kit/perdeon\nZ    perdeon\n");
        assert_eq!(names, ["/sbin/launchd", "/Volumes/My Kit/perdeon"]);
        assert!(is_perdeon(&names[1]));
    }

    #[test]
    fn tasklist_output_yields_image_names() {
        let text = "\"System\",\"4\",\"Services\",\"0\",\"144 K\"\r\n\"perdeonw.exe\",\"77\",\"Console\"\r\n";
        assert_eq!(names_from_tasklist(text), ["System", "perdeonw.exe"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stat_names_may_contain_parentheses() {
        assert_eq!(name_from_stat("9 (a (b) c) S 1").unwrap(), "a (b) c");
        assert_eq!(name_from_stat("9 (perdeon) Z 1"), None);
    }
}
