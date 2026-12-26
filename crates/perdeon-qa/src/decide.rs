//! Pure decisions: which steps make sense on this machine and what counts as an honest answer.

use serde_json::Value;

use crate::report::{DisplaySlot, Status};

/// What the harness should expect from one capability on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plan {
    /// Exercise the feature and require it to work.
    Run,
    /// Only one display is connected, so the feature has nothing to act on.
    NoSecondDisplay,
    /// Perdeon says it cannot do this here; require an honest error.
    ExpectUnsupported,
    /// The OS has not granted a permission; accept an honest `permission_required`.
    ExpectPermission,
}

pub fn plan_for(capability_state: &str, connected_displays: usize) -> Plan {
    match capability_state {
        _ if connected_displays < 2 => Plan::NoSecondDisplay,
        "unsupported" => Plan::ExpectUnsupported,
        "permission_required" => Plan::ExpectPermission,
        _ => Plan::Run,
    }
}

/// Judges the reply to an operation that perdeon itself declared unsupported.
pub fn judge_unsupported(ok: bool, error_code: &str) -> (Status, String) {
    match error_code {
        _ if ok => (
            Status::Fail,
            "perdeon reported success although it lists this capability as unsupported".into(),
        ),
        "DAEMON_NOT_RUNNING" => (
            Status::Fail,
            "the real reason is hidden: perdeon says its daemon is not running, but it is".into(),
        ),
        "" | "UNREADABLE_OUTPUT" | "NOT_STARTED" => (
            Status::Fail,
            "no structured error was returned for an unsupported operation".into(),
        ),
        code => (Status::Pass, format!("refused with {code}")),
    }
}

/// Converts `perdeon displays` output to anonymous slots, keeping the names separately so the
/// caller can hide them.
pub fn displays_from(data: &Value) -> Vec<(String, DisplaySlot)> {
    let outputs = data["outputs"].as_array().map_or(&[][..], Vec::as_slice);
    (1..)
        .zip(outputs)
        .map(|(n, output)| {
            let geometry = &output["geometry"];
            let slot = DisplaySlot {
                slot: format!("display-{n}"),
                connected: output["connected"].as_bool().unwrap_or(false),
                active: geometry.is_object(),
                is_primary: output["is_primary"].as_bool().unwrap_or(false),
                x: geometry["x"].as_i64().unwrap_or(0),
                y: geometry["y"].as_i64().unwrap_or(0),
                width: geometry["width"].as_u64().unwrap_or(0),
                height: geometry["height"].as_u64().unwrap_or(0),
                refresh_hz: output["current_mode"]["refresh_hz"].as_f64().unwrap_or(0.0),
                rotation: output["rotation"].as_u64().unwrap_or(0),
            };
            (output["name"].as_str().unwrap_or("").to_string(), slot)
        })
        .collect()
}

/// Two lit displays with the same origin show the same picture.
pub fn already_mirrored(slots: &[DisplaySlot]) -> bool {
    let lit: Vec<_> = slots.iter().filter(|s| s.connected && s.active).collect();
    lit.iter()
        .enumerate()
        .any(|(i, a)| lit[i + 1..].iter().any(|b| (a.x, a.y) == (b.x, b.y)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plans_follow_capability_and_display_count() {
        assert_eq!(plan_for("supported", 2), Plan::Run);
        assert_eq!(plan_for("degraded", 3), Plan::Run);
        assert_eq!(plan_for("unsupported", 2), Plan::ExpectUnsupported);
        assert_eq!(plan_for("permission_required", 2), Plan::ExpectPermission);
        assert_eq!(plan_for("supported", 1), Plan::NoSecondDisplay);
        assert_eq!(plan_for("unsupported", 1), Plan::NoSecondDisplay);
    }

    #[test]
    fn only_a_specific_error_is_honest() {
        assert_eq!(judge_unsupported(true, "").0, Status::Fail);
        assert_eq!(
            judge_unsupported(false, "DAEMON_NOT_RUNNING").0,
            Status::Fail
        );
        assert_eq!(judge_unsupported(false, "").0, Status::Fail);
        assert_eq!(
            judge_unsupported(false, "UNSUPPORTED_CAPABILITY").0,
            Status::Pass
        );
        assert_eq!(
            judge_unsupported(false, "DISPLAY_BACKEND_ERROR").0,
            Status::Pass
        );
    }

    fn output(name: &str, x: i64, lit: bool) -> Value {
        let geometry = lit.then(|| json!({"x": x, "y": 0, "width": 1920, "height": 1080}));
        json!({"name": name, "connected": true, "is_primary": x == 0, "geometry": geometry,
               "current_mode": {"refresh_hz": 59.94}, "rotation": 1})
    }

    #[test]
    fn displays_become_anonymous_slots() {
        let data = json!({"outputs": [output("eDP-1", 0, true), output("HDMI-1", 1920, false)]});
        let displays = displays_from(&data);
        assert_eq!(displays[0].0, "eDP-1");
        assert_eq!(displays[1].1.slot, "display-2");
        assert!(displays[0].1.active && !displays[1].1.active);
        assert_eq!(displays[0].1.refresh_hz, 59.94);
        assert!(displays_from(&Value::Null).is_empty());
    }

    #[test]
    fn mirrored_start_layout_is_detected() {
        let slots = |a: i64, b: i64, lit: bool| {
            let data = json!({"outputs": [output("A", a, true), output("B", b, lit)]});
            displays_from(&data)
                .into_iter()
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
        };
        assert!(already_mirrored(&slots(0, 0, true)));
        assert!(!already_mirrored(&slots(0, 1920, true)));
        assert!(
            !already_mirrored(&slots(0, 0, false)),
            "a dark display mirrors nothing"
        );
    }
}
