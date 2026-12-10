//! A video playing in place, over its card: starting it, telling the
//! player where the card was laid out, and stopping it when the card goes.
//!
//! One plays at a time, and only a video that is playing has a player: a
//! web view costs a browser's processes, and a paused one costs them too.
//! Paused or over, the player is let go of after [`GRACE`] (time enough to
//! change one's mind), and the card shows its still with the play mark;
//! where the video stood and how fast it ran are kept, and a press plays it
//! on from there in a new player. Scrolled out of sight or with the window
//! minimised, it is paused first, so that moment is known. Under a menu or
//! a dialog it is hidden and plays on, for its sound.
//!
//! It stops for good when its close control is pressed, when the
//! conversation it is in is left, when its message goes, when the
//! connection does, and once it has been paused or over for
//! [`KEPT_PAUSED`]: the card is then a card again.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, Context, Corners, DispatchPhase, IntoElement, MouseDownEvent, ParentElement,
    SharedString, Styled, Task, Window, canvas, deferred, div, prelude::*, px,
};

use super::Shell;
use super::kit::{Button, Emphasis, Size};
use crate::embed::youtube;
use crate::engine::{Connection, Conversation};
use crate::player::{Moment, Page, Said, Stage};

/// How long a video that is paused or over is remembered, its player let
/// go of long before.
const KEPT_PAUSED: Duration = Duration::from_secs(5 * 60);

/// How long a video that is paused or over keeps its player: a pause and
/// a press on play again within it does not make a new one.
pub(super) const GRACE: Duration = Duration::from_millis(1500);

/// Which message a video plays on: by its name where the server gave it
/// one, so that earlier messages arriving do not move it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    Named(SharedString),
    At(usize),
}

/// The video playing, and its player.
pub(super) struct Playing {
    /// The video's eleven-letter name.
    id: SharedString,
    conversation: Option<Conversation>,
    message: Key,
    /// The player, while there is one: none once it was let go of, when
    /// the card shows its still and a press plays it on.
    live: Option<Live>,
    /// Shown over the whole window rather than on its card.
    large: bool,
    /// Where it stood and how fast it ran when it last paused: where it
    /// plays on from.
    moment: Moment,
    /// Lets the player go once it has rested long enough, and the video
    /// later; dropped, it does neither.
    resting: Option<Task<()>>,
}

/// A player, and what hears its page.
struct Live {
    stage: Rc<RefCell<Stage>>,
    /// Hears what the page says, for as long as the player lives.
    _hearing: Task<()>,
}

impl Shell {
    /// Play the video `id` of message `index` on its card: in place where
    /// the reader has let `YouTube` in, else after asking; in the browser
    /// where nothing plays in place.
    pub(super) fn play_video(
        &mut self,
        index: usize,
        id: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trusted = self.trusts_youtube();
        let embeds = &mut self.panels.embeds;
        if !embeds.screens.plays_in_place() {
            self.follow_link(youtube::watch(&id).into(), cx);
            return;
        }
        if !embeds.lets_in_video(&id, trusted) {
            embeds.asking_play = Some(index);
            cx.notify();
            return;
        }
        embeds.asking_play = None;
        if embeds
            .playing
            .as_ref()
            .is_some_and(|playing| playing.id == id)
        {
            return;
        }
        self.stop_video(cx);
        let Some(live) = self.open_player(Page::of(&id), window, cx) else {
            return;
        };
        let message = match self
            .messages
            .get(index)
            .and_then(|message| message.id.clone())
        {
            Some(name) => Key::Named(name),
            None => Key::At(index),
        };
        self.panels.embeds.playing = Some(Playing {
            id,
            conversation: self.open,
            message,
            live: Some(live),
            large: false,
            moment: Moment::START,
            resting: None,
        });
        cx.notify();
    }

