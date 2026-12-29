//! Scrolls by itself, until somebody stops it.
//!
//! A page glides, and a feed of short videos goes on whenever one of them is over. Both go on beside
//! everything else that Dex does, under the stamp of whoever wanted them last. The kill switch ends
//! them like any other action.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dex_core::action::Action;
use dex_core::clip::{Clip, End, GRID, LOOK, Picture, Progress};
use dex_core::geometry::{Display, DisplayId, Point, Rect};
use dex_core::kill::Generation;
use dex_core::scroll::{Feed, Glide, Motion, Scrolling};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep};

use crate::followed::{self, Place, Sight, Step, Way};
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
/// The part of a page that pictures are taken of, in percent: its left, top, right and bottom edge. It
/// is where `followed` looks as well. A column at the side can stay where it is while the text glides.
const MIDDLE: [i32; 4] = [35, 30, 65, 75];
/// Parts of a picture that have to change if everything else says that the page stands still. An
/// advertisement in a page that does is smaller.
const MOST: usize = GRID * GRID / 2;
/// How long to believe that. It could be a large video at the end of a page.
const DOUBT: Duration = Duration::from_mins(2);
/// How long it may take until Dex has a window of its own in front, after the user has asked for one.
const TURNING: Duration = Duration::from_millis(250);
/// How long Dex remembers what somebody has interrupted. If every word is meant for Dex, it stops as
/// soon as they speak, and only then hears that they want the next video.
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
/// How long a video is left to the user after they have touched something. They may read what others
/// say about it.
const HANDS_ON: Duration = Duration::from_secs(10);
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
    running: Mutex<Running>,
}

/// Whatever scrolls now.
#[derive(Debug, Default)]
struct Running {
    /// How many there have been. The last one has this number.
    count: u64,
    /// Leads to it.
    orders: Option<mpsc::Sender<Order>>,
    /// What it does.
    motion: Option<Motion>,
    /// What somebody has interrupted by speaking, and when.
    interrupted: Option<(Instant, Motion)>,
}

