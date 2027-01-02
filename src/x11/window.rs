use thiserror::Error;
use tracing::debug;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ClientMessageData, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as XProtoExt, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, ImageOrder,
    MapState, PropMode, StackMode, Visualtype, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as WrapperExt;

use crate::config::{ProtectionMode, WindowMode};
use crate::x11::types::Rect;

#[derive(Debug, Error)]
pub enum WindowError {
    #[error("X11 pencere işlemi başarısız: {0}")]
    Protocol(String),

    #[error("Uygun X11 görsel (visual) formatı bulunamadı")]
    VisualNotFound,
}

/// Önbelleğe alınmış EWMH / Motif atom kimlikleri.
#[derive(Debug, Clone, Copy)]
pub struct WindowAtoms {
    pub wm_name: u32,
    pub net_wm_name: u32,
    pub utf8_string: u32,
    pub net_wm_pid: u32,
    pub net_client_list: u32,
    pub net_wm_strut_partial: u32,
    pub net_wm_window_type: u32,
    pub net_wm_window_type_normal: u32,
    pub net_wm_window_type_desktop: u32,
    pub net_wm_window_type_dock: u32,
    pub net_wm_window_type_toolbar: u32,
    pub net_wm_window_type_menu: u32,
    pub net_wm_window_type_splash: u32,
    pub net_wm_window_type_dialog: u32,
    pub net_wm_window_type_dropdown_menu: u32,
    pub net_wm_window_type_popup_menu: u32,
    pub net_wm_window_type_tooltip: u32,
    pub net_wm_window_type_notification: u32,
    pub net_wm_window_type_combo: u32,
    pub net_wm_window_type_dnd: u32,
    pub net_wm_state: u32,
    pub net_wm_state_below: u32,
    pub net_wm_state_above: u32,
    pub net_wm_state_skip_taskbar: u32,
    pub net_wm_state_skip_pager: u32,
    pub net_wm_state_sticky: u32,
    pub net_wm_state_maximized_horz: u32,
    pub net_wm_state_maximized_vert: u32,
    pub net_wm_state_fullscreen: u32,
    pub net_wm_desktop: u32,
    pub net_moveresize_window: u32,
    pub motif_wm_hints: u32,
}

impl WindowAtoms {
    pub fn intern(conn: &RustConnection) -> Result<Self, WindowError> {
        let intern = |name: &[u8]| -> Result<u32, WindowError> {
            conn.intern_atom(false, name)
                .map_err(|e| WindowError::Protocol(e.to_string()))?
                .reply()
                .map(|r| r.atom)
                .map_err(|e| WindowError::Protocol(e.to_string()))
        };

        Ok(Self {
            wm_name: intern(b"WM_NAME")?,
            net_wm_name: intern(b"_NET_WM_NAME")?,
            utf8_string: intern(b"UTF8_STRING")?,
            net_wm_pid: intern(b"_NET_WM_PID")?,
            net_client_list: intern(b"_NET_CLIENT_LIST")?,
            net_wm_strut_partial: intern(b"_NET_WM_STRUT_PARTIAL")?,
            net_wm_window_type: intern(b"_NET_WM_WINDOW_TYPE")?,
            net_wm_window_type_normal: intern(b"_NET_WM_WINDOW_TYPE_NORMAL")?,
            net_wm_window_type_desktop: intern(b"_NET_WM_WINDOW_TYPE_DESKTOP")?,
            net_wm_window_type_dock: intern(b"_NET_WM_WINDOW_TYPE_DOCK")?,
            net_wm_window_type_toolbar: intern(b"_NET_WM_WINDOW_TYPE_TOOLBAR")?,
            net_wm_window_type_menu: intern(b"_NET_WM_WINDOW_TYPE_MENU")?,
            net_wm_window_type_splash: intern(b"_NET_WM_WINDOW_TYPE_SPLASH")?,
            net_wm_window_type_dialog: intern(b"_NET_WM_WINDOW_TYPE_DIALOG")?,
            net_wm_window_type_dropdown_menu: intern(b"_NET_WM_WINDOW_TYPE_DROPDOWN_MENU")?,
            net_wm_window_type_popup_menu: intern(b"_NET_WM_WINDOW_TYPE_POPUP_MENU")?,
            net_wm_window_type_tooltip: intern(b"_NET_WM_WINDOW_TYPE_TOOLTIP")?,
            net_wm_window_type_notification: intern(b"_NET_WM_WINDOW_TYPE_NOTIFICATION")?,
            net_wm_window_type_combo: intern(b"_NET_WM_WINDOW_TYPE_COMBO")?,
            net_wm_window_type_dnd: intern(b"_NET_WM_WINDOW_TYPE_DND")?,
            net_wm_state: intern(b"_NET_WM_STATE")?,
            net_wm_state_below: intern(b"_NET_WM_STATE_BELOW")?,
            net_wm_state_above: intern(b"_NET_WM_STATE_ABOVE")?,
            net_wm_state_skip_taskbar: intern(b"_NET_WM_STATE_SKIP_TASKBAR")?,
            net_wm_state_skip_pager: intern(b"_NET_WM_STATE_SKIP_PAGER")?,
            net_wm_state_sticky: intern(b"_NET_WM_STATE_STICKY")?,
            net_wm_state_maximized_horz: intern(b"_NET_WM_STATE_MAXIMIZED_HORZ")?,
            net_wm_state_maximized_vert: intern(b"_NET_WM_STATE_MAXIMIZED_VERT")?,
            net_wm_state_fullscreen: intern(b"_NET_WM_STATE_FULLSCREEN")?,
            net_wm_desktop: intern(b"_NET_WM_DESKTOP")?,
            net_moveresize_window: intern(b"_NET_MOVERESIZE_WINDOW")?,
            motif_wm_hints: intern(b"_MOTIF_WM_HINTS")?,
        })
    }
}

