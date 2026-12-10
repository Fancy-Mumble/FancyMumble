//! The sheet turned to changing the channel, as the web UI's sheet in edit
//! mode: its look - an icon and a banner, each picked, cropped and kept in
//! the description - its name, and its description, written as it will be
//! read.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement,
    Styled, Window, div, prelude::*, px,
};

use super::super::Shell;
use super::super::cropper::{Cropper, Done};
use super::super::kit::{Button, Emphasis, IconButton, RichField, TextBox, Tone, icon};
use super::super::rich_text::Prose;
use super::super::text_input::TextInput;
use super::{Look, Raw, RawBanner, caps, compose, state};
use crate::engine::{Action, ChannelId};
use crate::theme::Theme;
use crate::words::t;

/// What a picked picture is cut to, and the most it may weigh once made:
/// tighter than a profile's, because both travel inside the description
/// with its text, under the server's limit for the whole of it.
const ICON: ((u32, u32), usize) = ((128, 128), 32_000);
const BANNER: ((u32, u32), usize) = ((640, 176), 64_000);

/// The sheet while the channel is being changed.
pub(in crate::ui) struct Editing {
    name: Entity<TextInput>,
    text: Entity<TextInput>,
    /// The look being made, as written and as drawn.
    raw: Raw,
    pub(super) look: Look,
    /// The picture being cut, while one is.
    pub(super) cropping: Option<Entity<Cropper>>,
}

/// Which picture a pick is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Icon,
    Banner,
}

/// Turn the sheet of `channel` to changing it, from what it is now.
pub(super) fn start(
    shell: &mut Shell,
    channel: ChannelId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = shell
        .snapshot
        .channels
        .iter()
        .find(|known| known.id == channel)
        .map(|known| known.name.to_string())
        .unwrap_or_default();
    let Some(sheet) = state(shell) else {
        return;
    };
    let body = sheet.body.clone();
    let name = cx.new(|cx| {
        let mut field = TextInput::new(t!("Name"), cx);
        field.set_text(name);
        field
    });
    let text = cx.new(|cx| {
        let mut field = TextInput::new(t!("Channel description..."), cx).rich();
        field.set_html(&body);
        field
    });
    let focus = name.clone();
    sheet.editing = Some(Editing {
        name,
        text,
        raw: sheet.raw.clone(),
        look: sheet.look.clone(),
        cropping: None,
    });
    let handle = focus.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
    cx.notify();
}

/// The open sheet's edit, if it is being edited.
fn edit_of(shell: &mut Shell) -> Option<&mut Editing> {
    state(shell).and_then(|sheet| sheet.editing.as_mut())
}

/// Ask for a picture for `kind`, and cut it.
fn pick(shell: &mut Shell, kind: Kind, cx: &mut Context<Shell>) {
    // The file as it is: the cropper reads it.
    let whole: fn(&[u8]) -> Result<Vec<u8>, String> = |file| Ok(file.to_vec());
    match kind {
        Kind::Icon => shell.pick_picture(cx, whole, |shell, file, cx| {
            crop(shell, Kind::Icon, file, cx)
        }),
        Kind::Banner => {
            shell.pick_picture(cx, whole, |shell, file, cx| {
                crop(shell, Kind::Banner, file, cx)
            });
        }
    }
}

/// Open the cropper over `file`, for `kind`.
fn crop(shell: &mut Shell, kind: Kind, file: Vec<u8>, cx: &mut Context<Shell>) {
    let ((target, most), viewer) = (
        if kind == Kind::Icon { ICON } else { BANNER },
        cx.weak_entity(),
    );
    let done: Done = Rc::new(move |made, _, cx| {
        let _ = viewer.update(cx, |shell, cx| {
            if let Some(editing) = edit_of(shell) {
                editing.cropping = None;
                if let Some(made) = made {
                    editing.take(kind, &made);
                }
            }
            cx.notify();
        });
    });
    let cropper = cx.new(|cx| Cropper::new(file, target, most, done, cx));
    if let Some(editing) = edit_of(shell) {
        editing.cropping = Some(cropper);
    }
    cx.notify();
}

impl Editing {
    /// Keep `made` as the room's `kind` of picture.
    fn take(&mut self, kind: Kind, made: &[u8]) {
        let Some(uri) = crate::picture::data_uri(made) else {
            return;
        };
        let drawn = crate::picture::picture(made.to_vec()).map(Arc::new);
        match kind {
            Kind::Icon => {
                self.raw.icon = Some(uri);
                self.look.icon = drawn;
            }
            Kind::Banner => {
                let banner = self.raw.banner.get_or_insert_with(RawBanner::default);
                banner.image = Some(uri);
                self.look.banner = drawn;
            }
        }
    }

    /// Let go of the room's `kind` of picture; a banner goes with its colour.
    fn clear(&mut self, kind: Kind) {
        match kind {
            Kind::Icon => {
                self.raw.icon = None;
                self.look.icon = None;
            }
            Kind::Banner => {
                self.raw.banner = None;
                self.look.banner = None;
                self.look.banner_color = None;
            }
        }
    }
}

