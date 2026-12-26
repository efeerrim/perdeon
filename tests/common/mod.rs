//! Helpers shared by integration tests that run on Linux, Windows and macOS alike.

use tempfile::TempDir;

/// Private IPC endpoint for a single test: a socket inside `dir` on Unix, or a named pipe whose
/// name is derived from the (randomly named) `dir` on Windows, where sockets are not files.
pub fn ipc_endpoint(dir: &TempDir, name: &str) -> String {
    #[cfg(unix)]
    {
        dir.path()
            .join(format!("{name}.sock"))
            .display()
            .to_string()
    }
    #[cfg(windows)]
    {
        let unique = dir
            .path()
            .file_name()
            .expect("temp dir has a name")
            .to_string_lossy();
        format!(
            r"\\.\pipe\perdeon-test-{}-{unique}-{name}",
            std::process::id()
        )
    }
}
