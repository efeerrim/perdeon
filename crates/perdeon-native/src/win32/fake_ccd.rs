//! A CCD database and driver in memory, behind the same functions Windows exports, so that entering
//! and leaving mirror mode can be tested without changing the display of the machine running the
//! tests. It follows the documented rules: a supplied configuration is temporary unless it is
//! saved, selecting a topology is remembered, and displays that are not mentioned are switched off.

use std::cell::RefCell;
use std::sync::MutexGuard;

use windows::Win32::Devices::Display::DISPLAYCONFIG_TOPOLOGY_EXTEND;
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

use super::*;

#[derive(Clone, Default)]
pub struct Config {
    pub paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    pub modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

pub struct Ccd {
    /// Adapter ID, which Windows changes when the driver restarts.
    pub adapter: u64,
    /// Target IDs of connected monitors.
    pub connected: Vec<u32>,
    /// Target IDs of outputs that are forced to be available without a monitor.
    pub forced: Vec<u32>,
    /// Target IDs of outputs with nothing plugged in.
    pub vacant: Vec<u32>,
    pub live: Config,
    /// Layout the user saved for the extended desktop.
    pub saved_extended: Config,
    pub remembered: DISPLAYCONFIG_TOPOLOGY_ID,
    /// Refuse every change, as Windows does while the session is locked.
    pub locked: bool,
    /// Accept topology requests without acting on them.
    pub ignores_topology: bool,
    /// Take supplied layouts only with SDC_ALLOW_CHANGES, and run every display at 60 Hz then.
    pub adjusts_layouts: bool,
    pub calls: Vec<SET_DISPLAY_CONFIG_FLAGS>,
    /// WM_DISPLAYCHANGE messages that the windows of the process have not received yet.
    pub notifications: usize,
}

thread_local! {
    static CCD: RefCell<Option<Ccd>> = const { RefCell::new(None) };
}

pub fn install(ccd: Ccd) {
    CCD.with(|c| *c.borrow_mut() = Some(ccd));
}

pub fn with<R>(f: impl FnOnce(&mut Ccd) -> R) -> R {
    CCD.with(|c| f(c.borrow_mut().as_mut().expect("no fake CCD installed")))
}

/// One display per entry: target ID, source ID, horizontal position and refresh rate in Hz.
pub fn config(adapter: u64, displays: &[(u32, u32, i32, u32)]) -> Config {
    let mut config = Config::default();
    for &(target, source, x, hz) in displays {
        let mut path = DISPLAYCONFIG_PATH_INFO {
            flags: 1, // DISPLAYCONFIG_PATH_ACTIVE
            ..DISPLAYCONFIG_PATH_INFO::default()
        };
        path.sourceInfo.adapterId = key_luid(adapter);
        path.sourceInfo.id = source;
        path.sourceInfo.Anonymous.modeInfoIdx = config.modes.len() as u32;
        path.targetInfo.adapterId = key_luid(adapter);
        path.targetInfo.id = target;
        path.targetInfo.Anonymous.modeInfoIdx = config.modes.len() as u32 + 1;
        path.targetInfo.targetAvailable = BOOL(1);
        path.targetInfo.refreshRate.Numerator = hz * 1000;
        path.targetInfo.refreshRate.Denominator = 1000;
        config.paths.push(path);

        let mut mode = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            id: source,
            adapterId: key_luid(adapter),
            ..DISPLAYCONFIG_MODE_INFO::default()
        };
        mode.Anonymous.sourceMode.width = 1920;
        mode.Anonymous.sourceMode.height = 1080;
        mode.Anonymous.sourceMode.position.x = x;
        config.modes.push(mode);

        let mut mode = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
            id: target,
            adapterId: key_luid(adapter),
            ..DISPLAYCONFIG_MODE_INFO::default()
        };
        mode.Anonymous
            .targetMode
            .targetVideoSignalInfo
            .activeSize
            .cx = 1920;
        mode.Anonymous
            .targetMode
            .targetVideoSignalInfo
            .activeSize
            .cy = 1080;
        config.modes.push(mode);
    }
    config
}

impl Ccd {
    pub fn new(connected: &[u32], live: Config) -> Self {
        Self {
            adapter: luid_key(live.paths[0].targetInfo.adapterId),
            connected: connected.to_vec(),
            forced: Vec::new(),
            vacant: Vec::new(),
            saved_extended: live.clone(),
            live,
            remembered: DISPLAYCONFIG_TOPOLOGY_EXTEND,
            locked: false,
            ignores_topology: false,
            adjusts_layouts: false,
            calls: Vec::new(),
            notifications: 0,
        }
    }

