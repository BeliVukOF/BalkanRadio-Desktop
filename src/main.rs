#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod draw;
mod keys;
mod l10n;
mod live;
mod now_playing;
mod prefs;
#[cfg(debug_assertions)]
mod shot;
mod stations;
mod theme;
mod update;
mod view;

use app::App;
use eframe::egui::ViewportBuilder;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONERROR, SW_RESTORE,
};

/// Two running copies would play over each other and overwrite each other's settings.
/// Returns true after bringing the window of the running copy to the front.
fn already_running() -> bool {
    // The handle stays open until the process ends, which releases the mutex.
    let mutex = unsafe { CreateMutexW(None, false, w!("BeliVukOF.BalkanRadio")) };
    if mutex.is_err() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return false;
    }
    unsafe {
        // No window yet when both start at the same moment: the first one will show its own.
        // The class is winit's; the title alone would also match an Explorer window of the folder.
        if let Ok(window) = FindWindowW(w!("Window Class"), w!("Balkan Radio")) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
    true
}

fn main() {
    // Same id as the Start menu shortcut, so the media overlay shows the app's name.
    // A failure only loses that name.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(w!("BeliVukOF.BalkanRadio")) };
    // Tests run several copies, each with its own data folder.
    if std::env::var_os("BALKAN_RADIO_DATA").is_none() && already_running() {
        return;
    }
    let result = run();
    if let Err(error) = &result {
        // Most likely no OpenGL driver; without a console nobody would see the reason.
        let l10n = l10n::L10n::new(&prefs::Prefs::load().language);
        let text = HSTRING::from(format!("{}\n\n{error}", l10n.t("msgStartFailed")));
        unsafe { MessageBoxW(None, &text, w!("Balkan Radio"), MB_ICONERROR) };
    }
    // A normal exit runs the cleanup code of every DLL, which can hang while Windows blocks the
    // audio worker. Everything worth keeping was saved in on_exit.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), result.is_err().into()) };
}

fn run() -> eframe::Result {
    let (width, height, maximized) = app::window_size();
    let mut viewport = ViewportBuilder::default()
        .with_title("Balkan Radio")
        .with_inner_size([width, height])
        .with_min_inner_size(app::MIN_SIZE)
        .with_maximized(maximized);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    #[cfg(debug_assertions)]
    if shot::requested() || std::env::var_os("BALKAN_RADIO_OFFSCREEN").is_some() {
        viewport = viewport.with_active(false).with_position([-6000.0, 0.0]);
    }
    let centered = viewport.position.is_none();
    let options = eframe::NativeOptions { viewport, centered, ..Default::default() };
    eframe::run_native(
        "Balkan Radio",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_fonts(theme::fonts());
            // Zooming would push the layout below its minimum size; Windows scaling still applies.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            #[cfg(debug_assertions)]
            if shot::requested() {
                return Ok(Box::new(shot::app(&cc.egui_ctx)));
            }
            let wake = cc.egui_ctx.clone();
            let player = audio::Player::new(move || wake.request_repaint()).ok();
            let mut app = App::new(&cc.egui_ctx, player);
            app.refresh(false);
            app.check_update(false);
            Ok(Box::new(app))
        }),
    )
}
