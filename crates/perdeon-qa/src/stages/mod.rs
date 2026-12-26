pub mod layout;
pub mod pointer;
pub mod readonly;

/// Isolated `config.toml` for the guarded stages: synthetic poster, no triggers, no window
/// evacuation, no tray, no notifications. `poster` is already a quoted TOML string.
fn guarded_config(poster: &str, pointer_policy: &str) -> String {
    let jail = pointer_policy != "disabled";
    format!(
        "# Isolated perdeon-qa configuration; deleted when the test ends.\n\
         schema_version = 1\n\n\
         [general]\n\
         primary = \"auto\"\n\
         poster_outputs = \"auto\"\n\
         pointer_jail = {jail}\n\
         pointer_policy = \"{pointer_policy}\"\n\
         poster_on_sleep = false\n\n\
         [poster]\n\
         background = {poster}\n\
         fit = \"fit\"\n\
         background_color = \"#101840\"\n\
         protection_mode = \"standard\"\n\
         evacuate_windows = false\n\n\
         [triggers]\n\
         processes = []\n\
         policy = \"disabled\"\n\n\
         [ui]\n\
         tray = false\n\
         notify = false\n"
    )
}