    /// Somebody else changes the layout: a cable, the Windows settings or a monitor's power button.
    pub fn arrange(&mut self, connected: &[u32], displays: &[(u32, u32, i32, u32)]) {
        self.connected = connected.to_vec();
        self.live = config(self.adapter, displays);
        self.notifications += 1;
    }

    /// Windows starts again and brings back what it remembers.
    pub fn restart(&mut self) {
        let clone = self.remembered == DISPLAYCONFIG_TOPOLOGY_CLONE;
        let flags = if clone {
            SDC_TOPOLOGY_CLONE
        } else {
            SDC_TOPOLOGY_EXTEND
        };
        self.set(Config::default(), SDC_APPLY | flags);
    }

    /// How often the screens were switched over, which makes them go black.
    pub fn mode_sets(&self) -> usize {
        let applied = |flags: &&SET_DISPLAY_CONFIG_FLAGS| flags.0 & SDC_APPLY.0 != 0;
        self.calls.iter().filter(applied).count()
    }

    /// Windows restarts the driver: every display keeps its picture, but the adapter ID is new.
    pub fn restart_driver(&mut self, adapter: u64) {
        self.adapter = adapter;
        for config in [&mut self.live, &mut self.saved_extended] {
            for path in &mut config.paths {
                path.sourceInfo.adapterId = key_luid(adapter);
                path.targetInfo.adapterId = key_luid(adapter);
            }
            for mode in &mut config.modes {
                mode.adapterId = key_luid(adapter);
            }
        }
    }

    fn set(&mut self, mut supplied: Config, flags: SET_DISPLAY_CONFIG_FLAGS) -> i32 {
        const ERROR_ACCESS_DENIED: i32 = 5;
        const ERROR_INVALID_PARAMETER: i32 = 87;
        const ERROR_BAD_CONFIGURATION: i32 = 1610;
        if self.locked {
            return ERROR_ACCESS_DENIED;
        }
        self.calls.push(flags);
        let has = |flag: SET_DISPLAY_CONFIG_FLAGS| flags.0 & flag.0 != 0;
        if has(SDC_APPLY) {
            self.notifications += 1;
        }
        if has(SDC_APPLY) == has(SDC_VALIDATE) {
            return ERROR_INVALID_PARAMETER;
        }
        if has(SDC_USE_SUPPLIED_DISPLAY_CONFIG) {
            let adapter = self.adapter;
            let known = supplied.paths.iter().all(|p| {
                luid_key(p.sourceInfo.adapterId) == adapter
                    && luid_key(p.targetInfo.adapterId) == adapter
                    && (self.connected.contains(&p.targetInfo.id)
                        || self.forced.contains(&p.targetInfo.id))
            }) && supplied
                .modes
                .iter()
                .all(|m| luid_key(m.adapterId) == adapter);
            if !known || supplied.paths.is_empty() {
                return ERROR_INVALID_PARAMETER;
            }
            if self.adjusts_layouts && !has(SDC_ALLOW_CHANGES) && !has(SDC_SAVE_TO_DATABASE) {
                return ERROR_BAD_CONFIGURATION;
            }
            if self.adjusts_layouts {
                for path in &mut supplied.paths {
                    path.targetInfo.refreshRate.Numerator = 60_000;
                }
            }
            if has(SDC_APPLY) {
                self.live = supplied;
                if has(SDC_SAVE_TO_DATABASE) {
                    self.saved_extended = self.live.clone();
                    self.remembered = DISPLAYCONFIG_TOPOLOGY_EXTEND;
                }
            }
            return 0;
        }
        if !supplied.paths.is_empty() || has(SDC_SAVE_TO_DATABASE) {
            return ERROR_INVALID_PARAMETER;
        }
        if has(SDC_VALIDATE) || self.ignores_topology {
            return 0;
        }
        if has(SDC_TOPOLOGY_CLONE) {
            let all: Vec<_> = self.connected.iter().map(|&t| (t, 0, 0, 60)).collect();
            self.live = config(self.adapter, &all);
            self.remembered = DISPLAYCONFIG_TOPOLOGY_CLONE;
        } else {
            self.live = self.saved_extended.clone();
            self.remembered = DISPLAYCONFIG_TOPOLOGY_EXTEND;
        }
        0
    }

