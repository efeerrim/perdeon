use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::{AutomationPolicy, AutomationRule, RuleAction, RuleTrigger, TriggersConfig};
use crate::core::types::{ControlMode, EffectiveMode};

/// Deterministic inputs fed into [`AutomationEngine::evaluate`].
#[derive(Debug, Clone, Default)]
pub struct AutomationInputs {
    pub running_processes: Vec<String>,
    pub active_window_classes: Vec<String>,
    pub active_window_titles: Vec<String>,
    /// Local wall-clock time as minutes since midnight (`0..1440`) for schedule rules.
    pub local_minutes_of_day: Option<u16>,
}

/// Deterministic decision produced by [`AutomationEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationDecision {
    pub target_mode: EffectiveMode,
    pub apply_profile: Option<String>,
    pub matched_rule: Option<String>,
    pub active_triggers: Vec<String>,
    pub external_session: bool,
    pub pending_confirmation: bool,
    pub grace_remaining_ms: Option<u64>,
    pub overridden_by_manual: bool,
    #[serde(default)]
    pub session_timed_out: bool,
}

/// Point-in-time read-only view of [`AutomationEngine`] state for status reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationSnapshot {
    pub active_triggers: Vec<String>,
    pub external_session: bool,
    pub grace_remaining_ms: Option<u64>,
    pub matched_rule: Option<String>,
    pub pending_confirmation: bool,
}

/// Deterministic, extensible, fully unit-testable automation rule engine.
///
/// Precedence rules (guaranteed deterministic):
/// 1. Explicit manual mode (`ControlMode::ManualPoster` / `ManualMirror`) ALWAYS overrides automatic rules.
/// 2. `AutomationPolicy::Disabled` suppresses all automatic transitions (keeps Poster in Auto).
/// 3. Active structured `[triggers.rules]` entries are sorted by `(priority DESC, name ASC)` —
///    highest priority wins; ties break alphabetically by rule name.
/// 4. Legacy `[triggers].processes` and external `SessionStarted` act as default Mirror rules
///    at priority `0` (so higher-priority explicit rules can override them cleanly!).
/// 5. Hysteresis (`grace_ms`) holds Mirror mode after triggers disappear before returning to Poster.
#[derive(Debug)]
pub struct AutomationEngine {
    policy: AutomationPolicy,
    watched_processes: Vec<String>,
    rules: Vec<AutomationRule>,
    grace: Duration,
    session_timeout: Option<Duration>,
    external_session_started: Option<Instant>,
    mirror_engaged: bool,
    approved_trigger_session: bool,
    grace_started_at: Option<Instant>,
    last_active_triggers: Vec<String>,
    last_matched_rule: Option<String>,
}

impl AutomationEngine {
    pub fn new(cfg: &TriggersConfig, grace_ms: u64) -> Self {
        Self {
            policy: cfg.policy,
            watched_processes: cfg.processes.clone(),
            rules: cfg.rules.clone(),
            grace: Duration::from_millis(grace_ms),
            session_timeout: if cfg.session_timeout_min > 0 {
                Some(Duration::from_secs(
                    cfg.session_timeout_min.saturating_mul(60),
                ))
            } else {
                None
            },
            external_session_started: None,
            mirror_engaged: false,
            approved_trigger_session: false,
            grace_started_at: None,
            last_active_triggers: Vec::new(),
            last_matched_rule: None,
        }
    }

    pub fn update_config(&mut self, cfg: &TriggersConfig, grace_ms: u64) {
        self.policy = cfg.policy;
        self.watched_processes = cfg.processes.clone();
        self.rules = cfg.rules.clone();
        self.grace = Duration::from_millis(grace_ms);
        self.session_timeout = if cfg.session_timeout_min > 0 {
            Some(Duration::from_secs(
                cfg.session_timeout_min.saturating_mul(60),
            ))
        } else {
            None
        };
    }

    /// Returns all process names that should be monitored (legacy `[triggers].processes` plus any
    /// enabled `RuleTrigger::Process` rules).
    pub fn all_watched_processes(&self) -> Vec<String> {
        let mut out = self.watched_processes.clone();
        for rule in &self.rules {
            if !rule.enabled {
                continue;
            }
            if let RuleTrigger::Process { name } = &rule.when {
                if !out.iter().any(|x| x == name) {
                    out.push(name.clone());
                }
            }
        }
        out
    }

    /// Resets any pending grace timer and confirmation approval when switching back to `Auto`.
    pub fn reset_grace_for_auto(&mut self) {
        self.grace_started_at = None;
        self.approved_trigger_session = false;
        if !self.has_live_trigger() {
            self.mirror_engaged = false;
        }
    }

    /// Returns `true` if there is currently an active process trigger, external session,
    /// or engaged mirror hysteresis window.
    pub fn has_live_trigger(&self) -> bool {
        self.external_session_started.is_some()
            || !self.last_active_triggers.is_empty()
            || self.mirror_engaged
    }

