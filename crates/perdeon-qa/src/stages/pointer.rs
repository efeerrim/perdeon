//! Pointer stage: confinement holds for a few seconds and then releases by itself.

use std::time::Duration;

use crate::console::Answer;
use crate::decide::Plan;
use crate::guarded::{Guarded, Stage, Step};
use crate::lang::Lang;
use crate::perdeon::Reply;
use crate::report::Status;

const INTRO_TR: &str = "\
  İMLEÇ TESTİ (yaklaşık 1 dakika)
  - İkinci ekranda \"PERDEON TEST\" yazılı bir resim açılır.
  - 10 saniye boyunca imleci o ekrana götürmeyi denersiniz; geçememesi gerekir.
  - Sonra imleç kendiliğinden serbest kalır.";
const INTRO_EN: &str = "\
  POINTER TEST (about 1 minute)
  - The second display shows a picture that says \"PERDEON TEST\".
  - For 10 seconds you try to move the pointer there; it should not get in.
  - Then the pointer is released by itself.";
const MACOS_TR: &str = "
  - macOS'ta imlecin o ekranda bir an görünüp hemen geri gelmesi normaldir. İzin gerekmez.";
const MACOS_EN: &str = "
  - On macOS the pointer may show up there for a moment and comes straight back. No permission is
    needed.";

pub const STAGE: Stage = Stage {
    config: |poster| super::guarded_config(poster, "block_poster_outputs"),
    intro,
    run,
};

const TRY_SECS: u64 = 10;
const FREE_SECS: u64 = 5;

fn intro(lang: Lang) -> String {
    let mut text = lang.pick(INTRO_TR, INTRO_EN).to_string();
    if cfg!(target_os = "macos") {
        text.push_str(lang.pick(MACOS_TR, MACOS_EN));
    }
    text
}

fn run(g: &mut Guarded) -> Step {
    g.ui.heading("İmleç sınırı", "Pointer confinement");
    let valid = g.call(&["config", "validate"]);
    g.must("test_config_valid", valid.ok, valid.took, &valid.describe())?;
    let plan = g.plan("pointer_confinement");
    if plan == Plan::NoSecondDisplay {
        let why = "only one display is connected, there is no poster screen to block";
        g.note("pointer_confined", Status::Skip, Duration::ZERO, why);
        return Ok(());
    }
    g.keep_going()?;
    match g.start_daemon() {
        Ok(took) => g.must("daemon_start", true, took, "isolated daemon answers")?,
        Err(why) => g.must("daemon_start", false, Duration::ZERO, &why)?,
    }

    let status = g.call(&["status"]);
    let active = jail_active(&status);
    let confined = match plan {
        Plan::ExpectUnsupported => {
            honest_absence(
                g,
                "pointer_unsupported_honest",
                "unsupported",
                active,
                &status,
            );
            false
        }
        Plan::ExpectPermission => {
            // macOS charges a program started from a terminal to the terminal, not to itself.
            g.ui.say(
                "  Erişilebilirlik izni yok, bu yüzden imleç sınırı denenmeyecek. Denemek isterseniz:\n  Sistem Ayarları > Gizlilik ve Güvenlik > Erişilebilirlik bölümünde Terminal'i (listede varsa\n  Perdeon'u da) açın, testi yeniden çalıştırın ve bitince izni kapatın.",
                "  The Accessibility permission is missing, so confinement is not tried. To try it, enable\n  Terminal (and Perdeon, if listed) under System Settings > Privacy & Security > Accessibility,\n  run this test again and turn the permission off afterwards.",
            );
            honest_absence(
                g,
                "pointer_permission_honest",
                "permission_required",
                active,
                &status,
            );
            false
        }
        _ => {
            let verdict = if active { Status::Pass } else { Status::Fail };
            let detail = format!("{}; {}", status.describe(), jail_summary(&status));
            g.note("pointer_confined", verdict, status.took, &detail);
            active
        }
    };

    if confined {
        g.hold(
            g.look(TRY_SECS),
            "İmleci ikinci ekrana götürmeyi deneyin. Kalan saniye:",
            "Try to move the pointer to the second display. Seconds left:",
        )?;
        release(g)?;
        g.hold(
            g.look(FREE_SECS),
            "Sınır kalktı. İmleci ikinci ekrana şimdi götürün. Kalan saniye:",
            "The limit is gone. Move the pointer to the second display now. Seconds left:",
        )?;
    }
    match g.quit_daemon() {
        Ok(took) => g.must(
            "daemon_quit",
            true,
            took,
            "quit accepted, process ended by itself",
        )?,
        Err(why) => g.must("daemon_quit", false, Duration::ZERO, &why)?,
    }
    g.must_match_snapshot("native_layout_after_quit")?;
    if confined {
        g.ask(
            "human_pointer_blocked",
            Answer::No,
            "İlk 10 saniyede imleç ikinci ekrana geçebildi mi?",
            "Could the pointer get into the second display in the first 10 seconds?",
        )?;
        g.ask(
            "human_pointer_free",
            Answer::Yes,
            "Sonrasında imleç ikinci ekrana rahatça geçebildi mi?",
            "Could the pointer move to the second display freely afterwards?",
        )?;
    }
    Ok(())
}

/// Turns confinement off through perdeon's own command and lets its status confirm the release.
fn release(g: &Guarded) -> Step {
    let reply = g.call(&["pointer", "set", "disabled"]);
    let status = g.call(&["status"]);
    let ok = reply.ok && status.ok && !jail_active(&status);
    let detail = format!("{}; {}", reply.describe(), jail_summary(&status));
    g.must("pointer_released", ok, reply.took, &detail)
}

fn honest_absence(g: &Guarded, id: &'static str, state: &str, active: bool, status: &Reply) {
    let (verdict, detail) = if status.ok && !active {
        (
            Status::Pass,
            format!("capability is {state} and status claims no confinement"),
        )
    } else {
        (
            Status::Fail,
            format!("capability is {state} but: {}", jail_summary(status)),
        )
    };
    g.note(id, verdict, status.took, &detail);
}

fn jail_active(status: &Reply) -> bool {
    status.data["jail"]["active"].as_bool().unwrap_or(false)
}

fn jail_summary(status: &Reply) -> String {
    let jail = &status.data["jail"];
    format!(
        "confinement active: {}, backend: {}",
        jail["active"],
        jail["backend"].as_str().unwrap_or("unknown")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn confinement_state_comes_from_status() {
        let reply = |data| Reply {
            ok: true,
            data,
            ..Default::default()
        };
        assert!(jail_active(&reply(json!({"jail": {"active": true}}))));
        assert!(!jail_active(&reply(json!({"jail": {"active": false}}))));
        assert!(!jail_active(&reply(json!({}))));
    }

    #[test]
    fn pointer_config_enables_confinement() {
        let text = (STAGE.config)("\"x\"");
        assert!(text.contains("pointer_policy = \"block_poster_outputs\""));
        assert!(text.contains("pointer_jail = true"));
    }
}
