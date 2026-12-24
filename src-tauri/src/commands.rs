//! What the windows may ask for. `capabilities/` decides which window may ask for what.

use std::time::Duration;

use dex_core::event::ActionRecord;
use dex_core::geometry::Rect;
use dex_core::settings::{KeySlot, ModelChoice, Settings};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use tauri::async_runtime::spawn_blocking;
use tauri::{AppHandle, Manager as _, State};

use crate::{Dex, windows};

/// Longest typed request. Far more than anyone types, far less than what breaks a model.
const MAX_REQUEST_CHARS: usize = 8_000;

/// Time for the composer to disappear before Dex looks at the screen.
const COMPOSER_GONE: Duration = Duration::from_millis(450);

/// An error as the UI shows it.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub(crate) struct CommandError(String);

impl<E: std::error::Error> From<E> for CommandError {
    fn from(error: E) -> Self {
        Self(error.to_string())
    }
}

type Result<T> = std::result::Result<T, CommandError>;

/// What the overlay needs to draw its first frame.
#[derive(Debug, Serialize)]
pub(crate) struct OverlayStart {
    active: bool,
    /// Height of the camera housing in points.
    inset: f64,
    actions: Vec<ActionRecord>,
}

#[tauri::command]
pub(crate) async fn overlay_ready(app: AppHandle, dex: State<'_, Dex>) -> Result<OverlayStart> {
    Ok(OverlayStart {
        active: dex.engine.is_active(),
        inset: windows::safe_area_top(&app),
        actions: dex.engine.bus().recent_actions(),
    })
}

#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes state by value")]
pub(crate) fn notch_bounds(dex: State<'_, Dex>, area: Option<Rect>) {
    dex.engine.set_notch(area);
}

#[tauri::command]
pub(crate) async fn send_text(app: AppHandle, dex: State<'_, Dex>, text: String) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    if text.chars().count() > MAX_REQUEST_CHARS {
        return Err(CommandError(format!("Keep it under {MAX_REQUEST_CHARS} characters")));
    }
    windows::hide_composer(&app)?;
    if !dex.engine.is_active() {
        crate::start(&app).await;
    }
    tokio::time::sleep(COMPOSER_GONE).await;
    // If starting failed, the overlay already says why.
    dex.engine.ask(text.to_owned()).await;
    Ok(())
}

#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes the handle by value")]
pub(crate) fn close_composer(app: AppHandle) -> Result<()> {
    Ok(windows::hide_composer(&app)?)
}

/// Everything the settings window shows.
#[derive(Debug, Serialize)]
pub(crate) struct SettingsView {
    settings: Settings,
    /// Slots that hold a key. The keys themselves never leave the Rust side.
    keys: Vec<KeySlot>,
    screen_allowed: bool,
    control_allowed: bool,
    active: bool,
}

#[tauri::command]
pub(crate) async fn load_settings(dex: State<'_, Dex>) -> Result<SettingsView> {
    let store = dex.store.clone();
    let (settings, keys) =
        spawn_blocking(move || (store.settings(), store.keys().into_keys().collect())).await?;
    Ok(SettingsView {
        settings,
        keys,
        screen_allowed: dex_runtime::permissions::can_see_screen(),
        control_allowed: dex_runtime::permissions::can_control(),
        active: dex.engine.is_active(),
    })
}

#[tauri::command]
pub(crate) async fn save_settings(
    app: AppHandle,
    dex: State<'_, Dex>,
    settings: Settings,
) -> Result<()> {
    settings.validate()?;
    dex.store.save(&settings)?;
    if dex.engine.is_active() {
        crate::start(&app).await;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_key(
    dex: State<'_, Dex>,
    slot: KeySlot,
    key: Option<SecretInput>,
) -> Result<()> {
    let store = dex.store.clone();
    spawn_blocking(move || store.set_key(slot, key.map(|key| key.0).as_ref())).await??;
    Ok(())
}

/// A key on its way from the text field to the keychain. Kept out of logs by its type.
#[derive(Debug)]
pub(crate) struct SecretInput(SecretString);

impl<'de> Deserialize<'de> for SecretInput {
    fn deserialize<D: serde::Deserializer<'de>>(source: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(source)?;
        let key = text.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err(serde::de::Error::custom("that does not look like a key"));
        }
        Ok(Self(key.into()))
    }
}

#[tauri::command]
pub(crate) async fn list_models(dex: State<'_, Dex>, choice: ModelChoice) -> Result<Vec<String>> {
    // The address decides where the key is sent, so it gets the same check as when saving.
    // The name does not matter yet.
    let probe = ModelChoice { model: "any".into(), ..choice.clone() };
    Settings { model: Some(probe), ..Settings::default() }.validate()?;
    let store = dex.store.clone();
    let slot = KeySlot::from(choice.provider);
    let key = spawn_blocking(move || store.key(slot)).await?;
    let mut models = dex_agent::model::Model::new(&choice, key.as_ref())?.list().await?;
    models.sort_unstable();
    Ok(models)
}

/// A macOS privacy permission.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Permission {
    Screen,
    Control,
}

#[tauri::command]
pub(crate) async fn open_permission(permission: Permission) -> Result<()> {
    // The system only shows its own prompt once, so also open the right page.
    let page = match permission {
        Permission::Screen => {
            dex_runtime::permissions::request_screen();
            "Privacy_ScreenCapture"
        }
        Permission::Control => {
            dex_runtime::permissions::request_control();
            "Privacy_Accessibility"
        }
    };
    if cfg!(target_os = "macos") {
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{page}");
        tokio::process::Command::new("/usr/bin/open").arg(url).status().await?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_session(app: AppHandle, active: bool) -> Result<()> {
    if active {
        crate::start(&app).await;
    } else {
        app.state::<Dex>().engine.stop();
    }
    Ok(())
}
