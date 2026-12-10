//! What developer mode adds to a channel's sheet: what the server granted
//! here, bit by bit, and what putting heavy messages away is doing to the
//! conversation - the machinery that is invisible when it works.

use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px,
};

use super::super::Shell;
use super::super::admin_pages::PERMISSIONS;
use super::super::kit::{IconButton, icon};
use super::{caps, fact};
use crate::engine::{Channel, Conversation};
use crate::rights::Right;
use crate::theme::Theme;
use crate::words::t;

/// The permissions card: the raw mask, and what it grants and withholds.
pub(super) fn permissions(channel: &Channel, theme: &Theme, cx: &mut Context<Shell>) -> AnyElement {
    let bits = channel.rights.bits();
    let chip = div()
        .ml_auto()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .px(px(8.0))
                .py(px(2.0))
                .rounded_full()
                .bg(theme.c.accent_soft)
                .text_size(px(9.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.c.accent_text)
                .child(t!("Developer mode")),
        )
        .child(
            IconButton::new("channel-sheet-refresh", "refresh-cw")
                .size(24.0)
                .glyph_size(12.0)
                .tip(t!("Force refresh state"))
                .on_click(cx.listener(|shell, _, _, cx| {
                    shell.take_snapshot();
                    cx.notify();
                })),
        )
        .into_any_element();
    let raw = bits.map_or_else(|| "null".to_owned(), |bits| format!("0x{bits:08X}"));
    let can_delete = channel.history && channel.rights.has(Right::DELETE_MESSAGE);
    let channel_bits = PERMISSIONS.iter().filter(|(_, _, root_only)| !root_only);
    let card = super::card(&t!("Permissions"), Some(chip), theme)
        .debug_selector(|| "channel-sheet-permissions".to_owned())
        .child(fact(t!("Raw"), raw, true, theme))
        .child(fact(t!("canDelete"), can_delete.to_string(), true, theme));
    let Some(bits) = bits else {
        return card.into_any_element();
    };
    let (granted, withheld): (Vec<_>, Vec<_>) =
        channel_bits.partition(|(bit, _, _)| bits & bit != 0);
    let group = |held: bool, perms: &[&(u32, &'static str, bool)]| -> Option<Div> {
        (!perms.is_empty()).then(|| {
            let count = perms.len();
            let label = if held {
                t!("Granted — {{count}}", "Granted — {{count}}", count = count)
            } else {
                t!(
                    "Withheld — {{count}}",
                    "Withheld — {{count}}",
                    count = count
                )
            };
            div()
                .mt(px(12.0))
                .child(div().mb(px(8.0)).child(caps(&label, 10.0, theme)))
                .child(
                    div().flex().flex_wrap().gap(px(5.0)).children(
                        perms
                            .iter()
                            .map(|&&(bit, name, _)| permission(bit, name, held, theme)),
                    ),
                )
        })
    };
    card.children(group(true, &granted))
        .children(group(false, &withheld))
        .into_any_element()
}

/// One permission, as a chip: lit where it is held, dashed where not.
fn permission(bit: u32, name: &'static str, held: bool, theme: &Theme) -> AnyElement {
    div()
        .id(SharedString::from(format!("permission-{bit:x}")))
        .debug_selector(move || format!("permission-{bit:x}-{held}"))
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded_full()
        .font_family(theme.skin.mono.clone())
        .text_size(px(10.5))
        .tooltip(super::super::kit::keyed_tip(
            format!("0x{bit:X}"),
            None::<SharedString>,
        ))
        .map(|chip| {
            if held {
                chip.bg(theme.c.accent_soft)
                    .text_color(theme.c.accent_text)
                    .child(icon("check", 8.0, theme.c.accent_text))
            } else {
                chip.border_1()
                    .border_dashed()
                    .border_color(theme.c.line2)
                    .text_color(theme.c.dim)
            }
        })
        .child(name)
        .into_any_element()
}

/// What putting heavy messages away is doing to the open conversation,
/// when it is this channel's.
pub(super) fn offload(shell: &Shell, channel: &Channel, theme: &Theme) -> AnyElement {
    let card = super::card(&t!("Offload queue"), None, theme)
        .debug_selector(|| "channel-sheet-offload".to_owned());
    if shell.shown != Some(Conversation::Channel(channel.id)) {
        return card
            .child(
                div()
                    .text_size(px(12.0))
                    .italic()
                    .text_color(theme.c.dim)
                    .child(t!("Open this channel to see what it is holding.")),
            )
            .into_any_element();
    }
    let figures = Figures::of(shell);
    let busy = figures.queued + figures.reading;
    let words = |bytes: usize| super::super::bytes_in_words(bytes as u64);
    let status = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(icon("cloud-upload", 13.0, theme.c.dim))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.c.text)
                .child(if busy > 0 {
                    t!("{{count}} in flight", "{{count}} in flight", count = busy)
                } else {
                    t!("Nothing queued")
                }),
        )
        .child(
            div()
                .ml_auto()
                .px(px(7.0))
                .py(px(2.0))
                .rounded_full()
                .bg(theme.c.card2)
                .font_family(theme.skin.mono.clone())
                .text_size(px(10.5))
                .text_color(theme.c.muted)
                .child(if busy > 0 { t!("working") } else { t!("idle") }),
        );
    card.child(status)
        .child(
            div()
                .mt(px(8.0))
                .child(fact(
                    t!("heavy bodies"),
                    figures.heavy.to_string(),
                    true,
                    theme,
                ))
                .child(fact(
                    t!("in cold storage"),
                    figures.away.to_string(),
                    true,
                    theme,
                ))
                .child(fact(
                    t!("queued to write"),
                    figures.queued.to_string(),
                    true,
                    theme,
                ))
                .child(fact(
                    t!("reading back"),
                    figures.reading.to_string(),
                    true,
                    theme,
                ))
                .child(fact(t!("heap freed"), words(figures.freed), true, theme))
                .child(fact(t!("still inline"), words(figures.inline), true, theme))
                .child(fact(
                    t!("all channels (away · queued · reading)"),
                    format!(
                        "{} · {} · {}",
                        shell.engine.kept_count(),
                        figures.queued,
                        figures.reading
                    ),
                    true,
                    theme,
                )),
        )
        .into_any_element()
}

/// The open conversation's heavy messages, counted.
#[derive(Debug, Default, PartialEq, Eq)]
struct Figures {
    /// Messages heavy with pictures, put away or not.
    heavy: usize,
    /// Of those, the ones put away.
    away: usize,
    /// Heavy ones not put away yet.
    queued: usize,
    /// Put-away ones whose pictures are being read back to be drawn.
    reading: usize,
    /// What putting them away gave the heap back, in bytes.
    freed: usize,
    /// What the heavy ones still held weigh, in bytes.
    inline: usize,
}

impl Figures {
    fn of(shell: &Shell) -> Self {
        let mut figures = Self::default();
        for (at, message) in shell.messages.iter().enumerate() {
            let away = crate::away::is_light(&message.html);
            let heavy = away || crate::away::is_heavy(&message.html);
            if !heavy {
                continue;
            }
            figures.heavy += 1;
            if away {
                figures.away += 1;
                figures.freed += message
                    .id
                    .as_ref()
                    .and_then(|id| shell.engine.kept_weight(id))
                    .unwrap_or(0);
                if shell.bodies.get(&at).is_some_and(|body| body.is_reading()) {
                    figures.reading += 1;
                }
            } else {
                figures.queued += 1;
                figures.inline += message.html.len();
            }
        }
        figures
    }
}
