//! The Dex desktop shell: windows, tray, shortcuts and settings around the engine.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account;
mod answer;
mod commands;
mod glass;
mod handle;
mod history;
mod rates;
mod speed;
mod store;
mod suggest;
mod windows;

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dex_agent::packs::Packs;
use dex_core::action::{Action, ActionId};
use dex_core::event::{ActionRecord, ActionStatus, AgentState, Caption, Event, Speaker};
use dex_core::safety::ControlMode;
use dex_core::settings::{Appearance, Connection, Settings};
use dex_runtime::permissions::{self, Access};
use dex_runtime::{Engine, StartError};
use tauri::async_runtime::{spawn, spawn_blocking};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, AppHandle, Emitter as _, Manager as _, RunEvent, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};
use tokio::sync::broadcast::error::RecvError;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::account::Account;
use crate::answer::Answer;
use crate::commands::Permission;
use crate::history::{History, Recorder};
use crate::rates::Rates;
use crate::store::Store;
use crate::suggest::Suggestions;

/// Event name on which windows receive everything from the bus.
const CHANNEL: &str = "dex";

const TOGGLE_COMPOSER: &str = "Alt+KeyD";
const TOGGLE_SESSION: &str = "Alt+Shift+KeyD";
const APPROVE: &str = "Alt+KeyY";
const REJECT: &str = "Alt+KeyN";

/// Time between two looks at a permission that is missing. macOS does not announce it.
const PERMISSION_POLL: Duration = Duration::from_secs(1);

/// Time a question has to be on screen before it can be approved, so that an answer to the
/// last one does not approve the next.
const READING_TIME: Duration = Duration::from_millis(600);

/// State shared by every command and shortcut.
struct Dex {
    engine: Engine,
    store: Store,
    saves: commands::Saves,
    history: History,
    account: Account,
    /// The languages that Dex can hear without a server.
    packs: Arc<Packs>,
    /// How the windows look right now.
    appearance: Mutex<Appearance>,
    /// Permissions that macOS was asked about anew since Dex started.
    renewed: Mutex<HashSet<Permission>>,
    /// Process the user was working in when the composer opened.
    previous_app: Mutex<Option<i32>>,
    /// The composer was told to fold up and has not done so yet.
    folding: AtomicBool,
    /// Finds applications while somebody types.
    suggestions: Arc<Mutex<Suggestions>>,
    /// What money is worth.
    rates: Rates,
    /// What the box shows to something that was asked aloud.
    answer: Answer,
}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| log(windows::open_settings(app))))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::overlay_ready,
            commands::composer_ready,
            commands::find_apps,
            commands::load_rates,
            commands::answered,
            commands::fit_answer,
            commands::set_glass,
            commands::notch_bounds,
            commands::send_text,
            commands::close_composer,
            commands::load_settings,
            commands::save_settings,
            commands::has_key,
            commands::set_key,
            commands::list_models,
            commands::list_languages,
            commands::fetch_language,
            commands::open_permission,
            commands::set_session,
            commands::load_history,
            commands::clear_history,
            commands::load_account,
            commands::sign_in_ways,
            commands::sign_in,
            commands::cancel_sign_in,
            commands::sign_out,
        ])
        .setup(|app| Ok(setup(app)?))
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|app, event| match event {
            // Dex lives in the menu bar, so closing its last window does not end it.
            RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            // Someone clicked its icon in the Dock or opened it again.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => log(windows::open_settings(app)),
            _ => {}
        }),
        Err(error) => {
            error!(%error, "Dex could not start");
            std::process::exit(1);
        }
    }
}

fn setup(app: &mut App) -> anyhow::Result<()> {
    let identifier = &app.config().identifier;
    let store = Store::new(&app.path().app_config_dir()?, identifier);
    let settings = store.settings();
    let packs = Arc::new(Packs::new(app.path().app_data_dir()?.join("languages")));
    app.manage(Dex {
        engine: Engine::new(Arc::clone(&packs)),
        packs,
        store,
        saves: commands::Saves::default(),
        history: History::open(&app.path().app_data_dir()?.join("history.db"), settings.history)?,
        account: Account::open(),
        appearance: Mutex::new(settings.appearance),
        renewed: Mutex::default(),
        previous_app: Mutex::default(),
        folding: AtomicBool::default(),
        suggestions: Arc::default(),
        rates: Rates::new(app.path().app_cache_dir()?.join("rates.json")),
        answer: Answer::default(),
    });

    let app = app.handle();
    spawn(forward_events(app.clone()));
    spawn(write_history(app.clone()));
    spawn(await_control(app.clone()));
    spawn(account::renew(app.clone()));
    windows::create_overlay(app)?;
    windows::create_composer(app)?;
    app.state::<Dex>().engine.offer_answers();
    let toggle_item = create_tray(app)?;
    spawn(follow_session(app.clone(), toggle_item));

    let shortcuts = app.global_shortcut();
    // Another application may already own a shortcut. The menu still works then.
    for (keys, run) in [
        (TOGGLE_COMPOSER, (|app| log(windows::toggle_composer(app))) as fn(&AppHandle)),
        (TOGGLE_SESSION, toggle_session),
    ] {
        let registered = shortcuts.on_shortcut(keys, move |app, _, event| {
            if event.state == ShortcutState::Pressed {
                run(app);
            }
        });
        if let Err(error) = registered {
            warn!(%error, keys, "could not register a shortcut");
        }
    }
    if let Some(count) = speed::wanted() {
        let app = app.clone();
        spawn(async move {
            if let Err(error) = speed::run(app, count).await {
                error!(%error, "the speed test failed");
            }
        });
    } else {
        windows::open_settings(app)?;
    }
    Ok(())
}

