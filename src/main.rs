#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod auth;
mod bus;
mod config;
mod eq;
mod gui;
mod instance;
mod limiter;
mod logfile;
mod media;
mod output;
mod player;
mod resample;
mod session_reads;
mod startup;
mod storage;
#[cfg(windows)]
mod thumbbar;
/// Pasek miniatury istnieje tylko w Windows.
#[cfg(not(windows))]
mod thumbbar {
    pub fn set_playing(_: bool) {}
}
mod update;

use eframe::egui;
use std::sync::Arc;

fn icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    logfile::init();
    update::cleanup();
    // po aktualizacji nowa wersja czeka, aÅ¼ stara siÄ™ zamknie
    instance::wait_for_previous();
    // drugie uruchomienie tylko pokazuje okno, ktÃ³re juÅ¼ dziaÅ‚a
    let Some(_instance) = instance::acquire() else {
        return Ok(());
    };
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    let handle = runtime.handle().clone();

    let viewport = egui::ViewportBuilder::default()
        .with_title("Tunely")
        .with_decorations(false)
        .with_transparent(true)
        .with_app_id("Tunely")
        .with_inner_size([1340.0, 780.0])
        .with_min_inner_size([940.0, 600.0])
        .with_icon(Arc::new(icon()));
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Tunely",
        options,
        Box::new(move |cc| {
            let (bus, events) = bus::Bus::new(cc.egui_ctx.clone());
            let app = Arc::new(app::App::new(bus)?);
            Ok(Box::new(gui::Gui::new(cc, app, events, handle)))
        }),
    )?;
    Ok(())
}
