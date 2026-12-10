//! A `YouTube` video's card: its still, its title, the play mark, and
//! what else can be done with it. While it plays in place, the player's
//! window lies over the still.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::Shell;
use super::embeds::{ROOM, Showing, Want};
use super::kit::{Button, Emphasis, IconButton, PlayMark};
use super::widgets::EMPHASIS;
use crate::embed::youtube;
use crate::engine::Preview;
use crate::theme::Theme;

/// How tall a video's still is on its card: 16 by 9 of the card's width.
const STAGE_HEIGHT: f32 = 236.0;

/// What a card shows of its video.
struct Video {
    index: usize,
    id: SharedString,
    still: Option<Arc<gpui::Image>>,
    title: SharedString,
    /// On the card, over the whole window, or not playing.
    playing: Option<bool>,
    /// Paused, and its player put away behind the still.
    tucked: bool,
}

impl Shell {
    /// The card of the video `id`, the first link of message `index`. The
    /// server's still and title where it sent them; else `YouTube`'s, once
    /// let in.
    pub(super) fn video_card(
        &mut self,
        index: usize,
        id: &SharedString,
        preview: Option<Arc<Preview>>,
        trusted: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (still_at, about_at) = (
            SharedString::from(youtube::still(id)),
            SharedString::from(youtube::about(id)),
        );
        let sent = preview.as_ref().and_then(|preview| preview.picture.clone());
        if sent.is_none() && self.panels.embeds.wants(&still_at, trusted) {
            self.fetch_embed(still_at.clone(), Want::Picture, cx);
            self.fetch_embed(about_at.clone(), Want::Title, cx);
        }
        let fetched = match self.panels.embeds.showing(&still_at, trusted) {
            Showing::Picture(still) => Some(still),
            _ => None,
        };
        let video = Video {
            index,
            id: id.clone(),
            still: sent.or(fetched),
            title: preview
                .and_then(|preview| preview.title.clone())
                .or_else(|| self.panels.embeds.title(&about_at))
                .unwrap_or_else(|| "YouTube video".into()),
            playing: self.video_at(index),
            tucked: self.video_tucked(index),
        };
        let let_in = self.panels.embeds.lets_in_video(id, trusted);
        // Not let in yet, the question stands in the middle of the still,
        // where the play mark would be: one press lets `YouTube` in and plays.
        let question = (!let_in).then(|| {
            let urls = vec![still_at, about_at];
            let id = id.clone();
            question(index, theme, cx, move |shell, window, cx| {
                shell.load_embeds(urls.clone(), cx);
                shell.play_video(index, id.clone(), window, cx);
            })
        });
        self.video(&video, question, theme, cx)
    }

    /// The card itself.
    fn video(
        &self,
        video: &Video,
        question: Option<AnyElement>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = video.index;
        div()
            .id(("embed-youtube", index))
            .debug_selector(move || format!("embed-youtube-{index}"))
            // Its own width, whatever else the message holds: the player
            // is laid over it at the size it is drawn.
            .w(px(ROOM.0))
            .max_w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(theme.skin.radius_md)
            .bg(theme.c.card)
            .border_1()
            .border_color(theme.c.line2)
            .child(self.video_still(video, question, cx))
            .child(
                div()
                    .pl(px(12.0))
                    .pr(px(6.0))
                    .pt(px(4.0))
                    .pb(px(9.0))
                    .flex()
                    .flex_col()
                    .child(
                        // What it is, and what can be done with it, on one
                        // row: the title has the row under it to itself.
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.c.muted)
                                    .child("YouTube"),
                            )
                            .child(video_actions(video, cx)),
                    )
                    .child(
                        div()
                            .truncate()
                            .pr(px(6.0))
                            .text_size(px(13.0))
                            .font_weight(EMPHASIS)
                            .text_color(theme.c.accent_text)
                            .child(video.title.clone()),
                    ),
            )
            .into_any_element()
    }

    /// The still, with the play mark over it; or, while the video plays
    /// on this card, the place its player lies over. Put away while
    /// paused, the still is back, and a press plays on. Not let in yet,
    /// `question` stands where the play mark would.
    fn video_still(
        &self,
        video: &Video,
        question: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let asks = question.is_some();
        let (index, id) = (video.index, video.id.clone());
        let on_card = video.playing == Some(false) && !video.tucked;
        div()
            .id(("embed-play", index))
            .debug_selector(move || format!("embed-play-{index}"))
            .relative()
            .w_full()
            .h(px(STAGE_HEIGHT))
            .bg(gpui::rgb(0x000a_0d14))
            .when_some(video.still.clone(), |stage, still| {
                stage.child(
                    gpui::img(crate::pictures::shown(&still, crate::pictures::Fit::Tile))
                        .absolute()
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover),
                )
            })
            .children(question)
            .when(video.playing.is_none() && !asks, |stage| {
                stage
                    .cursor_pointer()
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.play_video(index, id.clone(), window, cx);
                    }))
                    .child(PlayMark)
            })
            .when(video.tucked, |stage| {
                stage
                    .cursor_pointer()
                    .on_click(cx.listener(|shell, _, window, cx| shell.play_on(window, cx)))
                    .child(PlayMark)
            })
            .when(on_card, |stage| stage.children(self.video_stage()))
            .into_any_element()
    }
}

/// Whether to let `YouTube` in, asked in the middle of the still: Load
/// content, and what it does under it. `load` is what the button does.
fn question(
    index: usize,
    theme: &Theme,
    cx: &mut Context<Shell>,
    load: impl Fn(&mut Shell, &mut gpui::Window, &mut Context<Shell>) + 'static,
) -> AnyElement {
    div()
        .id(("embed-gate", index))
        .debug_selector(move || format!("embed-gate-{index}"))
        .absolute()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .child(
            Button::new("embed-load", "Load content")
                .selector(format!("embed-load-{index}"))
                .emphasis(Emphasis::Contained)
                .on_click(cx.listener(move |shell, _, window, cx| load(shell, window, cx))),
        )
        .child(
            div()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(theme.skin.radius_sm)
                .bg(gpui::black().opacity(0.6))
                .text_size(px(11.0))
                .text_color(gpui::white())
                .child("Loads and plays content from YouTube"),
        )
        .into_any_element()
}

/// What can be done with a video beside playing it: enlarge it while it
/// plays, and open it in the browser. A press on the video itself stops it.
fn video_actions(video: &Video, cx: &mut Context<Shell>) -> impl IntoElement {
    let index = video.index;
    let watch = SharedString::from(youtube::watch(&video.id));
    let playing = video.playing.is_some();
    div()
        .flex()
        .gap(px(2.0))
        .when(playing, |actions| {
            actions.child(
                IconButton::at("video-enlarge", index, "maximize-2")
                    .size(24.0)
                    .tip("Enlarge")
                    .on_click(cx.listener(|shell, _, _, cx| shell.enlarge_video(true, cx))),
            )
        })
        .child(
            IconButton::at("video-browser", index, "external-link")
                .size(24.0)
                .tip("Open in browser")
                .on_click(cx.listener(move |shell, _, _, cx| shell.follow_link(watch.clone(), cx))),
        )
}
