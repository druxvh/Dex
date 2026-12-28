//! Scrolls by itself, until somebody stops it.
//!
//! A page glides, and a feed of short videos goes on whenever one of them is over. Both go on beside
//! everything else that Dex does, under the stamp of whoever wanted them last. The kill switch ends
//! them like any other action.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dex_core::action::Action;
use dex_core::clip::{Clip, End, LOOK, Picture, Progress};
use dex_core::geometry::{Display, DisplayId, Point, Rect};
use dex_core::kill::Generation;
use dex_core::scroll::{Feed, Glide, Motion, Scrolling};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep};

use crate::followed::{self, Place, Sight, Step};
use crate::wheel::{self, Controls, Touches, Wheel};
use crate::{ActuationError, Desktop, accessibility};

/// Time between two looks at the user, the kill switch and the orders while a page glides.
const TICK: Duration = Duration::from_millis(100);
/// Time between two looks at how far the page has come.
const PROGRESS: Duration = Duration::from_millis(700);
/// How long the page rests after the user has scrolled it themselves.
const REST: Duration = Duration::from_millis(1_400);
/// Points after which a page has to have moved. Nobody notices less than that.
const NOTICEABLE: f32 = 45.0;
/// How long a page may stand still at its end, because more of it may load.
const END: Duration = Duration::from_secs(6);
/// How long it may take until Dex has a window of its own in front, after the user has asked for one.
const TURNING: Duration = Duration::from_millis(250);
/// How long Dex remembers what the kill switch has ended. If every word is meant for Dex, it stops as
/// soon as somebody speaks, and only then hears that they want the next video.
const AGAIN: Duration = Duration::from_secs(12);
/// Nobody relaxes for longer than that without a word. The display would never sleep.
const LONGEST: Duration = Duration::from_hours(1);

/// How long a feed takes to move, and the part of the next video that is not looked at.
const MOVING: Duration = Duration::from_millis(500);
/// How long a feed may take until it shows another video.
const TAKING: Duration = Duration::from_millis(2_500);
/// Time between two questions to the page of a feed.
const QUESTIONS: Duration = Duration::from_millis(230);
/// Seconds before the end of a video when the next one is asked for, because that takes a moment.
const EARLY: f32 = 0.3;
/// Attempts in a row that may fail.
const MAX_FAILURES: u8 = 3;

/// Told what goes on, and in a few words why it is over if the user may wonder.
type OnMotion = Box<dyn Fn(Option<Motion>, Option<&'static str>) + Send + Sync>;
/// Returns a tiny picture of a part of a display, if the user lets Dex see it.
type Glance = Box<dyn Fn(DisplayId, Rect) -> Option<Picture> + Send + Sync>;

/// What scrolling needs from the rest of Dex.
pub struct Lookout {
    /// Called whenever something begins to scroll by itself, does it in another way, or ends. Must
    /// not block.
    pub on_motion: OnMotion,
    /// Shows a part of a display in twelve by twelve grey squares.
    pub glance: Glance,
}

impl fmt::Debug for Lookout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lookout").finish_non_exhaustive()
    }
}

/// Another wish, while something scrolls.
struct Order {
    to: Scrolling,
    generation: Generation,
    done: oneshot::Sender<Result<(), ActuationError>>,
}

/// What scrolls by itself, if anything does.
#[derive(Debug)]
pub(crate) struct Scroller {
    lookout: Lookout,
    /// The pace that the user likes.
    glide: Mutex<Glide>,
    /// Leads to whatever scrolls now, and which one that is.
    running: Mutex<(u64, Option<mpsc::Sender<Order>>)>,
    /// What the kill switch has ended, and when.
    cut: Mutex<Option<(Instant, Motion)>>,
}

/// Why it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Somebody wanted that.
    Asked,
    /// The kill switch has ended it.
    Cut,
    /// The page or the feed is not there any more.
    Gone,
    /// There is no more of the page.
    End,
    /// The page does not do it.
    Stuck,
    /// It has been long enough.
    Late,
}

impl Why {
    const fn note(self) -> Option<&'static str> {
        match self {
            Self::Asked | Self::Cut | Self::Gone => None,
            Self::End => Some("That's the end of the page."),
            Self::Stuck => Some("This page doesn't let me go on."),
            Self::Late => Some("I've stopped scrolling. Say \u{201c}scroll\u{201d} to go on."),
        }
    }
}