    fn query(&self, flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Config {
        if flags != QDC_ALL_PATHS {
            return self.live.clone();
        }
        let targets = self.connected.iter().chain(&self.forced);
        let targets = targets.chain(&self.vacant);
        let all: Vec<_> = targets.map(|&t| (t, 0, 0, 60)).collect();
        let mut paths = config(self.adapter, &all).paths;
        for path in &mut paths {
            let target = &mut path.targetInfo;
            let mut live = self.live.paths.iter();
            let in_use = live.any(|p| p.targetInfo.id == target.id);
            target.targetAvailable = BOOL::from(!self.vacant.contains(&target.id));
            target.statusFlags = u32::from(in_use);
            if self.forced.contains(&target.id) {
                target.statusFlags |= 4; // DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_BOOT
            }
        }
        Config {
            paths,
            modes: Vec::new(),
        }
    }
}

pub unsafe fn GetDisplayConfigBufferSizes(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
    paths: *mut u32,
    modes: *mut u32,
) -> WIN32_ERROR {
    let config = with(|ccd| ccd.query(flags));
    *paths = config.paths.len() as u32;
    *modes = config.modes.len() as u32;
    WIN32_ERROR(0)
}

pub unsafe fn QueryDisplayConfig(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
    path_count: *mut u32,
    paths: *mut DISPLAYCONFIG_PATH_INFO,
    mode_count: *mut u32,
    modes: *mut DISPLAYCONFIG_MODE_INFO,
    topology: Option<*mut DISPLAYCONFIG_TOPOLOGY_ID>,
) -> WIN32_ERROR {
    if topology.is_some() != (flags == QDC_DATABASE_CURRENT) {
        return WIN32_ERROR(87);
    }
    let (config, remembered) = with(|ccd| (ccd.query(flags), ccd.remembered));
    if (*path_count as usize) < config.paths.len() || (*mode_count as usize) < config.modes.len() {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    std::ptr::copy_nonoverlapping(config.paths.as_ptr(), paths, config.paths.len());
    std::ptr::copy_nonoverlapping(config.modes.as_ptr(), modes, config.modes.len());
    if let Some(topology) = topology {
        *topology = remembered;
    }
    WIN32_ERROR(0)
}

pub unsafe fn SetDisplayConfig(
    paths: Option<&[DISPLAYCONFIG_PATH_INFO]>,
    modes: Option<&[DISPLAYCONFIG_MODE_INFO]>,
    flags: SET_DISPLAY_CONFIG_FLAGS,
) -> i32 {
    let supplied = Config {
        paths: paths.unwrap_or_default().to_vec(),
        modes: modes.unwrap_or_default().to_vec(),
    };
    with(|ccd| ccd.set(supplied, flags))
}

pub unsafe fn DisplayConfigGetDeviceInfo(request: *mut DISPLAYCONFIG_DEVICE_INFO_HEADER) -> i32 {
    fn write(text: &str, buffer: &mut [u16]) {
        for (dst, src) in buffer.iter_mut().zip(to_wide_null(text)) {
            *dst = src;
        }
    }
    let id = (*request).id;
    if (*request).r#type == DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME {
        let name = &mut *request.cast::<DISPLAYCONFIG_TARGET_DEVICE_NAME>();
        write(&format!("monitor-{id}"), &mut name.monitorDevicePath);
        if with(|ccd| ccd.connected.contains(&id)) {
            name.flags.Anonymous.value = 0b101; // name and IDs come from the monitor's EDID
            write(
                &format!("Monitor {id}"),
                &mut name.monitorFriendlyDeviceName,
            );
        }
    } else if id < 4 {
        let name = &mut *request.cast::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>();
        write(
            &format!(r"\\.\DISPLAY{}", id + 1),
            &mut name.viewGdiDeviceName,
        );
    } else {
        return 87;
    }
    0
}

static ONE_HOST: Mutex<()> = Mutex::new(());

/// The window host keeps its state in statics because the process has only one.
pub fn only_host() -> MutexGuard<'static, ()> {
    ONE_HOST.lock().unwrap_or_else(|e| e.into_inner())
}

/// Delivers the pending WM_DISPLAYCHANGE messages to the window host.
pub fn deliver_notifications() {
    for _ in 0..with(|ccd| std::mem::take(&mut ccd.notifications)) {
        emit_session_event(NativeSessionEvent::DisplayChanged);
    }
}

fn curtain_windows() -> Vec<(String, HWND)> {
    let windows = WINDOW_MAP.lock().unwrap();
    let windows = windows.iter().flat_map(HashMap::values);
    let mut windows: Vec<_> = windows
        .map(|w| (w.output_name.clone(), HWND(w.hwnd_raw as *mut _)))
        .collect();
    windows.sort_by(|a, b| a.0.cmp(&b.0));
    windows
}

/// Where the curtain windows really are, by output name.
pub fn curtains() -> Vec<(String, i32)> {
    let left = |hwnd| {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.map(|()| rect.left)
    };
    curtain_windows()
        .into_iter()
        .filter_map(|(name, hwnd)| Some((name, left(hwnd).ok()?)))
        .collect()
}

/// Windows moves the windows of a monitor that drops out to one that is left.
pub fn relocate_curtains(x: i32) {
    for (_, hwnd) in curtain_windows() {
        let flags = SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe { SetWindowPos(hwnd, HWND_BOTTOM, x, 0, 0, 0, flags) }.unwrap();
    }
}
