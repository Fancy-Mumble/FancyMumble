//! A marketplace plugin's own page as it is drawn: its banner and head with
//! the way to install it, what stands in the way, and below them what the
//! marketplace says of it: screenshots, capabilities, tags, ratings, its
//! settings, its README, its versions, its licence and source.

use std::sync::Arc;

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::super::Shell;
use super::super::kit::{
    Banner, Button, Card, Emphasis, GroupTitle, Note, PageTitle, PageView, Size, Surface, icon,
};
use super::market::{Detail, Market, Shown, incompatible_words};
use super::market_view::{ack_banner, facts, plugin_icon, slant};
use super::server_parts::{accent_pill, pill, scrolled};
use crate::marketplace::{self, Plugin, Version};
use crate::theme::Theme;
use crate::ui::widgets::EMPHASIS;
use crate::words::t;

/// How tall the banner is.
const BANNER: f32 = 110.0;

/// The page.
pub(super) fn render(
    market: &Market,
    detail: &Detail,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = detail.plugin.as_ref().map_or_else(
        || t!("Plugin Marketplace"),
        |plugin| plugin.name.clone().into(),
    );
    let back = Button::new("marketplace-back", t!("Back"))
        .emphasis(Emphasis::Outlined)
        .size(Size::Compact)
        .start_icon("arrow-left")
        .on_click(cx.listener(|shell, _, _, cx| shell.close_market_plugin(cx)));
    div()
        .id("admin-marketplace-plugin")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(PageTitle::new(title).below(20.0).action(back))
        .child(scrolled(
            "marketplace-plugin-body",
            body(market, detail, can_install, theme, cx),
        ))
        .into_any_element()
}

/// Under the title.
fn body(
    market: &Market,
    detail: &Detail,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let mut body = div()
        .when(detail.loading, |body| {
            body.child(
                div()
                    .debug_selector(|| "marketplace-plugin-loading".to_owned())
                    .text_size(px(12.0))
                    .text_color(theme.c.muted)
                    .child(t!("Loading marketplace...")),
            )
        })
        .when_some(detail.error.clone(), |body, error| {
            body.child(
                div()
                    .debug_selector(|| "marketplace-plugin-error".to_owned())
                    .child(Banner::new(Note::Danger).child(error)),
            )
        });
    let Some(plugin) = detail.plugin.as_ref() else {
        return body;
    };
    body = body
        .child(head(market, detail, plugin, can_install, theme, cx))
        .when(!can_install, |body| {
            body.child(Banner::new(Note::Warn).child(t!(
                "Installing plugins requires Fancy Mumble server version 0.4.0 or later."
            )))
        })
        .when(plugin.incompatible(), |body| {
            body.child(Banner::new(Note::Warn).child(incompatible_words()))
        })
        .when_some(detail.ack.as_ref(), |body, ack| {
            body.child(ack_banner("marketplace-plugin-ack", ack))
        })
        .when_some(plugin.description.clone(), |body, about| {
            body.child(
                div()
                    .mt(px(16.0))
                    .text_size(px(12.5))
                    .line_height(gpui::relative(1.6))
                    .child(about),
            )
        });
    body.children(gallery(market, plugin))
        .children(pills(t!("Capabilities"), &plugin.capabilities, theme))
        .children(pills(t!("Tags"), &plugin.tags, theme))
        .children(ratings(plugin, theme))
        .children(configuration(plugin, theme))
        .children(readme(detail, theme, cx))
        .children(versions(&plugin.versions, theme))
        .children(footer(plugin, theme))
}