impl Scroller {
    pub(crate) fn new(lookout: Lookout) -> Self {
        Self { lookout, glide: Mutex::default(), running: Mutex::default(), cut: Mutex::default() }
    }

    /// Ends whatever scrolls, because something else begins.
    pub(crate) fn stop(&self) {
        self.running.lock().unwrap_or_else(PoisonError::into_inner).1 = None;
    }

    fn running(&self) -> Option<mpsc::Sender<Order>> {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        running.1.clone().filter(|orders| !orders.is_closed())
    }

    /// Takes the place of whatever has scrolled before.
    fn begin(&self) -> (u64, mpsc::Receiver<Order>) {
        let (orders, waiting) = mpsc::channel(4);
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        *running = (running.0 + 1, Some(orders));
        (running.0, waiting)
    }

    /// Notes that one of them is over, unless another one goes on in its place.
    fn end(&self, id: u64, was: Motion, why: Why) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.0 == id {
            let cut = (why == Why::Cut).then(|| (Instant::now(), was));
            *self.cut.lock().unwrap_or_else(PoisonError::into_inner) = cut;
            running.1 = None;
            self.glide.lock().unwrap_or_else(PoisonError::into_inner).change(Scrolling::Stop);
            (self.lookout.on_motion)(None, why.note());
        }
    }

    /// Returns what the kill switch has ended a moment ago, once.
    fn take_cut(&self) -> Option<Motion> {
        let cut = self.cut.lock().unwrap_or_else(PoisonError::into_inner).take();
        cut.filter(|(at, _)| at.elapsed() < AGAIN).map(|(_, motion)| motion)
    }

    /// Changes the pace, and returns it if that means anything for a page.
    fn change(&self, to: Scrolling) -> Option<i16> {
        let mut glide = self.glide.lock().unwrap_or_else(PoisonError::into_inner);
        glide.change(to).then(|| glide.speed())
    }

    fn tell(&self, motion: Motion) {
        (self.lookout.on_motion)(Some(motion), None);
    }
}

/// Returns whether an action is in the way of a page that scrolls, or takes the user somewhere else.
pub(crate) const fn disturbs(action: &Action) -> bool {
    !matches!(
        action,
        Action::Annotate { .. }
            | Action::ClearOverlay
            | Action::AutoScroll { .. }
            | Action::Volume { .. }
            | Action::Playback { .. }
            | Action::RunCommand { .. }
    )
}

/// Does what the user wants with whatever scrolls, or with what is in front of them if nothing does.
pub(crate) async fn change(
    desktop: &Desktop,
    to: Scrolling,
    generation: Generation,
) -> Result<(), ActuationError> {
    if let Some(running) = desktop.scroller.running() {
        let is_new = matches!(to, Scrolling::Go | Scrolling::Keep)
            && !desktop.run(|hands| followed::is_in_front(hands)).await?;
        let (done, outcome) = oneshot::channel();
        if !is_new
            && running.send(Order { to, generation, done }).await.is_ok()
            && let Ok(outcome) = outcome.await
        {
            return outcome;
        }
        // The user has something else in front now, or it has ended just now.
    }
    if to == Scrolling::Stop {
        return Ok(());
    }
    if desktop.kill.is_stale(generation) {
        return Err(ActuationError::Cancelled);
    }
    let found = desktop.run(|hands| Some((followed::find(hands)?, hands.at_work()))).await?;
    let Some((place, display)) = found else { return Err(ActuationError::NothingToScroll) };
    match place.feed {
        Some(feed) => begin_feed(desktop, feed, place, display, to, generation).await,
        None => begin_page(desktop, place, display, to, generation),
    }
}