/// Send what changed, and turn the sheet back. Only what changed is sent:
/// a name or a description sent back as it was would rewrite it with
/// whatever this client last read.
fn save(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(super::super::Subject::Channel(channel)) =
        shell.info.as_ref().map(|info| info.subject)
    else {
        return;
    };
    let current = shell
        .snapshot
        .channels
        .iter()
        .find(|known| known.id == channel)
        .map(|known| known.name.to_string())
        .unwrap_or_default();
    let Some(sheet) = state(shell) else {
        return;
    };
    let Some(editing) = sheet.editing.take() else {
        return;
    };
    let name = editing.name.read(cx).text().to_owned();
    let name = (name != current).then_some(name);
    // The text as it was, unless it was changed: reading and writing it
    // again is not a change, though it may be written another way.
    let written = editing.text.read(cx).html();
    let body = if written == Prose::from_html(&sheet.body).to_html() {
        sheet.body.clone()
    } else {
        written
    };
    let unchanged = editing.raw == sheet.raw && body == sheet.body;
    let html = (!unchanged).then(|| compose(&editing.raw, &body));
    if name.is_none() && html.is_none() {
        cx.notify();
        return;
    }
    shell.engine.act(Action::ChangeChannel {
        channel,
        name,
        html: html.clone(),
    });
    // What was sent is what the sheet shows, before the server says so.
    if let Some(html) = html {
        shell.take_about(
            super::super::Subject::Channel(channel),
            Some(html.into()),
            cx,
        );
    }
    cx.notify();
}

/// The card the room is changed on, in place of its description.
pub(super) fn card(editing: &Editing, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let slots = div()
        .mt(px(8.0))
        .flex()
        .gap(px(10.0))
        .child(slot(Kind::Icon, editing, theme, cx))
        .child(slot(Kind::Banner, editing, theme, cx));
    let actions = div()
        .flex()
        .justify_end()
        .gap(px(8.0))
        .child(
            Button::new("channel-edit-cancel", t!("Cancel")).on_click(cx.listener(
                |shell, _, _, cx| {
                    if let Some(sheet) = state(shell) {
                        sheet.editing = None;
                    }
                    cx.notify();
                },
            )),
        )
        .child(
            Button::new("channel-edit-save", t!("Save"))
                .emphasis(Emphasis::Contained)
                .tone(Tone::Accent)
                .on_click(cx.listener(|shell, _, _, cx| save(shell, cx))),
        );
    super::card(&t!("Channel"), None, theme)
        .debug_selector(|| "channel-edit".to_owned())
        .gap(px(10.0))
        .child(div().child(label(&t!("Appearance"), theme)).child(slots))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label(&t!("Name"), theme))
                .child(TextBox::new(editing.name.clone()).named("channel-edit-name")),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label(&t!("Description"), theme))
                .child(
                    RichField::new("channel-edit-text", editing.text.clone())
                        .min_height(90.0)
                        .max_height(200.0),
                ),
        )
        .child(actions)
        .into_any_element()
}

/// A section's label inside the card.
fn label(text: &str, theme: &Theme) -> AnyElement {
    caps(text, 10.5, theme)
}

/// One picture of the room's look: a tile that picks it, which shows it
/// once picked, and under it its name and the way to let it go.
fn slot(kind: Kind, editing: &Editing, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let (id, what, width, picture, colour) = match kind {
        Kind::Icon => (
            "channel-edit-icon",
            t!("Icon"),
            56.0,
            editing.look.icon.clone(),
            None,
        ),
        Kind::Banner => (
            "channel-edit-banner",
            t!("Banner"),
            168.0,
            editing.look.banner.clone(),
            editing.look.banner_color,
        ),
    };
    let filled = picture.is_some() || colour.is_some();
    let accent = theme.c.accent;
    let tile = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(width))
        .h(px(56.0))
        .rounded(theme.skin.radius_md)
        .overflow_hidden()
        .cursor_pointer()
        .bg(colour.unwrap_or(theme.c.card2))
        .border_1()
        .border_dashed()
        .border_color(theme.c.line2)
        .hover(move |tile| tile.border_color(accent))
        .on_click(cx.listener(move |shell, _, _, cx| pick(shell, kind, cx)))
        .map(|tile| match picture {
            Some(picture) => tile.child(
                gpui::img(picture)
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover),
            ),
            None if filled => tile,
            None => tile.child(match kind {
                Kind::Icon => icon("hash", 20.0, theme.c.dim),
                Kind::Banner => icon("image", 18.0, theme.c.dim),
            }),
        });
    let clear = filled.then(|| {
        IconButton::new(
            if kind == Kind::Icon {
                "channel-edit-icon-clear"
            } else {
                "channel-edit-banner-clear"
            },
            "trash-2",
        )
        .size(18.0)
        .glyph_size(11.0)
        .tip(t!("Remove {{what}}", what = what.clone()))
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(editing) = edit_of(shell) {
                editing.clear(kind);
            }
            cx.notify();
        }))
    });
    div()
        .flex_none()
        .child(tile)
        .child(
            div()
                .mt(px(4.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme.c.dim)
                        .child(what),
                )
                .children(clear.map(|clear| div().ml_auto().child(clear))),
        )
        .into_any_element()
}
