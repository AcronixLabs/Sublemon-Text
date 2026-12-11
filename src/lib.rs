#![deny(unsafe_code)]

mod app;
mod app_state;
mod document;
mod editor_metrics;
mod lsp;
mod lsp_server;
mod omarchy_theme;
mod search;
mod syntax;
mod terminal;

#[cfg(target_os = "android")]
// Android's NativeActivity loader requires this exported entry-point symbol.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub fn android_main(android_app: winit::platform::android::activity::AndroidApp) {
    use eframe::egui;
    use std::fs;

    let app = android_app
        .internal_data_path()
        .map(|path| {
            let _ = fs::create_dir_all(&path);
            app::SublemonApp::android_new_document(path)
        })
        .unwrap_or_default();

    let image = image::load_from_memory(include_bytes!("../icon.png"))
        .expect("the bundled Sublemon icon must be a valid PNG")
        .into_rgba8();
    let (width, height) = image.dimensions();
    let icon = egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title("Sublemon")
        .with_icon(icon);
    let options = eframe::NativeOptions {
        android_app: Some(android_app),
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    if let Err(error) = eframe::run_native(
        "Sublemon",
        options,
        Box::new(|_creation_context| Ok(Box::new(app))),
    ) {
        eprintln!("Sublemon Android app failed: {error}");
    }
}