fn begin_page(
    desktop: &Desktop,
    place: Place,
    display: Display,
    to: Scrolling,
    generation: Generation,
) -> Result<(), ActuationError> {
    if let Some(Motion::Page { speed }) = desktop.scroller.take_cut()
        && !matches!(to, Scrolling::Go | Scrolling::Keep)
    {
        // "Slower" does not turn it around.
        desktop.scroller.glide.lock().unwrap_or_else(PoisonError::into_inner).resume(speed);
    }
    let speed = desktop.scroller.change(to).ok_or(ActuationError::NoFeed)?;
    let controls = Controls {
        aim: place.aim,
        speed: Arc::new(AtomicI32::new(speed.into())),
        at_pointer: Arc::new(AtomicBool::new(false)),
        kill: desktop.kill.clone(),
        generation: Arc::new(Mutex::new(generation)),
    };
    let wheel = Wheel::start(controls.clone())
        .ok_or_else(|| ActuationError::Input("there is no wheel to turn".to_owned()))?;
    let (id, orders) = desktop.scroller.begin();
    desktop.scroller.tell(Motion::Page { speed });
    let page = Page::new(desktop.clone(), display, &place, controls);
    let scroller = Arc::clone(&desktop.scroller);
    tokio::spawn(async move {
        let why = page.glide(orders).await;
        // It must not turn any more once somebody hears that it is over.
        drop(wheel);
        let speed = scroller.glide.lock().unwrap_or_else(PoisonError::into_inner).speed();
        scroller.end(id, Motion::Page { speed }, why);
    });
    Ok(())
}

/// A page that glides.
struct Page {
    desktop: Desktop,
    display: Display,
    /// The part of the display that it takes up, and the same in points on the desktop.
    area: Rect,
    edges: [i32; 4],
    controls: Controls,
    touches: Touches,
    /// The user has scrolled it themselves, and goes first.
    rests_until: Option<Instant>,
    /// `None` until the first look, which has nothing to compare with.
    seen: Option<Seen>,
    /// Looks in a row at something that stays where it is although the picture changes.
    excuses: usize,
    /// When it was seen to move, or was not meant to.
    moved: Instant,
    has_moved: bool,
    /// Looks in a row that nobody has answered.
    failures: u8,
}

/// What tells whether a page moves.
#[derive(Debug, Default)]
struct Seen {
    position: Option<(u32, f64)>,
    picture: Option<Picture>,
}

impl Seen {
    /// Returns whether the page has moved since `before`, or nobody can tell.
    fn differs_from(&self, before: &Self) -> bool {
        match (self.position, before.position) {
            // The scroll bar is always right, whatever else moves in the page.
            (Some((0, now)), Some((0, before))) => now.to_bits() != before.to_bits(),
            (Some(now), before) if Some(now) != before => true,
            (position, _) => match (&self.picture, &before.picture) {
                (Some(now), Some(before)) => now != before,
                (now, _) => position.is_none() && now.is_none(),
            },
        }
    }
}

impl Page {
    fn new(desktop: Desktop, display: Display, place: &Place, controls: Controls) -> Self {
        Self {
            desktop,
            display,
            area: display.area(place.area),
            edges: place.area,
            controls,
            touches: Touches::now(),
            rests_until: None,
            seen: None,
            excuses: 0,
            moved: Instant::now(),
            has_moved: false,
            failures: 0,
        }
    }

    async fn glide(mut self, mut orders: mpsc::Receiver<Order>) -> Why {
        let (start, mut looked) = (Instant::now(), Instant::now());
        loop {
            tokio::select! {
                biased;
                order = orders.recv() => {
                    // Something else has begun.
                    let Some(order) = order else { return Why::Gone };
                    if self.obey(order) == Some(0) {
                        return Why::Asked;
                    }
                }
                () = sleep(TICK) => {}
            }
            if self.desktop.kill.is_stale(self.generation()) {
                return Why::Cut;
            }
            if self.is_taken_over().await || self.has_lost_pointer() {
                return Why::Asked;
            }
            if start.elapsed() > LONGEST {
                return Why::Late;
            }
            let is_resting = self.rests_until.is_some_and(|until| Instant::now() < until);
            let speed = if is_resting { 0 } else { self.speed() };
            self.controls.speed.store(speed.into(), Ordering::Relaxed);
            if is_resting {
                self.moved = Instant::now();
            } else if looked.elapsed() >= PROGRESS {
                looked = Instant::now();
                if let Some(why) = self.look().await {
                    return why;
                }
            }
        }
    }

