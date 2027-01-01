//! What the windows may ask for. `capabilities/` decides which window may ask for what.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dex_account::{Profile, Way, Ways};
use dex_core::action::ActionId;
use dex_core::event::Event;
use dex_core::geometry::Rect;
use dex_core::settings::{
    Appearance, Connection, InvalidSettings, KeySlot, ModelChoice, Settings, Transcriber,
};
use dex_core::tongue::{TONGUES, Tongue};
use dex_runtime::permissions::Access;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use tauri::async_runtime::spawn_blocking;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, State, WebviewWindow};
use tracing::warn;

use crate::answer::{self, Area};
use crate::glass::{self, Pane};
use crate::history::Entry;
use crate::rates::Row;
use crate::suggest::Suggestion;
use crate::{Dex, handle, windows};

/// Longest typed request. Far more than anyone types, far less than what breaks a model.
const MAX_REQUEST_CHARS: usize = 8_000;

/// Longest answer that Dex says for the box.
const MAX_ANSWER_CHARS: usize = 300;

/// Entries of the history that settings shows.
const HISTORY_SHOWN: u32 = 200;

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

/// Words an error for the user, and logs only what caused it: what the server says can name them.
fn told(error: &anyhow::Error) -> CommandError {
    if let Some(cause) = error.source() {
        warn!(cause, "the account did not work");
    }
    CommandError(error.to_string())
}

/// What the overlay needs to draw its first frame.
#[derive(Debug, Serialize)]
pub(crate) struct OverlayStart {
    active: bool,
    /// Height of the camera housing in points.
    inset: f64,
    look: Look,
}

/// How a window should look.
#[derive(Debug, Serialize)]
pub(crate) struct Look {
    appearance: Appearance,
    /// Whether [`set_glass`] does anything on this system.
    can_blur: bool,
}

impl Look {
    fn of(dex: &Dex) -> Self {
        let appearance = dex.appearance.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Self { appearance, can_blur: glass::AVAILABLE }
    }
}

#[tauri::command]
pub(crate) async fn overlay_ready(app: AppHandle, dex: State<'_, Dex>) -> Result<OverlayStart> {
    Ok(OverlayStart {
        active: dex.engine.is_active(),
        inset: windows::safe_area_top(&app),
        look: Look::of(&dex),
    })
}

/// What the composer needs each time it opens.
#[derive(Debug, Serialize)]
pub(crate) struct ComposerStart {
    /// The notch is there, so the box grows out of it.
    active: bool,
    /// Height of the camera housing in points.
    inset: f64,
    look: Look,
}

#[tauri::command]
pub(crate) async fn composer_ready(app: AppHandle, dex: State<'_, Dex>) -> Result<ComposerStart> {
    Ok(ComposerStart {
        active: dex.engine.is_active(),
        inset: windows::safe_area_top(&app),
        look: Look::of(&dex),
    })
}

/// Finds the applications whose names somebody has begun to type. Opens nothing.
#[tauri::command]
pub(crate) async fn find_apps(dex: State<'_, Dex>, text: String) -> Result<Vec<Suggestion>> {
    let suggestions = Arc::clone(&dex.suggestions);
    let find = move || suggestions.lock().unwrap_or_else(PoisonError::into_inner).find(&text);
    Ok(spawn_blocking(find).await?)
}

/// Returns what money is worth, or nothing if Dex has never heard.
#[tauri::command]
pub(crate) async fn load_rates(dex: State<'_, Dex>) -> Result<Option<Arc<[Row]>>> {
    Ok(dex.rates.latest().await)
}

/// Answers a question of the agent with what Dex is to say, or with nothing. Whatever has an answer
/// shows in the box.
#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes the handle and the state by value")]
pub(crate) fn answered(
    app: AppHandle,
    dex: State<'_, Dex>,
    id: ActionId,
    say: Option<String>,
) -> Result<()> {
    let say = say.filter(|say| say.chars().count() <= MAX_ANSWER_CHARS);
    let shown = say.as_ref().map_or(Ok(()), |_| answer::show(&app));
    dex.engine.answer(id, say);
    Ok(shown?)
}

/// Tells where the box is in its window, while it shows an answer.
#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes the handle by value")]
pub(crate) fn fit_answer(app: AppHandle, area: Area) {
    answer::fit(&app, area);
}

