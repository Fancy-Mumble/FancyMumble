//! The Livery page as it is drawn: the server's name, line and greeting
//! with their counts, its chips, its artwork, its colours per mode, and
//! beside them the connect screen's card as the server's colours paint it.
//!
//! The web UI uploads, replaces and removes the banner and the icon through
//! the server's operator API; this view shows the artwork and where the
//! banner is cut, but does not change the pictures.

use gpui::{
    AnyElement, Context, Hsla, IntoElement, ParentElement, SharedString, Styled, div,
    linear_color_stop, linear_gradient, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Card, ColourWell, Emphasis, IconButton, Note, PageTitle, ScrollArea, Segmented,
    Size, Slider, Switch, TextBox, hex, icon,
};
use super::livery::{
    Field, LiveryPage, MOTD_MOST, NAME_MOST, Slot, TAG_LABEL_MOST, TAGLINE_MOST, TAGS_MOST, TONES,
    stock, used,
};
use crate::livery::{Rgb, TagTone};
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How wide the page is at most, and the preview beside the form.
const WIDEST: f32 = 1040.0;
const PREVIEW: f32 = 300.0;
/// How tall the banner is in the artwork section, and in the preview.
const BANNER: f32 = 110.0;
const PREVIEW_BANNER: f32 = 84.0;

/// `colour` as the view paints it, at `alpha`.
fn paint(colour: Rgb, alpha: f32) -> Hsla {
    Hsla {
        a: alpha,
        ..crate::theme::color(&colour.to_string())
    }
}

/// The page.
pub(super) fn render(
    shell: &Shell,
    page: &LiveryPage,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let form = div()
        .flex_1()
        .min_w(px(380.0))
        .flex()
        .flex_col()
        .child(identity(page, theme))
        .child(tags(page, theme, cx))
        .child(artwork(page, theme, cx))
        .child(colours(page, theme, cx))
        .when_some(page.error.clone(), |form, error| {
            form.child(
                div()
                    .mt(px(10.0))
                    .debug_selector(|| "livery-error".to_owned())
                    .child(Banner::new(Note::Danger).child(error)),
            )
        });
    let body = div()
        .id("livery-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(20.0))
                .pb(px(20.0))
                .child(form)
                .child(preview(page, &own_name(shell), theme, cx)),
        );
    div()
        .id("admin-livery-page")
        .max_w(px(WIDEST))
        .w_full()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            PageTitle::new(t!("Livery"))
                .below(20.0)
                .hint(t!(
                    "How this server appears on the connect screen. Every field is optional — a tagline alone is a perfectly good livery."
                ))
                .action(toolbar(page, theme, cx)),
        )
        .child(ScrollArea::div("livery-body", body))
        .into_any_element()
}

/// What is sent, the version and digest the server holds, and the save.
fn toolbar(page: &LiveryPage, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let digest = if page.digest.is_empty() {
        SharedString::from("—")
    } else {
        page.digest.clone()
    };
    let meta = format!(
        "{} · {} {} · {} {}",
        t!("Only filled fields are sent"),
        t!("version"),
        page.version,
        t!("digest"),
        digest
    );
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .debug_selector(|| "livery-meta".to_owned())
                .text_size(px(10.5))
                .text_color(theme.c.dim)
                .child(meta),
        )
        .child(
            Button::new("livery-save", t!("Save changes"))
                .emphasis(Emphasis::Contained)
                .size(Size::Compact)
                .disabled(!page.dirty() || page.draft.too_long())
                .on_click(cx.listener(|shell, _, _, cx| shell.save_livery(cx))),
        )
}

/// A section's heading.
fn heading(says: SharedString, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .mt(px(22.0))
        .mb(px(10.0))
        .text_size(px(12.5))
        .font_weight(EMPHASIS)
        .text_color(theme.c.text)
        .child(says)
}

/// `used` of `most`, red once over.
fn counter(text: &str, most: usize, theme: &Theme) -> impl IntoElement + use<> {
    let used = used(text);
    div()
        .text_size(px(10.5))
        .text_color(if used > most {
            theme.c.bad
        } else {
            theme.c.dim
        })
        .child(format!("{used}/{most}"))
}

