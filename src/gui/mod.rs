mod advanced;
pub mod app;
pub mod apps;
mod automatic_page;
pub mod capabilities_tab;
mod home;
pub mod i18n;
pub mod ipc_bridge;
mod only_window;
mod permissions;
mod poster_page;
pub mod profiles_tab;
pub mod screens;
pub mod service_tab;
mod settings_page;
mod setup;
mod stage;
pub mod theme;
mod updates;
pub mod widgets;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use eframe::egui;

use crate::config::Config;

const APP_ICON_PNG: &[u8] = include_bytes!("../../contrib/ekran-modu-simgesi.png");

/// Calls `report` with the file name of a library the window toolkit cannot load.
///
/// The toolkit loads its keyboard libraries with `expect`, and release builds abort on a panic, so the
/// panic hook is the last place where a missing package can become a readable error.
#[cfg(target_os = "linux")]
pub fn on_missing_library(report: impl Fn(&str) + Send + Sync + 'static) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.to_string();
        if let Some(library) = missing_library(&message) {
            report(library);
        }
        previous(info);
    }));
}

/// Finds the name in `Library libfoo.so could not be loaded.`
#[cfg(target_os = "linux")]
fn missing_library(panic_message: &str) -> Option<&str> {
    let (_, rest) = panic_message.split_once("Library ")?;
    let (library, _) = rest.split_once(" could not be loaded")?;
    Some(library)
}

/// Opens the window. `start_service` makes sure that Perdeon runs in the background as well.
pub fn launch_settings(config_path: PathBuf, start_service: bool) -> Result<()> {
    let Some(only_window) = only_window::OnlyWindow::claim(&config_path) else {
        return Ok(());
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Perdeon")
        // The name of the desktop file: Linux desktops take the icon from there.
        .with_app_id("perdeon")
        .with_inner_size([980.0, 780.0])
        .with_min_inner_size([480.0, 480.0]);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut options = eframe::NativeOptions {
        viewport,
        // Counted from the corner of the main screen, which only Windows and macOS put at 0,0.
        centered: cfg!(any(target_os = "windows", target_os = "macos")),
        ..Default::default()
    };
    // A window with a few buttons is no reason to wake the second graphics card of a laptop.
    #[cfg(target_os = "windows")]
    if let eframe::egui_wgpu::WgpuSetup::CreateNew {
        power_preference, ..
    } = &mut options.wgpu_options.wgpu_setup
    {
        *power_preference = wgpu::PowerPreference::LowPower;
    }

    eframe::run_native(
        "Perdeon",
        options,
        Box::new(move |cc| {
            install_system_fonts(&cc.egui_ctx);
            only_window.watch(&cc.egui_ctx);
            Ok(Box::new(app::SettingsApp::new(
                cc,
                config_path,
                start_service,
                only_window,
            )))
        }),
    )
    .map_err(|err| anyhow!("The settings window could not start: {err}"))
}

/// Tells somebody who clicked the app icon why no window appears. There is no terminal to read.
pub fn say_window_failed(config_path: &Path, detail: &str) {
    let language = Config::load(config_path)
        .map(|config| config.ui.language)
        .unwrap_or_default();
    let lang = i18n::Lang::resolve(language);
    let text = lang.t(
        "Perdeon penceresi açılamadı.\n\nBilgisayarı yeniden başlatıp tekrar deneyin. Sorun sürerse \
         ekran kartı sürücüsünü güncelleyin.",
        "The Perdeon window could not open.\n\nRestart the computer and try again. If that does not \
         help, update the driver of the graphics card.",
    );
    // Linux shows the message through a program that is started from the runtime.
    #[cfg(target_os = "linux")]
    let _runtime = ipc_bridge::shared_runtime().map(|runtime| runtime.enter());
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Perdeon")
        .set_description(format!(
            "{text}\n\n{}: {detail}",
            lang.t("Ayrıntı", "Detail")
        ))
        .show();
}

#[cfg(target_os = "macos")]
fn runs_from_app_bundle() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        exe.parent()
            .is_some_and(|dir| dir.ends_with("Contents/MacOS"))
    })
}