/// Returns a part of an area, whose edges are in percent of it.
fn part([left, top, right, bottom]: [i32; 4], [x1, y1, x2, y2]: [i32; 4]) -> [i32; 4] {
    let (width, height) = (right - left, bottom - top);
    let across = |percent| left + width * percent / 100;
    let down = |percent| top + height * percent / 100;
    [across(x1), down(y1), across(x2), down(y2)]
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
        Self { lookout, glide: Mutex::default(), running: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends whatever scrolls, because something else begins.
    pub(crate) fn stop(&self) {
        self.state().orders = None;
    }

    fn running(&self) -> Option<mpsc::Sender<Order>> {
        self.state().orders.clone().filter(|orders| !orders.is_closed())
    }

    /// Takes the place of whatever has scrolled before.
    fn begin(&self, motion: Motion) -> (u64, mpsc::Receiver<Order>) {
        let (orders, waiting) = mpsc::channel(4);
        let mut running = self.state();
        (running.count, running.orders) = (running.count + 1, Some(orders));
        self.tell(&mut running, motion);
        (running.count, waiting)
    }

    fn tell(&self, running: &mut Running, motion: Motion) {
        running.motion = Some(motion);
        (self.lookout.on_motion)(Some(motion), None);
    }

    /// Notes that one of them is over, unless another one goes on in its place.
    fn end(&self, id: u64, why: Why) {
        let mut running = self.state();
        if running.count == id {
            (running.orders, running.motion) = (None, None);
            self.glide.lock().unwrap_or_else(PoisonError::into_inner).change(Scrolling::Stop);
            (self.lookout.on_motion)(None, why.note());
        }
    }

    /// Notes that whatever scrolls is about to end, only because somebody speaks.
    pub(crate) fn interrupt(&self) {
        let mut running = self.state();
        // They may take a breath in between.
        if let Some(motion) = running.motion {
            running.interrupted = Some((Instant::now(), motion));
        }
    }

    /// Forgets what was interrupted, because the user wants it to be over.
    pub(crate) fn forget(&self) {
        self.state().interrupted = None;
    }

    /// Returns what somebody has interrupted a moment ago, once.
    fn take_interrupted(&self) -> Option<Motion> {
        let interrupted = self.state().interrupted.take();
        interrupted.filter(|(at, _)| at.elapsed() < AGAIN).map(|(_, motion)| motion)
    }

    /// Takes the pace that the user likes for posts, or the one for something to read.
    fn browse(&self, has_posts: bool) {
        self.glide.lock().unwrap_or_else(PoisonError::into_inner).browse(has_posts);
    }

    /// Changes the pace, after it has gone on at `speed` if that is what it did a moment ago. Returns
    /// the new one if this means anything for a page.
    fn change(&self, to: Scrolling, speed: Option<i16>) -> Option<i16> {
        let mut glide = self.glide.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = *glide;
        if let Some(speed) = speed {
            next.resume(speed);
        }
        next.change(to).then(|| {
            *glide = next;
            next.speed()
        })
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
        desktop.scroller.forget();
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
    let before = match desktop.scroller.take_interrupted() {
        // "Slower" does not turn it around.
        Some(Motion::Page { speed }) if !matches!(to, Scrolling::Go | Scrolling::Keep) => {
            Some(speed)
        }
        _ => None,
    };
    desktop.scroller.browse(place.has_posts);
    let speed = desktop.scroller.change(to, before).ok_or(ActuationError::NoFeed)?;
    let controls = Controls {
        aim: place.aim,
        speed: Arc::new(AtomicI32::new(speed.into())),
        at_pointer: Arc::new(AtomicBool::new(false)),
        kill: desktop.kill.clone(),
        generation: Arc::new(Mutex::new(generation)),
    };
    let wheel = Wheel::start(controls.clone())
        .ok_or_else(|| ActuationError::Input("there is no wheel to turn".to_owned()))?;
    let (id, orders) = desktop.scroller.begin(Motion::Page { speed });
    let page = Page::new(desktop.clone(), display, &place, controls);
    let scroller = Arc::clone(&desktop.scroller);
    tokio::spawn(async move {
        let why = page.glide(orders).await;
        // It must not turn any more once somebody hears that it is over.
        drop(wheel);
        scroller.end(id, why);
    });
    Ok(())
}

/// A page that glides.
struct Page {
    desktop: Desktop,
    display: Display,
    /// The part of the display that pictures are taken of.
    middle: Rect,
    /// What the page takes up, in points on the desktop.
    edges: [i32; 4],
    controls: Controls,
    touches: Touches,
    /// The user has scrolled it themselves, and goes first.
    rests_until: Option<Instant>,
    trail: Trail,
    /// When it was seen to move, or was not meant to.
    moved: Instant,
    has_moved: bool,
    /// Looks in a row that nobody has answered.
    failures: u8,
}

/// Tells from one look after the other whether a page moves.
#[derive(Debug)]
struct Trail {
    /// The last picture, if nothing in the page could tell.
    picture: Option<Picture>,
    /// When something in it was seen to move.
    sure: Instant,
}

impl Trail {
    const fn new(now: Instant) -> Self {
        Self { picture: None, sure: now }
    }

    /// Returns whether the page has moved since the last look. Only takes a picture if the page itself
    /// can't tell, because that is work for the system.
    fn follow(&mut self, way: Way, now: Instant, glance: impl FnOnce() -> Option<Picture>) -> bool {
        match way {
            Way::Moves => (self.picture, self.sure) = (None, now),
            Way::Stands => {}
            Way::SeemsToStand | Way::Unclear => {
                let before = std::mem::replace(&mut self.picture, glance());
                let changes = self.picture.zip(before).map_or(0, |(now, before)| {
                    now.iter().zip(&before).filter(|(now, before)| now != before).count()
                });
                return if way == Way::Unclear {
                    // Without a picture nobody can tell, and most pages do move.
                    changes > 0 || self.picture.is_none()
                } else {
                    changes > MOST && now - self.sure < DOUBT
                };
            }
        }
        way == Way::Moves
    }
}

impl Page {
    fn new(desktop: Desktop, display: Display, place: &Place, controls: Controls) -> Self {
        Self {
            desktop,
            display,
            middle: display.area(part(place.area, MIDDLE)),
            edges: place.area,
            controls,
            touches: Touches::now(),
            rests_until: None,
            trail: Trail::new(Instant::now()),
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
        let scroller = &self.desktop.scroller;
        let speed = scroller.change(to, None);
        if let Some(speed) = speed.filter(|speed| *speed != 0) {
            scroller.tell(&mut scroller.state(), Motion::Page { speed });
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
        let Some(Sight { way, .. }) = sight else {
            self.failures += 1;
            return (self.failures >= MAX_FAILURES).then_some(Why::Gone);
        };
        self.failures = 0;
        let glance = || (self.desktop.scroller.lookout.glance)(self.display.id, self.middle);
        if self.trail.follow(way, Instant::now(), glance) {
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
    let was_on = desktop.scroller.take_interrupted() == Some(Motion::Feed);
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
        let (id, orders) = desktop.scroller.begin(Motion::Feed);
        let scroller = Arc::clone(&desktop.scroller);
        tokio::spawn(async move {
            let why = show.go_on(orders).await;
            scroller.end(id, why);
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
    /// When the user has done something with this one, such as pressing a button next to it.
    touched: Option<Instant>,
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
            touched: None,
        }
    }

    /// Watches the same one from its beginning.
    fn restart(&mut self) {
        let touched = self.touched;
        *self = Self { touched, ..Self::new(self.address.take()) };
    }

    /// Nobody has seen it until `at`, so everything before that says nothing.
    fn skip(&mut self, at: f32) {
        (self.progress, self.clip, self.looked) = (Progress::default(), self.clip.again(), at);
    }

    /// Returns whether the user does something with it right now.
    fn is_theirs(&self) -> bool {
        self.touched.is_some_and(|touched| touched.elapsed() < HANDS_ON)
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
        // All of these sites have it in the middle, higher than wide.
        let spot = part(place.area, [40, 12, 60, 70]);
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
                    self.video.touched = None;
                }
                () = sleep(Duration::from_secs_f32(LOOK)) => {}
            }
            if self.desktop.kill.is_stale(self.generation) {
                return Why::Cut;
            }
            if heard.elapsed() > LONGEST {
                return Why::Late;
            }
            self.notice_user();
            match self.look().await {
                Now::Plays => {}
                Now::Gone => return Why::Gone,
                Now::Over if self.video.is_theirs() || !self.may_step().await => {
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

    /// Notices what the user does with the video that plays. It is theirs for a moment then.
    fn notice_user(&mut self) {
        let now = Touches::now();
        let before = std::mem::replace(&mut self.touches, now);
        // In another window it has nothing to do with this one.
        if now == before || !self.is_in_front {
            return;
        }
        let has_address = self.video.address.as_deref().is_some_and(has_own_address);
        if !has_address && (now.keys, now.scrolls) != (before.keys, before.scrolls) {
            // They may have gone to another one, and nothing says so.
            self.video = Video::new(self.video.address.take());
        } else {
            self.video.touched = Some(Instant::now());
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
            if is_in_front && !self.is_in_front {
                // Somebody has just come back to it.
                self.video.touched = Some(Instant::now());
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
        let at = self.video.since.elapsed().as_secs_f32();
        if !self.is_in_front {
            // Something else is there now, and that says nothing about the video.
            self.video.skip(at);
        }
        if !self.is_in_front || Instant::now() < self.video.since {
            return Now::Plays;
        }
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
        has_posts: false,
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

    /// Looks at a page again and again, and returns whether it has moved each time. In each picture,
    /// so many parts are different from the last one, or there is none.
    fn follow(way: Way, changes: Option<usize>, looks: u32) -> Vec<bool> {
        let start = Instant::now();
        let mut trail = Trail::new(start);
        let look = |look: u32| {
            let shade = u8::from(look % 2 == 1);
            let glance = || {
                changes.map(|changes| {
                    std::array::from_fn(|part| if part < changes { shade } else { 0 })
                })
            };
            trail.follow(way, start + PROGRESS * look, glance)
        };
        (1..=looks).map(look).collect()
    }

    #[test]
    fn a_page_ends_whatever_moves_in_it() {
        let whole = GRID * GRID;
        // An advertisement, next to text that stands still.
        assert_eq!(follow(Way::SeemsToStand, Some(20), 5), [false; 5]);
        assert_eq!(follow(Way::SeemsToStand, Some(0), 5), [false; 5]);
        assert_eq!(follow(Way::SeemsToStand, None, 5), [false; 5]);
        // The scroll bar is always right, so nobody has to look.
        assert_eq!(follow(Way::Stands, Some(whole), 5), [false; 5]);
        // Something is in front of the page, and behind that it glides. A video looks the same.
        let looks = follow(Way::SeemsToStand, Some(whole), 400);
        let doubted = usize::try_from(DOUBT.as_millis() / PROGRESS.as_millis()).unwrap();
        assert!(!looks[0], "there is nothing to compare with yet");
        assert!(looks[1..doubted].iter().all(|moves| *moves));
        assert!(looks[doubted..].iter().all(|moves| !moves), "not for an hour");
        // Some applications say nothing about what is in them.
        assert_eq!(follow(Way::Unclear, Some(3), 3), [false, true, true]);
        assert_eq!(follow(Way::Unclear, Some(0), 3), [false; 3]);
        assert_eq!(follow(Way::Unclear, None, 3), [true; 3]);
        assert_eq!(follow(Way::Moves, None, 3), [true; 3]);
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
    }

    #[test]
    fn a_video_that_nobody_has_seen_for_a_while_is_not_over() {
        let mut video = Video::new(None);
        assert!(!watch(&mut video, 0.0, 10.0, true));
        // The user was somewhere else, for longer than any of these videos takes.
        video.skip(600.0);
        assert!(!watch(&mut video, 600.0, 615.0, true));
        assert!(watch(&mut video, 615.0, 640.0, true));
        // They have paused it before that, so it is no photo.
        let mut video = Video::new(None);
        assert!(!watch(&mut video, 0.0, 8.0, true) && !watch(&mut video, 8.0, 12.0, false));
        video.skip(42.0);
        assert!(!watch(&mut video, 42.0, 200.0, false));
        assert!(watch(&mut Video::new(None), 0.0, 12.0, false), "and this one is");
    }

    #[test]
    fn pictures_show_the_middle_of_a_page() {
        assert_eq!(part([0, 0, 1000, 800], MIDDLE), [350, 240, 650, 600]);
        assert_eq!(part([100, 50, 300, 250], [40, 12, 60, 70]), [180, 74, 220, 190]);
        assert_eq!(part([-1440, 0, 0, 900], [0, 0, 100, 100]), [-1440, 0, 0, 900]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_video_is_theirs_only_for_a_moment() {
        let mut video = Video { touched: Some(Instant::now()), ..Video::new(None) };
        // A short one plays again until they are done.
        video.restart();
        assert!(video.is_theirs() && video.share.is_none());
        assert!(!Video::new(None).is_theirs(), "the next one is not");
        tokio::time::advance(HANDS_ON).await;
        assert!(!video.is_theirs());
    }

    #[tokio::test]
    async fn only_what_somebody_has_interrupted_goes_on() {
        let scroller = Scroller::new(lookout());
        let page = Motion::Page { speed: -60 };
        let (id, _orders) = scroller.begin(page);
        scroller.interrupt();
        scroller.end(id, Why::Cut);
        // They take a breath, and nothing scrolls any more.
        scroller.interrupt();
        assert_eq!(scroller.take_interrupted(), Some(page));
        assert_eq!(scroller.take_interrupted(), None, "only once");
        // Whoever says "stop" does not want it back.
        let (id, _orders) = scroller.begin(page);
        scroller.interrupt();
        scroller.end(id, Why::Cut);
        scroller.forget();
        assert_eq!(scroller.take_interrupted(), None);
        // And without that, it was the kill switch.
        let (id, _orders) = scroller.begin(page);
        scroller.end(id, Why::Cut);
        assert_eq!(scroller.take_interrupted(), None);
    }

    #[test]
    fn a_page_goes_on_the_way_it_went() {
        let scroller = Scroller::new(lookout());
        assert_eq!(scroller.change(Scrolling::Slower, Some(-30)), Some(-15));
        assert_eq!(scroller.change(Scrolling::Stop, None), Some(0));
        // That means nothing for a page, so it leaves no trace.
        assert_eq!(scroller.change(Scrolling::Next, Some(-30)), None);
        assert_eq!(scroller.change(Scrolling::Go, None), Some(15));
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
        let page = Motion::Page { speed: 30 };
        let (first, mut orders) = scroller.begin(page);
        let (second, _waiting) = scroller.begin(page);
        assert!(orders.recv().await.is_none(), "the first one has to end");
        let shown = [(Some(page), None), (Some(page), None)];
        scroller.end(first, Why::Gone);
        assert_eq!(*told.lock().unwrap(), shown, "another one goes on in its place");
        assert!(scroller.running().is_some());
        assert_eq!(scroller.change(Scrolling::Fast, None), Some(240));
        scroller.end(second, Why::End);
        assert_eq!(told.lock().unwrap()[2..], [(None, Why::End.note())]);
        assert!(scroller.running().is_none());
        assert_eq!(scroller.change(Scrolling::Go, None), Some(240), "it remembers the pace");
    }
}