/// A field's label with its count, over the box.
fn labelled(
    label: SharedString,
    count: impl IntoElement,
    field: impl IntoElement,
    theme: &Theme,
) -> impl IntoElement {
    div()
        .mb(px(12.0))
        .child(
            div()
                .mb(px(5.0))
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(EMPHASIS)
                        .text_color(theme.c.muted)
                        .child(label),
                )
                .child(count),
        )
        .child(field)
}

/// The name, the line under it, and the greeting.
fn identity(page: &LiveryPage, theme: &Theme) -> AnyElement {
    let Some(fields) = page.fields.as_ref() else {
        return div().into_any_element();
    };
    let draft = &page.draft;
    let shown = draft.name.trim();
    let address = format!(
        "mumble://{}:64738",
        if shown.is_empty() {
            "your.server"
        } else {
            shown
        }
    );
    let motd_count = div()
        .text_size(px(10.5))
        .text_color(if used(&draft.motd) > MOTD_MOST {
            theme.c.bad
        } else {
            theme.c.dim
        })
        .child(format!(
            "{} · {}/{MOTD_MOST}",
            t!("plain text"),
            used(&draft.motd)
        ));
    div()
        .child(heading(t!("Identity"), theme))
        .child(labelled(
            t!("Display name"),
            counter(&draft.name, NAME_MOST, theme),
            div()
                .child(TextBox::new(fields.name.clone()).named("livery-name"))
                .child(
                    div()
                        .mt(px(4.0))
                        .text_size(px(10.5))
                        .text_color(theme.c.dim)
                        .child(format!(
                            "{} {address} {}",
                            t!("Shown next to"),
                            t!("— never instead of it.")
                        )),
                ),
            theme,
        ))
        .child(labelled(
            t!("Tagline"),
            counter(&draft.tagline, TAGLINE_MOST, theme),
            TextBox::new(fields.tagline.clone()).named("livery-tagline"),
            theme,
        ))
        .child(labelled(
            t!("Message of the day"),
            motd_count,
            div()
                .debug_selector(|| "livery-motd".to_owned())
                .min_h(px(64.0))
                .px(px(13.0))
                .py(px(9.0))
                .rounded(theme.skin.radius_md)
                .bg(theme.c.input)
                .border_1()
                .border_color(theme.c.line2)
                .text_size(px(12.5))
                .child(fields.motd.clone()),
            theme,
        ))
        .into_any_element()
}

/// A tone's colour in the editor, which is the app's.
fn tone_colour(tone: TagTone, theme: &Theme) -> Hsla {
    match tone {
        TagTone::Neutral => theme.c.muted,
        TagTone::Ok => theme.c.ok,
        TagTone::Warn => theme.c.warn,
        TagTone::Bad => theme.c.bad,
        TagTone::Accent => theme.c.accent,
    }
}