    fn generation(&self) -> Generation {
        *self.controls.generation.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn speed(&self) -> i16 {
        self.desktop.scroller.glide.lock().unwrap_or_else(PoisonError::into_inner).speed()
    }

    /// Changes the pace, and returns it.
    fn obey(&mut self, Order { to, generation, done }: Order) -> Option<i16> {
        *self.controls.generation.lock().unwrap_or_else(PoisonError::into_inner) = generation;
        let speed = self.desktop.scroller.change(to);
        if let Some(speed) = speed.filter(|speed| *speed != 0) {
            self.desktop.scroller.tell(Motion::Page { speed });
            // Another direction may have more of it.
            (self.rests_until, self.moved) = (None, Instant::now());
        }
        // Nobody waits any more if this fails.
        let _ = done.send(speed.map(drop).ok_or(ActuationError::NoFeed));
        speed
    }

    /// Returns whether the user does something else now. If they only scroll, the page waits.
    async fn is_taken_over(&mut self) -> bool {
        let now = Touches::now();
        let before = std::mem::replace(&mut self.touches, now);
        if now.scrolls != before.scrolls {
            self.rests_until = Some(Instant::now() + REST);
        }
        if (now.presses, now.keys) == (before.presses, before.keys) {
            return false;
        }
        // Whoever opens the box wants to say something about it, and it goes on until then.
        sleep(TURNING).await;
        self.touches = Touches::now();
        !matches!(self.desktop.run(|_| accessibility::is_own_focus()).await, Ok(true))
    }

    /// Returns whether the steps go to whatever is under the pointer, and that is not the page any
    /// more.
    fn has_lost_pointer(&self) -> bool {
        self.controls.at_pointer.load(Ordering::Relaxed)
            && wheel::pointer().is_some_and(|(x, y)| {
                let [left, top, right, bottom] = self.edges.map(f64::from);
                !((left..right).contains(&x) && (top..bottom).contains(&y))
            })
    }

    /// Looks whether the page still moves. Returns why it is over, if it is.
    async fn look(&mut self) -> Option<Why> {
        let sight = self.desktop.run(|hands| followed::look(hands, false)).await.ok().flatten();
        let Some(Sight { position, .. }) = sight else {
            self.failures += 1;
            return (self.failures >= MAX_FAILURES).then_some(Why::Gone);
        };
        self.failures = 0;
        let before = self.seen.replace(Seen { position, picture: None });
        let has_bar = matches!(position, Some((0, _)));
        let is_still =
            position.is_none() || before.as_ref().is_none_or(|before| before.position == position);
        // Only if the page itself can't tell, because the system has to take pictures for it.
        let picture = (is_still && !has_bar)
            .then(|| (self.desktop.scroller.lookout.glance)(self.display.id, self.area))
            .flatten();
        self.seen = Some(Seen { position, picture });
        let Some(before) = before else {
            // From here on it can be compared.
            self.moved = Instant::now();
            return None;
        };
        let has_moved = Seen { position, picture }.differs_from(&before);
        self.excuses = if has_moved && is_still && position.is_some() {
            // It follows something that stays where it is, such as a menu. If everything does, the
            // page has come to its end, and only an advertisement in it moves.
            let _ = self.desktop.run(followed::look_elsewhere).await;
            self.excuses + 1
        } else if is_still {
            self.excuses
        } else {
            0
        };
        if has_moved && self.excuses <= followed::SPOTS.len() {
            (self.moved, self.has_moved) = (Instant::now(), true);
            return None;
        }
        self.judge().await
    }

    /// Decides what it means that nothing has moved for a while.
    async fn judge(&mut self) -> Option<Why> {
        let still = self.moved.elapsed();
        let points = still.as_secs_f32() * f32::from(self.speed().unsigned_abs());
        if self.has_moved {
            if still < END || points < 2.0 * NOTICEABLE {
                return None;
            }
            let is_seen = self.desktop.run(|hands| followed::is_in_front(hands)).await;
            return Some(if is_seen == Ok(true) { Why::End } else { Why::Gone });
        }
        // A first look at anything takes a moment.
        if points < NOTICEABLE || still < PROGRESS * 4 {
            return None;
        }
        if self.controls.at_pointer.swap(true, Ordering::Relaxed) {
            return Some(Why::Stuck);
        }
        // Some applications only listen to the wheel where the pointer is.
        let (display, at) = (self.display, self.place());
        let generation = self.generation();
        let moved = self.desktop.run(move |hands| {
            hands.face(Some(display.id))?;
            let moved = hands.move_to(at, generation);
            hands.rest();
            moved
        });
        if !matches!(moved.await, Ok(Ok(_))) {
            return Some(Why::Gone);
        }
        self.moved = Instant::now();
        None
    }

    /// The place on the display where the wheel turns.
    fn place(&self) -> Point {
        #[expect(clippy::cast_possible_truncation, reason = "a desktop is far smaller than that")]
        let whole = |edge: f64| edge.round() as i32;
        let (x, y) = self.controls.aim.at;
        self.display.nearest((whole(x), whole(y)))
    }
}

async fn begin_feed(
    desktop: &Desktop,
    feed: Feed,
    place: Place,
    display: Display,
    to: Scrolling,
    generation: Generation,
) -> Result<(), ActuationError> {
    // Whoever had it go on by itself until they spoke wants that for the next one as well.
    let was_on = desktop.scroller.take_cut() == Some(Motion::Feed);
    let (goes_on, step) = match to {
        Scrolling::Go => (true, Some(false)),
        Scrolling::Keep => (true, None),
        Scrolling::Next => (was_on, Some(false)),
        Scrolling::Back | Scrolling::Previous => (was_on, Some(true)),
        _ => return Err(ActuationError::NoPace),
    };
    let mut show = Show::new(desktop.clone(), feed, place, display, generation);
    if let Some(is_back) = step {
        show.step(is_back).await?;
    }
    if goes_on {
        let (id, orders) = desktop.scroller.begin();
        desktop.scroller.tell(Motion::Feed);
        let scroller = Arc::clone(&desktop.scroller);
        tokio::spawn(async move {
            let why = show.go_on(orders).await;
            scroller.end(id, Motion::Feed, why);
        });
    }
    Ok(())
}

/// A feed that goes on by itself.
struct Show {
    desktop: Desktop,
    feed: Feed,
    display: DisplayId,
    /// The middle of the video, without the buttons and the words around it.
    spot: Rect,
    generation: Generation,
    video: Video,
    /// The page was asked last at this moment.
    asked: Option<Instant>,
    /// The user had it in front then.
    is_in_front: bool,
    touches: Touches,
    failures: u8,
}

/// The one that plays.
struct Video {
    address: Option<String>,
    /// From here on it can be looked at.
    since: Instant,
    /// Where its slider was at the last look, and when, if it has one.
    share: Option<(f32, f32)>,
    progress: Progress,
    clip: Clip,
    /// The last look at its pictures, and for how many seconds it has moved until then.
    looked: f32,
    moving: f32,
    /// The user does something with this one, such as writing a comment, so Dex does not go on.
    is_held: bool,
}

impl Video {
    fn new(address: Option<String>) -> Self {
        Self {
            address,
            since: Instant::now() + MOVING,
            share: None,
            progress: Progress::default(),
            clip: Clip::default(),
            looked: 0.0,
            moving: 0.0,
            is_held: false,
        }
    }
}

impl Video {
    /// Watches the same one from its beginning.
    fn restart(&mut self) {
        let is_held = self.is_held;
        *self = Self { is_held, ..Self::new(self.address.take()) };
    }