    /// Approves a pending `AutomationPolicy::Confirm` mirror trigger while keeping `Auto` mode.
    /// Automatically resets once the trigger drops and `grace_ms` expires.
    pub fn confirm_mirror(&mut self) -> bool {
        if self.policy == AutomationPolicy::Confirm && self.mirror_engaged {
            self.approved_trigger_session = true;
            true
        } else {
            false
        }
    }

    pub fn session_started(&mut self, now: Instant) {
        self.external_session_started = Some(now);
        self.mirror_engaged = true;
        self.grace_started_at = None;
    }

    pub fn session_ended(&mut self, now: Instant) {
        self.external_session_started = None;
        if self.mirror_engaged {
            if self.grace.is_zero() {
                self.mirror_engaged = false;
                self.approved_trigger_session = false;
                self.grace_started_at = None;
            } else {
                self.grace_started_at.get_or_insert(now);
            }
        }
    }

    /// Read-only status snapshot without advancing state.
    pub fn snapshot(&self, now: Instant, current_mode: EffectiveMode) -> AutomationSnapshot {
        let external_session = match (self.external_session_started, self.session_timeout) {
            (Some(started), Some(timeout)) => now.saturating_duration_since(started) < timeout,
            (Some(_), None) => true,
            (None, _) => false,
        };
        let grace_remaining_ms = if self.mirror_engaged {
            self.grace_started_at.map(|start| {
                self.grace
                    .saturating_sub(now.saturating_duration_since(start))
                    .as_millis() as u64
            })
        } else {
            None
        };
        let pending_confirmation = self.policy == AutomationPolicy::Confirm
            && self.mirror_engaged
            && !self.approved_trigger_session
            && current_mode == EffectiveMode::Poster;
        AutomationSnapshot {
            active_triggers: self.last_active_triggers.clone(),
            external_session,
            grace_remaining_ms,
            matched_rule: self.last_matched_rule.clone(),
            pending_confirmation,
        }
    }