/// Blurs what is behind a part of the calling window. Runs on the main thread, because it is
/// not `async`, and that is where `AppKit` has to be used.
#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes the window by value")]
pub(crate) fn set_glass(window: WebviewWindow, pane: Option<Pane>) -> Result<()> {
    Ok(glass::place(&window, pane)?)
}

/// Tells which part of the display the notch and its light cover, where the notch itself is while it
/// rests and can be clicked, and whether Dex has time to watch the pointer.
#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes state by value")]
pub(crate) fn notch_bounds(
    app: AppHandle,
    dex: State<'_, Dex>,
    area: Option<Rect>,
    rest: Option<Rect>,
    watches: bool,
) -> Result<()> {
    dex.engine.set_notch(area);
    handle::watch_pointer(&app, watches)?;
    Ok(handle::place(&app, rest)?)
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
    if dex.engine.ask(text.to_owned()).await {
        Ok(())
    } else {
        // The overlay says why. The composer keeps the text.
        Err(CommandError("Dex did not start, so your request was not sent".into()))
    }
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
    screen_allowed: bool,
    control_allowed: bool,
    /// `None` where the system has no such thing.
    sound_allowed: Option<bool>,
    active: bool,
}

#[tauri::command]
pub(crate) async fn load_settings(dex: State<'_, Dex>) -> Result<SettingsView> {
    let store = dex.store.clone();
    Ok(SettingsView {
        settings: spawn_blocking(move || store.settings()).await?,
        screen_allowed: dex_runtime::permissions::can_see_screen(),
        control_allowed: dex_runtime::permissions::can_control(),
        sound_allowed: match dex_runtime::permissions::sound() {
            Access::Unsupported => None,
            access => Some(access == Access::Allowed),
        },
        active: dex.engine.is_active(),
    })
}

/// Counts how often settings were saved. Saving can wait for a language, and must not undo what was saved
/// meanwhile.
#[derive(Debug, Default)]
pub(crate) struct Saves(Mutex<u64>);

impl Saves {
    fn begin(&self) -> u64 {
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *latest += 1;
        *latest
    }

    /// Does `write`, unless another one has begun after `turn`. None can begin meanwhile.
    fn finish<T>(&self, turn: u64, write: impl FnOnce() -> T) -> Option<T> {
        let latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (*latest == turn).then(write)
    }
}

/// Returns the language to fetch before `new` is saved. Anything else can be changed without one, also
/// offline: if it is missing, starting a session says so.
fn language_to_fetch(old: &Settings, new: &Settings) -> Option<&'static Tongue> {
    let is_here = new.connection == Connection::Local;
    let is_new = old.transcriber != new.transcriber || old.connection != new.connection;
    new.transcriber.as_ref().filter(|_| is_here && is_new).and_then(Transcriber::tongue)
}

