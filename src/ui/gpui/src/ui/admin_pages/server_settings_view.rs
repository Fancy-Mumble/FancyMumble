//! The Server settings page as it is drawn: its title with the save, why
//! the last save did not go out, and each group of settings as rows of a
//! label beside the control that edits it.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, ElementId, IntoElement, ParentElement, SharedString, Styled, div,
    prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Emphasis, Empty, GroupTitle, Note, PageTitle, PageView, ScrollArea, Select,
    Size, Surface, Switch, TextBox,
};
use super::countries::{COUNTRIES, name_of};
use super::server_settings::{Kind, SettingsPage};
use crate::engine::ServerSetting;
use crate::page::Page;
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How wide the page is at most.
const WIDEST: f32 = 760.0;
/// How wide the column of labels is.
const LABELS: f32 = 240.0;
/// How tall a box of several lines is at least: eight of them.
const LINES: f32 = 150.0;
/// How tall a preview of markup is, at least and at most.
const PREVIEW_LEAST: f32 = 160.0;
const PREVIEW_MOST: f32 = 420.0;

/// The page.
pub(super) fn render(page: &SettingsPage, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let title = t!("Server settings");
    let root = div()
        .id("admin-settings-page")
        .max_w(px(WIDEST))
        .w_full()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col();
    if page.snapshot.is_none() {
        return root
            .child(PageTitle::new(title).below(20.0))
            .when_some(page.error.clone().filter(|_| page.loaded), |root, error| {
                root.child(Banner::new(Note::Danger).child(error))
            })
            .child(div().mt(px(10.0)).child(Empty::new(if page.loaded {
                t!(
                    "Server settings aren't available. This server may not support runtime settings, or you may not have permission to change them."
                )
            } else {
                t!("Loading server settings…")
            })))
            .into_any_element();
    }
    let body = div()
        .id("settings-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .when_some(page.error.clone(), |body, error| {
            body.child(
                div()
                    .debug_selector(|| "settings-error".to_owned())
                    .child(Banner::new(Note::Danger).child(error)),
            )
        })
        .children(
            page.groups()
                .into_iter()
                .map(|(group, settings)| group_of(page, group, &settings, theme, cx)),
        );
    root.child(
        PageTitle::new(title)
            .below(20.0)
            .hint(t!(
                "Change server settings at runtime. Changes apply immediately and are saved on the server."
            ))
            .action(toolbar(page, theme, cx)),
    )
    .child(ScrollArea::div("settings-body", body))
    .into_any_element()
}

/// The save, and that the last one was taken.
fn toolbar(
    page: &SettingsPage,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let changed = page.changed().len();
    let mut says = if page.busy {
        t!("Saving…").to_string()
    } else {
        t!("Save changes").to_string()
    };
    if changed > 0 {
        says.push_str(&format!(" ({changed})"));
    }
    let save = Button::new("settings-save", says)
        .emphasis(Emphasis::Contained)
        .size(Size::Compact)
        .disabled(page.busy || changed == 0)
        .on_click(cx.listener(|shell, _, _, cx| shell.save_server_settings_page(cx)));
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .when(page.error.is_none() && page.saved && changed == 0, |bar| {
            bar.child(
                div()
                    .debug_selector(|| "settings-saved".to_owned())
                    .text_size(px(11.0))
                    .text_color(theme.c.ok)
                    .child(t!("Saved")),
            )
        })
        .child(save)
}

/// A group of settings under its title.
fn group_of(
    page: &SettingsPage,
    group: &str,
    settings: &[&ServerSetting],
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    div()
        .child(GroupTitle::new(group.to_owned()))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(settings.iter().map(|setting| row(page, setting, theme, cx))),
        )
        .into_any_element()
}

