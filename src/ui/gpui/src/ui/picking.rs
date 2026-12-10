//! Picking out words of a message with the pointer, to copy them: a press
//! sets where the pick starts, a drag carries its other end, a double press
//! takes a word and a triple one the whole text. What is picked is drawn
//! under a band of the accent, and `Ctrl+C` puts it on the clipboard.
//!
//! One pick at a time, in one text: a message's quote, code or list item is
//! a text of its own. It lives on the view's thread only, so it is kept
//! there rather than threaded through every place a text is drawn.

use std::cell::RefCell;
use std::ops::Range;

use gpui::{ElementId, HighlightStyle, Hsla, Pixels, Point, SharedString, TextLayout};

/// What is picked, and in which text.
struct Pick {
    id: ElementId,
    text: SharedString,
    /// Where the press was, and where the pointer is now: in bytes of
    /// `text`, either way round.
    anchor: usize,
    head: usize,
    /// Still being drawn out: the button has not come up.
    dragging: bool,
    /// How the text was last laid out: where the pointer is, in it.
    layout: TextLayout,
}

thread_local! {
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}

/// What of the text `id` is picked, if anything is.
pub(super) fn picked_in(id: &ElementId) -> Option<Range<usize>> {
    PICK.with_borrow(|pick| {
        let pick = pick.as_ref().filter(|pick| &pick.id == id)?;
        let range = pick.anchor.min(pick.head)..pick.anchor.max(pick.head);
        (!range.is_empty()).then_some(range)
    })
}

/// The words picked, if any are.
pub(super) fn picked_text() -> Option<String> {
    PICK.with_borrow(|pick| {
        let pick = pick.as_ref()?;
        let range = pick.anchor.min(pick.head)..pick.anchor.max(pick.head);
        pick.text
            .get(range)
            .filter(|words| !words.is_empty())
            .map(str::to_owned)
    })
}

/// The text `id` was laid out again: follow it, so the pointer is read
/// against where the words are now.
pub(super) fn laid_out(id: &ElementId, layout: &TextLayout) {
    PICK.with_borrow_mut(|pick| {
        if let Some(pick) = pick.as_mut().filter(|pick| &pick.id == id) {
            pick.layout = layout.clone();
        }
    });
}

/// A press in the text `id`, the `count`th in a row, at `at`.
pub(super) fn pressed(
    id: ElementId,
    text: SharedString,
    layout: TextLayout,
    at: Point<Pixels>,
    count: usize,
) {
    let index = index_at(&layout, at);
    let (anchor, head) = match count {
        2 => word_around(&text, index),
        3.. => (0, text.len()),
        _ => (index, index),
    };
    PICK.set(Some(Pick {
        id,
        text,
        anchor,
        head,
        dragging: count < 2,
        layout,
    }));
}

/// The pointer moved with the button held: carry the pick's end there.
/// Whether that changed what is picked.
pub(super) fn dragged(at: Point<Pixels>) -> bool {
    PICK.with_borrow_mut(|pick| {
        let Some(pick) = pick.as_mut().filter(|pick| pick.dragging) else {
            return false;
        };
        let head = index_at(&pick.layout, at);
        std::mem::replace(&mut pick.head, head) != head
    })
}

/// The button came up: the pick is drawn out.
pub(super) fn released() {
    PICK.with_borrow_mut(|pick| {
        if let Some(pick) = pick.as_mut() {
            pick.dragging = false;
        }
    });
}

/// Let go of the pick. Whether there was one to let go of.
pub(super) fn clear() -> bool {
    PICK.take().is_some()
}

/// The byte of `layout`'s text nearest `at`, on a character's edge.
fn index_at(layout: &TextLayout, at: Point<Pixels>) -> usize {
    let text = layout.text();
    let index = layout
        .index_for_position(at)
        .unwrap_or_else(|nearest| nearest);
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The word `index` stands in, as the start and end of it.
fn word_around(text: &str, index: usize) -> (usize, usize) {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '\'';
    let start = text[..index]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(index, |(at, _)| at);
    let end = text[index..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(at, _)| index + at);
    (start, end)
}

/// `highlights` with `picked` laid over them in `ground`: cut where the pick
/// starts and ends, so they stay in order and do not overlap.
pub(super) fn over(
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    picked: &Range<usize>,
    ground: Hsla,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let band = |style: HighlightStyle| HighlightStyle {
        background_color: Some(ground),
        ..style
    };
    let mut out = Vec::with_capacity(highlights.len() + 3);
    let mut covered = picked.start;
    let gap_fill = |out: &mut Vec<_>, until: usize, covered: &mut usize| {
        let until = until.min(picked.end);
        if *covered < until {
            out.push((*covered..until, band(HighlightStyle::default())));
            *covered = until;
        }
    };
    for (range, style) in highlights {
        if range.end <= picked.start || range.start >= picked.end {
            if range.start >= picked.end {
                gap_fill(&mut out, picked.end, &mut covered);
            }
            out.push((range, style));
            continue;
        }
        if range.start < picked.start {
            out.push((range.start..picked.start, style));
        }
        let inner = range.start.max(picked.start)..range.end.min(picked.end);
        gap_fill(&mut out, inner.start, &mut covered);
        out.push((inner.clone(), band(style)));
        covered = covered.max(inner.end);
        if range.end > picked.end {
            out.push((picked.end..range.end, style));
        }
    }
    gap_fill(&mut out, picked.end, &mut covered);
    out.sort_by_key(|(range, _)| range.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground() -> Hsla {
        gpui::hsla(0.5, 0.5, 0.5, 0.4)
    }

    fn bold() -> HighlightStyle {
        HighlightStyle {
            font_weight: Some(gpui::FontWeight::BOLD),
            ..HighlightStyle::default()
        }
    }

    #[test]
    fn a_pick_in_plain_words_is_one_band() {
        let out = over(Vec::new(), &(2..5), ground());
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, 2..5);
        assert_eq!(out[0].1.background_color, Some(ground()));
    }

    #[test]
    fn a_pick_across_a_mark_cuts_it_and_keeps_it() {
        // "ab[cd]ef" with "cdef" bold, picked "bcd".
        let out = over(vec![(2..6, bold())], &(1..4), ground());
        let ranges: Vec<_> = out.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![1..2, 2..4, 4..6]);
        assert_eq!(out[1].1.font_weight, Some(gpui::FontWeight::BOLD));
        assert_eq!(out[1].1.background_color, Some(ground()));
        assert_eq!(out[2].1.background_color, None);
        // In order, and nothing overlaps.
        assert!(out.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start));
    }

    #[test]
    fn marks_wholly_outside_the_pick_are_untouched() {
        let out = over(vec![(0..1, bold()), (8..9, bold())], &(3..5), ground());
        let ranges: Vec<_> = out.iter().map(|(range, _)| range.clone()).collect();
        assert_eq!(ranges, vec![0..1, 3..5, 8..9]);
    }

    #[test]
    fn a_double_press_takes_the_word() {
        let text = "hello wide world";
        assert_eq!(word_around(text, 7), (6, 10));
        assert_eq!(word_around(text, 0), (0, 5));
        assert_eq!(word_around(text, text.len()), (11, 16));
    }
}