/// The card at the head: the banner, the icon over its edge, the name and
/// what is known of it, and what can be done.
fn head(
    market: &Market,
    detail: &Detail,
    plugin: &Plugin,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let banner_url = marketplace::picture_url(plugin.banner_url.as_deref(), &market.base);
    let banner = div().h(px(BANNER)).w_full().overflow_hidden();
    let banner = match market.picture(banner_url.as_ref()) {
        Some(Shown::Got(picture)) => banner.child(
            gpui::img(Arc::clone(picture))
                .size_full()
                .object_fit(gpui::ObjectFit::Cover),
        ),
        _ => {
            let (from, to) = marketplace::banner_colours(plugin.seed());
            banner.bg(slant(from, to))
        }
    };
    Card::new()
        .p(px(0.0))
        .overflow_hidden()
        .child(banner)
        .child(
            div()
                .px(px(16.0))
                .py(px(14.0))
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(14.0))
                .child(div().mt(px(-32.0)).child(plugin_icon(
                    plugin,
                    market,
                    54.0,
                    theme.skin.radius_lg,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(7.0))
                                .child(
                                    div()
                                        .text_size(px(17.0))
                                        .font_weight(EMPHASIS)
                                        .child(SharedString::from(plugin.name.clone())),
                                )
                                .when(plugin.official, |line| {
                                    line.child(accent_pill(t!("Official"), 10.0, theme))
                                }),
                        )
                        .child(
                            div()
                                .mt(px(4.0))
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(10.0))
                                .text_size(px(11.0))
                                .text_color(theme.c.muted)
                                .children(facts(plugin, false, true, theme)),
                        ),
                )
                .child(actions(market, detail, plugin, can_install, theme, cx)),
        )
}

/// Installed, Install, Open in store, Homepage.
fn actions(
    market: &Market,
    detail: &Detail,
    plugin: &Plugin,
    can_install: bool,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let installed = market.installed(&plugin.id);
    let id = plugin.id.clone();
    let install = Button::new(
        "marketplace-plugin-install",
        if detail.installing {
            t!("Installing...")
        } else {
            t!("Install")
        },
    )
    .size(Size::Compact)
    .start_icon("download")
    .emphasis(Emphasis::Contained)
    .disabled(
        detail.installing
            || !can_install
            || plugin.manifest_url.is_none()
            || plugin.incompatible()
            || installed,
    )
    .on_click(cx.listener(move |shell, _, _, cx| shell.install_market_plugin(&id, cx)));
    let store = marketplace::store_url(&market.base, &plugin.id).map(|url| {
        Button::new("marketplace-plugin-store", t!("Open in store"))
            .size(Size::Compact)
            .start_icon("globe")
            .emphasis(Emphasis::Outlined)
            .on_click(move |_, _, cx| cx.open_url(&url))
    });
    let homepage = plugin.homepage.clone().map(|url| {
        Button::new("marketplace-plugin-homepage", t!("Homepage"))
            .size(Size::Compact)
            .emphasis(Emphasis::Outlined)
            .on_click(move |_, _, cx| cx.open_url(&url))
    });
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .when(installed, |row| {
            row.child(
                div()
                    .debug_selector(|| "marketplace-plugin-installed".to_owned())
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .text_size(px(11.0))
                    .text_color(theme.c.ok)
                    .child(icon("check", 12.0, theme.c.ok))
                    .child(t!("Installed")),
            )
        })
        .child(install)
        .children(store)
        .children(homepage)
}

/// The screenshots, in a row that scrolls sideways.
fn gallery(market: &Market, plugin: &Plugin) -> Option<AnyElement> {
    let shots: Vec<Arc<gpui::Image>> = plugin
        .gallery
        .iter()
        .filter_map(|url| marketplace::picture_url(Some(url), &market.base))
        .filter_map(|url| match market.pictures.get(&url) {
            Some(Shown::Got(picture)) => Some(Arc::clone(picture)),
            _ => None,
        })
        .collect();
    if shots.is_empty() {
        return None;
    }
    Some(
        div()
            .child(GroupTitle::new(t!("Screenshots")))
            .child(
                div()
                    .id("marketplace-gallery")
                    .overflow_x_scroll()
                    .pb(px(6.0))
                    .flex()
                    .gap(px(8.0))
                    .children(shots.into_iter().map(|shot| {
                        let size = shot_size(&shot);
                        div()
                            .flex_none()
                            .h(px(160.0))
                            .w(px(size))
                            .rounded(px(8.0))
                            .overflow_hidden()
                            .child(
                                gpui::img(shot)
                                    .size_full()
                                    .object_fit(gpui::ObjectFit::Contain),
                            )
                    })),
            )
            .into_any_element(),
    )
}

