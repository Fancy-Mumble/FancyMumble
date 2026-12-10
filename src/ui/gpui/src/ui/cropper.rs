//! Choosing the part of a picture that is kept, as the web UI's
//! `ImageEditor` does with a rectangle: the picture under a frame of the
//! shape it is made at, dragged to place and zoomed with the wheel or the
//! slider, never so far that the frame shows past its edge. Apply makes
//! that part, at its size, as a JPEG small enough to carry.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Context, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels,
    Point, Render, ScrollEvent, Styled, Window, div, prelude::*, px,
};

use super::kit::{Button, Dialog, Emphasis, Slider, Tone, icon};
use crate::theme::ActiveTheme;
use crate::words::t;

/// The window the picture is moved in.
const VIEW: f32 = 380.0;
/// How much of the window's width the frame takes.
const FRAME: f32 = 0.9;
/// How many times the least zoom the most is.
const MOST: f32 = 5.0;
/// How much darker what is outside the frame is.
const SHADE: f32 = 0.55;

/// What becomes of a crop: the picture made, or `None` for cancelled.
pub(super) type Done = Rc<dyn Fn(Option<Vec<u8>>, &mut Window, &mut App)>;

/// The picture, once it has been read and turned upright.
struct Opened {
    /// What the frame is cut from.
    bytes: Arc<Vec<u8>>,
    shown: Arc<gpui::Image>,
    /// Its size, in its own pixels.
    natural: (f32, f32),
}

impl Opened {
    /// The picture [`crate::picture::upright`] made, ready to show.
    fn read((bytes, (width, height)): (Vec<u8>, (u32, u32))) -> Result<Self, String> {
        let shown = crate::picture::picture(bytes.clone())
            .ok_or_else(|| "the picture could not be shown".to_owned())?;
        #[expect(clippy::cast_precision_loss, reason = "a picture's side")]
        let natural = (width as f32, height as f32);
        Ok(Self {
            bytes: Arc::new(bytes),
            shown: Arc::new(shown),
            natural,
        })
    }
}

/// The cropper.
pub(super) struct Cropper {
    opened: Option<Opened>,
    /// What is made: its size, and the most bytes it may take.
    target: (u32, u32),
    most: usize,
    /// How many window pixels one of the picture's is, and the least that
    /// still covers the frame.
    zoom: f32,
    least: f32,
    /// Where the picture's top left corner stands in the window.
    at: (f32, f32),
    /// Where the pointer was when the picture was last moved, while it is
    /// held.
    held: Option<Point<Pixels>>,
    /// Whether Apply was pressed and the picture is being made.
    making: bool,
    done: Done,
}

impl Cropper {
    /// A cropper over the picture in `file`, making it at `target` in at
    /// most `most` bytes, and telling `done`.
    pub(super) fn new(
        file: Vec<u8>,
        target: (u32, u32),
        most: usize,
        done: Done,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |cropper, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { crate::picture::upright(&file) })
                .await;
            let _ = cropper.update(cx, |cropper, cx| {
                match read.and_then(Opened::read) {
                    Ok(opened) => cropper.open(opened),
                    Err(problem) => tracing::warn!("the picture could not be read: {problem}"),
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            opened: None,
            target,
            most,
            zoom: 1.0,
            least: 1.0,
            at: (0.0, 0.0),
            held: None,
            making: false,
            done,
        }
    }

    /// The frame, in the window: left, top, width, height.
    fn frame(&self) -> (f32, f32, f32, f32) {
        let width = VIEW * FRAME;
        #[expect(clippy::cast_precision_loss, reason = "a picture's side")]
        let height = width * (self.target.1 as f32 / self.target.0 as f32);
        ((VIEW - width) / 2.0, (VIEW - height) / 2.0, width, height)
    }

    /// Show `opened`, zoomed so it just covers the frame, in the middle.
    fn open(&mut self, opened: Opened) {
        let (left, top, width, height) = self.frame();
        let (across, down) = opened.natural;
        self.least = (width / across).max(height / down);
        self.zoom = self.least;
        self.at = (
            left + width / 2.0 - across * self.zoom / 2.0,
            top + height / 2.0 - down * self.zoom / 2.0,
        );
        self.opened = Some(opened);
    }

    /// `at` moved so the picture still covers the frame at `zoom`.
    fn clamped(&self, at: (f32, f32), zoom: f32) -> (f32, f32) {
        let Some(opened) = &self.opened else {
            return at;
        };
        let (left, top, width, height) = self.frame();
        let (across, down) = opened.natural;
        (
            at.0.max(left + width - across * zoom).min(left),
            at.1.max(top + height - down * zoom).min(top),
        )
    }

    /// Zoom to `zoom`, kept between the least and the most, about the
    /// frame's middle.
    fn zoom_to(&mut self, zoom: f32) {
        let zoom = zoom.clamp(self.least, self.least * MOST);
        let (left, top, width, height) = self.frame();
        let middle = (left + width / 2.0, top + height / 2.0);
        let under = (
            (middle.0 - self.at.0) / self.zoom,
            (middle.1 - self.at.1) / self.zoom,
        );
        self.at = self.clamped((middle.0 - under.0 * zoom, middle.1 - under.1 * zoom), zoom);
        self.zoom = zoom;
    }

    /// The part of the picture inside the frame, in its own pixels.
    fn crop(&self) -> [f32; 4] {
        let (left, top, width, height) = self.frame();
        [
            (left - self.at.0) / self.zoom,
            (top - self.at.1) / self.zoom,
            width / self.zoom,
            height / self.zoom,
        ]
    }

    fn on_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.held = Some(event.position);
        cx.stop_propagation();
    }