/// The chips: each with its label, link, tone and a way to take it away.
fn tags(page: &LiveryPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let Some(fields) = page.fields.as_ref() else {
        return div().into_any_element();
    };
    let draft = &page.draft;
    let rows =
        draft
            .tags
            .iter()
            .zip(&fields.tags)
            .enumerate()
            .map(|(at, (tag, (label, href)))| {
                let dots = TONES.into_iter().map(|tone| {
                    let taken = tag.tone == tone;
                    let name: SharedString = format!("livery-tag-{at}-{}", tone.name()).into();
                    let selector = name.clone();
                    div()
                        .id(gpui::ElementId::Name(name))
                        .debug_selector(move || selector.to_string())
                        .size(px(14.0))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(tone_colour(tone, theme))
                        .when(taken, |dot| dot.border_2().border_color(theme.c.text))
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.tone_livery_tag(at, tone, cx);
                        }))
                });
                div()
                    .mb(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div().w(px(150.0)).flex_none().child(
                            TextBox::new(label.clone()).named(format!("livery-tag-{at}-label")),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            TextBox::new(href.clone()).named(format!("livery-tag-{at}-href")),
                        ),
                    )
                    .child(div().flex_none().flex().gap(px(3.0)).children(dots))
                    .child(
                        IconButton::at("livery-tag-remove", at, "x")
                            .size(24.0)
                            .tip(t!("Remove tag"))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.remove_livery_tag(at, cx);
                            })),
                    )
                    .when(used(&tag.label) > TAG_LABEL_MOST, |row| {
                        row.child(counter(&tag.label, TAG_LABEL_MOST, theme))
                    })
            });
    div()
        .child(
            div()
                .mt(px(4.0))
                .mb(px(8.0))
                .flex()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(EMPHASIS)
                        .child(t!("Tags")),
                )
                .child(div().text_size(px(10.5)).text_color(theme.c.dim).child(t!(
                    "{{count}} of {{max}}",
                    count = draft.tags.len(),
                    max = TAGS_MOST
                ))),
        )
        .children(rows)
        .when(draft.tags.len() < TAGS_MOST, |section| {
            section.child(
                Button::new("livery-add-tag", t!("+ Add tag"))
                    .size(Size::Compact)
                    .on_click(cx.listener(|shell, _, _, cx| shell.add_livery_tag(cx))),
            )
        })
        .child(
            div()
                .mt(px(6.0))
                .text_size(px(10.5))
                .text_color(theme.c.dim)
                .child(t!(
                    "Tags carry a tone, not a colour — they adapt to each viewer's theme."
                )),
        )
        .into_any_element()
}

/// The banner and the icon as the server holds them, and where the banner
/// is cut.
fn artwork(page: &LiveryPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .child(heading(t!("Artwork"), theme))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.0))
                .child(banner_tile(page, theme, cx))
                .child(icon_tile(page, theme)),
        )
        .into_any_element()
}

/// Whether the server's colours are on; when they are, a card per mode
/// listing its colours, the colour open for editing, and a warning where a
/// client will lighten the accent.
fn colours(page: &LiveryPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let on = page.draft.coloured();
    let head = div()
        .mt(px(22.0))
        .mb(px(10.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(EMPHASIS)
                .child(t!("App colours")),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(10.5))
                .text_color(theme.c.dim)
                .child(t!("optional — banner alone is a common setup")),
        )
        .child(
            div()
                .id("livery-colours")
                .debug_selector(|| "livery-colours".to_owned())
                .cursor_pointer()
                .child(Switch::new(on))
                .on_click(cx.listener(|shell, _, _, cx| shell.switch_livery_colours(cx))),
        );
    let mut section = div().child(head);
    if !on {
        return section.into_any_element();
    }
    section = section.child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(10.0))
            .child(mode_card(page, true, theme, cx))
            .child(mode_card(page, false, theme, cx)),
    );
    if let Some(slot) = page.open {
        section = section.child(editor(page, slot, theme, cx));
    }
    let (shown, stored) = page.draft.shown_accent(page.dark);
    if stored.is_some() {
        let swatch = |colour: Rgb| div().size(px(12.0)).rounded(px(3.0)).bg(paint(colour, 1.0));
        let mode = if page.dark { "dark" } else { "light" };
        section = section.child(
            div()
                .mt(px(10.0))
                .debug_selector(|| "livery-clamped".to_owned())
                .child(
                    Banner::new(Note::Warn)
                        .title(t!("Kept, but lightened for readability:"))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(5.0))
                                .child(format!("{mode} accent {}", t!("renders as")))
                                .children(stored.map(swatch))
                                .child("→")
                                .child(swatch(shown))
                                .child(
                                    div()
                                        .font_family(theme.skin.mono.clone())
                                        .child(shown.to_string()),
                                )
                                .child(t!("so text stays legible. The stored value is unchanged.")),
                        ),
                ),
        );
    }
    section.into_any_element()
}

/// The colours of `dark` or light mode, each a row that opens it.
fn mode_card(page: &LiveryPage, dark: bool, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let rows = Slot::ALL
        .into_iter()
        .map(|slot| slot_row(page, dark, slot, theme, cx));
    Card::new()
        .flex_1()
        .min_w(px(200.0))
        .child(
            div()
                .mb(px(8.0))
                .text_size(px(11.5))
                .font_weight(EMPHASIS)
                .child(if dark {
                    t!("Dark mode")
                } else {
                    t!("Light mode")
                }),
        )
        .child(div().flex().flex_col().gap(px(2.0)).children(rows))
        .into_any_element()
}