    pub fn evaluate(
        &mut self,
        control_mode: ControlMode,
        current_mode: EffectiveMode,
        inputs: &AutomationInputs,
        now: Instant,
    ) -> AutomationDecision {
        // Check external session timeout.
        let mut session_timed_out = false;
        if let (Some(started), Some(timeout)) =
            (self.external_session_started, self.session_timeout)
        {
            if now.saturating_duration_since(started) >= timeout {
                self.external_session_started = None;
                session_timed_out = true;
            }
        }
        let external_session = self.external_session_started.is_some();

        // Collect legacy watched process matches BEFORE appending structured rule process names,
        // so non-mirror rules (e.g., `ApplyProfile` or `Poster`) never falsely trigger `legacy_mirror`.
        let mut active_triggers: Vec<String> = inputs
            .running_processes
            .iter()
            .filter(|p| self.watched_processes.contains(p))
            .cloned()
            .collect();
        let legacy_process_matched = !active_triggers.is_empty();

        // Evaluate structured rules.
        let mut matched_rules: Vec<&AutomationRule> = self
            .rules
            .iter()
            .filter(|r| r.enabled && rule_matches(&r.when, inputs, external_session))
            .collect();

        // Deterministic priority ordering: highest priority first, then alphabetical by name.
        matched_rules.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.name.cmp(&b.name))
        });

        for r in &matched_rules {
            if let (RuleTrigger::Process { name }, RuleAction::Mirror) = (&r.when, &r.action) {
                if !active_triggers.contains(name) {
                    active_triggers.push(name.clone());
                }
            }
        }
        active_triggers.sort();
        active_triggers.dedup();
        self.last_active_triggers = active_triggers.clone();

        // Manual modes ALWAYS override automatic rules.
        if control_mode != ControlMode::Auto {
            let target_mode = match control_mode {
                ControlMode::ManualMirror => EffectiveMode::Mirror,
                ControlMode::ManualPoster => EffectiveMode::Poster,
                ControlMode::Auto => unreachable!(),
            };
            self.last_matched_rule = None;
            return AutomationDecision {
                target_mode,
                apply_profile: None,
                matched_rule: None,
                active_triggers,
                external_session,
                pending_confirmation: false,
                grace_remaining_ms: None,
                overridden_by_manual: true,
                session_timed_out,
            };
        }

        if self.policy == AutomationPolicy::Disabled {
            self.mirror_engaged = false;
            self.approved_trigger_session = false;
            self.grace_started_at = None;
            self.last_matched_rule = None;
            return AutomationDecision {
                target_mode: EffectiveMode::Poster,
                apply_profile: None,
                matched_rule: None,
                active_triggers,
                external_session,
                pending_confirmation: false,
                grace_remaining_ms: None,
                overridden_by_manual: false,
                session_timed_out,
            };
        }

        // Determine raw winner between explicit rules (with priority) and default process/session trigger (priority 0).
        let legacy_mirror = legacy_process_matched || external_session;
        let top_rule = matched_rules.first().copied();

        let (raw_wants_mirror, apply_profile, matched_rule_name) = match top_rule {
            Some(rule) if rule.priority >= 0 || !legacy_mirror => match &rule.action {
                RuleAction::Mirror => (true, None, Some(rule.name.clone())),
                RuleAction::Poster => (false, None, Some(rule.name.clone())),
                RuleAction::ApplyProfile { profile } => (
                    legacy_mirror,
                    Some(profile.clone()),
                    Some(rule.name.clone()),
                ),
            },
            _ => (legacy_mirror, None, None),
        };
        self.last_matched_rule = matched_rule_name.clone();

        // Apply hysteresis (`grace_ms`) when dropping from Mirror -> Poster.
        if raw_wants_mirror {
            self.mirror_engaged = true;
            self.grace_started_at = None;
        } else if self.mirror_engaged {
            // An explicit Poster rule with priority > 0 bypasses grace immediately.
            let forced_poster =
                top_rule.is_some_and(|r| r.priority > 0 && matches!(r.action, RuleAction::Poster));
            if forced_poster || self.grace.is_zero() {
                self.mirror_engaged = false;
                self.approved_trigger_session = false;
                self.grace_started_at = None;
            } else {
                let start = *self.grace_started_at.get_or_insert(now);
                if now.saturating_duration_since(start) >= self.grace {
                    self.mirror_engaged = false;
                    self.approved_trigger_session = false;
                    self.grace_started_at = None;
                }
            }
        }

        let grace_remaining_ms = if self.mirror_engaged {
            self.grace_started_at.map(|start| {
                self.grace
                    .saturating_sub(now.saturating_duration_since(start))
                    .as_millis() as u64
            })
        } else {
            None
        };

        if self.policy == AutomationPolicy::Confirm {
            let pending = self.mirror_engaged
                && !self.approved_trigger_session
                && current_mode == EffectiveMode::Poster;
            let target_mode = if self.mirror_engaged {
                if self.approved_trigger_session {
                    EffectiveMode::Mirror
                } else {
                    current_mode
                }
            } else {
                EffectiveMode::Poster
            };
            return AutomationDecision {
                target_mode,
                apply_profile,
                matched_rule: matched_rule_name,
                active_triggers,
                external_session,
                pending_confirmation: pending,
                grace_remaining_ms,
                overridden_by_manual: false,
                session_timed_out,
            };
        }

        AutomationDecision {
            target_mode: if self.mirror_engaged {
                EffectiveMode::Mirror
            } else {
                EffectiveMode::Poster
            },
            apply_profile,
            matched_rule: matched_rule_name,
            active_triggers,
            external_session,
            pending_confirmation: false,
            grace_remaining_ms,
            overridden_by_manual: false,
            session_timed_out,
        }
    }
}

fn rule_matches(trigger: &RuleTrigger, inputs: &AutomationInputs, external_session: bool) -> bool {
    match trigger {
        RuleTrigger::Process { name } => inputs.running_processes.iter().any(|p| p == name),
        RuleTrigger::WindowClass { pattern } => {
            let pat = pattern.to_ascii_lowercase();
            inputs
                .active_window_classes
                .iter()
                .any(|c| c.to_ascii_lowercase().contains(&pat))
        }
        RuleTrigger::WindowTitle { pattern } => {
            let pat = pattern.to_ascii_lowercase();
            inputs
                .active_window_titles
                .iter()
                .any(|t| t.to_ascii_lowercase().contains(&pat))
        }
        RuleTrigger::ExternalSession => external_session,
        RuleTrigger::Schedule {
            start_hhmm,
            end_hhmm,
        } => inputs
            .local_minutes_of_day
            .is_some_and(|mins| schedule_contains_minute(start_hhmm, end_hhmm, mins)),
    }
}

/// Evaluates whether `minute_of_day` (`0..1440`) falls inside `[start_hhmm, end_hhmm)`,
/// supporting both daytime (`09:00..17:00`) and overnight (`22:00..06:00`) ranges.
pub fn schedule_contains_minute(start_hhmm: &str, end_hhmm: &str, minute_of_day: u16) -> bool {
    let (Some(start), Some(end)) = (parse_hhmm_minutes(start_hhmm), parse_hhmm_minutes(end_hhmm))
    else {
        return false;
    };
    if start == end {
        return true;
    }
    if start < end {
        minute_of_day >= start && minute_of_day < end
    } else {
        // Overnight wrap (e.g. 22:00 -> 06:00)
        minute_of_day >= start || minute_of_day < end
    }
}

fn parse_hhmm_minutes(raw: &str) -> Option<u16> {
    let (h_str, m_str) = raw.trim().split_once(':')?;
    let h: u16 = h_str.parse().ok()?;
    let m: u16 = m_str.parse().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}
