//! `perdeon-qa`: test-kit harness for Linux, macOS and Windows.
//!
//! Drives the real perdeon binary as a black box, uses the independent rescue tool as the judge of
//! the display layout, and writes a report without personal data. Exit codes: 0 all checks passed
//! or were skipped, 1 a check failed, 2 usage error, 3 refused by a safety precondition.

mod console;
mod decide;
mod guarded;
mod host;
mod interrupt;
mod lang;
mod perdeon;
mod preflight;
mod report;
mod rescue;
mod sanitize;
mod stages;
mod subprocess;
mod testcard;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};

use crate::console::Console;
use crate::guarded::{End, Options};
use crate::lang::{title, Lang};
use crate::report::{Recorder, Report, Status};

/// First argument of the internal launcher that detaches the watchdog from the terminal (Unix).
#[cfg(unix)]
const DETACH_ARG: &str = "__detach";

const EXIT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_REFUSED: u8 = 3;

#[derive(Parser)]
#[command(
    name = "perdeon-qa",
    version,
    about = "Safe, reversible test kit harness for perdeon"
)]
struct Cli {
    #[command(subcommand)]
    stage: StageArgs,
}

#[derive(Subcommand)]
enum StageArgs {
    /// Checks that change nothing: no daemon, no window, no layout change
    Readonly(Common),
    /// Poster, mirroring, crash recovery and rescue drill; changes the display layout for seconds
    Layout(GuardedArgs),
    /// Pointer confinement for ten seconds, then automatic release
    Pointer(GuardedArgs),
}

#[derive(Args)]
struct Common {
    /// Path of the perdeon binary under test
    #[arg(long, value_name = "PATH")]
    perdeon: PathBuf,
    /// Report file (default: the kit's raporlar folder, otherwise the current directory)
    #[arg(long, value_name = "FILE")]
    out: Option<PathBuf>,
    /// Console language
    #[arg(long, value_enum, default_value_t)]
    lang: Lang,
}

#[derive(Args)]
struct GuardedArgs {
    #[command(flatten)]
    common: Common,
    /// Path of the rescue tool (perdeon-rescue.sh or perdeon-rescue.ps1)
    #[arg(long, value_name = "PATH")]
    rescue: PathBuf,
    /// Seconds after which the watchdog restores the displays no matter what
    #[arg(long, value_name = "SECS", default_value_t = 900,
          value_parser = clap::value_parser!(u64).range(120..=7200))]
    timeout: u64,
    /// Give consent to layout changes without typing the confirmation word
    #[arg(long)]
    yes_change_layout: bool,
    /// Never wait for a person: short holds, questions recorded as skipped
    #[arg(long)]
    non_interactive: bool,
}

fn main() -> ExitCode {
    #[cfg(unix)]
    {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if args.first().is_some_and(|a| a == DETACH_ARG) {
            let _ = rescue::become_detached(&args[1..]);
            return ExitCode::from(EXIT_FAILED);
        }
    }
    match execute(Cli::parse()) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            Console::new(Lang::En, false).line(&format!("perdeon-qa: {err:#}"));
            ExitCode::from(EXIT_FAILED)
        }
    }
}

fn execute(cli: Cli) -> Result<u8> {
    match cli.stage {
        StageArgs::Readonly(common) => {
            let ui = Console::new(common.lang, false);
            let Some(session) = Session::open("readonly", &ui, &common, None)? else {
                return Ok(EXIT_USAGE);
            };
            stages::readonly::run(&ui, &session.rec, &common.perdeon)?;
            session.close(&ui)
        }
        StageArgs::Layout(args) => run_guarded("layout", &args, &stages::layout::STAGE),
        StageArgs::Pointer(args) => run_guarded("pointer", &args, &stages::pointer::STAGE),
    }
}

fn run_guarded(name: &'static str, args: &GuardedArgs, stage: &guarded::Stage) -> Result<u8> {
    let ui = Console::new(args.common.lang, !args.non_interactive);
    let Some(session) = Session::open(name, &ui, &args.common, Some(&args.rescue))? else {
        return Ok(EXIT_USAGE);
    };
    let options = Options {
        perdeon: args.common.perdeon.clone(),
        rescue: args.rescue.clone(),
        timeout_secs: args.timeout,
        consent_flag: args.yes_change_layout,
    };
    match guarded::run(&ui, &session.rec, &options, stage) {
        Ok(End::Finished) => session.close(&ui),
        Ok(End::Refused) => {
            session.close(&ui)?;
            Ok(EXIT_REFUSED)
        }
        Err(err) => {
            let detail = format!("{err:#}");
            let check = session
                .rec
                .check("internal_error", Status::Fail, Duration::ZERO, &detail);
            ui.check(&check);
            session.close(&ui)
        }
    }
}

/// One run of one stage: its recorder and the place its report goes to.
struct Session {
    rec: Recorder,
    out: PathBuf,
    stage: &'static str,
}