/// Creates the menu bar icon and returns the item that starts and stops a session.
fn create_tray(app: &AppHandle) -> anyhow::Result<MenuItem<Wry>> {
    let toggle = MenuItem::with_id(app, "toggle", "Start Dex", true, Some("Alt+Shift+D"))?;
    let ask = MenuItem::with_id(app, "ask", "Type a Request\u{2026}", true, Some("Alt+D"))?;
    let settings = MenuItem::with_id(app, "settings", "Settings\u{2026}", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Dex", true, None::<&str>)?;
    let line = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&toggle, &ask, &line, &settings, &quit])?;
    TrayIconBuilder::new()
        .icon_templated(tauri::include_image!("icons/tray.png"))
        .tooltip("Dex")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "toggle" => toggle_session(app),
            "ask" => log(windows::toggle_composer(app)),
            "settings" => log(windows::open_settings(app)),
            "quit" => {
                app.state::<Dex>().engine.stop();
                app.exit(0);
            }
            _ => {}
        })
        .build(app)?;
    Ok(toggle)
}

fn toggle_session(app: &AppHandle) {
    if app.state::<Dex>().engine.is_wanted() {
        app.state::<Dex>().engine.stop();
    } else {
        let app = app.clone();
        spawn(async move { start(&app).await });
    }
}

/// Starts a session with the saved settings. If that fails, the overlay says why and
/// settings opens.
async fn start(app: &AppHandle) {
    let dex = app.state::<Dex>();
    // macOS may ask as soon as Dex looks at the screen, unless an outdated answer is in the way.
    Permission::Screen.renew(app).await;
    let store = dex.store.clone();
    let saved = spawn_blocking(move || {
        let settings = speed::adapt(store.settings());
        let keys = store.keys(&settings);
        (settings, keys)
    });
    let problem = match saved.await {
        Ok((settings, keys)) => match dex.engine.start(&settings, &keys).await {
            Ok(()) => return ask_ahead(&settings),
            Err(StartError::Stopped) => return,
            Err(error) => error.to_string(),
        },
        Err(error) => error.to_string(),
    };
    warn!(problem, "could not start a session");
    dex.engine.bus().publish(Event::Problem { message: problem });
    log(windows::open_settings(app));
}

/// Has macOS ask now what it would otherwise ask in the middle of a task: whether Dex may hear what the
/// Mac plays, if it has to understand somebody over a video, and whether it may open the user's
/// folders, if commands run without a question. macOS only shows each of these once, whatever the
/// answer is.
fn ask_ahead(settings: &Settings) {
    // During development they would be about the terminal.
    if tauri::is_dev() {
        return;
    }
    let hears = settings.transcriber.is_some() || settings.connection != Connection::Local;
    let runs_commands = settings.commands && settings.control == ControlMode::FullControl;
    spawn_blocking(move || {
        if hears && permissions::sound() == Access::Unasked {
            let access = permissions::request_sound();
            info!(?access, "asked for the sound of other applications");
        }
        let folders = ["Desktop", "Documents", "Downloads"].into_iter().filter(|_| runs_commands);
        for folder in folders {
            // Whoever opens it is asked. Nothing looks at what is in it.
            let opened = std::env::home_dir().map(|home| std::fs::read_dir(home.join(folder)));
            info!(folder, may_open = matches!(opened, Some(Ok(_))), "tried a folder");
        }
    });
}

