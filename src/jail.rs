use tracing::{debug, info, warn};
use x11rb::protocol::xfixes;
use x11rb::rust_connection::RustConnection;

use crate::config::PointerPolicy;
use crate::x11::types::{BarrierLine, JailBackendKind, Rect};
use crate::x11::xfixes::{
    clamp_pointer_to_allowed, compute_barriers_for_policy, create_barriers, destroy_barriers,
};

/// Multi-monitor aware pointer confinement manager.
/// Uses one-way XFixes >= 5 pointer barriers (0% idle CPU, never traps pointer on poster displays)
/// plus instant `EnterNotify` clamping for absolute input devices (touchscreens / drawing tablets),
/// falling back to 20 ms `QueryPointer`/`WarpPointer` when XFixes 5 is unavailable.
#[derive(Debug)]
pub struct PointerJail {
    xfixes_capable: bool,
    active: bool,
    backend: JailBackendKind,
    policy: PointerPolicy,
    primary: Option<Rect>,
    allowed_rects: Vec<Rect>,
    blocked_rects: Vec<Rect>,
    screen: (u16, u16),
    barriers: Vec<xfixes::Barrier>,
    barrier_lines: Vec<BarrierLine>,
}

impl PointerJail {
    pub fn new(xfixes_capable: bool) -> Self {
        Self {
            xfixes_capable,
            active: false,
            backend: JailBackendKind::Disabled,
            policy: PointerPolicy::Disabled,
            primary: None,
            allowed_rects: Vec::new(),
            blocked_rects: Vec::new(),
            screen: (0, 0),
            barriers: Vec::new(),
            barrier_lines: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn backend(&self) -> JailBackendKind {
        self.backend
    }

    pub fn barrier_count(&self) -> usize {
        self.barriers.len()
    }

    pub fn needs_polling(&self) -> bool {
        self.active && self.backend == JailBackendKind::Polling
    }

    /// Backwards-compatible single-primary enable (used by `PrimaryOnly` callers).
    pub fn enable(&mut self, conn: &RustConnection, root: u32, primary: Rect, screen: (u16, u16)) {
        self.enable_with_policy(
            conn,
            root,
            PointerPolicy::PrimaryOnly,
            primary,
            &[primary],
            &[],
            screen,
        );
    }

    /// Enables or updates pointer confinement according to `policy`, `allowed_rects`, and `blocked_rects`.
    /// Idempotent when geometry, policy, and barrier lines are unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn enable_with_policy(
        &mut self,
        conn: &RustConnection,
        root: u32,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        screen: (u16, u16),
    ) {
        if policy == PointerPolicy::Disabled {
            self.disable(conn);
            return;
        }

        let effective_allowed: Vec<Rect> = match policy {
            PointerPolicy::PrimaryOnly => vec![primary],
            PointerPolicy::BlockPosterOutputs => {
                if allowed_rects.is_empty() {
                    vec![primary]
                } else {
                    allowed_rects.to_vec()
                }
            }
            PointerPolicy::Disabled => Vec::new(),
        };

        let lines =
            compute_barriers_for_policy(policy, primary, &effective_allowed, blocked_rects, screen);

        if self.active
            && self.policy == policy
            && self.primary == Some(primary)
            && self.allowed_rects == effective_allowed
            && self.blocked_rects == blocked_rects
            && self.screen == screen
            && self.barrier_lines == lines
        {
            return;
        }

        if !self.barriers.is_empty() {
            destroy_barriers(conn, &self.barriers);
            self.barriers.clear();
        }

        if let Err(err) = clamp_pointer_to_allowed(conn, root, &effective_allowed) {
            debug!(error = %err, "Hapis öncesi imleç hizalama uyarısı");
        }

        self.policy = policy;
        self.primary = Some(primary);
        self.allowed_rects = effective_allowed;
        self.blocked_rects = blocked_rects.to_vec();
        self.screen = screen;
        self.barrier_lines = lines.clone();
        self.active = true;

        if lines.is_empty() {
            self.backend = if self.xfixes_capable {
                JailBackendKind::XFixes
            } else {
                JailBackendKind::Polling
            };
            debug!(primary = %primary, "Ekran sınırları bariyer gerektirmiyor; 0 barrier kuruldu");
            return;
        }

        if self.xfixes_capable {
            match create_barriers(conn, root, &lines) {
                Ok(ids) => {
                    self.barriers = ids;
                    self.backend = JailBackendKind::XFixes;
                    info!(
                        policy = policy.as_str(),
                        primary = %primary,
                        allowed = self.allowed_rects.len(),
                        barriers = self.barriers.len(),
                        "Fare hapsi etkin (tek-yönlü XFixes pointer barrier)"
                    );
                    return;
                }
                Err(err) => {
                    warn!(
                        error = %err,
                        "XFixes pointer barrier kurulamadı; 20 ms QueryPointer/WarpPointer yedeğine geçiliyor"
                    );
                    if !crate::x11::xfixes::supports_pointer_barriers(conn) {
                        self.xfixes_capable = false;
                    }
                }
            }
        }

        self.backend = JailBackendKind::Polling;
        info!(
            policy = policy.as_str(),
            primary = %primary,
            "Fare hapsi etkin (20 ms QueryPointer/WarpPointer yedeği)"
        );
    }

    /// Force-rearms pointer barriers (protects against Xorg barrier loss after suspend/resume).
    #[allow(clippy::too_many_arguments)]
    pub fn force_rearm_with_policy(
        &mut self,
        conn: &RustConnection,
        root: u32,
        policy: PointerPolicy,
        primary: Rect,
        allowed_rects: &[Rect],
        blocked_rects: &[Rect],
        screen: (u16, u16),
    ) {
        self.disable(conn);
        self.enable_with_policy(
            conn,
            root,
            policy,
            primary,
            allowed_rects,
            blocked_rects,
            screen,
        );
    }

    pub fn force_rearm(
        &mut self,
        conn: &RustConnection,
        root: u32,
        primary: Rect,
        screen: (u16, u16),
    ) {
        self.disable(conn);
        self.enable(conn, root, primary, screen);
    }

    /// Fare hapsini kapatır ve tüm XFixes barrier kaynaklarını serbest bırakır.
    pub fn disable(&mut self, conn: &RustConnection) {
        if !self.barriers.is_empty() {
            destroy_barriers(conn, &self.barriers);
            self.barriers.clear();
        }
        if self.active {
            debug!("Fare hapsi devre dışı bırakıldı");
        }
        self.active = false;
        self.backend = JailBackendKind::Disabled;
        self.policy = PointerPolicy::Disabled;
        self.primary = None;
        self.allowed_rects.clear();
        self.blocked_rects.clear();
        self.barrier_lines.clear();
    }

    /// Instant clamp invoked when an `EnterNotify` event hits a poster window (handles
    /// touchscreens, drawing tablets, and absolute pointer warps with 0% idle CPU).
    pub fn clamp_on_poster_enter(&self, conn: &RustConnection, root: u32) {
        if !self.active || self.allowed_rects.is_empty() {
            return;
        }
        let _ = clamp_pointer_to_allowed(conn, root, &self.allowed_rects);
    }

    /// Polling yedeği etkinken 20 ms'de bir imleç konumunu kontrol eder ve sınır içine çeker.
    pub fn poll_clamp(&self, conn: &RustConnection, root: u32) {
        if !self.needs_polling() || self.allowed_rects.is_empty() {
            return;
        }
        let _ = clamp_pointer_to_allowed(conn, root, &self.allowed_rects);
    }
}
