//! Generates one permission per command, so each window can be given only what it needs.

fn main() {
    let commands = tauri_build::AppManifest::new().commands(&[
        "overlay_ready",
        "composer_ready",
        "find_apps",
        "load_rates",
        "answered",
        "fit_answer",
        "set_glass",
        "notch_bounds",
        "send_text",
        "close_composer",
        "load_settings",
        "save_settings",
        "has_key",
        "set_key",
        "list_models",
        "list_languages",
        "fetch_language",
        "open_permission",
        "set_session",
        "load_history",
        "clear_history",
        "load_account",
        "sign_in_ways",
        "sign_in",
        "cancel_sign_in",
        "sign_out",
    ]);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Some of what Dex hears with came with macOS 14.2. Dex checks for that before it uses it, but
        // without this an older system would not even start it.
        println!("cargo::rustc-link-arg-bins=-Wl,-weak_framework,CoreAudio");
    }
    let attributes = tauri_build::Attributes::new().app_manifest(commands);
    if let Err(error) = tauri_build::try_build(attributes) {
        // A build script can only fail by exiting, and cargo shows what it printed.
        println!("cargo::error={error:#}");
    }
}
