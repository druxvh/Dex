//! Finds a video and starts it, with one click and never a second.
//!
//! Every way to start a video by hand also pauses one that is running, and a page starts its video
//! by itself, a moment after it was opened. So Dex presses one result, and then waits. Only if the
//! browser does not let the page begin does it press the button that the page shows for that.

use std::time::Duration;

use dex_core::kill::Generation;
use dex_core::video;
use tokio::time::{Instant, sleep};

use crate::page::{self, Player};
use crate::{ActuationError, Desktop, apps};

/// How long a search may take to show its results.
const RESULTS: Duration = Duration::from_secs(9);
/// How long the page of a video may take to show a player.
const PLAYER: Duration = Duration::from_millis(3_500);
/// How long to look whether the video starts by itself.
const START: Duration = Duration::from_secs(9);
/// How long the button to start it has to be there. It can show for a moment while a page loads.
const BLOCKED: Duration = Duration::from_millis(1_500);
const POLL: Duration = Duration::from_millis(150);

/// Finds the best video for `words` and starts it. Returns once its page is there.
pub(crate) async fn play(
    desktop: &Desktop,
    words: &str,
    generation: Generation,
) -> Result<(), ActuationError> {
    let results = video::search(words).map_err(|error| ActuationError::Input(error.to_string()))?;
    desktop.run(move |hands| apps::visit(&results, || hands.check(generation))).await??;

    let start = Instant::now();
    let (video, is_pressed) = loop {
        let words = words.to_owned();
        let pressed =
            desktop.run(move |hands| page::press_best(hands, &words, generation)).await??;
        match pressed {
            Some(pressed) => break pressed,
            None if start.elapsed() > RESULTS => return Err(ActuationError::NoVideo),
            None => wait(desktop, generation).await?,
        }
    };
    if !is_pressed || !has_player(desktop, generation).await? {
        let address = video.address().map_err(|error| ActuationError::Input(error.to_string()))?;
        desktop.run(move |hands| apps::visit(&address, || hands.check(generation))).await??;
    }
    // Nobody has to wait for this. If Dex is stopped meanwhile, it leaves the page alone.
    let desktop = desktop.clone();
    tokio::spawn(async move { help(&desktop, generation).await });
    Ok(())
}

/// Returns whether the page in front gets a player soon.
async fn has_player(desktop: &Desktop, generation: Generation) -> Result<bool, ActuationError> {
    let start = Instant::now();
    while start.elapsed() < PLAYER {
        if desktop.run(|_| page::player()).await? != Player::Missing {
            return Ok(true);
        }
        wait(desktop, generation).await?;
    }
    Ok(false)
}

/// Starts the video if the browser keeps the page from doing it.
async fn help(desktop: &Desktop, generation: Generation) -> Result<(), ActuationError> {
    let start = Instant::now();
    let mut since: Option<Instant> = None;
    while start.elapsed() < START {
        if desktop.run(|_| page::player()).await? == Player::Blocked {
            if since.get_or_insert_with(Instant::now).elapsed() > BLOCKED {
                desktop.run(move |hands| page::press_play(hands, generation)).await??;
                return Ok(());
            }
        } else {
            since = None;
        }
        wait(desktop, generation).await?;
    }
    Ok(())
}

/// Waits until it is worth looking again, unless Dex was stopped.
async fn wait(desktop: &Desktop, generation: Generation) -> Result<(), ActuationError> {
    tokio::select! {
        () = desktop.kill.cancelled(generation) => Err(ActuationError::Cancelled),
        () = sleep(POLL) => Ok(()),
    }
}
