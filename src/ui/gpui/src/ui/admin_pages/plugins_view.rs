//! The Server plugins page as it is drawn: its title with the way to read
//! the list again, where the server keeps its plugins, why the last request
//! failed, and a card for each plugin with what can be done to it.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Card, Dialog, Emphasis, IconButton, Note, PageTitle, Size, Tone, icon,
};
use super::plugins::Plugins;
use super::server_parts::{badge, empty, scrolled};
use crate::engine::AdminPlugin;
use crate::theme::Theme;
use crate::words::t;

/// How wide the page is at most: a reading column, as the web UI's.
const WIDEST: f32 = 760.0;

/// The page.
pub(super) fn render(
    page: &Plugins,
    supported: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = PageTitle::new(t!("Server Plugins")).below(20.0);
    if !supported {
        return div()
            .id("admin-plugins-page")
            .max_w(px(WIDEST))
            .child(title)
            .child(
                div()
                    .debug_selector(|| "plugins-unsupported".to_owned())
                    .child(Banner::new(Note::Info).child(t!(
                        "This feature requires Fancy Mumble server version 0.4.0 or later."
                    ))),
            )
            .into_any_element();
    }
    let refresh = Button::new("plugins-refresh", t!("Refresh"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .start_icon("refresh-cw")
        .disabled(page.loading)
        .on_click(cx.listener(|shell, _, _, cx| shell.refresh_plugins(cx)));
    div()
        .id("admin-plugins-page")
        .max_w(px(WIDEST))
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title.action(refresh))
        .child(scrolled("plugins-body", body(page, theme, cx)))
        .into_any_element()
}

/// Under the title: the directory, the error, and the list.
fn body(page: &Plugins, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_col()
        .when_some(page.dir.clone(), |body, dir| {
            body.child(
                div()
                    .mb(px(12.0))
                    .text_size(px(11.0))
                    .text_color(theme.c.muted)
                    .child(format!("{}: ", t!("Plugins directory")))
                    .child(
                        div()
                            .font_family(theme.skin.mono.clone())
                            .child(SharedString::from(dir)),
                    )
                    .flex()
                    .flex_wrap(),
            )
        })
        .when_some(page.error.clone(), |body, error| {
            body.child(
                div()
                    .debug_selector(|| "plugins-error".to_owned())
                    .mt(px(-10.0))
                    .mb(px(12.0))
                    .child(Banner::new(Note::Danger).child(error)),
            )
        })
        .child(list(page, theme, cx))
}

/// The cards, or what the page says while it has none.
fn list(page: &Plugins, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    if page.list.is_empty() {
        return if page.loading {
            empty("plugins-empty", None, t!("Loading plugins..."), theme)
        } else {
            empty(
                "plugins-empty",
                Some("puzzle"),
                t!("No plugins installed on the server."),
                theme,
            )
        };
    }
    div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .children(
            page.list
                .iter()
                .enumerate()
                .map(|(at, plugin)| card(at, plugin, page.busy.as_deref(), theme, cx)),
        )
        .into_any_element()
}

/// One plugin: its name with what stands out about it, where its file is,
/// and what can be done to it.
fn card(
    at: usize,
    plugin: &AdminPlugin,
    busy: Option<&str>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    div()
        .id(("plugin", at))
        .debug_selector(move || format!("plugin-{at}"))
        .child(
            Card::new().px(px(14.0)).py(px(12.0)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(icon("puzzle", 24.0, theme.c.muted))
                    .child(about(plugin, theme))
                    .child(actions(at, plugin, busy == Some(plugin.name.as_str()), cx)),
            ),
        )
        .into_any_element()
}

/// Its name, version and badges, and its path under them.
fn about(plugin: &AdminPlugin, theme: &Theme) -> impl IntoElement + use<> {
    let broken = plugin.load_error.is_some();
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(crate::ui::widgets::EMPHASIS)
                        .child(SharedString::from(plugin.name.clone())),
                )
                .when(!broken && !plugin.version.is_empty(), |line| {
                    line.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.c.dim)
                            .child(format!("v{}", plugin.version)),
                    )
                })
                .when(plugin.marketplace_id.is_some(), |line| {
                    line.child(badge(t!("Marketplace"), theme.c.muted, theme))
                })
                // Switched on but not loaded: the server runs an older
                // instance than the file on disk.
                .when(!plugin.loaded && plugin.enabled, |line| {
                    line.child(badge(t!("Restart pending"), theme.c.warn, theme))
                })
                .when(broken, |line| {
                    line.child(badge(t!("Broken"), theme.c.bad, theme))
                }),
        )
        .when_some(plugin.path.clone(), |about, path| {
            about.child(
                div()
                    .mt(px(2.0))
                    .font_family(theme.skin.mono.clone())
                    .text_size(px(10.5))
                    .text_color(theme.c.dim)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(path)),
            )
        })
        .when_some(plugin.load_error.clone(), |about, why| {
            about.child(
                div()
                    .mt(px(2.0))
                    .text_size(px(10.5))
                    .text_color(theme.c.bad)
                    .child(SharedString::from(why)),
            )
        })
}