/// One setting: what it is beside what edits it.
fn row(
    page: &SettingsPage,
    setting: &ServerSetting,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let label = if setting.label.is_empty() {
        setting.key.clone()
    } else {
        setting.label.clone()
    };
    let name = div()
        .flex_none()
        .w(px(LABELS))
        .min_w_0()
        .child(div().text_size(px(12.5)).font_weight(EMPHASIS).child(label))
        .children(setting.help.clone().map(|help| {
            div()
                .mt(px(3.0))
                .text_size(px(11.0))
                .text_color(theme.c.muted)
                .child(help)
        }));
    div()
        .py(px(10.0))
        .flex()
        .items_start()
        .gap(px(16.0))
        .border_b_1()
        .border_color(theme.c.line)
        .child(name)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(control(page, setting, theme, cx)),
        )
        .into_any_element()
}

/// What the tests call the control of `setting`.
fn named(setting: &ServerSetting) -> SharedString {
    format!("setting-{}", setting.key).into()
}

/// The control that edits `setting`, as its kind asks.
fn control(
    page: &SettingsPage,
    setting: &ServerSetting,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let field = page.field(&setting.key).cloned();
    match (Kind::of(setting), field) {
        (Kind::Switch, _) => switch(page, setting, cx),
        (Kind::Choice, _) => choice(page, setting, cx),
        (Kind::Country, _) => country(page, setting, cx),
        (Kind::Html, Some(field)) => html(page, setting, field, theme, cx),
        (Kind::Code, Some(field)) => lines(setting, field, theme).into_any_element(),
        (_, Some(field)) => TextBox::new(field).named(named(setting)).into_any_element(),
        (_, None) => div().into_any_element(),
    }
}

/// A switch, for a setting that is on or off.
fn switch(page: &SettingsPage, setting: &ServerSetting, cx: &mut Context<Shell>) -> AnyElement {
    let on = matches!(page.value_of(setting), "true" | "1");
    let key = setting.key.clone();
    let name = named(setting);
    div()
        .id(ElementId::Name(name.clone()))
        .debug_selector(move || name.to_string())
        .py(px(6.0))
        .cursor_pointer()
        .child(Switch::new(on))
        .on_click(cx.listener(move |shell, _, _, cx| {
            let flipped = if on { "false" } else { "true" };
            shell.edit_setting(&key, flipped.to_owned(), cx);
        }))
        .into_any_element()
}

/// A dropdown of the values the server lists. A value it sent that is not
/// among them is still the value, and listed first: leaving it out would
/// change the setting without anybody choosing to.
fn choice(page: &SettingsPage, setting: &ServerSetting, cx: &mut Context<Shell>) -> AnyElement {
    let value = page.value_of(setting).to_owned();
    let mut values: Vec<String> = Vec::new();
    if !value.is_empty() && !setting.options.contains(&value) {
        values.push(value.clone());
    }
    values.extend(setting.options.iter().cloned());
    let chosen = values.iter().position(|one| *one == value).unwrap_or(0);
    dropdown(setting, values.clone(), values, chosen, cx)
}

/// A dropdown of the countries, by name, the code kept; a code the list
/// does not know is still the value, and listed by itself.
fn country(page: &SettingsPage, setting: &ServerSetting, cx: &mut Context<Shell>) -> AnyElement {
    let value = page.value_of(setting).to_owned();
    let lower = value.to_ascii_lowercase();
    let mut values = vec![String::new()];
    let mut names = vec!["-".to_owned()];
    if !value.is_empty() && name_of(&lower).is_none() {
        values.push(lower.clone());
        names.push(value);
    }
    for (code, name) in COUNTRIES {
        values.push(code.to_owned());
        names.push(name.to_owned());
    }
    let chosen = values.iter().position(|one| *one == lower).unwrap_or(0);
    dropdown(setting, names, values, chosen, cx)
}

/// A dropdown that shows `names` and sets the value beside the one chosen.
fn dropdown(
    setting: &ServerSetting,
    names: Vec<String>,
    values: Vec<String>,
    chosen: usize,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let key = setting.key.clone();
    Select::new(
        named(setting),
        names.into_iter().map(SharedString::from).collect(),
        chosen,
    )
    .on_choose(cx.listener(move |shell, at: &usize, _, cx| {
        if let Some(value) = values.get(*at) {
            shell.edit_setting(&key, value.clone(), cx);
        }
    }))
    .into_any_element()
}

