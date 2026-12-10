//! The Emotes page as it is drawn: the form adding an emote, how the last
//! request went, every emote the server keeps with a way to delete it, and
//! the dialog asking whether to.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Card, Dialog, Emphasis, Empty, GroupTitle, Note, PageTitle, ScrollArea, Size,
    TextBox, Tone,
};
use super::emotes::{EmotesPage, Status};
use crate::engine::ServerEmote;
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How wide the page is at most, and the column of the form's labels.
const WIDEST: f32 = 760.0;
const LABELS: f32 = 150.0;

/// The page.
pub(super) fn render(page: &EmotesPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let count = page.emotes.as_ref().map_or(0, Vec::len);
    let list = match page.emotes.as_ref() {
        None => Empty::new(t!("Loading...")).into_any_element(),
        Some(emotes) if emotes.is_empty() => div()
            .debug_selector(|| "emotes-empty".to_owned())
            .child(Empty::new(t!("No custom emotes yet.")))
            .into_any_element(),
        Some(emotes) => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(emotes.iter().map(|emote| row(emote, theme, cx)))
            .into_any_element(),
    };
    let body = div()
        .id("emotes-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(form(page, theme, cx))
        .child(GroupTitle::new(t!(
            "Existing emotes ({{count}})",
            count = count
        )))
        .child(list);
    div()
        .id("admin-emotes-page")
        .max_w(px(WIDEST))
        .w_full()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(PageTitle::new(t!("Add custom emote")).below(20.0))
        .child(ScrollArea::div("emotes-body", body))
        .into_any_element()
}

/// A label beside what it labels.
fn field_row(label: SharedString, field: impl IntoElement, theme: &Theme) -> impl IntoElement {
    div()
        .mb(px(10.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(
            div()
                .w(px(LABELS))
                .flex_none()
                .text_size(px(12.0))
                .font_weight(EMPHASIS)
                .text_color(theme.c.text)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(field))
}

/// The form adding an emote.
fn form(page: &EmotesPage, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let choose = Button::new(
        "emote-choose",
        if page.file.is_some() {
            t!("Change file")
        } else {
            t!("Choose file")
        },
    )
    .emphasis(Emphasis::Outlined)
    .size(Size::Compact)
    .on_click(cx.listener(|shell, _, _, cx| shell.choose_emote_file(cx)));
    let add = Button::new(
        "emote-add",
        if page.submitting {
            t!("Uploading...")
        } else {
            t!("Add emote")
        },
    )
    .emphasis(Emphasis::Contained)
    .size(Size::Compact)
    .disabled(page.submitting)
    .on_click(cx.listener(|shell, _, _, cx| shell.add_emote(cx)));
    Card::new()
        .child(field_row(
            t!("Shortcode"),
            TextBox::new(page.shortcode.clone()).named("emote-shortcode"),
            theme,
        ))
        .child(field_row(
            t!("Alias emoji"),
            TextBox::new(page.alias.clone()).named("emote-alias"),
            theme,
        ))
        .child(field_row(
            t!("Description"),
            TextBox::new(page.description.clone()).named("emote-description"),
            theme,
        ))
        .child(
            div()
                .mt(px(4.0))
                .mb(px(7.0))
                .text_size(px(12.0))
                .font_weight(EMPHASIS)
                .child(t!("Image")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(choose)
                .when_some(page.file.as_ref(), |row, file| {
                    row.child(
                        div()
                            .debug_selector(|| "emote-file".to_owned())
                            .min_w_0()
                            .truncate()
                            .font_family(theme.skin.mono.clone())
                            .text_size(px(11.0))
                            .text_color(theme.c.muted)
                            .child(file.to_string_lossy().into_owned()),
                    )
                }),
        )
        .child(div().mt(px(14.0)).child(add))
        .when_some(page.status.clone(), |card, status| {
            let (tone, says, name) = match status {
                Status::Ok(says) => (Note::Ok, says, "emote-status-ok"),
                Status::Failed(says) => (Note::Danger, says, "emote-status-failed"),
            };
            card.child(
                div()
                    .mt(px(10.0))
                    .debug_selector(move || name.to_owned())
                    .child(Banner::new(tone).child(says)),
            )
        })
}

/// One emote: its picture, shortcode, emoji and meaning, and its delete.
fn row(emote: &ServerEmote, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let shortcode = emote.shortcode.clone();
    let picture = div()
        .size(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .map(|tile| match emote.picture.as_ref() {
            Some(picture) => tile.child(
                gpui::img(std::sync::Arc::clone(picture))
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            ),
            None => tile.text_size(px(18.0)).child(emote.alias_emoji.clone()),
        });
    Card::new().px(px(14.0)).py(px(10.0)).child(
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .font_family(theme.skin.mono.clone())
                            .text_size(px(11.5))
                            .font_weight(EMPHASIS)
                            .child(format!(":{}:", emote.shortcode)),
                    )
                    .child(div().text_size(px(14.0)).child(emote.alias_emoji.clone()))
                    .when(!emote.description.is_empty(), |line| {
                        line.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .italic()
                                .text_size(px(11.0))
                                .text_color(theme.c.muted)
                                .child(emote.description.clone()),
                        )
                    }),
            )
            .child(
                Button::new("emote-delete", t!("Delete"))
                    .keyed(format!("emote-delete-{}", emote.shortcode))
                    .tone(Tone::Danger)
                    .size(Size::Compact)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.ask_delete_emote(shortcode.clone(), cx);
                    })),
            ),
    )
}

/// The dialog asking whether to delete the emote it was asked about.
pub(super) fn dialogs(page: &EmotesPage, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let shortcode = page.deleting.clone()?;
    Some(
        Dialog::new("emote-delete-dialog")
            .w(px(400.0))
            .gap(px(14.0))
            .p(px(22.0))
            .title(t!("Delete"))
            .child(
                div()
                    .text_size(px(12.5))
                    .child(t!("Delete emote :{{shortcode}}:?", shortcode = shortcode)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(Button::new("emote-delete-cancel", t!("Cancel")).on_click(
                        cx.listener(|shell, _, _, cx| shell.answer_delete_emote(false, cx)),
                    ))
                    .child(
                        Button::new("emote-delete-confirm", t!("Delete"))
                            .emphasis(Emphasis::Contained)
                            .tone(Tone::Danger)
                            .on_click(cx.listener(|shell, _, _, cx| {
                                shell.answer_delete_emote(true, cx);
                            })),
                    ),
            )
            .into_any_element(),
    )
}