/// How wide a screenshot 160 high is.
fn shot_size(shot: &gpui::Image) -> f32 {
    image::load_from_memory(shot.bytes())
        .ok()
        .map_or(284.0, |decoded| {
            let (width, height) = (decoded.width(), decoded.height());
            let width = f32::from(u16::try_from(width).unwrap_or(u16::MAX));
            let height = f32::from(u16::try_from(height.max(1)).unwrap_or(u16::MAX));
            160.0 * width / height
        })
}

/// A heading and its words as pills, where there are any.
fn pills(title: SharedString, words: &[String], theme: &Theme) -> Option<AnyElement> {
    (!words.is_empty()).then(|| {
        div()
            .child(GroupTitle::new(title))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(words.iter().map(|word| pill(word.clone(), 10.5, theme))),
            )
            .into_any_element()
    })
}

/// The stars, as the marketplace counted them. Reviews need a sign-in and
/// live elsewhere, so only the tally is shown, as the web UI shows it.
fn ratings(plugin: &Plugin, theme: &Theme) -> Option<AnyElement> {
    let rating = plugin.rating?;
    let total = plugin.ratings();
    if total == 0 {
        return None;
    }
    let rounded = rating.round();
    let stars = (1..=5u8).map(|star| {
        let lit = f32::from(star) <= rounded;
        icon("star", 13.0, if lit { theme.c.text } else { theme.c.dim })
    });
    let summary = div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .text_size(px(28.0))
                .font_weight(EMPHASIS)
                .line_height(gpui::relative(1.0))
                .child(format!("{rating:.1}")),
        )
        .child(div().mt(px(4.0)).flex().gap(px(1.0)).children(stars))
        .child(
            div()
                .mt(px(3.0))
                .text_size(px(10.5))
                .text_color(theme.c.dim)
                .child(t!("{{count}} rating", "{{count}} ratings", count = total)),
        );
    Some(
        div()
            .child(GroupTitle::new(t!("Ratings & reviews")))
            .child(
                Card::new().child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(24.0))
                        .child(summary)
                        .children(
                            plugin
                                .histogram()
                                .map(|counts| histogram(counts, total, theme)),
                        ),
                ),
            )
            .into_any_element(),
    )
}

/// How many gave each number of stars, five first, as bars.
fn histogram(counts: &[u64], total: u64, theme: &Theme) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w(px(180.0))
        .children((1..=5usize).rev().map(|stars| {
            let count = counts.get(stars - 1).copied().unwrap_or_default();
            let share = share(count, total);
            div()
                .py(px(2.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(10.5))
                .child(div().w(px(22.0)).child(format!("{stars}\u{2605}")))
                .child(
                    div()
                        .flex_1()
                        .h(px(5.0))
                        .rounded(theme.skin.radius_pill)
                        .overflow_hidden()
                        .bg(theme.c.card2)
                        .child(div().h_full().w(gpui::relative(share)).bg(theme.c.accent)),
                )
                .child(
                    div()
                        .w(px(26.0))
                        .flex()
                        .justify_end()
                        .child(count.to_string()),
                )
        }))
}

/// `count` of `total`, from 0 to 1.
fn share(count: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    let per_mille = count.saturating_mul(1000) / total;
    f32::from(u16::try_from(per_mille.min(1000)).unwrap_or(1000)) / 1000.0
}

/// The server settings it reads, as code.
fn configuration(plugin: &Plugin, theme: &Theme) -> Option<AnyElement> {
    let snippet = plugin
        .ini_snippet
        .clone()
        .filter(|snippet| !snippet.trim().is_empty())?;
    Some(
        div()
            .child(GroupTitle::new(t!("Configuration")))
            .child(
                div()
                    .id("marketplace-ini")
                    .debug_selector(|| "marketplace-ini".to_owned())
                    .p(px(12.0))
                    .rounded(theme.skin.radius_md)
                    .overflow_x_scroll()
                    .font_family(theme.skin.mono.clone())
                    .text_size(px(11.0))
                    .bg(theme.c.card2)
                    .whitespace_nowrap()
                    .children(
                        snippet
                            .lines()
                            .map(|line| div().child(SharedString::from(line.to_owned()))),
                    ),
            )
            .into_any_element(),
    )
}