fn load_window_icon() -> Option<egui::IconData> {
    // An app bundle has the icon in every size. One that is set here would replace it in the Dock and
    // the app switcher; the empty one tells the toolkit to leave it alone.
    #[cfg(target_os = "macos")]
    if runs_from_app_bundle() {
        return Some(egui::IconData::default());
    }
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

/// A font file and the place of the face in it, for collections.
type Face = (&'static str, u32);

/// Loads the font of the system, and its semibold face for headings. Both draw `ğ ü ş ı İ ö ç`.
fn install_system_fonts(ctx: &egui::Context) {
    // The faces of a pair belong to one family. Where only a file with variable weights exists,
    // headings are as light as the text: egui draws the regular weight of such a file.
    #[cfg(target_os = "linux")]
    const FAMILIES: &[(Face, Option<Face>)] = &[
        (
            ("/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf", 0),
            Some(("/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", 0),
            Some(("/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/google-noto/NotoSans-Regular.ttf", 0),
            Some(("/usr/share/fonts/google-noto/NotoSans-Bold.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/noto/NotoSans-Regular.ttf", 0),
            Some(("/usr/share/fonts/noto/NotoSans-Bold.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf", 0),
            None,
        ),
        (
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
            Some(("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", 0),
            Some(("/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf", 0)),
        ),
        (
            ("/usr/share/fonts/TTF/DejaVuSans.ttf", 0),
            Some(("/usr/share/fonts/TTF/DejaVuSans-Bold.ttf", 0)),
        ),
        (
            (
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                0,
            ),
            Some((
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                0,
            )),
        ),
        (
            (
                "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
                0,
            ),
            Some((
                "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
                0,
            )),
        ),
    ];
    #[cfg(target_os = "windows")]
    const FAMILIES: &[(Face, Option<Face>)] = &[
        (
            (r"C:\Windows\Fonts\segoeui.ttf", 0),
            Some((r"C:\Windows\Fonts\seguisb.ttf", 0)),
        ),
        (
            (r"C:\Windows\Fonts\arial.ttf", 0),
            Some((r"C:\Windows\Fonts\arialbd.ttf", 0)),
        ),
    ];
    // San Francisco is one file with variable weights. Helvetica Neue has both faces.
    #[cfg(target_os = "macos")]
    const FAMILIES: &[(Face, Option<Face>)] = &[
        (
            ("/System/Library/Fonts/HelveticaNeue.ttc", 0),
            Some(("/System/Library/Fonts/HelveticaNeue.ttc", 10)),
        ),
        (
            ("/System/Library/Fonts/Supplemental/Arial.ttf", 0),
            Some(("/System/Library/Fonts/Supplemental/Arial Bold.ttf", 0)),
        ),
    ];
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    const FAMILIES: &[(Face, Option<Face>)] = &[];

    let load = |(path, index): Face| {
        let mut data = egui::FontData::from_owned(std::fs::read(path).ok()?);
        data.index = index;
        Some(Arc::new(data))
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut text = fonts
        .families
        .remove(&egui::FontFamily::Proportional)
        .unwrap_or_default();
    let mut heading = text.clone();
    let found = FAMILIES
        .iter()
        .find_map(|(regular, semibold)| Some((load(*regular)?, semibold.and_then(load))));
    if let Some((regular, semibold)) = found {
        fonts.font_data.insert("system".to_owned(), regular);
        text.insert(0, "system".to_owned());
        heading.insert(0, "system".to_owned());
        if let Some(semibold) = semibold {
            fonts
                .font_data
                .insert("system semibold".to_owned(), semibold);
            heading.insert(0, "system semibold".to_owned());
        }
    }
    fonts.families.insert(egui::FontFamily::Proportional, text);
    fonts.families.insert(widgets::heading_font(), heading);
    ctx.set_fonts(fonts);
}