/// Saves the settings. Does nothing if others are saved before these are ready.
#[tauri::command]
pub(crate) async fn save_settings(
    app: AppHandle,
    dex: State<'_, Dex>,
    settings: Settings,
) -> Result<()> {
    let turn = dex.saves.begin();
    settings.validate()?;
    if let Some(tongue) = language_to_fetch(&dex.store.settings(), &settings) {
        dex.packs.fetch(tongue, |_| ()).await?; // it may still be on its way
    }
    let write = || {
        let old = dex.store.settings();
        dex.store.save(&settings).map(|()| old)
    };
    let Some(old) = dex.saves.finish(turn, write).transpose()? else {
        return Ok(());
    };
    let history = dex.history.clone();
    let keep = settings.history;
    spawn_blocking(move || history.keep(keep)).await??;

    let appearance = settings.appearance.clone();
    *dex.appearance.lock().unwrap_or_else(PoisonError::into_inner) = appearance.clone();
    dex.engine.bus().publish(Event::Appearance(appearance));
    if dex.engine.is_wanted() && old.needs_restart(&settings) {
        crate::start(&app).await;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn load_history(dex: State<'_, Dex>) -> Result<Vec<Entry>> {
    let history = dex.history.clone();
    Ok(spawn_blocking(move || history.latest(HISTORY_SHOWN)).await??)
}

#[tauri::command]
pub(crate) async fn clear_history(dex: State<'_, Dex>) -> Result<()> {
    let history = dex.history.clone();
    Ok(spawn_blocking(move || history.clear()).await??)
}

/// Returns whether a key is stored. The key itself never leaves the Rust side.
#[tauri::command]
pub(crate) async fn has_key(dex: State<'_, Dex>, slot: KeySlot) -> Result<bool> {
    let store = dex.store.clone();
    Ok(spawn_blocking(move || store.key(&slot).is_some()).await?)
}

#[tauri::command]
pub(crate) async fn set_key(
    dex: State<'_, Dex>,
    slot: KeySlot,
    key: Option<SecretInput>,
) -> Result<()> {
    if let KeySlot::Server(origin) = &slot
        && KeySlot::for_url(origin)? != slot
    {
        return Err(CommandError(format!("{origin} is not the address of a server")));
    }
    let store = dex.store.clone();
    spawn_blocking(move || store.set_key(&slot, key.map(|key| key.0).as_ref())).await??;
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
    let slot = choice.key_slot()?;
    let store = dex.store.clone();
    let key = spawn_blocking(move || store.key(&slot)).await?;
    let mut models = dex_agent::model::Model::new(&choice, key.as_ref())?.list().await?;
    models.sort_unstable();
    Ok(models)
}

/// A language that Dex can hear by itself.
#[derive(Debug, Serialize)]
pub(crate) struct Language {
    code: &'static str,
    name: &'static str,
    own_name: &'static str,
    knows_name: bool,
    /// Bytes to fetch for it, or nothing if it is there.
    missing: Option<u64>,
}

#[tauri::command]
pub(crate) async fn list_languages(dex: State<'_, Dex>) -> Result<Vec<Language>> {
    let packs = Arc::clone(&dex.packs);
    let list = move || {
        let describe = |tongue: &'static Tongue| Language {
            code: tongue.code,
            name: tongue.name,
            own_name: tongue.own_name,
            knows_name: tongue.knows_name,
            missing: (!packs.has(tongue)).then_some(tongue.pack.bytes),
        };
        TONGUES.iter().map(describe).collect()
    };
    Ok(spawn_blocking(list).await?)
}

/// Fetches a language, and tells `progress` how much of it has arrived, in percent.
#[tauri::command]
pub(crate) async fn fetch_language(
    dex: State<'_, Dex>,
    code: String,
    progress: Channel<u8>,
) -> Result<()> {
    let tongue = Tongue::find(&code).ok_or(InvalidSettings::UnknownLanguage)?;
    // If nobody looks any more, it still arrives.
    let tell = |share| drop(progress.send(share));
    Ok(dex.packs.fetch(tongue, tell).await?)
}

/// What settings shows about the account. Never the sign-in itself.
#[derive(Debug, Serialize)]
pub(crate) struct AccountView {
    /// Whether this build has accounts at all.
    available: bool,
    profile: Option<Profile>,
}

#[tauri::command]
pub(crate) async fn load_account(dex: State<'_, Dex>) -> Result<AccountView> {
    let available = dex.account.is_available();
    let store = dex.store.clone();
    let session = spawn_blocking(move || available.then(|| store.account()).flatten()).await?;
    Ok(AccountView { available, profile: session.map(|session| session.profile().clone()) })
}

#[tauri::command]
pub(crate) async fn sign_in_ways(dex: State<'_, Dex>) -> Result<Ways> {
    Ok(dex.account.ways().await?)
}

/// Waits until the user is back from the browser. Returns nothing if they gave up.
#[tauri::command]
pub(crate) async fn sign_in(
    app: AppHandle,
    dex: State<'_, Dex>,
    way: Way,
) -> Result<Option<Profile>> {
    let Some(session) = dex.account.sign_in(&way).await.map_err(|error| told(&error))? else {
        return Ok(None);
    };
    let profile = dex.account.keep(&dex.store, session).await.map_err(|error| told(&error))?;
    windows::open_settings(&app)?;
    Ok(Some(profile))
}

#[tauri::command]
#[expect(clippy::needless_pass_by_value, reason = "Tauri passes the state by value")]
pub(crate) fn cancel_sign_in(dex: State<'_, Dex>) {
    dex.account.cancel();
}

#[tauri::command]
pub(crate) async fn sign_out(dex: State<'_, Dex>) -> Result<()> {
    dex.account.sign_out(&dex.store).await.map_err(|error| told(&error))
}

/// A macOS privacy permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Permission {
    Screen,
    Control,
    /// To hear what the Mac plays.
    Sound,
}