/// Switch it, reload it, remove it.
fn actions(
    at: usize,
    plugin: &AdminPlugin,
    busy: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let broken = plugin.load_error.is_some();
    let words = if broken {
        t!("Incompatible")
    } else if plugin.enabled {
        t!("Enabled")
    } else {
        t!("Disabled")
    };
    let name = plugin.name.clone();
    let toggle = Button::new("plugin-toggle", words)
        .selector(format!("plugin-toggle-{at}"))
        .size(Size::Compact)
        .start_icon("power")
        .emphasis(if plugin.enabled {
            Emphasis::Contained
        } else {
            Emphasis::Outlined
        })
        .disabled(busy || broken)
        .on_click(cx.listener(move |shell, _, _, cx| shell.toggle_plugin(&name, cx)));
    let name = plugin.name.clone();
    let reload = plugin.enabled.then(|| {
        Button::new("plugin-reload", t!("Reload"))
            .selector(format!("plugin-reload-{at}"))
            .size(Size::Compact)
            .start_icon("refresh-cw")
            .emphasis(Emphasis::Outlined)
            .disabled(busy)
            .on_click(cx.listener(move |shell, _, _, cx| shell.reload_plugin(&name, cx)))
    });
    // A plugin that comes with the server has no file to remove, and the
    // server would refuse.
    let name = plugin.name.clone();
    let uninstall = (!plugin.builtin).then(|| {
        IconButton::at("plugin-uninstall", at, "trash-2")
            .size(30.0)
            .glyph_size(14.0)
            .tip(t!("Uninstall plugin"))
            .faded(busy)
            .on_click(cx.listener(move |shell, _, _, cx| {
                if shell.plugins_page().is_some_and(|page| page.busy.is_none()) {
                    shell.ask_uninstall_plugin(Some(name.clone()), cx);
                }
            }))
    });
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(toggle)
        .children(reload)
        .children(uninstall)
}

/// The question whether to remove a plugin, while it is asked.
pub(super) fn dialog(page: &Plugins, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let name = page.uninstalling.clone()?;
    Some(
        Dialog::new("plugin-uninstall-dialog")
            .w(px(444.0))
            .gap(px(14.0))
            .p(px(22.0))
            .title(t!("Uninstall plugin"))
            .on_dismiss(cx.listener(|shell, _, _, cx| shell.ask_uninstall_plugin(None, cx)))
            .child(div().text_size(px(12.5)).child(t!(
                "Uninstall plugin \"{{name}}\"? This removes it from the server.",
                name = name
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        Button::new("plugin-uninstall-cancel", t!("Cancel")).on_click(
                            cx.listener(|shell, _, _, cx| shell.ask_uninstall_plugin(None, cx)),
                        ),
                    )
                    .child(
                        Button::new("plugin-uninstall-confirm", t!("Uninstall plugin"))
                            .emphasis(Emphasis::Contained)
                            .tone(Tone::Danger)
                            .on_click(
                                cx.listener(|shell, _, _, cx| shell.confirm_uninstall_plugin(cx)),
                            ),
                    ),
            )
            .into_any_element(),
    )
}
