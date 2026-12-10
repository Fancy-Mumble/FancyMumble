//! Small parts the pages that look after the server itself share: a word
//! edged in its colour beside a name, what a list says while empty, with
//! its picture, and the body of a page that scrolls under its title.

use gpui::{
    AnyElement, Div, ElementId, Hsla, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::*, px,
};

use super::super::kit::{ScrollArea, icon};
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;

/// A small word beside a plugin's name, edged in its colour: the web UI's
/// `Badge`.
pub(super) fn badge(label: SharedString, color: Hsla, theme: &Theme) -> Div {
    div()
        .flex_none()
        .px(px(7.0))
        .py(px(2.0))
        .rounded(theme.skin.radius_pill)
        .text_size(px(10.0))
        .font_weight(EMPHASIS)
        .text_color(color)
        .border_1()
        .border_color(color)
        .child(label)
}

/// What a list says while it has nothing, in a dashed outline, with a
/// picture over the words where it has one: the web UI's `EmptyState`.
pub(super) fn empty(
    id: &'static str,
    glyph: Option<&'static str>,
    says: SharedString,
    theme: &Theme,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .px(px(16.0))
        .py(px(28.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .rounded(theme.skin.radius_lg)
        .border_1()
        .border_dashed()
        .border_color(theme.c.line2)
        .text_size(px(12.0))
        .text_color(theme.c.muted)
        .when_some(glyph, |empty, glyph| {
            empty.child(icon(glyph, 30.0, theme.c.muted))
        })
        .child(says)
        .into_any_element()
}

/// The part of a page under its title, which scrolls when it is longer
/// than the pane.
pub(super) fn scrolled(id: impl Into<ElementId>, body: impl IntoElement) -> AnyElement {
    let id = id.into();
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(ScrollArea::div(
            id.clone(),
            div()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .pb(px(24.0))
                .child(body),
        ))
        .into_any_element()
}