    fn on_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.held else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.held = None;
            return;
        }
        let moved = event.position - from;
        self.held = Some(event.position);
        self.at = self.clamped(
            (
                self.at.0 + f32::from(moved.x),
                self.at.1 + f32::from(moved.y),
            ),
            self.zoom,
        );
        cx.notify();
    }

    fn on_wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        // A turn away from the reader zooms in, as a browser's wheel does.
        let turned = f32::from(event.delta.pixel_delta(px(20.0)).y);
        self.zoom_to(self.zoom * (1.0 + turned * 0.001));
        cx.stop_propagation();
        cx.notify();
    }

    /// Make the framed part and say so.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = &self.opened else {
            return;
        };
        if self.making {
            return;
        }
        self.making = true;
        let (bytes, crop, target, most) = (
            Arc::clone(&opened.bytes),
            self.crop(),
            self.target,
            self.most,
        );
        let window_handle = window.window_handle();
        cx.spawn(async move |cropper, cx| {
            let made = cx
                .background_executor()
                .spawn(async move { crate::picture::cropped(&bytes, crop, target, most) })
                .await;
            let Ok(done) = cropper.update(cx, |cropper, cx| {
                cropper.making = false;
                cx.notify();
                Rc::clone(&cropper.done)
            }) else {
                return;
            };
            match made {
                Ok(made) => {
                    let _ = window_handle.update(cx, |_, window, cx| done(Some(made), window, cx));
                }
                Err(problem) => tracing::warn!("the picture could not be cropped: {problem}"),
            }
        })
        .detach();
    }
}

impl Render for Cropper {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = ActiveTheme::get(cx);
        let (left, top, width, height) = self.frame();
        let shade = gpui::hsla(0.0, 0.0, 0.0, SHADE);
        let mut view = div()
            .id("cropper-view")
            .debug_selector(|| "cropper-view".to_owned())
            .relative()
            .flex_none()
            .w(px(VIEW))
            .h(px(VIEW))
            .overflow_hidden()
            .rounded(px(8.0))
            .bg(gpui::rgb(0x000a_0a0a))
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|cropper, _, _, _| cropper.held = None),
            )
            .on_scroll(cx.listener(Self::on_wheel));
        if let Some(opened) = &self.opened {
            view = view.child(
                gpui::img(Arc::clone(&opened.shown))
                    .absolute()
                    .left(px(self.at.0))
                    .top(px(self.at.1))
                    .w(px(opened.natural.0 * self.zoom))
                    .h(px(opened.natural.1 * self.zoom)),
            );
        }
        // Everything outside the frame, darkened: above it, below it, and
        // either side of it.
        let band = |l: f32, t: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(px(l))
                .top(px(t))
                .w(px(w))
                .h(px(h))
                .bg(shade)
        };
        view = view
            .child(band(0.0, 0.0, VIEW, top))
            .child(band(0.0, top + height, VIEW, VIEW - top - height))
            .child(band(0.0, top, left, height))
            .child(band(left + width, top, VIEW - left - width, height))
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(6.0))
                    .border(px(1.5))
                    .border_color(gpui::hsla(0.0, 0.0, 1.0, 0.5)),
            );
        let at = (self.zoom - self.least) / (self.least * (MOST - 1.0));
        let zoom = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(icon("search", 16.0, theme.c.muted))
            .child(
                div()
                    .flex_1()
                    .child(Slider::new("cropper-zoom", at).on_change(cx.listener(
                        |cropper, at: &f32, _, cx| {
                            // In steps of a twentieth of the least, as the
                            // web UI's slider moves.
                            let step = cropper.least * 0.05;
                            let zoom = cropper.least * (1.0 + at * (MOST - 1.0));
                            cropper.zoom_to((zoom / step).round() * step);
                            cx.notify();
                        },
                    ))),
            );
        let actions = div()
            .flex()
            .justify_end()
            .gap(px(10.0))
            .child(
                Button::new("cropper-cancel", t!("Cancel")).on_click(cx.listener(
                    |cropper, _, window, cx| {
                        let done = Rc::clone(&cropper.done);
                        done(None, window, cx);
                    },
                )),
            )
            .child(
                Button::new("cropper-apply", t!("Apply"))
                    .emphasis(Emphasis::Contained)
                    .tone(Tone::Accent)
                    .disabled(self.opened.is_none() || self.making)
                    .on_click(cx.listener(|cropper, _, window, cx| cropper.apply(window, cx))),
            );
        let done = Rc::clone(&self.done);
        Dialog::new("cropper")
            .title(t!("Crop Banner"))
            .veil(0.6)
            .on_dismiss(move |_, window, cx| done(None, window, cx))
            .p(px(24.0))
            .gap(px(16.0))
            .child(view)
            .child(zoom)
            .child(actions)
    }
}