/// The banner as the server holds it, and where it is cut.
fn banner_tile(
    page: &LiveryPage,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let focus = page.draft.focus_y;
    div()
        .flex_1()
        .min_w(px(220.0))
        .rounded(theme.skin.radius_lg)
        .border_1()
        .border_color(theme.c.line)
        .bg(theme.c.card)
        .overflow_hidden()
        .child(
            div()
                .relative()
                .h(px(BANNER))
                .bg(theme.c.card2)
                .flex()
                .items_center()
                .justify_center()
                .map(|strip| match page.banner.as_ref() {
                    Some(picture) => strip.child(
                        gpui::img(crate::pictures::shown(
                            picture,
                            crate::pictures::Fit::Livery(50, focus),
                        ))
                        .debug_selector(|| "livery-admin-banner".to_owned())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(gpui::ObjectFit::Cover),
                    ),
                    None => strip.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.c.dim)
                            .child(t!("No banner")),
                    ),
                }),
        )
        .child(
            div()
                .px(px(12.0))
                .py(px(8.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(EMPHASIS)
                        .child(t!("Banner")),
                )
                .when(page.banner.is_some(), |below| {
                    below.child(
                        div()
                            .mt(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(10.5))
                                    .text_color(theme.c.muted)
                                    .child(t!("Focus Y")),
                            )
                            .child(div().flex_1().child(
                                Slider::new("livery-focus", f32::from(focus) / 100.0).on_change(
                                    cx.listener(|shell, at: &f32, _, cx| {
                                        #[expect(
                                            clippy::cast_possible_truncation,
                                            clippy::cast_sign_loss,
                                            reason = "a place along the bar, made a percentage"
                                        )]
                                        let y = (at.clamp(0.0, 1.0) * 100.0).round() as u8;
                                        shell.focus_livery(y, cx);
                                    }),
                                ),
                            ))
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(32.0))
                                    .text_size(px(10.5))
                                    .text_color(theme.c.dim)
                                    .child(format!("{focus}%")),
                            ),
                    )
                }),
        )
}

/// The icon as the server holds it.
fn icon_tile(page: &LiveryPage, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .w(px(120.0))
        .rounded(theme.skin.radius_lg)
        .border_1()
        .border_color(theme.c.line)
        .bg(theme.c.card)
        .p(px(12.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .size(px(56.0))
                .rounded(theme.skin.radius_lg)
                .overflow_hidden()
                .bg(theme.c.card2)
                .flex()
                .items_center()
                .justify_center()
                .map(|tile| match page.icon.as_ref() {
                    Some(picture) => tile.child(
                        gpui::img(crate::pictures::shown(picture, crate::pictures::Fit::Face))
                            .debug_selector(|| "livery-admin-icon".to_owned())
                            .size_full(),
                    ),
                    None => tile.child(icon("image", 18.0, theme.c.dim)),
                }),
        )
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(EMPHASIS)
                .child(t!("Icon")),
        )
}