    /// Returns whether it is over, or just about to be. `glance` takes a picture of it.
    fn has_ended(
        &mut self,
        at: f32,
        longest: f32,
        glance: impl FnOnce() -> Option<Picture>,
    ) -> bool {
        if let Some((then, share)) = self.share {
            // The slider knows, also how long it is and whether somebody has paused it.
            let end = self.progress.read(then, share);
            return end.is_some_and(|end| at >= end - EARLY);
        }
        let end = glance().and_then(|picture| self.clip.look(at, picture));
        if !self.clip.rests(at) {
            self.moving += at - self.looked;
        }
        self.looked = at;
        // One that stands still was paused by the user.
        matches!(end, Some(End::Restarted | End::Photo)) || self.moving > longest
    }
}

/// How a feed is right now.
#[derive(Debug, PartialEq)]
enum Now {
    /// The video goes on.
    Plays,
    /// Or it is over.
    Over,
    /// The user is somewhere else.
    Gone,
}

impl Show {
    fn new(
        desktop: Desktop,
        feed: Feed,
        place: Place,
        display: Display,
        generation: Generation,
    ) -> Self {
        let [left, top, right, bottom] = place.area;
        let (width, height) = (right - left, bottom - top);
        // All of these sites have it in the middle, higher than wide.
        let spot = [
            left + width * 2 / 5,
            top + height * 12 / 100,
            left + width * 3 / 5,
            top + height * 70 / 100,
        ];
        Self {
            desktop,
            feed,
            display: display.id,
            spot: display.area(spot),
            generation,
            video: Video::new(None),
            asked: None,
            is_in_front: true,
            touches: Touches::now(),
            failures: 0,
        }
    }

