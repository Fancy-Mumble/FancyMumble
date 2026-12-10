//! The live figures on somebody's sheet, as the web UI's `ConnectionCharts`
//! draws them: the round trips over the last 45 seconds as two lines, and a
//! strip of bars each for bandwidth and packet loss.

use std::collections::VecDeque;

use gpui::{
    AnyElement, Bounds, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Styled, canvas, div,
    point, prelude::*, px, relative,
};

use super::model::{Sample, WINDOW};
use crate::theme::Theme;
use crate::words::t;

/// How tall the round-trip chart is.
const CHART_HIGH: f32 = 64.0;

/// How tall a strip of bars is.
const STRIP_HIGH: f32 = 26.0;

/// Where reading `index` of `count` stands across `width`: the newest at
/// the right edge, and a window not yet full filling in from the right.
#[expect(clippy::cast_precision_loss, reason = "a slot among a few dozen")]
fn slot_x(index: usize, count: usize, width: f32) -> f32 {
    let slots = WINDOW.max(count);
    (index + (slots - count)) as f32 / (slots - 1) as f32 * width
}

/// The range a chart of `values` spans, with room above and below its lines
/// for the labels of its ends to sit clear of them. Its own range, and not
/// pinned to zero: on a decent connection that is a flat line.
pub(super) fn range(values: impl Iterator<Item = f32>) -> Option<(f32, f32)> {
    let (low, high) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    let pad = ((high - low) * 0.3).max(1.0);
    Some(((low - pad).max(0.0), high + pad))
}

/// The UDP and TCP round trips over the window: UDP, the voice's, in the
/// accent with a wash under it; TCP dashed in the text colour, so the two
/// read apart by their line before their colour.
pub(super) fn round_trips(samples: &VecDeque<Sample>, theme: &Theme) -> AnyElement {
    let count = samples.len();
    let points: Vec<(f32, f32)> = samples.iter().map(|s| (s.udp_ms, s.tcp_ms)).collect();
    let span = range(points.iter().flat_map(|(udp, tcp)| [*udp, *tcp]));
    let (accent, text, line) = (theme.c.accent, theme.c.text, theme.c.line);
    let lines = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            for step in [0.25, 0.5, 0.75] {
                let mut rule = PathBuilder::stroke(px(1.0));
                rule.move_to(at(0.0, height * step));
                rule.line_to(at(width, height * step));
                if let Ok(rule) = rule.build() {
                    window.paint_path(rule, line);
                }
            }
            let Some((bottom, top)) = span.filter(|_| count > 1) else {
                return;
            };
            let y = |value: f32| (top - value) / (top - bottom) * height;
            let x = |index: usize| slot_x(index, count, width);
            // The wash under the voice's line, then the two lines.
            let mut wash = PathBuilder::fill();
            wash.move_to(at(x(0), height));
            for (index, (udp, _)) in points.iter().enumerate() {
                wash.line_to(at(x(index), y(*udp)));
            }
            wash.line_to(at(x(count - 1), height));
            wash.close();
            if let Ok(wash) = wash.build() {
                window.paint_path(wash, Hsla { a: 0.14, ..accent });
            }
            let mut tcp = PathBuilder::stroke(px(1.5)).dash_array(&[px(4.0), px(3.0)]);
            let mut udp = PathBuilder::stroke(px(2.0));
            for (index, (udp_ms, tcp_ms)) in points.iter().enumerate() {
                let (on_udp, on_tcp) = (at(x(index), y(*udp_ms)), at(x(index), y(*tcp_ms)));
                if index == 0 {
                    udp.move_to(on_udp);
                    tcp.move_to(on_tcp);
                } else {
                    udp.line_to(on_udp);
                    tcp.line_to(on_tcp);
                }
            }
            if let Ok(tcp) = tcp.build() {
                window.paint_path(tcp, Hsla { a: 0.75, ..text });
            }
            if let Ok(udp) = udp.build() {
                window.paint_path(udp, accent);
            }
        },
    )
    .absolute()
    .inset_0();
    let scale = |high: f32, top: bool| {
        div()
            .absolute()
            .left(px(6.0))
            .when(top, |label| label.top(px(4.0)))
            .when(!top, |label| label.bottom(px(4.0)))
            .px(px(4.0))
            .rounded(px(4.0))
            .bg(theme.c.card2)
            .text_size(px(9.5))
            .text_color(theme.c.dim)
            .child(t!("{{value}} ms", value = format!("{high:.0}")))
    };
    div()
        .debug_selector(|| "sheet-round-trips".to_owned())
        .relative()
        .h(px(CHART_HIGH))
        .rounded(px(8.0))
        .overflow_hidden()
        .bg(theme.c.card2)
        .child(lines)
        .map(|chart| match span.filter(|_| count > 1) {
            Some((low, high)) => chart.child(scale(high, true)).child(scale(low, false)),
            None => chart.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(theme.c.dim)
                    .child(t!("Collecting readings…")),
            ),
        })
        .into_any_element()
}

/// One thin bar a reading, the newest at the right, scaled to the window's
/// largest. A reading that is missing is a stub, so the strip keeps time.
pub(super) fn strip(values: &[Option<f32>], ink: Hsla, theme: &Theme) -> AnyElement {
    let largest = values.iter().flatten().copied().fold(0.0_f32, f32::max);
    let largest = if largest > 0.0 { largest } else { 1.0 };
    let empty = WINDOW.saturating_sub(values.len());
    let bar = |value: Option<f32>| {
        let (tall, colour) = match value {
            Some(value) => ((value / largest).clamp(0.0, 1.0), ink),
            None => (0.0, theme.c.line),
        };
        div()
            .flex_1()
            .min_h(px(2.0))
            .h(relative(tall))
            .rounded(px(1.0))
            .bg(colour)
    };
    div()
        .h(px(STRIP_HIGH))
        .flex()
        .items_end()
        .gap(px(2.0))
        .children((0..empty).map(|_| div().flex_1()))
        .children(values.iter().map(|value| bar(*value)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_reading_stands_at_the_right_edge() {
        assert!((slot_x(44, 45, 480.0) - 480.0).abs() < 0.01);
        assert!((slot_x(0, 45, 480.0)).abs() < 0.01);
        assert!(
            (slot_x(1, 2, 480.0) - 480.0).abs() < 0.01,
            "a new window fills from the right"
        );
    }

    #[test]
    fn a_chart_spans_its_own_range_with_room_round_it() {
        assert_eq!(range(std::iter::empty()), None);
        let (low, high) = range([24.0, 26.0].into_iter()).expect("a range");
        assert!(low < 24.0 && high > 26.0);
        assert!(low >= 0.0);
        let (low, _) = range([0.5].into_iter()).expect("a range");
        assert!(low.abs() < f32::EPSILON, "never under nothing");
    }
}
