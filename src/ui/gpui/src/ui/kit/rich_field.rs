//! A field that writes what is typed as it will be read, boxed as the web
//! UI's `RichTextField` with its default tools: a strip of buttons - bold,
//! italic, underline and a colour - over the field, each doing to what is
//! selected (or to what is typed next) what it says.
//!
//! ```ignore
//! RichField::new("channel-description", field).min_height(90.0).max_height(200.0)
//! ```

use gpui::{
    AnyElement, App, ElementId, Entity, Focusable as _, Hsla, IntoElement, ParentElement,
    RenderOnce, SharedString, Styled, Window, deferred, div, prelude::*, px,
};

use super::super::rich_text::Tool;
use super::super::text_input::TextInput;
use super::{Sheet, icon};
use crate::theme::{ActiveTheme, Theme};
use crate::words::t;

/// The colours offered, in the web UI's order.
pub(crate) const SWATCHES: [[u8; 3]; 12] = [
    [0xff, 0xff, 0xff],
    [0xcc, 0xcc, 0xcc],
    [0x99, 0x99, 0x99],
    [0xff, 0x4d, 0x4d],
    [0xff, 0x99, 0x33],
    [0xff, 0xcc, 0x00],
    [0x66, 0xcc, 0x66],
    [0x33, 0xbb, 0xff],
    [0x99, 0x66, 0xff],
    [0xff, 0x66, 0xcc],
    [0x41, 0xb4, 0xf9],
    [0x00, 0xff, 0xaa],
];

/// A colour as red, green and blue, as the window draws it.
pub(crate) fn ink([r, g, b]: [u8; 3]) -> Hsla {
    gpui::rgb(u32::from_be_bytes([0, r, g, b])).into()
}

/// Whether the colours are open, kept from one frame to the next.
#[derive(Default)]
struct Open(bool);

/// The field and its strip.
#[derive(IntoElement)]
pub(crate) struct RichField {
    id: &'static str,
    field: Entity<TextInput>,
    min_height: Option<f32>,
    max_height: Option<f32>,
}

impl RichField {
    /// `field`, which should be a rich one, under its strip; `id` names the
    /// buttons `<id>-bold`, `<id>-italic`, `<id>-underline`, `<id>-colour`.
    pub(crate) fn new(id: &'static str, field: Entity<TextInput>) -> Self {
        Self {
            id,
            field,
            min_height: None,
            max_height: None,
        }
    }

    /// The least the text takes, empty.
    pub(crate) fn min_height(mut self, height: f32) -> Self {
        self.min_height = Some(height);
        self
    }

    /// The most the text takes before it scrolls.
    pub(crate) fn max_height(mut self, height: f32) -> Self {
        self.max_height = Some(height);
        self
    }
}

/// Give `field` the keyboard back: a button is pressed without the text
/// losing its place.
fn refocus(field: &Entity<TextInput>, window: &mut Window, cx: &mut App) {
    let handle = field.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
}