    async fn go_on(mut self, mut orders: mpsc::Receiver<Order>) -> Why {
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                biased;
                order = orders.recv() => {
                    let Some(Order { to, generation, done }) = order else { return Why::Gone };
                    (self.generation, heard) = (generation, Instant::now());
                    let outcome = match to {
                        Scrolling::Go | Scrolling::Next => self.step(false).await,
                        Scrolling::Back | Scrolling::Previous => self.step(true).await,
                        Scrolling::Keep | Scrolling::Stop => Ok(()),
                        _ => Err(ActuationError::NoPace),
                    };
                    // Nobody waits any more if this fails.
                    let _ = done.send(outcome);
                    if to == Scrolling::Stop {
                        return Why::Asked;
                    }
                    self.video.is_held = false;
                }
                () = sleep(Duration::from_secs_f32(LOOK)) => {}
            }
            if self.desktop.kill.is_stale(self.generation) {
                return Why::Cut;
            }
            if heard.elapsed() > LONGEST {
                return Why::Late;
            }
            self.notice_user().await;
            match self.look().await {
                Now::Plays => {}
                Now::Gone => return Why::Gone,
                Now::Over if self.video.is_held || !self.may_step().await => {
                    // It plays once more, and by then the user may be done.
                    self.video.restart();
                }
                Now::Over => match self.step(false).await {
                    Ok(()) => self.failures = 0,
                    Err(ActuationError::Cancelled) => return Why::Cut,
                    Err(_) => {
                        self.failures += 1;
                        if self.failures >= MAX_FAILURES {
                            return Why::Stuck;
                        }
                        // It plays once more, and then there is another chance.
                        self.video.restart();
                    }
                },
            }
        }
    }

    /// Notices what the user does with the video that plays, and leaves it to them.
    async fn notice_user(&mut self) {
        let now = Touches::now();
        let before = std::mem::replace(&mut self.touches, now);
        let has_address = self.video.address.as_deref().is_some_and(has_own_address);
        if !has_address && (now.keys, now.scrolls) != (before.keys, before.scrolls) {
            // They may have gone to another one, and nothing says so.
            self.video = Video::new(self.video.address.take());
        }
        let has_touched = now.presses != before.presses || (has_address && now.keys != before.keys);
        if has_touched {
            // Whoever opens the box wants to say something about it.
            sleep(TURNING).await;
            self.touches = Touches::now();
            let is_own = self.desktop.run(|_| accessibility::is_own_focus()).await;
            self.video.is_held |= is_own != Ok(true);
        }
    }

    /// Returns whether nobody minds if the next video comes: the feed is in front, and the user does
    /// not write a comment.
    async fn may_step(&self) -> bool {
        let look = |hands: &mut _| followed::is_shown(hands) && !followed::is_writing();
        self.desktop.run(look).await == Ok(true)
    }

    async fn look(&mut self) -> Now {
        if self.asked.is_none_or(|asked| asked.elapsed() >= QUESTIONS) {
            self.asked = Some(Instant::now());
            let asked = self
                .desktop
                .run(|hands| (followed::look(hands, true), followed::is_in_front(hands)));
            let Ok((Some(sight), is_in_front)) = asked.await else { return Now::Gone };
            if sight.address.as_deref().and_then(Feed::at) != Some(self.feed) {
                return Now::Gone;
            }
            self.is_in_front = is_in_front;
            if sight.address != self.video.address {
                // The user has gone on, or Dex has.
                self.video = Video::new(sight.address);
                return Now::Plays;
            }
            let at = self.video.since.elapsed().as_secs_f32();
            self.video.share = sight.share.map(|share| (at, share));
        }
        let now = Instant::now();
        if !self.is_in_front {
            // Something else is there now, and that says nothing about the video.
            self.video.clip = Clip::default();
        }
        if !self.is_in_front || now < self.video.since {
            return Now::Plays;
        }
        let at = (now - self.video.since).as_secs_f32();
        let glance = || (self.desktop.scroller.lookout.glance)(self.display, self.spot);
        if self.video.has_ended(at, longest(self.feed), glance) { Now::Over } else { Now::Plays }
    }

    /// Goes to the next video, or to the one before, and waits until it is there.
    async fn step(&mut self, is_back: bool) -> Result<(), ActuationError> {
        for way in Step::ways(self.feed) {
            let generation = self.generation;
            let before = self.address().await;
            let step = move |hands: &mut _| followed::step(hands, *way, is_back, generation);
            if !self.desktop.run(step).await?? {
                continue;
            }
            let start = Instant::now();
            while start.elapsed() < TAKING {
                sleep(TICK).await;
                if self.desktop.kill.is_stale(generation) {
                    return Err(ActuationError::Cancelled);
                }
                let now = self.address().await;
                let is_told = before.as_deref().is_some_and(has_own_address);
                if now != before || (!is_told && start.elapsed() > MOVING) {
                    self.video = Video::new(now);
                    return Ok(());
                }
            }
        }
        Err(ActuationError::NoNext)
    }

    async fn address(&self) -> Option<String> {
        let sight = self.desktop.run(|hands| followed::look(hands, true)).await;
        sight.ok().flatten()?.address
    }
}