/// One colour of `dark` or light mode: its swatch, its name and its value,
/// which opens it for editing.
fn slot_row(
    page: &LiveryPage,
    dark: bool,
    slot: Slot,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let colours = page.draft.colours(dark);
    let (value, swatch): (String, Option<gpui::Background>) = match slot {
        Slot::Aura => {
            let from = colours.colour(Field::AuraFrom);
            let to = colours.colour(Field::AuraTo).or(from);
            let value = match (colours.aura_from.is_empty(), colours.aura_to.is_empty()) {
                (false, false) => format!("{} → {}", colours.aura_from, colours.aura_to),
                _ => colours.aura_from.clone(),
            };
            let swatch = from.zip(to).map(|(from, to)| {
                linear_gradient(
                    135.0,
                    linear_color_stop(paint(from, 1.0), 0.0),
                    linear_color_stop(paint(to, 1.0), 1.0),
                )
            });
            (value, swatch)
        }
        Slot::Accent | Slot::Surface => {
            let field = slot.fields()[0];
            (
                colours.get(field).to_owned(),
                colours
                    .colour(field)
                    .map(|colour| paint(colour, 1.0).into()),
            )
        }
    };
    let open = page.open == Some(slot) && page.dark == dark;
    let name: SharedString = format!(
        "livery-{}-{}",
        if dark { "dark" } else { "light" },
        slot.id()
    )
    .into();
    let selector = name.clone();
    let empty = value.is_empty();
    div()
        .id(gpui::ElementId::Name(name))
        .debug_selector(move || selector.to_string())
        .px(px(8.0))
        .py(px(5.0))
        .rounded(theme.skin.radius_md)
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .when(open, |row| row.bg(theme.c.accent_soft))
        .when(!open, |row| {
            let hover = theme.c.card2;
            row.hover(move |hovered| hovered.bg(hover))
        })
        .child(
            div()
                .size(px(16.0))
                .flex_none()
                .rounded(px(4.0))
                .border_1()
                .border_color(theme.c.line2)
                .map(|well| match swatch {
                    Some(fill) => well.bg(fill),
                    None => well,
                }),
        )
        .child(
            div()
                .w(px(60.0))
                .text_size(px(11.5))
                .text_color(theme.c.muted)
                .child(slot.name()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.0))
                .font_family(theme.skin.mono.clone())
                .text_color(if empty { theme.c.dim } else { theme.c.text })
                .child(if empty {
                    t!("stock").to_string()
                } else {
                    value
                }),
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.open_livery_slot(dark, slot, cx)))
}

/// The well and the box of each colour of `slot`, in the mode being
/// edited, with a way to clear each back to stock.
fn editor(page: &LiveryPage, slot: Slot, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let Some(fields) = page.fields.as_ref() else {
        return div().into_any_element();
    };
    let dark = page.dark;
    let colours = page.draft.colours(dark);
    let rows = slot.fields().iter().map(|&field| {
        let well: &'static str = match field {
            Field::Accent => "livery-well-accent",
            Field::Surface => "livery-well-surface",
            Field::AuraFrom => "livery-well-aura_from",
            Field::AuraTo => "livery-well-aura_to",
        };
        let clear: &'static str = match field {
            Field::Accent => "livery-clear-accent",
            Field::Surface => "livery-clear-surface",
            Field::AuraFrom => "livery-clear-aura_from",
            Field::AuraTo => "livery-clear-aura_to",
        };
        div()
            .mb(px(6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                ColourWell::new(well, colours.colour(field).map(|colour| paint(colour, 1.0)))
                    .on_pick(cx.listener(move |shell, colour: &Hsla, _, cx| {
                        shell.set_livery_colour(field, hex(*colour), cx);
                    })),
            )
            .child(
                div()
                    .w(px(160.0))
                    .font_family(theme.skin.mono.clone())
                    .child(
                        TextBox::new(fields.colour(dark, field).clone())
                            .named(format!("livery-hex-{}", field.key())),
                    ),
            )
            .child(
                IconButton::new(clear, "x")
                    .size(24.0)
                    .tip(t!("Clear"))
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.set_livery_colour(field, String::new(), cx);
                    })),
            )
    });
    Card::new()
        .mt(px(10.0))
        .child(
            div()
                .mb(px(8.0))
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .font_weight(EMPHASIS)
                        .child(format!(
                            "{} · {}",
                            if dark {
                                t!("Dark mode")
                            } else {
                                t!("Light mode")
                            },
                            slot.id()
                        )),
                )
                .child(
                    IconButton::new("livery-slot-close", "x")
                        .size(24.0)
                        .tip(t!("Close"))
                        .on_click(cx.listener(|shell, _, _, cx| shell.close_livery_slot(cx))),
                ),
        )
        .children(rows)
        .into_any_element()
}

