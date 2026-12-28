//! Finds a video and starts it, with one click and never a second.
//!
//! Every way to start a video by hand also pauses one that is running, and a page starts its video
//! by itself, a moment after it was opened. So Dex presses one result, and then waits. Only if the
//! browser does not let the page begin does it press the button that the page shows for that.
//!
//! All of this happens in the browser, wherever the user is by then: whoever goes on with their work
//! does not get the browser in front of it a second time. Chromium takes no press while it is behind,
//! so there the video opens next to the results.

use std::time::Duration;

use dex_core::kill::Generation;
use dex_core::video::{self, Video};
use tokio::time::{Instant, sleep};

use crate::input::Hands;
use crate::page::{self, Player, Shows};
use crate::{ActuationError, Desktop, apps};

/// How long a search may take to show its results.
const RESULTS: Duration = Duration::from_secs(9);
/// How long the browser may take to leave the results after one was pressed.
const LEAVING: Duration = Duration::from_millis(3_500);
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
    if !is_pressed || has_stayed(desktop, &video, generation).await? {
        let address = video.address().map_err(|error| ActuationError::Input(error.to_string()))?;
        let open = move |hands: &mut Hands| {
            let check = || hands.check(generation);
            if apps::is_browsing() {
                apps::visit(&address, check)
            } else {
                apps::visit_behind(&address, check)
            }
        };
        desktop.run(open).await??;
    }
    // Nobody has to wait for this. If Dex is stopped meanwhile, it leaves the page alone.
    let desktop = desktop.clone();
    tokio::spawn(async move { help(&desktop, video, generation).await });
    Ok(())
}

/// Returns whether the browser still shows the results, although one of them was pressed. If it shows
/// anything else, the press has worked, and opening the video as well would play it twice.
async fn has_stayed(
    desktop: &Desktop,
    video: &Video,
    generation: Generation,
) -> Result<bool, ActuationError> {
    let start = Instant::now();
    loop {
        let wanted = video.clone();
        let shows = desktop.run(move |_| page::shows(&wanted)).await?;
        if shows == Shows::Video {
            return Ok(false);
        }
        if start.elapsed() > LEAVING {
            return Ok(shows == Shows::Results);
        }
        wait(desktop, generation).await?;
    }
}

/// Starts the video if the browser keeps the page from doing it.
async fn help(
    desktop: &Desktop,
    video: Video,
    generation: Generation,
) -> Result<(), ActuationError> {
    let start = Instant::now();
    let mut since: Option<Instant> = None;
    while start.elapsed() < START {
        let wanted = video.clone();
        if desktop.run(move |_| page::player(&wanted)).await? == Player::Blocked {
            if since.get_or_insert_with(Instant::now).elapsed() > BLOCKED {
                let video = video.clone();
                let press = move |hands: &mut Hands| page::press_play_of(hands, &video, generation);
                // The browser may not take it as long as the user is somewhere else.
                if desktop.run(press).await?? {
                    return Ok(());
                }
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