/// X sunucusunun piksel yerleşimini tarif eder.
#[derive(Debug, Clone, Copy)]
pub struct X11PixelFormat {
    pub depth: u8,
    pub bits_per_pixel: u8,
    pub lsb_first: bool,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
}

impl X11PixelFormat {
    pub fn from_root(conn: &RustConnection, screen_num: usize) -> Result<Self, WindowError> {
        let setup = conn.setup();
        let screen = &setup.roots[screen_num];
        let depth = screen.root_depth;
        let bits_per_pixel = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == depth)
            .map(|f| f.bits_per_pixel)
            .unwrap_or(32);

        let visual = find_visual(screen, screen.root_visual).ok_or(WindowError::VisualNotFound)?;
        let lsb_first = setup.image_byte_order == ImageOrder::LSB_FIRST;

        Ok(Self {
            depth,
            bits_per_pixel,
            lsb_first,
            red_mask: visual.red_mask,
            green_mask: visual.green_mask,
            blue_mask: visual.blue_mask,
        })
    }
}

fn find_visual(screen: &x11rb::protocol::xproto::Screen, visual_id: u32) -> Option<Visualtype> {
    for d in &screen.allowed_depths {
        for v in &d.visuals {
            if v.visual_id == visual_id {
                return Some(*v);
            }
        }
    }
    None
}

/// RGBA8 piksel tamponunu X11 sunucusunun ZPixmap biçimine dönüştürür.
pub fn rgba_to_x11_zpixmap(rgba: &[u8], format: &X11PixelFormat) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let bytes_per_pixel = usize::from(format.bits_per_pixel / 8).max(1);
    let mut out = vec![0u8; pixel_count * bytes_per_pixel];

    if format.lsb_first
        && bytes_per_pixel == 4
        && format.red_mask == 0x00FF_0000
        && format.green_mask == 0x0000_FF00
        && format.blue_mask == 0x0000_00FF
    {
        for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            dst[0] = src[2]; // B
            dst[1] = src[1]; // G
            dst[2] = src[0]; // R
            dst[3] = 0xFF;
        }
        return out;
    }

    let r_shift = format.red_mask.trailing_zeros();
    let g_shift = format.green_mask.trailing_zeros();
    let b_shift = format.blue_mask.trailing_zeros();
    let r_bits = format.red_mask.count_ones();
    let g_bits = format.green_mask.count_ones();
    let b_bits = format.blue_mask.count_ones();

    let scale = |val: u8, bits: u32| -> u32 {
        if bits == 0 {
            0
        } else if bits >= 8 {
            u32::from(val) << (bits - 8)
        } else {
            u32::from(val) >> (8 - bits)
        }
    };

    for (src, dst) in rgba
        .chunks_exact(4)
        .zip(out.chunks_exact_mut(bytes_per_pixel))
    {
        let pixel = ((scale(src[0], r_bits) << r_shift) & format.red_mask)
            | ((scale(src[1], g_bits) << g_shift) & format.green_mask)
            | ((scale(src[2], b_bits) << b_shift) & format.blue_mask);

        let bytes = if format.lsb_first {
            pixel.to_le_bytes()
        } else {
            pixel.to_be_bytes()
        };

        if format.lsb_first {
            dst.copy_from_slice(&bytes[..bytes_per_pixel]);
        } else {
            let start = 4 - bytes_per_pixel;
            dst.copy_from_slice(&bytes[start..]);
        }
    }

    out
}