/// A chip of the preview, toned as a client tones it.
fn preview_chip(label: &str, tone: TagTone, accent: Rgb) -> impl IntoElement + use<> {
    let toned = |r, g, b| {
        (
            paint(Rgb([r, g, b]), 0.14),
            paint(Rgb([r, g, b]), 0.35),
            Some(paint(Rgb([r, g, b]), 1.0)),
        )
    };
    let (fill, line, ink) = match tone {
        TagTone::Neutral => (
            paint(Rgb([255, 255, 255]), 0.08),
            gpui::transparent_black(),
            None,
        ),
        TagTone::Ok => toned(0x3c, 0xd8, 0x8e),
        TagTone::Warn => toned(0xec, 0xba, 0x55),
        TagTone::Bad => toned(0xf5, 0x7e, 0x7e),
        TagTone::Accent => (
            paint(accent, 0.16),
            paint(accent, 0.4),
            Some(paint(accent, 1.0)),
        ),
    };
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .text_size(px(10.0))
        .bg(fill)
        .border_1()
        .border_color(line)
        .when_some(ink, Styled::text_color)
        .child(label.to_owned())
}

/// The connect screen's card for this server, in its colours for the mode
/// chosen, with the way between the modes over it.
fn preview(
    page: &LiveryPage,
    me: &SharedString,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let dark = page.dark;
    let colours = page.draft.colours(dark);
    div()
        .flex_none()
        .w(px(PREVIEW))
        .child(
            div()
                .mb(px(10.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(EMPHASIS)
                        .text_color(theme.c.dim)
                        .child(t!("CONNECT PREVIEW")),
                )
                .child(
                    Segmented::new("livery-mode", [t!("Dark"), t!("Light")], usize::from(!dark))
                        .on_choose(cx.listener(|shell, at: &usize, _, cx| {
                            shell.livery_mode(*at == 0, cx);
                        })),
                ),
        )
        .child(preview_card(page, me, theme))
        .when(
            !dark && colours.surface.is_empty() && colours.aura_from.is_empty(),
            |column| {
                column.child(
                    div()
                        .mt(px(9.0))
                        .text_size(px(10.5))
                        .text_color(theme.c.dim)
                        .child(t!(
                            "Surface & aura not set for light — viewers get stock colours."
                        )),
                )
            },
        )
        .into_any_element()
}

/// The card itself: what a client will draw, recomputed as the operator
/// types.
fn preview_card(page: &LiveryPage, me: &SharedString, theme: &Theme) -> impl IntoElement + use<> {
    let dark = page.dark;
    let colours = page.draft.colours(dark);
    let (stock_surface, _, text) = stock(dark);
    let surface = colours.colour(Field::Surface).unwrap_or(stock_surface);
    let (accent, _) = page.draft.shown_accent(dark);
    let aura_from = colours.colour(Field::AuraFrom);
    let aura_to = colours.colour(Field::AuraTo).or(aura_from);
    let shown_name = page.draft.name.trim();
    let name = if shown_name.is_empty() {
        "your.server"
    } else {
        shown_name
    };
    let strip = preview_strip(page, name, accent);
    let body = preview_body(page, name, accent, aura_from.zip(aura_to), me, theme);
    div()
        .debug_selector(|| "livery-preview".to_owned())
        .rounded(theme.skin.radius_xl)
        .overflow_hidden()
        .bg(paint(surface, 1.0))
        .text_color(paint(text, 1.0))
        .border_1()
        .border_color(paint(aura_from.unwrap_or(accent), 0.6))
        .child(strip)
        .child(body)
}

/// The banner strip of the card, or the name where there is no banner.
fn preview_strip(page: &LiveryPage, name: &str, accent: Rgb) -> gpui::Div {
    div()
        .relative()
        .h(px(PREVIEW_BANNER))
        .bg(paint(accent, 0.13))
        .flex()
        .items_center()
        .justify_center()
        .map(|strip| match page.banner.as_ref() {
            Some(picture) => strip.child(
                gpui::img(crate::pictures::shown(
                    picture,
                    crate::pictures::Fit::Livery(50, page.draft.focus_y),
                ))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(gpui::ObjectFit::Cover),
            ),
            None => strip.child(
                div()
                    .text_size(px(13.0))
                    .opacity(0.7)
                    .child(name.to_owned()),
            ),
        })
}

/// Under the strip: the mark, the name and address, the line, the chips,
/// the greeting and the button.
fn preview_body(
    page: &LiveryPage,
    name: &str,
    accent: Rgb,
    aura: Option<(Rgb, Rgb)>,
    me: &SharedString,
    theme: &Theme,
) -> gpui::Div {
    let draft = &page.draft;
    let aura_from = aura.map(|(from, _)| from);
    let initial = name
        .chars()
        .next()
        .map(|first| first.to_uppercase().to_string())
        .unwrap_or_default();
    let address = format!("mumble://{name}:64738");
    let mark = preview_mark(page, initial, accent, theme);
    let connect = preview_connect(aura, accent, me, theme);
    let labelled: Vec<_> = draft
        .tags
        .iter()
        .filter(|tag| !tag.label.trim().is_empty())
        .collect();
    div()
        .relative()
        .px(px(16.0))
        .pt(px(14.0))
        .pb(px(16.0))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .when_some(aura_from, |body, from| {
            body.bg(linear_gradient(
                180.0,
                linear_color_stop(paint(from, 0.25), 0.0),
                linear_color_stop(paint(from, 0.0), 0.6),
            ))
        })
        .child(mark)
        .child(
            div()
                .debug_selector(|| "livery-preview-name".to_owned())
                .text_size(px(14.0))
                .font_weight(EMPHASIS)
                .child(name.to_owned()),
        )
        .child(
            div()
                .font_family(theme.skin.mono.clone())
                .text_size(px(10.0))
                .opacity(0.65)
                .child(address),
        )
        .when(!draft.tagline.is_empty(), |body| {
            body.child(
                div()
                    .mt(px(7.0))
                    .text_size(px(11.5))
                    .opacity(0.85)
                    .child(draft.tagline.clone()),
            )
        })
        .when(!labelled.is_empty(), |body| {
            body.child(
                div()
                    .mt(px(9.0))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(4.0))
                    .children(
                        labelled
                            .iter()
                            .map(|tag| preview_chip(&tag.label, tag.tone, accent)),
                    ),
            )
        })
        .when(!draft.motd.is_empty(), |body| {
            body.child(
                div()
                    .mt(px(9.0))
                    .text_size(px(10.5))
                    .opacity(0.7)
                    .child(draft.motd.clone()),
            )
        })
        .child(div().w_full().child(connect))
}