impl Permission {
    fn is_granted(self) -> bool {
        match self {
            Self::Screen => dex_runtime::permissions::can_see_screen(),
            Self::Control => dex_runtime::permissions::can_control(),
            Self::Sound => dex_runtime::permissions::sound() == Access::Allowed,
        }
    }

    /// Clears an answer that does not let Dex in, the first time this is called.
    ///
    /// Once is enough. Screen Recording can stay "not allowed" until Dex is reopened, and doing
    /// this again would take back what the user just allowed.
    pub(crate) async fn renew(self, app: &AppHandle) {
        let dex = app.state::<Dex>();
        let is_first = dex.renewed.lock().unwrap_or_else(PoisonError::into_inner).insert(self);
        if is_first && !self.is_granted() {
            self.forget(&app.config().identifier).await;
        }
    }

    /// Makes macOS forget its answer for Dex.
    ///
    /// The answer is tied to the signature of one build. After an update without a certificate
    /// it no longer applies, although System Settings still shows it as switched on.
    async fn forget(self, identifier: &str) {
        // During development macOS asks on behalf of the terminal, and the entry belongs to an
        // installed Dex.
        if !cfg!(target_os = "macos") || tauri::is_dev() {
            return;
        }
        let service = match self {
            Self::Screen => "ScreenCapture",
            Self::Control => "Accessibility",
            Self::Sound => "AudioCapture",
        };
        let reset = tokio::process::Command::new("/usr/bin/tccutil")
            .args(["reset", service, identifier])
            .output()
            .await;
        match reset {
            Ok(output) if output.status.success() => {}
            Ok(output) => warn!(status = %output.status, service, "could not renew a permission"),
            Err(error) => warn!(%error, service, "could not renew a permission"),
        }
    }
}

#[tauri::command]
pub(crate) async fn open_permission(app: AppHandle, permission: Permission) -> Result<()> {
    permission.renew(&app).await;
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
        Permission::Sound => {
            // During development the question would be about the terminal, which has no reason to
            // give, and macOS ends whoever asks without one.
            let is_granted = !tauri::is_dev()
                && spawn_blocking(dex_runtime::permissions::request_sound).await?
                    == Access::Allowed;
            if is_granted {
                return Ok(());
            }
            "Privacy_ScreenCapture"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_save_does_not_undo_a_newer_one() {
        let saves = Saves::default();
        let (slow, newer) = (saves.begin(), saves.begin());
        assert_eq!(saves.finish(newer, || "newer"), Some("newer"));
        assert_eq!(saves.finish(slow, || "older"), None);
    }

    #[test]
    fn only_a_new_language_has_to_be_there_to_save() {
        let hears = |language: &str| Settings {
            transcriber: Some(Transcriber::BuiltIn { language: language.into() }),
            ..Settings::default()
        };
        let fetched =
            |old: &Settings, new: &Settings| language_to_fetch(old, new).map(|tongue| tongue.code);
        let (english, hindi) = (hears("en"), hears("hi"));
        assert_eq!(fetched(&english, &hindi), Some("hi"));
        assert_eq!(fetched(&Settings::default(), &hindi), Some("hi"));
        let careful = Settings { welcomed: !hindi.welcomed, ..hindi.clone() };
        assert_eq!(fetched(&hindi, &careful), None, "this works offline");
        let connection = Connection::Livekit { url: "wss://a.example".into(), room: "dex".into() };
        let elsewhere = Settings { connection, ..hindi.clone() };
        assert_eq!(fetched(&english, &elsewhere), None, "another machine listens");
        assert_eq!(fetched(&elsewhere, &hindi), Some("hi"));
    }

    /// Keys and the account are for settings alone, and so is fetching something. The other windows show
    /// text from outside.
    #[test]
    fn only_settings_can_reach_keys_and_the_account() {
        let sensitive = ["key", "account", "sign", "settings", "session", "permission", "language"];
        for (window, file) in [
            ("overlay", include_str!("../capabilities/overlay.json")),
            ("composer", include_str!("../capabilities/composer.json")),
        ] {
            let capability: serde_json::Value = serde_json::from_str(file).unwrap();
            assert_eq!(capability["windows"], serde_json::json!([window]));
            for permission in capability["permissions"].as_array().unwrap() {
                let name = permission.as_str().unwrap();
                assert!(!sensitive.iter().any(|word| name.contains(word)), "{window}: {name}");
            }
        }
    }
}