/// The README, read from its Markdown and drawn as a page.
fn readme(detail: &Detail, theme: &Theme, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let page = detail.readme.clone()?;
    let viewer = cx.weak_entity();
    Some(
        div()
            .debug_selector(|| "marketplace-readme".to_owned())
            .child(GroupTitle::new("README"))
            .child(
                Card::new().child(
                    PageView::new("marketplace-readme", page, Surface::text(12.5, 1.55, theme))
                        .on_link(move |url, _, cx| {
                            let _ = viewer.update(cx, |shell, cx| shell.follow_link(url, cx));
                        }),
                ),
            )
            .into_any_element(),
    )
}

/// Each released version: its number, when, what it needs, what changed.
fn versions(versions: &[Version], theme: &Theme) -> Option<AnyElement> {
    if versions.is_empty() {
        return None;
    }
    Some(
        div()
            .child(GroupTitle::new(t!("Versions")))
            .child(
                div()
                    .debug_selector(|| "marketplace-versions".to_owned())
                    .rounded(theme.skin.radius_lg)
                    .border_1()
                    .border_color(theme.c.line)
                    .bg(theme.c.card)
                    .overflow_hidden()
                    .children(versions.iter().enumerate().map(|(at, version)| {
                        version_row(version, theme)
                            .when(at > 0, |row| row.border_t_1().border_color(theme.c.line))
                    })),
            )
            .into_any_element(),
    )
}

/// One version, as a row of the table.
fn version_row(version: &Version, theme: &Theme) -> gpui::Div {
    let mut needs = Vec::new();
    if let Some(server) = version.min_server_version.clone() {
        needs.push(div().child(t!("server ≥ {{version}}", version = server)));
    }
    if let Some(fancy) = version.min_fancy_server_version.clone() {
        needs.push(div().child(t!("Fancy server ≥ {{version}}", version = fancy)));
    }
    if let Some(abi) = version.abi_version {
        needs.push(
            div()
                .when(version.compatible == Some(false), |need| {
                    need.text_color(theme.c.bad)
                })
                .child(t!("API v{{version}}", version = abi)),
        );
    }
    div()
        .px(px(12.0))
        .py(px(8.0))
        .flex()
        .items_center()
        .gap(px(14.0))
        .text_size(px(12.0))
        .child(
            div()
                .w(px(110.0))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .font_weight(EMPHASIS)
                        .when(version.yanked, |number| number.opacity(0.5))
                        .child(SharedString::from(version.version.clone())),
                )
                .when(version.yanked, |cell| {
                    cell.child(
                        div()
                            .text_size(px(9.5))
                            .text_color(theme.c.bad)
                            .child(t!("yanked")),
                    )
                }),
        )
        .child(
            div()
                .w(px(90.0))
                .flex_none()
                .child(released(version.released_at.as_deref())),
        )
        .child(
            div()
                .w(px(200.0))
                .flex_none()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .text_size(px(10.5))
                .text_color(theme.c.muted)
                .children(needs),
        )
        .child(div().flex_1().min_w_0().child(SharedString::from(
            version.changelog.clone().unwrap_or_default(),
        )))
}

/// When a version came out, as a day.
fn released(at: Option<&str>) -> SharedString {
    at.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map(|at| {
            at.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .or_else(|| at.map(|at| at.chars().take(10).collect()))
        .unwrap_or_default()
        .into()
}

/// Its licence, and the way to its source.
fn footer(plugin: &Plugin, theme: &Theme) -> Option<AnyElement> {
    if plugin.license.is_none() && plugin.source_url.is_none() {
        return None;
    }
    let source = plugin.source_url.clone().map(|url| {
        Button::new("marketplace-plugin-source", t!("Source code"))
            .size(Size::Compact)
            .emphasis(Emphasis::Outlined)
            .on_click(move |_, _, cx| cx.open_url(&url))
    });
    Some(
        div()
            .mt(px(18.0))
            .flex()
            .items_center()
            .justify_between()
            .child(match plugin.license.clone() {
                Some(license) => div()
                    .text_size(px(11.5))
                    .text_color(theme.c.muted)
                    .child(format!("{}: ", t!("License")))
                    .child(
                        div()
                            .font_weight(EMPHASIS)
                            .text_color(theme.c.text)
                            .child(license),
                    )
                    .flex(),
                None => div(),
            })
            .children(source)
            .into_any_element(),
    )
}
