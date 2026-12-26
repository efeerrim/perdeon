use perdeon::config::{Config, MirrorConfig, Placement, RestoreMode};
use perdeon::core::layout::{
    is_currently_mirrored, is_layout_satisfied, plan_mirror_layout, plan_poster_layout,
    resolve_roles, select_max_mode, select_mirror_mode, select_restore_mode,
};
use perdeon::core::types::{DisplaySnapshot, ModeInfo, OutputInfo, Rect, ScreenTopology};

fn mode(id: u32, w: u16, h: u16, hz: f64) -> ModeInfo {
    ModeInfo {
        id,
        width: w,
        height: h,
        refresh_hz: hz,
    }
}

/// Synthetic dual-display fixture: eDP-1 1920x1080@60 + HDMI-2 4K monitor (4K@30 + 4K@60 + FHD@60)
fn dual_4k_extended_topology() -> ScreenTopology {
    let edp_mode = mode(10, 1920, 1080, 60.0);
    let hdmi_4k60 = mode(20, 3840, 2160, 60.0);
    let hdmi_4k30 = mode(21, 3840, 2160, 30.0);
    let hdmi_fhd60 = mode(22, 1920, 1080, 60.0);

    ScreenTopology {
        screen_width: 5760,
        screen_height: 2160,
        min_width: 320,
        max_width: 16384,
        min_height: 200,
        max_height: 16384,
        outputs: vec![
            OutputInfo {
                id: 1,
                name: "eDP-1".into(),
                connected: true,
                is_primary: true,
                crtc: Some(100),
                geometry: Some(Rect::new(0, 0, 1920, 1080)),
                current_mode: Some(edp_mode.clone()),
                preferred_mode: Some(edp_mode.clone()),
                available_modes: vec![edp_mode],
                available_crtcs: vec![100, 101],
                rotation: 1,
                mm_width: 310,
                mm_height: 174,
            },
            OutputInfo {
                id: 2,
                name: "HDMI-2".into(),
                connected: true,
                is_primary: false,
                crtc: Some(101),
                geometry: Some(Rect::new(1920, 0, 3840, 2160)),
                current_mode: Some(hdmi_4k30.clone()),
                preferred_mode: Some(hdmi_4k60.clone()),
                available_modes: vec![hdmi_4k60, hdmi_4k30, hdmi_fhd60],
                available_crtcs: vec![100, 101, 102],
                rotation: 1,
                mm_width: 620,
                mm_height: 340,
            },
        ],
    }
}

#[test]
fn rect_contains_and_clamps_with_1px_right_bottom_tolerance() {
    let primary = Rect::new(0, 0, 1920, 1080);
    assert!(primary.contains(0, 0));
    assert!(primary.contains(1919, 1079));
    assert!(!primary.contains(1920, 500));
    assert!(!primary.contains(500, 1080));

    assert_eq!(primary.clamp_point(1920, 500), (1919, 500));
    assert_eq!(primary.clamp_point(2500, 1500), (1919, 1079));
    assert_eq!(primary.clamp_point(-10, -5), (0, 0));

    // Off-origin primary (when a poster monitor is placed on the left/top)
    let shifted = Rect::new(3840, 1080, 1920, 1080);
    assert_eq!(shifted.clamp_point(100, 200), (3840, 1080));
    assert_eq!(shifted.clamp_point(6000, 3000), (5759, 2159));
}

/// XFixes pointer barriers exist only on X11; Windows and macOS confine through `ClipCursor` and
/// `CGEventTap` instead.
#[cfg(target_os = "linux")]
#[test]
fn computes_barriers_for_all_multi_monitor_arrangements() {
    use perdeon::core::types::{BarrierDirectionMask, BarrierLine};
    use perdeon::x11::xfixes::compute_barriers;

    // 1. Primary left (1920x1080) + 4K poster right (3840x2160) -> virtual 5760x2160
    // Both right edge (x=1920) and bottom edge (y=1080, because virtual height is 2160!) are sealed.
    let barriers = compute_barriers(Rect::new(0, 0, 1920, 1080), (5760, 2160));
    assert_eq!(
        barriers,
        vec![
            BarrierLine {
                x1: 1920,
                y1: 0,
                x2: 1920,
                y2: 2160,
                allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_X,
            },
            BarrierLine {
                x1: 0,
                y1: 1080,
                x2: 5760,
                y2: 1080,
                allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_Y,
            },
        ]
    );

    // 2. Same height side-by-side (1920x1080 + 1920x1080) -> single one-way vertical barrier at x=1920
    let same_h = compute_barriers(Rect::new(0, 0, 1920, 1080), (3840, 1080));
    assert_eq!(
        same_h,
        vec![BarrierLine {
            x1: 1920,
            y1: 0,
            x2: 1920,
            y2: 1080,
            allowed_directions: BarrierDirectionMask::ALLOW_NEGATIVE_X,
        }]
    );

    // 3. Poster on the left of primary -> single one-way vertical barrier at x=1920 (allows +X return)
    let left_poster = compute_barriers(Rect::new(1920, 0, 1920, 1080), (3840, 1080));
    assert_eq!(
        left_poster,
        vec![BarrierLine {
            x1: 1920,
            y1: 0,
            x2: 1920,
            y2: 1080,
            allowed_directions: BarrierDirectionMask::ALLOW_POSITIVE_X,
        }]
    );

    // 4. Primary surrounded on all 4 sides -> 4 barriers (right, left, bottom, top)
    let surround = compute_barriers(Rect::new(1920, 1080, 1920, 1080), (5760, 3240));
    assert_eq!(surround.len(), 4);

    // 5. Single monitor -> 0 barriers needed
    let single = compute_barriers(Rect::new(0, 0, 1920, 1080), (1920, 1080));
    assert!(single.is_empty());
}