/// Returns whether an address belongs to one video, so that another video has another one.
fn has_own_address(address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    // "youtube.com/shorts/{id}", and not "instagram.com/reels/".
    !["", "shorts", "reel", "reels", "spotlight", "foryou", "following", "friends"].contains(&last)
        && !last.contains("tiktok.com")
}

/// Returns after how many seconds to go on, even if nobody has noticed the end of a video. Live ones
/// have none.
const fn longest(feed: Feed) -> f32 {
    match feed {
        // Three minutes are the most there.
        Feed::YouTube | Feed::Instagram => 190.0,
        _ => 300.0,
    }
}

#[cfg(test)]
mod tests {
    use dex_core::action::{Key, Loudness, Playback};

    use super::*;

    #[test]
    fn a_page_goes_on_while_something_else_happens_beside_it() {
        for action in [
            Action::Volume { to: Loudness::Up },
            Action::Playback { to: Playback::Pause },
            Action::AutoScroll { to: Scrolling::Faster },
            Action::ClearOverlay,
        ] {
            assert!(!disturbs(&action), "{action}");
        }
        for action in [
            Action::OpenApp { name: "Notes".into() },
            Action::Type { text: "a".into() },
            Action::Hotkey { modifiers: vec![], key: Key::Enter },
            Action::Scroll { at: None, lines: 5 },
        ] {
            assert!(disturbs(&action), "{action}");
        }
    }

    fn lookout() -> Lookout {
        Lookout { on_motion: Box::new(|_, _| ()), glance: Box::new(|_, _| None) }
    }

    const PLACE: Place = Place {
        aim: crate::wheel::Aim { process: 0, window: 0, at: (0.0, 0.0), corner: (0.0, 0.0) },
        area: [0, 0, 800, 600],
        feed: None,
    };

    #[tokio::test]
    async fn a_page_and_a_feed_end_with_the_kill_switch() {
        let desktop = Desktop::without_hands(lookout());
        let display = Display { id: DisplayId(1), x: 0, y: 0, width: 800, height: 600 };
        let (kill, generation) = (desktop.kill.clone(), desktop.kill.generation());
        let controls = Controls {
            aim: PLACE.aim,
            speed: Arc::default(),
            at_pointer: Arc::default(),
            kill: kill.clone(),
            generation: Arc::new(Mutex::new(generation)),
        };
        let page = Page::new(desktop.clone(), display, &PLACE, controls);
        let show = Show::new(desktop.clone(), Feed::YouTube, PLACE, display, generation);
        let ((_page, one), (_show, other)) = (mpsc::channel(1), mpsc::channel(1));
        kill.trigger();
        // Without the switch, both would find out that nothing is there.
        assert_eq!(page.glide(one).await, Why::Cut);
        assert_eq!(show.go_on(other).await, Why::Cut);
        // And nothing old begins again.
        let again = change(&desktop, Scrolling::Go, generation).await;
        assert!(matches!(again, Err(ActuationError::Cancelled)), "{again:?}");
    }

    #[test]
    fn a_page_that_stands_still_is_no_other_page() {
        let seen = |position, picture: Option<u8>| Seen {
            position,
            picture: picture.map(|shade| [shade; 144]),
        };
        let (bar, mark) = (Some((0, 1.0)), Some((3, 200.0)));
        // At the end of a page, a video in it goes on.
        assert!(!seen(bar, Some(1)).differs_from(&seen(bar, Some(2))));
        assert!(seen(Some((0, 0.9)), None).differs_from(&seen(bar, None)));
        // What it follows can be a menu that stays where it is.
        assert!(seen(mark, Some(1)).differs_from(&seen(mark, Some(2))));
        assert!(!seen(mark, Some(1)).differs_from(&seen(mark, Some(1))));
        assert!(!seen(mark, None).differs_from(&seen(mark, None)));
        assert!(seen(Some((4, 200.0)), None).differs_from(&seen(mark, None)));
        // Nobody can tell.
        assert!(seen(None, None).differs_from(&seen(None, None)));
        assert!(!seen(None, Some(1)).differs_from(&seen(None, Some(1))));
    }

