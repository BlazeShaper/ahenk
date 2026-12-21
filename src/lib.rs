//! Ahenk — Rust ile yazılmış Android müzik çalar.

mod analysis;
mod core;
mod dil;
mod engine;
mod library;
mod platform;
mod service;
#[allow(deprecated)]
mod ui;

pub static ANDROID_APP: std::sync::Mutex<Option<winit::platform::android::activity::AndroidApp>> = std::sync::Mutex::new(None);

pub(crate) fn init_log() {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("Ahenk").with_filter(android_logger::FilterBuilder::new().parse("info,symphonia=warn,symphonia_core=error,symphonia_format_isomp4=warn,symphonia_bundle_mp3=warn").build()));
    std::panic::set_hook(Box::new(|info| {
        log::error!("PANİK: {info}");
    }));
}

#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    init_log();
    let data_dir = app.internal_data_path().unwrap_or_else(|| "/data/data/com.ugur.ahenk/files".into());
    log::info!("Ahenk başlıyor, veri klasörü: {}", data_dir.display());
    service::init();
    let core = core::core(data_dir);
    *ANDROID_APP.lock().unwrap() = Some(app.clone());
    let options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    let c2 = core.clone();
    if let Err(e) = eframe::run_native("Ahenk", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, c2))))) {
        log::error!("eframe hata: {e}");
    }
    core.save_state();
    log::info!("Ahenk arayüzü kapandı (ses sürebilir)");
}