/// A button on the strip: pressed where `on`.
fn tool_button(
    id: SharedString,
    says: SharedString,
    on: bool,
    glyph: AnyElement,
    theme: &Theme,
    click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let selector = id.clone();
    div()
        .id(ElementId::Name(id))
        .debug_selector(move || selector.to_string())
        .flex_none()
        .w(px(26.0))
        .h(px(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.skin.radius_sm)
        .cursor_pointer()
        .text_color(if on {
            theme.c.accent_text
        } else {
            theme.c.muted
        })
        .when(on, |button| button.bg(theme.c.accent_soft))
        .when(!on, |button| {
            let hover = theme.c.hover;
            button.hover(move |button| button.bg(hover))
        })
        .tooltip(super::keyed_tip(says, None::<SharedString>))
        .on_click(move |_, window, cx| click(window, cx))
        .child(glyph)
}

impl RichField {
    /// The strip: bold, italic, underline and the colour, each pressed
    /// where what it sets is on.
    fn strip(&self, open: &Entity<Open>, theme: &Theme, cx: &App) -> gpui::Div {
        let is_open = open.read(cx).0;
        let (pressed, colour) = {
            let field = self.field.read(cx);
            (
                [Tool::Bold, Tool::Italic, Tool::Underline].map(|tool| field.tool_on(tool)),
                field.colour(),
            )
        };
        let id = self.id;
        let toggle = |tool: Tool| {
            let field = self.field.clone();
            move |window: &mut Window, cx: &mut App| {
                field.update(cx, |field, cx| field.toggle_tool(tool, cx));
                refocus(&field, window, cx);
            }
        };
        let ink_of = |on: bool| {
            if on {
                theme.c.accent_text
            } else {
                theme.c.muted
            }
        };
        let marks = [
            (Tool::Bold, "bold", t!("Bold")),
            (Tool::Italic, "italic", t!("Italic")),
            (Tool::Underline, "underline", t!("Underline")),
        ];
        let mut strip = div()
            .px(px(6.0))
            .py(px(4.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .border_b_1()
            .border_color(theme.c.line);
        for ((tool, name, says), on) in marks.into_iter().zip(pressed) {
            // Underline is a letter, as the web UI draws it.
            let glyph = if tool == Tool::Underline {
                div()
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .underline()
                    .child("U")
                    .into_any_element()
            } else {
                icon(name, 13.0, ink_of(on)).into_any_element()
            };
            strip = strip.child(tool_button(
                format!("{id}-{name}").into(),
                says,
                on,
                glyph,
                theme,
                toggle(tool),
            ));
        }
        let toggler = open.clone();
        let colour_button = tool_button(
            format!("{id}-colour").into(),
            t!("Text colour"),
            is_open,
            div()
                .text_size(px(12.5))
                .font_weight(gpui::FontWeight::BOLD)
                .line_height(px(13.0))
                .border_b(px(3.0))
                .border_color(colour.map_or(theme.c.text, ink))
                .child("A")
                .into_any_element(),
            theme,
            move |_, cx| {
                toggler.update(cx, |open, cx| {
                    open.0 = !open.0;
                    cx.notify();
                });
            },
        );
        strip.child(
            div()
                .relative()
                .flex_none()
                .child(colour_button)
                .when(is_open, |holder| {
                    holder.child(div().absolute().left_0().top_full().child(swatches(
                        id,
                        &self.field,
                        open,
                        theme,
                    )))
                }),
        )
    }

    /// Where the text is written: at least and at most as tall as asked.
    fn text(&self, theme: &Theme) -> AnyElement {
        let mut text = div()
            .px(px(13.0))
            .py(px(10.0))
            .text_size(px(12.5))
            .line_height(px(19.375))
            .text_color(theme.c.text)
            .child(self.field.clone());
        if let Some(least) = self.min_height {
            text = text.min_h(px(least + 20.0));
        }
        match self.max_height {
            Some(most) => div()
                .id(ElementId::Name(SharedString::from(format!(
                    "{}-text",
                    self.id
                ))))
                .max_h(px(most + 20.0))
                .overflow_y_scroll()
                .child(text)
                .into_any_element(),
            None => text.into_any_element(),
        }
    }
}

impl RenderOnce for RichField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = ActiveTheme::get(cx);
        let open = window.use_keyed_state(
            ElementId::Name(SharedString::from(format!("{}-swatches", self.id))),
            cx,
            |_, _| Open::default(),
        );
        let focused = self
            .field
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        div()
            .w_full()
            .flex()
            .flex_col()
            .rounded(theme.skin.radius_md)
            .bg(theme.c.card)
            .border_1()
            .border_color(if focused {
                theme.c.accent_line
            } else {
                theme.c.line2
            })
            .child(self.strip(&open, &theme, cx))
            .child(self.text(&theme))
    }
}

/// The colours to pick from, and the way back to the text's own.
fn swatches(
    id: &'static str,
    field: &Entity<TextInput>,
    open: &Entity<Open>,
    theme: &Theme,
) -> impl IntoElement {
    let close = |open: &Entity<Open>, cx: &mut App| {
        open.update(cx, |open, cx| {
            open.0 = false;
            cx.notify();
        });
    };
    let chosen = |colour: Option<[u8; 3]>| {
        let field = field.clone();
        let open = open.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            field.update(cx, |field, cx| field.set_colour(colour, cx));
            close(&open, cx);
            refocus(&field, window, cx);
        }
    };
    let grid = div()
        .grid()
        .grid_cols(6)
        .gap(px(4.0))
        .children(SWATCHES.iter().enumerate().map(|(at, &swatch)| {
            div()
                .id(ElementId::NamedInteger(
                    SharedString::from(format!("{id}-swatch")),
                    at as u64,
                ))
                .debug_selector(move || format!("{id}-swatch-{at}"))
                .size(px(20.0))
                .rounded(theme.skin.radius_sm)
                .bg(ink(swatch))
                .cursor_pointer()
                .on_click(chosen(Some(swatch)))
        }));
    let reset = div()
        .id(ElementId::Name(SharedString::from(format!(
            "{id}-reset-colour"
        ))))
        .debug_selector(move || format!("{id}-reset-colour"))
        .mt(px(6.0))
        .py(px(3.0))
        .w_full()
        .flex()
        .justify_center()
        .rounded(theme.skin.radius_sm)
        .bg(theme.c.card2)
        .text_size(px(11.0))
        .text_color(theme.c.muted)
        .cursor_pointer()
        .hover({
            let text = theme.c.text;
            move |reset| reset.text_color(text)
        })
        .on_click(chosen(None))
        .child(t!("Reset colour"));
    let closer = open.clone();
    deferred(
        div()
            .mt(px(6.0))
            .on_mouse_down_out(move |_, _, cx| close(&closer, cx))
            .child(
                Sheet::new("rich-swatches")
                    .p(px(8.0))
                    .bg(theme.c.bg0)
                    .child(grid)
                    .child(reset),
            ),
    )
    .with_priority(1)
}