    /// Watches a video in which no picture is like another, or one and the same while it is paused.
    /// Returns whether it is over by then.
    fn watch(video: &mut Video, from: f32, to: f32, moves: bool) -> bool {
        let looks = (0_u32..).zip(std::iter::successors(Some(from), |at| Some(at + LOOK)));
        looks.take_while(|(_, at)| *at < to).any(|(look, at)| {
            let seed = if moves { look + 1 } else { 0 };
            let picture = std::array::from_fn(|part| {
                let part = u32::try_from(part).unwrap() + 1;
                let mut mixed = (seed * 256 + part).wrapping_mul(0x85EB_CA6B);
                mixed = (mixed ^ (mixed >> 13)).wrapping_mul(0xC2B2_AE35);
                u8::try_from((mixed ^ (mixed >> 16)) & 0xFF).unwrap()
            });
            video.has_ended(at, 30.0, || Some(picture))
        })
    }

    #[test]
    fn a_video_that_somebody_has_paused_is_never_over() {
        let mut video = Video::new(None);
        assert!(!watch(&mut video, 0.0, 10.0, true));
        assert!(!watch(&mut video, 10.0, 200.0, false), "it is paused");
        assert!(watch(&mut video, 200.0, 230.0, true), "nobody has noticed the end");
        // A slider knows better how long it is.
        let mut video = Video { share: Some((40.0, 0.1)), ..Video::new(None) };
        assert!(!video.has_ended(40.0, 30.0, || None));
        // Watching it again is not the same as another one.
        video.is_held = true;
        video.restart();
        assert!(video.is_held && video.share.is_none());
        assert!(!Video::new(None).is_held);
    }

    #[tokio::test]
    async fn what_the_kill_switch_has_ended_can_go_on() {
        let scroller = Scroller::new(lookout());
        let page = Motion::Page { speed: -60 };
        for (why, expected) in [(Why::Cut, Some(page)), (Why::Asked, None), (Why::Gone, None)] {
            let (id, _orders) = scroller.begin();
            scroller.end(id, page, why);
            assert_eq!(scroller.take_cut(), expected, "{why:?}");
            assert_eq!(scroller.take_cut(), None, "only once");
        }
    }

    #[test]
    fn some_feeds_tell_which_video_plays() {
        for address in [
            "https://www.youtube.com/shorts/abc",
            "https://www.instagram.com/reels/C5R/",
            "https://www.facebook.com/reel/1169743615295284?s=1",
        ] {
            assert!(has_own_address(address), "{address}");
        }
        for address in [
            "https://www.instagram.com/reels/",
            "https://www.tiktok.com/",
            "https://www.tiktok.com/foryou?lang=en",
            "https://www.youtube.com/shorts",
        ] {
            assert!(!has_own_address(address), "{address}");
        }
    }

    #[tokio::test]
    async fn only_the_latest_one_counts() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&told);
        let scroller = Scroller::new(Lookout {
            on_motion: Box::new(move |motion, note| heard.lock().unwrap().push((motion, note))),
            glance: Box::new(|_, _| None),
        });
        assert!(scroller.running().is_none());
        let (first, mut orders) = scroller.begin();
        let (second, _waiting) = scroller.begin();
        assert!(orders.recv().await.is_none(), "the first one has to end");
        let page = Motion::Page { speed: 30 };
        scroller.end(first, page, Why::Gone);
        assert_eq!(*told.lock().unwrap(), [], "another one goes on in its place");
        assert!(scroller.running().is_some());
        assert_eq!(scroller.change(Scrolling::Fast), Some(60));
        scroller.end(second, page, Why::End);
        assert_eq!(*told.lock().unwrap(), [(None, Why::End.note())]);
        assert!(scroller.running().is_none());
        assert_eq!(scroller.change(Scrolling::Go), Some(60), "it remembers the pace");
    }
}