/// The server's tile on the card, or its initial where it has none.
fn preview_mark(page: &LiveryPage, initial: String, accent: Rgb, theme: &Theme) -> gpui::Div {
    div()
        .size(px(42.0))
        .mx_auto()
        .mt(px(-34.0))
        .mb(px(8.0))
        .rounded(theme.skin.radius_lg)
        .overflow_hidden()
        .bg(paint(accent, 1.0))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(17.0))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(gpui::white())
        .map(|mark| match page.icon.as_ref() {
            Some(picture) => mark.child(
                gpui::img(crate::pictures::shown(picture, crate::pictures::Fit::Face)).size_full(),
            ),
            None => mark.child(initial),
        })
}

/// The card's button, in the aura where there is one.
fn preview_connect(
    aura: Option<(Rgb, Rgb)>,
    accent: Rgb,
    me: &SharedString,
    theme: &Theme,
) -> gpui::Div {
    div()
        .mt(px(12.0))
        .py(px(8.0))
        .rounded(theme.skin.radius_md)
        .text_size(px(11.5))
        .font_weight(EMPHASIS)
        .text_color(gpui::white())
        .map(|button| match aura {
            Some((from, to)) => button.bg(linear_gradient(
                90.0,
                linear_color_stop(paint(from, 1.0), 0.0),
                linear_color_stop(paint(to, 1.0), 1.0),
            )),
            None => button.bg(paint(accent, 1.0)),
        })
        .child(format!("{} {me}", t!("Connect as")))
}

/// The local user's name, as the preview's button greets them.
fn own_name(shell: &Shell) -> SharedString {
    shell
        .snapshot
        .users
        .iter()
        .find(|user| Some(user.session) == shell.snapshot.own_session)
        .map(|user| user.name.clone())
        .unwrap_or_else(|| "you".into())
}