#[test]
fn selects_4k_at_30hz_for_max_refresh_cap_and_fhd_for_mirror() {
    let topo = dual_4k_extended_topology();
    let edp = &topo.outputs[0];
    let hdmi = &topo.outputs[1];

    let max_30 = select_max_mode(hdmi, 30.0).unwrap();
    assert_eq!((max_30.width, max_30.height), (3840, 2160));
    assert!((max_30.refresh_hz - 30.0).abs() < 0.1);

    let max_60 = select_max_mode(hdmi, 60.0).unwrap();
    assert_eq!((max_60.width, max_60.height), (3840, 2160));
    assert!((max_60.refresh_hz - 60.0).abs() < 0.1);

    let mirror = select_mirror_mode(hdmi, edp.current_mode.as_ref().unwrap()).unwrap();
    assert_eq!((mirror.width, mirror.height), (1920, 1080));

    let explicit = select_restore_mode(
        hdmi,
        &RestoreMode::Explicit {
            width: 3840,
            height: 2160,
            refresh: Some(30.0),
        },
        60.0,
        None,
    )
    .unwrap();
    assert_eq!(explicit.id, 21);
}

#[test]
fn plans_mirror_and_poster_layouts_and_checks_idempotency() {
    let topo = dual_4k_extended_topology();
    let cfg = Config::parse_str("[poster]\nbackground = \"/tmp/bg.jpg\"\n").unwrap();
    let roles = resolve_roles(&topo, &cfg).unwrap();
    assert_eq!(roles.primary.name, "eDP-1");
    assert_eq!(roles.poster_outputs.len(), 1);
    assert_eq!(roles.poster_outputs[0].name, "HDMI-2");
    assert!(!is_currently_mirrored(&roles));

    let snap = DisplaySnapshot::capture(&topo);
    let poster_plan = plan_poster_layout(&topo, &roles, &cfg.mirror, Some(&snap)).unwrap();
    assert!(
        is_layout_satisfied(&topo, &poster_plan),
        "cold extended layout must be idempotently satisfied without RandR mutation"
    );

    let mirror_plan = plan_mirror_layout(&topo, &roles).unwrap();
    assert_eq!(mirror_plan.screen_width, 1920);
    assert_eq!(mirror_plan.screen_height, 1080);
    assert!(mirror_plan.outputs.iter().all(|o| o.x == 0 && o.y == 0));
    assert!(!is_layout_satisfied(&topo, &mirror_plan));

    // Left / Above placement shifts coordinates so min_x == 0, min_y == 0
    let left_cfg = MirrorConfig {
        restore_mode: RestoreMode::Max,
        max_refresh: 30.0,
        placement: Placement::LeftOfPrimary,
        grace_ms: 2000,
    };
    let left_plan = plan_poster_layout(&topo, &roles, &left_cfg, None).unwrap();
    let p = left_plan
        .outputs
        .iter()
        .find(|o| o.name == "eDP-1")
        .unwrap();
    let h = left_plan
        .outputs
        .iter()
        .find(|o| o.name == "HDMI-2")
        .unwrap();
    assert_eq!(h.x, 0);
    assert_eq!(p.x, 3840);
    assert_eq!(left_plan.screen_width, 5760);

    let above_cfg = MirrorConfig {
        restore_mode: RestoreMode::Max,
        max_refresh: 30.0,
        placement: Placement::AbovePrimary,
        grace_ms: 2000,
    };
    let above_plan = plan_poster_layout(&topo, &roles, &above_cfg, None).unwrap();
    let p = above_plan
        .outputs
        .iter()
        .find(|o| o.name == "eDP-1")
        .unwrap();
    let h = above_plan
        .outputs
        .iter()
        .find(|o| o.name == "HDMI-2")
        .unwrap();
    assert_eq!(h.y, 0);
    assert_eq!(p.y, 2160);
    assert_eq!(above_plan.screen_height, 3240);
}