    /// A player for `page` over `window`, hidden until placed; none where
    /// there is no web view to show it in, and the video goes to the
    /// browser instead.
    fn open_player(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Live> {
        let (tell, told) = async_channel::unbounded();
        let screen = match self.panels.embeds.screens.open(&page, window, tell) {
            Ok(screen) => screen,
            Err(error) => {
                tracing::warn!(%error, "the video cannot play here");
                self.follow_link(youtube::watch(&page.id).into(), cx);
                return None;
            }
        };
        let mut stage = Stage::new(screen);
        // The keyboard stays with the client until the player is clicked.
        stage.release_keys();
        let hearing = cx.spawn(async move |shell, cx| {
            while let Ok(said) = told.recv().await {
                let heard = shell.update(cx, |shell, cx| shell.heard(said, cx));
                if heard.is_err() {
                    break;
                }
            }
        });
        Some(Live {
            stage: Rc::new(RefCell::new(stage)),
            _hearing: hearing,
        })
    }

    /// Whether `YouTube`'s host is trusted.
    pub(super) fn trusts_youtube(&self) -> bool {
        self.panels
            .links
            .trusted
            .iter()
            .any(|host| host == "www.youtube.com")
    }

    /// Stop the video playing, if one is, and give back what it held.
    pub(super) fn stop_video(&mut self, cx: &mut Context<Self>) {
        if let Some(playing) = self.panels.embeds.playing.take() {
            if let Some(live) = &playing.live {
                live.stage.borrow_mut().release_keys();
            }
            drop(playing);
            crate::trim::soon(cx);
            cx.notify();
        }
    }

    /// Show the video over the whole window, or back on its card.
    pub(super) fn enlarge_video(&mut self, large: bool, cx: &mut Context<Self>) {
        if let Some(playing) = self.panels.embeds.playing.as_mut() {
            playing.large = large;
            cx.notify();
        }
    }

    /// Shrink the enlarged video back onto its card; whether there was one.
    pub(crate) fn shrink_video(&mut self, cx: &mut Context<Self>) -> bool {
        let large = self
            .panels
            .embeds
            .playing
            .as_ref()
            .is_some_and(|playing| playing.large);
        if large {
            self.enlarge_video(false, cx);
        }
        large
    }

    /// The page said how the video stands. Paused or over, the player
    /// holds less, and is let go of if it stays so.
    fn heard(&mut self, said: Said, cx: &mut Context<Self>) {
        let Some(playing) = self.panels.embeds.playing.as_mut() else {
            return;
        };
        match said {
            Said::Failed => {
                let watch = youtube::watch(&playing.id);
                self.stop_video(cx);
                self.follow_link(watch.into(), cx);
                return;
            }
            // Enlarged, there is no conversation under it to scroll.
            Said::Wheel(_) if playing.large => return,
            #[expect(clippy::cast_precision_loss, reason = "a few hundred pixels")]
            Said::Wheel(down) => {
                self.rows.scroll_by(px(down as f32));
                cx.notify();
                return;
            }
            // Out of sight: paused, so where it stood is known, and then
            // let go of as any paused one is.
            Said::Minimised => {
                if let Some(live) = &playing.live {
                    live.stage.borrow_mut().pause();
                }
                return;
            }
            Said::Playing | Said::Paused(_) | Said::Ended => {}
        }
        match said {
            Said::Paused(moment) => playing.moment = moment,
            Said::Ended => playing.moment = Moment::START,
            _ => {}
        }
        let resting = said != Said::Playing;
        if let Some(live) = &playing.live {
            live.stage.borrow_mut().rest(resting);
        }
        playing.resting = resting.then(|| {
            let executor = cx.background_executor().clone();
            cx.spawn(async move |shell, cx| {
                executor.timer(GRACE).await;
                let _ = shell.update(cx, Self::let_player_go);
                executor.timer(KEPT_PAUSED.saturating_sub(GRACE)).await;
                let _ = shell.update(cx, Self::stop_video);
            })
        });
    }

    /// Let go of the paused player: its web view and every process of it.
    /// The card shows its still, and a press plays it on.
    fn let_player_go(&mut self, cx: &mut Context<Self>) {
        if let Some(playing) = self.panels.embeds.playing.as_mut()
            && let Some(live) = playing.live.take()
        {
            live.stage.borrow_mut().release_keys();
            drop(live);
            playing.large = false;
            crate::trim::soon(cx);
            cx.notify();
        }
    }

    /// The video's card was not drawn in a frame: scrolled out of sight.
    /// A playing video is paused, and its player let go of as any paused
    /// one is.
    fn video_unseen(&mut self) {
        if let Some(playing) = self.panels.embeds.playing.as_ref()
            && playing.resting.is_none()
            && let Some(live) = &playing.live
        {
            live.stage.borrow_mut().pause();
        }
    }

    /// Play on from a pause: the same player within [`GRACE`], else a new
    /// one from where the video stood.
    pub(super) fn play_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(playing) = self.panels.embeds.playing.as_ref() else {
            return;
        };
        if let Some(live) = &playing.live {
            live.stage.borrow_mut().play_on();
            cx.notify();
            return;
        }
        let page = Page::of(&playing.id).from(playing.moment);
        let Some(live) = self.open_player(page, window, cx) else {
            self.stop_video(cx);
            return;
        };
        if let Some(playing) = self.panels.embeds.playing.as_mut() {
            playing.live = Some(live);
            playing.resting = None;
        }
        cx.notify();
    }

    /// Whether the video on message `index` has no player now: its card
    /// shows the still, and a press plays it on.
    pub(super) fn video_tucked(&self, index: usize) -> bool {
        self.panels.embeds.playing.as_ref().is_some_and(|playing| {
            playing.live.is_none() && self.playing_index(playing) == Some(index)
        })
    }