/// A box of several lines in the fixed-width face, for source.
fn lines(
    setting: &ServerSetting,
    field: gpui::Entity<super::super::text_input::TextInput>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    let name = named(setting);
    div()
        .debug_selector(move || name.to_string())
        .min_h(px(LINES))
        .px(px(13.0))
        .py(px(9.0))
        .rounded(theme.skin.radius_md)
        .bg(theme.c.input)
        .border_1()
        .border_color(theme.c.line2)
        .text_size(px(12.5))
        .font_family(theme.skin.mono.clone())
        .child(field)
}

/// Markup: its source, or what a connecting client will see of it, as
/// the welcome dialog draws it; the way between them over it.
///
/// The web UI has a third way, a visual editor; this view has none for a
/// whole document, so markup is written as source here.
fn html(
    page: &SettingsPage,
    setting: &ServerSetting,
    field: gpui::Entity<super::super::text_input::TextInput>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let previewing = page.previews.get(&setting.key);
    let modes = div()
        .flex()
        .justify_end()
        .gap(px(4.0))
        .child(mode(setting, false, previewing.is_none(), theme, cx))
        .child(mode(setting, true, previewing.is_some(), theme, cx));
    let shown = match previewing {
        Some(read) => preview(setting, read.as_ref(), theme),
        None => lines(setting, field, theme).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(modes)
        .child(shown)
        .into_any_element()
}

/// One of the ways to look at markup, as a small segment.
fn mode(
    setting: &ServerSetting,
    preview: bool,
    on: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let key = setting.key.clone();
    let name: SharedString = format!(
        "{}-{}",
        named(setting),
        if preview { "preview" } else { "source" }
    )
    .into();
    let selector = name.clone();
    div()
        .id(ElementId::Name(name))
        .debug_selector(move || selector.to_string())
        .px(px(8.0))
        .py(px(2.0))
        .rounded(theme.skin.radius_sm)
        .text_size(px(11.0))
        .font_weight(EMPHASIS)
        .cursor_pointer()
        .text_color(if on { theme.c.accent } else { theme.c.muted })
        .when(on, |segment| segment.bg(theme.c.accent_soft))
        .when(!on, |segment| {
            let text = theme.c.text;
            segment.hover(move |hovered| hovered.text_color(text))
        })
        .child(if preview { t!("Preview") } else { t!("HTML") })
        .on_click(cx.listener(move |shell, _, _, cx| shell.preview_setting(&key, preview, cx)))
}

/// The markup as it will be shown, or that nothing of it will be.
fn preview(setting: &ServerSetting, read: Option<&Arc<Page>>, theme: &Theme) -> AnyElement {
    let name: SharedString = format!("{}-shown", named(setting)).into();
    let selector = name.clone();
    let shown = match read {
        None => div().into_any_element(),
        Some(read) if read.is_empty() => div()
            .text_size(px(11.5))
            .text_color(theme.c.muted)
            .child(t!(
                "Nothing to show. This setting is empty, or every part of it was removed by the safety filter every client applies before rendering it."
            ))
            .into_any_element(),
        Some(read) => {
            PageView::new(name.clone(), Arc::clone(read), Surface::text(12.5, 1.5, theme))
                .into_any_element()
        }
    };
    ScrollArea::div(
        name.clone(),
        div()
            .id(ElementId::Name(name))
            .debug_selector(move || selector.to_string())
            .min_h(px(PREVIEW_LEAST))
            .max_h(px(PREVIEW_MOST))
            .overflow_y_scroll()
            .p(px(13.0))
            .rounded(theme.skin.radius_md)
            .bg(theme.c.card)
            .border_1()
            .border_color(theme.c.line2)
            .child(shown),
    )
    .into_any_element()
}