impl Session {
    /// Returns `None` after explaining a wrong path; clap handles every other usage error.
    fn open(
        stage: &'static str,
        ui: &Console,
        common: &Common,
        rescue: Option<&PathBuf>,
    ) -> Result<Option<Self>> {
        for path in std::iter::once(&common.perdeon).chain(rescue) {
            if !path.is_file() {
                let what = ui.lang.pick("Dosya bulunamadı", "File not found");
                ui.line(&format!("  {what}: {}", path.display()));
                return Ok(None);
            }
        }
        interrupt::install()?;
        let kit_root = host::kit_root();
        let kit = kit_root.as_deref().and_then(host::kit_info);
        let out = match &common.out {
            Some(path) => std::path::absolute(path).context("resolve report path")?,
            None => default_report_path(stage, kit_root.as_deref()),
        };
        let rec = Recorder::new(
            Report::new(stage, host::detect(), kit),
            host::private_values(),
        );
        guarded::install_panic_hook(rec.clone(), out.clone(), ui.lang);
        ui.line("");
        ui.say(
            "Perdeon test aracı: rapor adınızı, dosyalarınızı ve ekran görüntünüzü içermez.",
            "Perdeon test tool: the report contains no names, files or screen contents.",
        );
        Ok(Some(Self { rec, out, stage }))
    }

    /// Writes the report, prints the summary and returns the exit code.
    fn close(self, ui: &Console) -> Result<u8> {
        self.rec.write_to(&self.out)?;
        let report = self.rec.snapshot();
        let summary = &report.summary;
        ui.heading("Sonuç", "Result");
        let counts = match ui.lang {
            Lang::Tr => format!(
                "  {} tamam, {} sorun, {} atlandı",
                summary.passed, summary.failed, summary.skipped
            ),
            Lang::En => format!(
                "  {} passed, {} failed, {} skipped",
                summary.passed, summary.failed, summary.skipped
            ),
        };
        if !report.checks.is_empty() {
            ui.line(&counts);
        }
        for check in report.checks.iter().filter(|c| c.status == Status::Fail) {
            ui.line(&format!("    - {}", title(check.id, ui.lang)));
        }
        next_steps(ui, self.stage, &summary.result);
        let label = ui.lang.pick("Rapor", "Report");
        ui.line(&format!("  {label}: {}", self.out.display()));
        ui.line("");
        Ok(if summary.failed > 0 { EXIT_FAILED } else { 0 })
    }
}

fn next_steps(ui: &Console, stage: &str, result: &str) {
    match (result, stage) {
        ("refused", _) => ui.say(
            "  Test başlatılmadı ve ekranlarınıza dokunulmadı.",
            "  The test did not start and your displays were not touched.",
        ),
        ("fail", _) => ui.say(
            "  Bir şeyi düzeltmeniz gerekmiyor; aşağıdaki raporu bize gönderin.\n  Ekranlarda bir gariplik kaldıysa 0-KURTARMA dosyasını çalıştırın.",
            "  You do not have to fix anything; please send us the report below.\n  If a display still looks wrong, run 0-KURTARMA.",
        ),
        (_, "readonly") => ui.say(
            "  Her şey yolunda. Sıradaki adım: 2-EKRAN-DUZENI-TESTI",
            "  All good. Next step: 2-EKRAN-DUZENI-TESTI",
        ),
        (_, "layout") => ui.say(
            "  Her şey yolunda, ekranlarınız ilk halinde. Sıradaki adım: 3-IMLEC-TESTI",
            "  All good, your displays are as before. Next step: 3-IMLEC-TESTI",
        ),
        _ => ui.say(
            "  Her şey yolunda. Testler bitti; raporlar klasörünü bize gönderebilirsiniz.",
            "  All good. The tests are done; please send us the reports folder.",
        ),
    }
}

fn default_report_path(stage: &str, kit_root: Option<&Path>) -> PathBuf {
    let name = format!("perdeon-qa-{stage}-{}.json", host::compact_timestamp());
    match kit_root {
        Some(root) => root.join("raporlar").join(name),
        None => PathBuf::from(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn contract_command_lines_parse() {
        for line in [
            "perdeon-qa readonly --perdeon p --out r.json --lang en",
            "perdeon-qa layout --perdeon p --rescue r --timeout 300 --yes-change-layout --non-interactive",
            "perdeon-qa pointer --perdeon p --rescue r --lang tr",
        ] {
            assert!(Cli::try_parse_from(line.split(' ')).is_ok(), "{line}");
        }
        for line in [
            "perdeon-qa layout --perdeon p",
            "perdeon-qa readonly",
            "perdeon-qa layout --perdeon p --rescue r --timeout 5",
        ] {
            assert_eq!(
                Cli::try_parse_from(line.split(' '))
                    .err()
                    .unwrap()
                    .exit_code(),
                2
            );
        }
    }

    #[test]
    fn kit_reports_go_to_the_reports_folder() {
        let path = default_report_path("layout", Some(Path::new("kit")));
        assert_eq!(path.parent().unwrap(), Path::new("kit").join("raporlar"));
    }
}