    /// Whether the video plays on message `index`'s card, and over the
    /// whole window or not.
    pub(super) fn video_at(&self, index: usize) -> Option<bool> {
        let playing = self.panels.embeds.playing.as_ref()?;
        (self.playing_index(playing) == Some(index)).then_some(playing.large)
    }

    /// The index of the message `playing` plays on, while it is there.
    fn playing_index(&self, playing: &Playing) -> Option<usize> {
        match &playing.message {
            Key::Named(name) => self
                .messages
                .iter()
                .position(|message| message.id.as_ref() == Some(name)),
            // Without a name, it is the message at that place while that
            // message still links the video.
            Key::At(index) => self
                .messages
                .get(*index)
                .is_some_and(|message| message.html.contains(playing.id.as_ref()))
                .then_some(*index),
        }
    }

    /// Where the player goes, drawn on its stage: the player is put where
    /// this was laid out, once everything that can hold it is.
    pub(super) fn video_stage(&self) -> Option<AnyElement> {
        let stage = Rc::clone(&self.panels.embeds.playing.as_ref()?.live.as_ref()?.stage);
        let seen = Rc::clone(&stage);
        Some(
            div()
                .absolute()
                .size_full()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            seen.borrow_mut().seen(bounds, window.content_mask().bounds);
                        },
                        move |bounds, (), window, _| {
                            // A screen rendering off screen is drawn here, by the
                            // client; one the system composes lies over this instead.
                            if let Some(frame) = stage.borrow_mut().frame() {
                                let _ = window.paint_image(
                                    bounds,
                                    bounds,
                                    Corners::default(),
                                    frame,
                                    0,
                                    false,
                                );
                            }
                            // A press anywhere in the client gives it the keyboard
                            // back from the player.
                            let keys = Rc::clone(&stage);
                            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, _| {
                                if phase == DispatchPhase::Capture {
                                    keys.borrow_mut().release_keys();
                                }
                            });
                        },
                    )
                    .size_full(),
                )
                // Nothing: but it keeps a conversation scrolled under the
                // player off a scroll layer, whose tiles would move the
                // card without laying it out again, and the player with it.
                .child(deferred(div()))
                .into_any_element(),
        )
    }

    /// What stands over the window for the video: the video enlarged, and
    /// after it the watch that places the player once everything that can
    /// hold it is laid out. Stops it first if its card is gone for good.
    pub(super) fn video_layer(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let gone = self.panels.embeds.playing.as_ref().is_some_and(|playing| {
            playing.conversation != self.open
                || self.snapshot.connection != Connection::Connected
                || self.playing_index(playing).is_none()
        });
        if gone {
            self.stop_video(cx);
        }
        let screens = Rc::clone(&self.panels.embeds.screens);
        let playing = self.panels.embeds.playing.as_ref();
        if playing.is_none() && !screens.unsettled() {
            return Vec::new();
        }
        let stage = playing
            .and_then(|playing| playing.live.as_ref())
            .map(|live| Rc::clone(&live.stage));
        let shell = cx.weak_entity();
        let watch = canvas(
            move |_, window, cx| {
                if let Some(stage) = stage
                    && stage.borrow_mut().settle(window)
                {
                    // Out of sight: told once this frame is drawn, not while
                    // the shell is.
                    cx.defer(move |cx| {
                        let _ = shell.update(cx, |shell, _| shell.video_unseen());
                    });
                }
                // After the player is placed: what that moved reaches the
                // system in this frame.
                screens.settle(window);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element();
        let large = playing
            .is_some_and(|playing| playing.large)
            .then(|| self.large_video(cx));
        large.into_iter().chain([watch]).collect()
    }

    /// The video over the whole window, with the way back.
    fn large_video(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("video-large")
            .debug_selector(|| "video-large".to_owned())
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::black().opacity(0.9))
            .flex()
            .flex_col()
            .p(px(16.0))
            .gap(px(10.0))
            .child(
                div().flex().justify_end().child(
                    Button::new("video-shrink", "Back to the conversation")
                        .size(Size::Small)
                        .emphasis(Emphasis::Contained)
                        .on_click(cx.listener(|shell, _, _, cx| shell.enlarge_video(false, cx))),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .bg(gpui::black())
                    .children(self.video_stage()),
            )
            .into_any_element()
    }

    /// The surface what floats over the window is drawn on while a video
    /// plays, above it.
    pub(super) fn video_overlay(&self) -> Option<gpui::CompositionSurfaceId> {
        self.panels
            .embeds
            .playing
            .as_ref()?
            .live
            .as_ref()?
            .stage
            .borrow()
            .overlay()
    }

    /// The video playing, for the tests.
    #[cfg(test)]
    pub(super) fn video_playing(&self) -> Option<&str> {
        Some(self.panels.embeds.playing.as_ref()?.id.as_ref())
    }
}