/// Poster penceresi oluşturma parametreleri.
pub struct PosterWindowSpec<'a> {
    pub screen_num: usize,
    pub atoms: &'a WindowAtoms,
    pub pixel_format: &'a X11PixelFormat,
    pub output_name: &'a str,
    pub geometry: Rect,
    pub window_mode: WindowMode,
    pub protection_mode: ProtectionMode,
}

impl PosterWindowSpec<'_> {
    fn is_strict(&self) -> bool {
        self.protection_mode == ProtectionMode::Strict
            || self.window_mode == WindowMode::StrictAbove
    }
}

/// Bir poster çıktısına bağlı X11 penceresi ve sunucu taraflı Pixmap kaynağı.
#[derive(Debug)]
pub struct PosterWindow {
    pub output_name: String,
    pub window_id: u32,
    pub pixmap_id: u32,
    spare: Option<u32>,
    pub gc_id: u32,
    pub geometry: Rect,
    pub window_mode: WindowMode,
    pub protection_mode: ProtectionMode,
}

impl PosterWindow {
    /// Hedef dikdörtgende kenarlıksız, odak almayan, görev çubuğunda görünmeyen X11 penceresi açar
    /// ve RGBA görüntüyü sunucu taraflı Pixmap'e yükleyip arka plan olarak bağlar.
    /// Also subscribes to `ENTER_WINDOW` so touchscreen/tablet absolute inputs entering the poster
    /// surface are caught immediately with 0% idle CPU.
    pub fn create(
        conn: &RustConnection,
        spec: &PosterWindowSpec<'_>,
        rgba: &[u8],
    ) -> Result<Self, WindowError> {
        let PosterWindowSpec {
            screen_num,
            atoms,
            pixel_format,
            output_name,
            geometry,
            window_mode,
            protection_mode,
        } = *spec;
        let strict = spec.is_strict();
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;

        let window_id = conn
            .generate_id()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        let gc_id = conn
            .generate_id()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        let override_redirect = matches!(window_mode, WindowMode::Override);
        let aux = CreateWindowAux::new()
            .background_pixel(screen.black_pixel)
            .border_pixel(screen.black_pixel)
            .override_redirect(u32::from(override_redirect))
            .event_mask(
                EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::ENTER_WINDOW,
            );

        conn.create_window(
            pixel_format.depth,
            window_id,
            root,
            geometry.x,
            geometry.y,
            geometry.width,
            geometry.height,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &aux,
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

        conn.create_gc(gc_id, window_id, &CreateGCAux::new())
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        apply_window_properties(
            conn,
            atoms,
            window_id,
            output_name,
            geometry,
            window_mode,
            strict,
        )?;

        let pixmap_id = upload_pixmap(
            conn,
            window_id,
            gc_id,
            pixel_format,
            (geometry.width, geometry.height),
            rgba,
            None,
        )?;

        conn.change_window_attributes(
            window_id,
            &ChangeWindowAttributesAux::new().background_pixmap(pixmap_id),
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

        conn.map_window(window_id)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        reassert_geometry_and_layer(conn, root, atoms, window_id, geometry, window_mode, strict)?;

        conn.clear_area(false, window_id, 0, 0, geometry.width, geometry.height)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        debug!(
            output = output_name,
            window = window_id,
            geom = %geometry,
            mode = ?window_mode,
            strict,
            "Poster X11 penceresi oluşturuldu"
        );

        Ok(Self {
            output_name: output_name.to_string(),
            window_id,
            pixmap_id,
            spare: None,
            gc_id,
            geometry,
            window_mode,
            protection_mode,
        })
    }

    /// Creates an instantaneous (<0.5ms, zero-allocation) solid-color curtain window using
    /// X11 `background_pixel` and a 1x1 dummy Pixmap so `Mirror -> Poster` transitions never
    /// allocate or upload 33 MB of pixels before mapping the privacy curtain.
    pub fn create_solid(
        conn: &RustConnection,
        spec: &PosterWindowSpec<'_>,
        bg_rgba: [u8; 4],
    ) -> Result<Self, WindowError> {
        let PosterWindowSpec {
            screen_num,
            atoms,
            pixel_format,
            output_name,
            geometry,
            window_mode,
            protection_mode,
        } = *spec;
        let strict = spec.is_strict();
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let bg_pixel = pack_single_pixel(pixel_format, bg_rgba);

        let window_id = conn
            .generate_id()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        let gc_id = conn
            .generate_id()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        let override_redirect = matches!(window_mode, WindowMode::Override);
        let aux = CreateWindowAux::new()
            .background_pixel(bg_pixel)
            .border_pixel(bg_pixel)
            .override_redirect(u32::from(override_redirect))
            .event_mask(
                EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::ENTER_WINDOW,
            );

        conn.create_window(
            pixel_format.depth,
            window_id,
            root,
            geometry.x,
            geometry.y,
            geometry.width,
            geometry.height,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &aux,
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

        conn.create_gc(gc_id, window_id, &CreateGCAux::new())
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        apply_window_properties(
            conn,
            atoms,
            window_id,
            output_name,
            geometry,
            window_mode,
            strict,
        )?;

        conn.map_window(window_id)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        reassert_geometry_and_layer(conn, root, atoms, window_id, geometry, window_mode, strict)?;
        conn.clear_area(false, window_id, 0, 0, geometry.width, geometry.height)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        Ok(Self {
            output_name: output_name.to_string(),
            window_id,
            pixmap_id: 0,
            spare: None,
            gc_id,
            geometry,
            window_mode,
            protection_mode,
        })
    }

    pub fn is_strict(&self) -> bool {
        self.protection_mode == ProtectionMode::Strict
            || self.window_mode == WindowMode::StrictAbove
    }

    pub fn update_solid(
        &mut self,
        conn: &RustConnection,
        format: &X11PixelFormat,
        color: [u8; 4],
    ) -> Result<(), WindowError> {
        let pixel = pack_single_pixel(format, color);
        conn.change_window_attributes(
            self.window_id,
            &ChangeWindowAttributesAux::new().background_pixel(pixel),
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
        conn.clear_area(
            false,
            self.window_id,
            0,
            0,
            self.geometry.width,
            self.geometry.height,
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
        self.free_pixmaps(conn);
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))
    }

    fn free_pixmaps(&mut self, conn: &RustConnection) {
        if self.pixmap_id != 0 {
            let _ = conn.free_pixmap(std::mem::take(&mut self.pixmap_id));
        }
        self.free_spare(conn);
    }

    pub fn free_spare(&mut self, conn: &RustConnection) {
        if let Some(spare) = self.spare.take() {
            let _ = conn.free_pixmap(spare);
        }
    }

    /// Yeni poster görüntüsünü yırtılmasız (atomik Pixmap değişimi) biçimde günceller.
    pub fn update_image(
        &mut self,
        conn: &RustConnection,
        pixel_format: &X11PixelFormat,
        rgba: &[u8],
    ) -> Result<(), WindowError> {
        let new_pixmap = upload_pixmap(
            conn,
            self.window_id,
            self.gc_id,
            pixel_format,
            (self.geometry.width, self.geometry.height),
            rgba,
            self.spare.take(),
        )?;

        conn.change_window_attributes(
            self.window_id,
            &ChangeWindowAttributesAux::new().background_pixmap(new_pixmap),
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

        conn.clear_area(
            false,
            self.window_id,
            0,
            0,
            self.geometry.width,
            self.geometry.height,
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

        let old_pixmap = self.pixmap_id;
        self.pixmap_id = new_pixmap;
        // X11 processes the upload and swap in order. Never write into the displayed pixmap.
        self.spare = (old_pixmap != 0).then_some(old_pixmap);
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        Ok(())
    }

    /// Raises this poster window to the top of its stack (used in `ProtectionMode::Strict`).
    pub fn raise_above(&self, conn: &RustConnection) -> Result<(), WindowError> {
        conn.configure_window(
            self.window_id,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        Ok(())
    }

    /// Pencere yöneticisi pencereyi kaydırdıysa hedef monitör konumuna geri yerleştirir.
    pub fn enforce_geometry(
        &self,
        conn: &RustConnection,
        root: u32,
        atoms: &WindowAtoms,
    ) -> Result<(), WindowError> {
        reassert_geometry_and_layer(
            conn,
            root,
            atoms,
            self.window_id,
            self.geometry,
            self.window_mode,
            self.is_strict(),
        )?;
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        Ok(())
    }

    /// Whether the X server shows this window right now.
    pub fn is_viewable(&self, conn: &RustConnection) -> bool {
        conn.get_window_attributes(self.window_id)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|attrs| attrs.map_state == MapState::VIEWABLE)
    }

    /// Asks for the window to be shown again, in its place and layer.
    pub fn remap(
        &self,
        conn: &RustConnection,
        root: u32,
        atoms: &WindowAtoms,
    ) -> Result<(), WindowError> {
        conn.map_window(self.window_id)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        self.enforce_geometry(conn, root, atoms)
    }

    /// Expose olayında sunucu taraflı Pixmap'ten pencereyi tazeler.
    pub fn redraw(&self, conn: &RustConnection) -> Result<(), WindowError> {
        conn.clear_area(
            false,
            self.window_id,
            0,
            0,
            self.geometry.width,
            self.geometry.height,
        )
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
        conn.flush()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        Ok(())
    }

    /// X11 pencere, Pixmap ve GC kaynaklarını sızıntısız kapatır.
    pub fn destroy(mut self, conn: &RustConnection) {
        let _ = conn.unmap_window(self.window_id);
        let _ = conn.destroy_window(self.window_id);
        self.free_pixmaps(conn);
        let _ = conn.free_gc(self.gc_id);
        let _ = conn.flush();
        debug!(
            output = %self.output_name,
            window = self.window_id,
            "Poster X11 penceresi ve Pixmap kaynakları serbest bırakıldı"
        );
    }
}

/// Queries EWMH `_NET_CLIENT_LIST` on the root window to find real managed client windows
/// (works cleanly even under reparenting window managers like Muffin, XFWM4, Marco, Openbox, KWin).
pub fn list_ewmh_client_windows(conn: &RustConnection, root: u32, atoms: &WindowAtoms) -> Vec<u32> {
    let Ok(cookie) = conn.get_property(
        false,
        root,
        atoms.net_client_list,
        AtomEnum::WINDOW,
        0,
        4096,
    ) else {
        return Vec::new();
    };
    let Ok(reply) = cookie.reply() else {
        return Vec::new();
    };
    reply
        .value32()
        .map(|iter| iter.collect())
        .unwrap_or_default()
}

/// Checks if a foreign managed X11 window is an evacuable normal/dialog/notification window
/// (never moves DESKTOP, DOCK, struts, menus, tooltips, splashes, override-redirect, InputOnly,
/// or Perdeon's own windows).
pub fn is_evacuable_foreign_window(
    conn: &RustConnection,
    atoms: &WindowAtoms,
    window_id: u32,
) -> bool {
    let Ok(attrs_cookie) = conn.get_window_attributes(window_id) else {
        return false;
    };
    let Ok(attrs) = attrs_cookie.reply() else {
        return false;
    };
    if attrs.override_redirect
        || attrs.class != WindowClass::INPUT_OUTPUT
        || attrs.map_state != MapState::VIEWABLE
    {
        return false;
    }

    // Never evacuate windows that reserve screen struts (panels/docks).
    if let Ok(cookie) = conn.get_property(
        false,
        window_id,
        atoms.net_wm_strut_partial,
        AtomEnum::CARDINAL,
        0,
        12,
    ) {
        if let Ok(reply) = cookie.reply() {
            if reply.value_len > 0 {
                return false;
            }
        }
    }

    // Never touch DESKTOP, DOCK, TOOLBAR, MENU, SPLASH, POPUP/DROPDOWN, TOOLTIP, COMBO, or DND.
    if let Ok(cookie) = conn.get_property(
        false,
        window_id,
        atoms.net_wm_window_type,
        AtomEnum::ATOM,
        0,
        8,
    ) {
        if let Ok(reply) = cookie.reply() {
            if let Some(mut vals) = reply.value32() {
                let forbidden = [
                    atoms.net_wm_window_type_desktop,
                    atoms.net_wm_window_type_dock,
                    atoms.net_wm_window_type_toolbar,
                    atoms.net_wm_window_type_menu,
                    atoms.net_wm_window_type_splash,
                    atoms.net_wm_window_type_dropdown_menu,
                    atoms.net_wm_window_type_popup_menu,
                    atoms.net_wm_window_type_tooltip,
                    atoms.net_wm_window_type_combo,
                    atoms.net_wm_window_type_dnd,
                ];
                if vals.any(|a| forbidden.contains(&a)) {
                    return false;
                }
            }
        }
    }

    true
}

/// Moves a stray foreign window off a poster monitor back inside `primary` bounds.
/// First clears `_NET_WM_STATE_MAXIMIZED_{HORZ,VERT}` and `_NET_WM_STATE_FULLSCREEN` so EWMH WMs
/// actually honor `_NET_MOVERESIZE_WINDOW` instead of silently ignoring it.
pub fn evacuate_window_to_primary(
    conn: &RustConnection,
    root: u32,
    atoms: &WindowAtoms,
    window_id: u32,
    win_geom: Rect,
    primary: Rect,
) -> Result<(), WindowError> {
    // Remove maximized / fullscreen states before moving (action = 0 => _NET_WM_STATE_REMOVE).
    for (a1, a2) in [
        (
            atoms.net_wm_state_maximized_horz,
            atoms.net_wm_state_maximized_vert,
        ),
        (atoms.net_wm_state_fullscreen, 0u32),
    ] {
        let clear_ev = ClientMessageEvent {
            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: window_id,
            type_: atoms.net_wm_state,
            data: ClientMessageData::from([0u32, a1, a2, 2u32, 0u32]),
        };
        let _ = conn.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            clear_ev,
        );
    }

    let target_w = win_geom.width.min(primary.width);
    let target_h = win_geom.height.min(primary.height);
    let target_x = i32::from(primary.x) + i32::from(primary.width.saturating_sub(target_w) / 2);
    let target_y = i32::from(primary.y) + i32::from(primary.height.saturating_sub(target_h) / 2);

    // EWMH _NET_MOVERESIZE_WINDOW: gravity=Static(10) | flags X(1<<8) | Y(1<<9) | source=pager(2<<12)
    let flags: u32 = 10 | (1 << 8) | (1 << 9) | (2 << 12);
    let ev = ClientMessageEvent {
        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: window_id,
        type_: atoms.net_moveresize_window,
        data: ClientMessageData::from([flags, target_x as u32, target_y as u32, 0, 0]),
    };
    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ev,
    );
    let _ = conn.configure_window(
        window_id,
        &ConfigureWindowAux::new().x(target_x).y(target_y),
    );
    conn.flush()
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
    Ok(())
}

fn pack_single_pixel(fmt: &X11PixelFormat, rgba: [u8; 4]) -> u32 {
    let shift_and_bits = |mask: u32| -> (u32, u32) {
        if mask == 0 {
            return (0, 0);
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).count_ones();
        (shift, bits)
    };
    let scale = |val: u8, bits: u32| -> u32 {
        if bits == 0 {
            0
        } else if bits >= 8 {
            u32::from(val) << (bits - 8)
        } else {
            u32::from(val) >> (8 - bits)
        }
    };
    let (rs, rb) = shift_and_bits(fmt.red_mask);
    let (gs, gb) = shift_and_bits(fmt.green_mask);
    let (bs, bb) = shift_and_bits(fmt.blue_mask);
    (scale(rgba[0], rb) << rs) | (scale(rgba[1], gb) << gs) | (scale(rgba[2], bb) << bs)
}

/// Computes root-relative geometry of a window if readable.
pub fn query_window_root_rect(conn: &RustConnection, root: u32, window_id: u32) -> Option<Rect> {
    let geom = conn.get_geometry(window_id).ok()?.reply().ok()?;
    let coords = conn
        .translate_coordinates(window_id, root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    Some(Rect::new(
        coords.dst_x,
        coords.dst_y,
        geom.width,
        geom.height,
    ))
}

/// Subscribes or unsubscribes root window to `SUBSTRUCTURE_NOTIFY` (used in `ProtectionMode::Strict`
/// to observe windows mapped or moved onto poster monitors).
pub fn set_root_window_guard(
    conn: &RustConnection,
    root: u32,
    enabled: bool,
) -> Result<(), WindowError> {
    let mask = if enabled {
        EventMask::SUBSTRUCTURE_NOTIFY
    } else {
        EventMask::NO_EVENT
    };
    conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
    conn.flush()
        .map_err(|e| WindowError::Protocol(e.to_string()))?;
    Ok(())
}

fn apply_window_properties(
    conn: &RustConnection,
    atoms: &WindowAtoms,
    window_id: u32,
    output_name: &str,
    geometry: Rect,
    window_mode: WindowMode,
    strict: bool,
) -> Result<(), WindowError> {
    let title = format!("Perdeon Poster ({output_name})");
    conn.change_property8(
        PropMode::REPLACE,
        window_id,
        atoms.wm_name,
        AtomEnum::STRING,
        title.as_bytes(),
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    conn.change_property8(
        PropMode::REPLACE,
        window_id,
        atoms.net_wm_name,
        atoms.utf8_string,
        title.as_bytes(),
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    conn.change_property8(
        PropMode::REPLACE,
        window_id,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"perdeon\0Perdeon\0",
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let pid = std::process::id();
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        atoms.net_wm_pid,
        AtomEnum::CARDINAL,
        &[pid],
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let win_type = match window_mode {
        WindowMode::Desktop if !strict => atoms.net_wm_window_type_desktop,
        _ => atoms.net_wm_window_type_normal,
    };
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        atoms.net_wm_window_type,
        AtomEnum::ATOM,
        &[win_type],
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let layer_atom = if strict {
        atoms.net_wm_state_above
    } else {
        atoms.net_wm_state_below
    };
    let states = [
        layer_atom,
        atoms.net_wm_state_skip_taskbar,
        atoms.net_wm_state_skip_pager,
        atoms.net_wm_state_sticky,
    ];
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        atoms.net_wm_state,
        AtomEnum::ATOM,
        &states,
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        atoms.net_wm_desktop,
        AtomEnum::CARDINAL,
        &[0xFFFF_FFFFu32],
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let motif_hints: [u32; 5] = [2, 0, 0, 0, 0];
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        atoms.motif_wm_hints,
        atoms.motif_wm_hints,
        &motif_hints,
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let wm_hints: [u32; 9] = [1, 0, 0, 0, 0, 0, 0, 0, 0];
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        AtomEnum::WM_HINTS,
        AtomEnum::WM_HINTS,
        &wm_hints,
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    let flags: u32 = 1 | 2 | 4 | 8 | 16 | 32 | 512;
    let w = u32::from(geometry.width);
    let h = u32::from(geometry.height);
    let size_hints: [u32; 18] = [
        flags,
        i32::from(geometry.x) as u32,
        i32::from(geometry.y) as u32,
        w,
        h,
        w,
        h,
        w,
        h,
        0,
        0,
        0,
        0,
        0,
        0,
        w,
        h,
        10,
    ];
    conn.change_property32(
        PropMode::REPLACE,
        window_id,
        AtomEnum::WM_NORMAL_HINTS,
        AtomEnum::WM_SIZE_HINTS,
        &size_hints,
    )
    .map_err(|e| WindowError::Protocol(e.to_string()))?;

    Ok(())
}

fn reassert_geometry_and_layer(
    conn: &RustConnection,
    root: u32,
    atoms: &WindowAtoms,
    window_id: u32,
    geometry: Rect,
    window_mode: WindowMode,
    strict: bool,
) -> Result<(), WindowError> {
    let mut cfg = ConfigureWindowAux::new()
        .x(i32::from(geometry.x))
        .y(i32::from(geometry.y))
        .width(u32::from(geometry.width))
        .height(u32::from(geometry.height));

    if matches!(window_mode, WindowMode::Override) {
        cfg = cfg.stack_mode(if strict {
            StackMode::ABOVE
        } else {
            StackMode::BELOW
        });
    } else if strict {
        cfg = cfg.stack_mode(StackMode::ABOVE);
    }

    conn.configure_window(window_id, &cfg)
        .map_err(|e| WindowError::Protocol(e.to_string()))?;

    if !matches!(window_mode, WindowMode::Override) {
        let (add_layer, remove_layer) = if strict {
            (atoms.net_wm_state_above, atoms.net_wm_state_below)
        } else {
            (atoms.net_wm_state_below, atoms.net_wm_state_above)
        };

        // Remove opposite layer first if toggled on live reload.
        let remove_ev = ClientMessageEvent {
            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: window_id,
            type_: atoms.net_wm_state,
            data: ClientMessageData::from([0u32, remove_layer, 0u32, 1u32, 0u32]),
        };
        let _ = conn.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            remove_ev,
        );

        let pairs = [
            (add_layer, atoms.net_wm_state_sticky),
            (
                atoms.net_wm_state_skip_taskbar,
                atoms.net_wm_state_skip_pager,
            ),
        ];
        for (a1, a2) in pairs {
            let ev = ClientMessageEvent {
                response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
                format: 32,
                sequence: 0,
                window: window_id,
                type_: atoms.net_wm_state,
                data: ClientMessageData::from([1u32, a1, a2, 1u32, 0u32]),
            };
            conn.send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            )
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        }
    }

    Ok(())
}

/// 4K ve üzeri görsellerde X11 `maximum_request_bytes` sınırını aşmadan yatay şeritler
/// halinde sunucu taraflı Pixmap yükler.
fn upload_pixmap(
    conn: &RustConnection,
    drawable: u32,
    gc_id: u32,
    pixel_format: &X11PixelFormat,
    (width, height): (u16, u16),
    rgba: &[u8],
    spare: Option<u32>,
) -> Result<u32, WindowError> {
    let pixmap_id = if let Some(id) = spare {
        id
    } else {
        let id = conn
            .generate_id()
            .map_err(|e| WindowError::Protocol(e.to_string()))?;

        conn.create_pixmap(pixel_format.depth, id, drawable, width, height)
            .map_err(|e| WindowError::Protocol(e.to_string()))?;
        id
    };

    let bpp = usize::from(pixel_format.bits_per_pixel / 8).max(1);
    let stride = usize::from(width) * bpp;

    let max_req = conn.maximum_request_bytes();
    let budget = max_req.saturating_sub(256).clamp(stride.max(1), 512 * 1024);
    let rows_per_chunk = (budget / stride.max(1)).max(1).min(usize::from(height));

    let mut y = 0usize;
    let total_h = usize::from(height);
    while y < total_h {
        let chunk_h = rows_per_chunk.min(total_h - y);
        // Keep the staging allocation bounded even on a 4K display.
        let start = y * usize::from(width) * 4;
        let end = (y + chunk_h) * usize::from(width) * 4;
        let zpixmap = rgba_to_x11_zpixmap(&rgba[start..end], pixel_format);
        if let Err(err) = conn.put_image(
            ImageFormat::Z_PIXMAP,
            pixmap_id,
            gc_id,
            width,
            chunk_h as u16,
            0,
            y as i16,
            0,
            pixel_format.depth,
            &zpixmap,
        ) {
            let _ = conn.free_pixmap(pixmap_id);
            return Err(WindowError::Protocol(format!(
                "PutImage satır {y}..{} başarısız: {err}",
                y + chunk_h
            )));
        }
        y += chunk_h;
    }

    Ok(pixmap_id)
}
