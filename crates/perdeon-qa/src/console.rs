//! Calm console output, countdowns and short yes/no questions.
//!
//! Output never panics: when the terminal window is closed every write fails, and a panic at that
//! moment would interrupt the recovery of the displays. Turkish letters need no code page change on
//! Windows, because the Rust standard library talks to real consoles in UTF-16.

use std::io::{BufRead, IsTerminal, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::interrupt;
use crate::lang::{title, Lang};
use crate::report::{Check, Status};

const TICK: Duration = Duration::from_millis(100);
/// An unanswered question must not hold the stage (and its watchdog budget) forever.
const ANSWER_LIMIT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Answer(Answer),
    /// Input closed or no reply in time.
    Silent,
    Interrupted,
    /// The run is unattended.
    NotAsked,
}

pub struct Console {
    pub lang: Lang,
    pub interactive: bool,
    input: OnceLock<Receiver<String>>,
}

impl Console {
    pub fn new(lang: Lang, interactive: bool) -> Self {
        Self {
            lang,
            interactive,
            input: OnceLock::new(),
        }
    }

    pub fn line(&self, text: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
    }

    pub fn say(&self, tr: &str, en: &str) {
        self.line(self.lang.pick(tr, en));
    }

    pub fn heading(&self, tr: &str, en: &str) {
        self.line("");
        self.line(self.lang.pick(tr, en));
        self.line(&"-".repeat(60));
    }

    pub fn check(&self, check: &Check) {
        let tag = match check.status {
            Status::Pass => self.lang.pick("[TAMAM]  ", "[PASS]"),
            Status::Fail => self.lang.pick("[SORUN]  ", "[FAIL]"),
            Status::Skip => self.lang.pick("[ATLANDI]", "[SKIP]"),
        };
        self.line(&format!("  {tag} {}", title(check.id, self.lang)));
        if check.status != Status::Pass && !check.id.starts_with("human_") {
            self.line(&format!("            {}", check.detail));
        }
    }

    /// Waits while telling the user that everything returns by itself.
    /// Returns `false` when the user or the system asked to stop.
    pub fn countdown(&self, seconds: u64, tr: &str, en: &str) -> bool {
        let label = self.lang.pick(tr, en);
        let live = self.interactive && std::io::stdout().is_terminal();
        if !live {
            self.line(&format!("  {label} ({seconds} s)"));
        }
        for left in (1..=seconds).rev() {
            if live {
                let mut out = std::io::stdout().lock();
                let _ = write!(out, "\r  {label} {left:>2} ");
                let _ = out.flush();
            }
            let until = Instant::now() + Duration::from_secs(1);
            while Instant::now() < until {
                if interrupt::requested() {
                    self.line("");
                    return false;
                }
                std::thread::sleep(TICK);
            }
        }
        if live {
            self.line("");
        }
        !interrupt::requested()
    }

    fn input(&self) -> &Receiver<String> {
        self.input.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                for line in std::io::stdin().lock().lines() {
                    if line.map_or(true, |l| tx.send(l).is_err()) {
                        break;
                    }
                }
            });
            rx
        })
    }

    fn read_line(&self, limit: Duration) -> Result<String, Reply> {
        let input = self.input();
        let until = Instant::now() + limit;
        loop {
            if interrupt::requested() {
                return Err(Reply::Interrupted);
            }
            match input.recv_timeout(TICK) {
                Ok(line) => return Ok(line),
                Err(RecvTimeoutError::Timeout) if Instant::now() < until => {}
                Err(_) => return Err(Reply::Silent),
            }
        }
    }

    pub fn ask(&self, tr: &str, en: &str) -> Reply {
        self.line("");
        self.line(&format!("  ? {}", self.lang.pick(tr, en)));
        let hint = self.lang.pick(
            "    e = evet, h = hayır, b = bilmiyorum; sonra Enter",
            "    y = yes, n = no, u = unsure; then Enter",
        );
        self.line(hint);
        // Keys pressed during a countdown are not answers to this question.
        while self.input().try_recv().is_ok() {}
        let until = Instant::now() + ANSWER_LIMIT;
        loop {
            match self.read_line(until.saturating_duration_since(Instant::now())) {
                Ok(line) => match parse_answer(&line) {
                    Some(answer) => return Reply::Answer(answer),
                    None => self.line(hint),
                },
                Err(reply) => return reply,
            }
        }
    }

    /// Typed confirmation. Three attempts, exact word, no default.
    pub fn typed_consent(&self) -> bool {
        let word = self.lang.consent_word();
        for _ in 0..3 {
            self.line("");
            self.line(&match self.lang {
                Lang::Tr => format!("  Başlamak için büyük harflerle {word} yazıp Enter'a basın."),
                Lang::En => format!("  Type {word} in capital letters and press Enter to start."),
            });
            self.say(
                "  Vazgeçmek için bu pencereyi kapatabilirsiniz.",
                "  Close this window to cancel.",
            );
            match self.read_line(Duration::from_secs(600)) {
                Ok(line) if line.trim() == word => return true,
                Ok(_) => {}
                Err(_) => return false,
            }
        }
        false
    }
}

fn parse_answer(line: &str) -> Option<Answer> {
    match line.trim().to_lowercase().as_str() {
        "e" | "evet" | "y" | "yes" => Some(Answer::Yes),
        "h" | "hayır" | "hayir" | "n" | "no" => Some(Answer::No),
        "b" | "bilmiyorum" | "u" | "unsure" | "?" => Some(Answer::Unsure),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_understood_in_both_languages() {
        assert_eq!(parse_answer(" E "), Some(Answer::Yes));
        assert_eq!(parse_answer("Hayır"), Some(Answer::No));
        assert_eq!(parse_answer("hayir"), Some(Answer::No));
        assert_eq!(parse_answer("b"), Some(Answer::Unsure));
        assert_eq!(parse_answer(""), None);
        assert_eq!(parse_answer("belki"), None);
    }
}