/// Passes everything on the bus to the windows, and offers the approval shortcuts exactly
/// while there is something to approve.
async fn forward_events(app: AppHandle) {
    let mut events = app.state::<Dex>().engine.bus().subscribe();
    let mut asking: Option<ActionId> = None;
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(missed)) => {
                warn!(missed, "the overlay fell behind");
                continue;
            }
            Err(RecvError::Closed) => return,
        };
        let question = match &event {
            Event::Action(ActionRecord {
                id,
                status: ActionStatus::AwaitingApproval { .. },
                ..
            }) => Some(*id),
            Event::Action(ActionRecord { id, .. }) if asking == Some(*id) => None,
            Event::Session { .. } => None,
            _ => asking,
        };
        match &event {
            Event::Lookup { id, text } => {
                answer::look_up(&app, *id, text);
                continue;
            }
            Event::Sheet { part } => {
                log(answer::read_out(&app, part));
                continue;
            }
            // The box lies on the notch, so it shows what somebody is saying instead.
            Event::Hearing { text } => log(answer::hear(&app, Some(text))),
            Event::State { state } if *state != AgentState::Listening => {
                log(answer::hear(&app, None));
                if *state == AgentState::Idle {
                    log(answer::settle(&app));
                }
            }
            // Something new begins, and Dex may click where the last answer is.
            Event::Killed
            | Event::Caption(Caption { speaker: Speaker::User, .. })
            | Event::Session { .. } => log(answer::dismiss(&app).map(drop)),
            // The overlay draws it now, below the answer.
            Event::Action(ActionRecord {
                action: Action::Annotate { area, .. },
                status: ActionStatus::Done,
                ..
            }) => log(answer::make_room(&app, *area)),
            Event::Action(ActionRecord { action, status, .. })
                if answer::is_in_the_way(action, status) =>
            {
                log(answer::dismiss(&app).map(drop));
            }
            _ => {}
        }
        // Before the window hears of it, and before anything is drawn there.
        if matches!(event, Event::Session { active: true } | Event::Display { .. }) {
            log(windows::fit_overlay(&app));
        }
        if let Event::Session { active } = event {
            log(windows::follow_session(&app, active));
        }
        // Emit first, so the user never approves something that is not on screen yet.
        let concerns_settings = matches!(event, Event::Session { .. } | Event::Problem { .. });
        let targets = [Some(windows::OVERLAY), concerns_settings.then_some(windows::SETTINGS)];
        for window in targets.into_iter().flatten() {
            if let Err(error) = app.emit_to(window, CHANNEL, &event) {
                warn!(%error, window, "could not reach a window");
            }
        }
        if question != asking {
            asking = question;
            offer_approval(&app, question);
        }
    }
}

/// Writes down what Dex does, one entry after the other.
async fn write_history(app: AppHandle) {
    let mut events = app.state::<Dex>().engine.bus().subscribe();
    let mut recorder = Recorder::default();
    loop {
        let record = match events.recv().await {
            Ok(event) => recorder.record(&event),
            Err(RecvError::Lagged(missed)) => {
                warn!(missed, "the history fell behind");
                None
            }
            Err(RecvError::Closed) => return,
        };
        let Some(record) = record else { continue };
        let history = app.state::<Dex>().history.clone();
        match spawn_blocking(move || history.add(&record)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!(%error, "could not write to the history"),
            Err(error) => warn!(%error, "could not write to the history"),
        }
    }
}

/// Hands the mouse and keyboard to a running session as soon as the user allows it.
async fn await_control(app: AppHandle) {
    let mut was_allowed = dex_runtime::permissions::can_control();
    loop {
        tokio::time::sleep(PERMISSION_POLL).await;
        let is_allowed = dex_runtime::permissions::can_control();
        // A session looks for its devices when it starts.
        if is_allowed && !was_allowed && app.state::<Dex>().engine.is_wanted() {
            start(&app).await;
        }
        was_allowed = is_allowed;
    }
}

fn offer_approval(app: &AppHandle, question: Option<ActionId>) {
    let shortcuts = app.global_shortcut();
    let asked = Instant::now();
    for (keys, approve) in [(APPROVE, true), (REJECT, false)] {
        if shortcuts.is_registered(keys)
            && let Err(error) = shortcuts.unregister(keys)
        {
            warn!(%error, keys, "could not release a shortcut");
        }
        let Some(id) = question else { continue };
        let registered = shortcuts.on_shortcut(keys, move |app, _, event| {
            let is_answer = !approve || asked.elapsed() >= READING_TIME;
            if event.state == ShortcutState::Pressed && is_answer {
                app.state::<Dex>().engine.resolve(id, approve);
            }
        });
        if let Err(error) = registered {
            warn!(%error, keys, "could not register a shortcut");
        }
    }
}

/// Keeps the menu in step with the session.
async fn follow_session(app: AppHandle, toggle: MenuItem<Wry>) {
    let mut events = app.state::<Dex>().engine.bus().subscribe();
    loop {
        match events.recv().await {
            Ok(Event::Session { active }) => {
                log(toggle.set_text(if active { "Stop Dex" } else { "Start Dex" }));
            }
            Err(RecvError::Closed) => return,
            _ => {}
        }
    }
}

fn log(result: tauri::Result<()>) {
    if let Err(error) = result {
        error!(%error, "a window or menu operation failed");
    }
}
