//! Removes personal data from every string that may end up in a report.
//!
//! Two layers: exact values known at runtime (home, user, host, temp dir, monitor names) and
//! shape-based rules (user directories, Windows device paths, UUIDs) that also catch values the
//! harness never saw, such as `C:\Users\FIRSTN~1` or a monitor path printed by the rescue tool.

const MAX_LEN: usize = 600;

#[derive(Debug, Clone)]
struct Needle {
    text: Vec<char>,
    replacement: String,
}

#[derive(Debug, Clone, Default)]
pub struct Sanitizer {
    needles: Vec<Needle>,
}

impl Sanitizer {
    /// Registers a private value. Values shorter than two characters are ignored: replacing them
    /// would only corrupt unrelated text.
    pub fn hide(&mut self, value: &str, replacement: &str) {
        let trimmed = value.trim().trim_end_matches(['/', '\\']);
        if trimmed.chars().count() < 2 {
            return;
        }
        let text: Vec<char> = trimmed.chars().collect();
        if self.needles.iter().any(|n| n.text == text) {
            return;
        }
        self.needles.push(Needle {
            text,
            replacement: replacement.to_string(),
        });
        // Longest first, so a home path wins over the user name it contains.
        self.needles
            .sort_by_key(|n| std::cmp::Reverse(n.text.len()));
    }

    /// Returns `input` without personal data, on one line, limited to a readable length.
    pub fn clean(&self, input: &str) -> String {
        let flat: Vec<char> = input
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .collect();
        let known = self.replace_known(&flat);
        let shaped = replace_shapes(&known);
        if shaped.chars().count() <= MAX_LEN {
            return shaped;
        }
        let mut cut: String = shaped.chars().take(MAX_LEN).collect();
        cut.push('…');
        cut
    }

    fn replace_known(&self, chars: &[char]) -> Vec<char> {
        let mut out = Vec::with_capacity(chars.len());
        let mut i = 0;
        while i < chars.len() {
            match self.needles.iter().find(|n| matches_at(chars, i, &n.text)) {
                Some(needle) => {
                    out.extend(needle.replacement.chars());
                    i += needle.text.len();
                }
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        out
    }
}

/// Case-insensitive, slash-insensitive match that respects word boundaries on both ends.
fn matches_at(chars: &[char], at: usize, needle: &[char]) -> bool {
    let end = at + needle.len();
    if end > chars.len() {
        return false;
    }
    if needle[0].is_alphanumeric() && at > 0 && is_word(chars[at - 1]) {
        return false;
    }
    if chars.get(end).is_some_and(|c| is_word(*c)) {
        return false;
    }
    chars[at..end]
        .iter()
        .zip(needle)
        .all(|(a, b)| same_char(*a, *b))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn same_char(a: char, b: char) -> bool {
    let is_sep = |c| c == '/' || c == '\\';
    a == b || (is_sep(a) && is_sep(b)) || a.to_lowercase().eq(b.to_lowercase())
}

fn starts_with(chars: &[char], at: usize, prefix: &str) -> bool {
    let window = chars.get(at..at + prefix.chars().count());
    window.is_some_and(|w| w.iter().zip(prefix.chars()).all(|(a, b)| same_char(*a, b)))
}

fn ends_token(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | '|')
}

fn replace_shapes(chars: &[char]) -> String {
    const USER_DIRS: [&str; 2] = ["/home/", "/users/"];
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if starts_with(chars, i, r"\\.\") || starts_with(chars, i, r"\\?\") {
            out.push_str("<device>");
            while i < chars.len() && !ends_token(chars[i]) {
                i += 1;
            }
            continue;
        }
        if let Some(dir) = USER_DIRS.iter().find(|d| starts_with(chars, i, d)) {
            let start = i + dir.chars().count();
            let is_end = |c: &char| ends_token(*c) || matches!(c, '/' | '\\');
            let len = chars[start..].iter().take_while(|c| !is_end(c)).count();
            if len > 0 && chars[start] != '<' {
                out.extend(&chars[i..start]);
                out.push_str("<user>");
                i = start + len;
                continue;
            }
        }
        if is_uuid_at(chars, i) {
            out.push_str("<id>");
            i += 36;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_uuid_at(chars: &[char], at: usize) -> bool {
    chars.get(at..at + 36).is_some_and(|w| {
        w.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == '-',
            _ => c.is_ascii_hexdigit(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Sanitizer {
        let mut s = Sanitizer::default();
        s.hide("tester", "<user>");
        s.hide("/home/tester", "<home>");
        s.hide("DP-1", "display-2");
        s.hide("eDP-1", "display-1");
        s.hide("workbench", "<host>");
        s
    }

    #[test]
    fn longest_value_wins_and_case_is_ignored() {
        let s = sample();
        assert_eq!(s.clean("/home/tester/x by TESTER"), "<home>/x by <user>");
    }

    #[test]
    fn values_are_only_replaced_as_whole_words() {
        let s = sample();
        assert_eq!(s.clean("eDP-1 and DP-1"), "display-1 and display-2");
        assert_eq!(s.clean("testers workbenches"), "testers workbenches");
    }

    #[test]
    fn windows_short_profile_names_are_caught_by_shape() {
        let s = Sanitizer::default();
        assert_eq!(
            s.clean(r"open C:\Users\FIRSTN~1\AppData\Local\Temp\a.toml failed"),
            r"open C:\Users\<user>\AppData\Local\Temp\a.toml failed"
        );
    }

    #[test]
    fn device_paths_and_uuids_are_removed() {
        let s = Sanitizer::default();
        assert_eq!(
            s.clean(r"was \\?\DISPLAY#ABC1234#5&1#{e6f07b5f}, now \\.\DISPLAY2 off"),
            "was <device>, now <device> off"
        );
        assert_eq!(
            s.clean("screen 37D8832A-2D66-02CA-B9F7-8F30A301B230 moved"),
            "screen <id> moved"
        );
    }

    #[test]
    fn slashes_are_interchangeable_in_paths() {
        let mut s = Sanitizer::default();
        s.hide(r"C:\Work\Temp", "<temp>");
        assert_eq!(s.clean("c:/work/temp/run.log"), "<temp>/run.log");
    }

    #[test]
    fn one_character_values_never_corrupt_text() {
        let mut s = Sanitizer::default();
        s.hide("e", "<user>");
        s.hide("/", "<home>");
        assert_eq!(s.clean("/usr/bin/e"), "/usr/bin/e");
    }

    #[test]
    fn non_ascii_names_are_hidden() {
        let mut s = Sanitizer::default();
        s.hide("Şükrü", "<user>");
        assert_eq!(s.clean("dizin: şükrü yok"), "dizin: <user> yok");
    }

    #[test]
    fn long_text_is_cut_and_flattened() {
        let s = Sanitizer::default();
        let cleaned = s.clean(&"line\n".repeat(400));
        assert!(cleaned.chars().count() <= MAX_LEN + 1);
        assert!(!cleaned.contains('\n'));
    }
}
