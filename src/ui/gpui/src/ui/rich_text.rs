//! Text written the way it will be read: the words of a rich field and how
//! each stretch of them is set, read from HTML and written back to it, as
//! the web UI's `RichTextField` does with its "prose" preset.
//!
//! What is kept is what that preset keeps: paragraphs, line breaks, bold,
//! italic, underline, struck text, code, links, a colour, and pictures set
//! into the text. A picture is one character of the text (`PICTURE`)
//! carrying where it is from. Anything else is read for its words.

use std::ops::Range;
use std::sync::Arc;

use crate::rich::{attribute, color, entity, skip_element};

/// The character a picture stands as in the text.
pub(crate) const PICTURE: char = '\u{FFFC}';

/// How a stretch of the text is set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    /// The colour its writer gave it, as red, green and blue.
    pub color: Option<[u8; 3]>,
    /// Where it leads, if it is a link.
    pub link: Option<Arc<str>>,
    /// Where the picture it is comes from, if it is one.
    pub picture: Option<Arc<str>>,
}

/// One of the ways a stretch is set that a key or a button turns on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
}

impl Tool {
    /// Whether `look` has it.
    pub(crate) const fn on(self, look: &Look) -> bool {
        match self {
            Self::Bold => look.bold,
            Self::Italic => look.italic,
            Self::Underline => look.underline,
            Self::Strike => look.strike,
            Self::Code => look.code,
        }
    }

    /// Give `look` it, or take it away.
    pub(crate) const fn set(self, look: &mut Look, on: bool) {
        match self {
            Self::Bold => look.bold = on,
            Self::Italic => look.italic = on,
            Self::Underline => look.underline = on,
            Self::Strike => look.strike = on,
            Self::Code => look.code = on,
        }
    }
}

/// The text of a rich field and how it is set.
///
/// The runs cover the text exactly, in order: each a length in bytes, on
/// character boundaries, and never empty; two runs side by side never
/// look the same.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Prose {
    text: String,
    runs: Vec<(usize, Look)>,
}

impl Prose {
    /// `text`, set plainly.
    pub(crate) fn plain(text: &str) -> Self {
        let mut prose = Self::default();
        prose.splice(0..0, text, &Look::default());
        prose
    }

    /// The words, with `\n` between paragraphs and `PICTURE` for each
    /// picture.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Each stretch and how it is set, in order.
    pub(crate) fn runs(&self) -> impl Iterator<Item = (Range<usize>, &Look)> {
        let mut at = 0;
        self.runs.iter().map(move |(len, look)| {
            let range = at..at + len;
            at += len;
            (range, look)
        })
    }

    /// How the character covering byte `at` is set.
    fn look_of(&self, at: usize) -> Option<&Look> {
        self.runs()
            .find(|(range, _)| range.contains(&at))
            .map(|(_, look)| look)
    }

    /// How text typed at `at` is set: as the character before it, or, at
    /// the start of a paragraph, the one after it - never as a picture.
    pub(crate) fn look_at(&self, at: usize) -> Look {
        let before = self.text[..at].chars().next_back();
        let after = self.text[at..].chars().next();
        let from = match (before, after) {
            (Some(c), _) if c != '\n' => self.look_of(at - c.len_utf8()),
            (_, Some(c)) if c != '\n' => self.look_of(at),
            _ => None,
        };
        Look {
            picture: None,
            ..from.cloned().unwrap_or_default()
        }
    }

    /// Replace `range` with `text`, set as `look`.
    pub(crate) fn splice(&mut self, range: Range<usize>, text: &str, look: &Look) {
        self.cut(range.start);
        self.cut(range.end);
        let mut at = 0;
        let mut kept = Vec::with_capacity(self.runs.len() + 1);
        for (len, run) in self.runs.drain(..) {
            if at == range.start && !text.is_empty() {
                kept.push((text.len(), look.clone()));
            }
            if at < range.start || at >= range.end {
                kept.push((len, run));
            }
            at += len;
        }
        if at == range.start && !text.is_empty() {
            kept.push((text.len(), look.clone()));
        }
        self.runs = kept;
        self.text.replace_range(range, text);
        self.merge();
    }

    /// Follow the text to `after`, as it was edited: what changed between
    /// the two is set as `typing`, or, without one, as text typed where it
    /// changed would be.
    pub(crate) fn edit(&mut self, after: &str, typing: Option<&Look>) {
        let before = self.text.as_str();
        let mut start = before
            .bytes()
            .zip(after.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !before.is_char_boundary(start) || !after.is_char_boundary(start) {
            start -= 1;
        }
        let room = before.len().min(after.len()) - start;
        let mut tail = before
            .bytes()
            .rev()
            .zip(after.bytes().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        while !before.is_char_boundary(before.len() - tail)
            || !after.is_char_boundary(after.len() - tail)
        {
            tail -= 1;
        }
        let look = typing.cloned().unwrap_or_else(|| self.look_at(start));
        let inserted = after[start..after.len() - tail].to_owned();
        self.splice(start..self.text.len() - tail, &inserted, &look);
    }

    /// Change how `range` is set by `change`.
    pub(crate) fn restyle(&mut self, range: Range<usize>, change: impl Fn(&mut Look)) {
        if range.is_empty() {
            return;
        }
        self.cut(range.start);
        self.cut(range.end);
        let mut at = 0;
        for (len, look) in &mut self.runs {
            if at >= range.start && at < range.end {
                change(look);
            }
            at += *len;
        }
        self.merge();
    }

    /// Whether every word in `range` has `tool`. The breaks between
    /// paragraphs are not words.
    pub(crate) fn all(&self, range: &Range<usize>, tool: Tool) -> bool {
        let mut any = false;
        for (run, look) in self.runs() {
            if run.end <= range.start || run.start >= range.end {
                continue;
            }
            let words = self.text[run.start.max(range.start)..run.end.min(range.end)]
                .chars()
                .any(|c| c != '\n');
            if words {
                if !tool.on(look) {
                    return false;
                }
                any = true;
            }
        }
        any
    }

    /// Turn `tool` on over `range`, or off where all of it has it already.
    #[cfg(test)]
    pub(crate) fn toggle(&mut self, range: Range<usize>, tool: Tool) {
        let on = !self.all(&range, tool);
        self.restyle(range, |look| tool.set(look, on));
    }

    /// The colour of `range`'s first words, if they have one.
    pub(crate) fn color_in(&self, range: &Range<usize>) -> Option<[u8; 3]> {
        self.runs()
            .find(|(run, _)| run.end > range.start && run.start < range.end.max(range.start + 1))
            .and_then(|(_, look)| look.color)
    }

    /// Split the run covering `at` there, so a run starts at it.
    fn cut(&mut self, at: usize) {
        let mut start = 0;
        for index in 0..self.runs.len() {
            let len = self.runs[index].0;
            if at > start && at < start + len {
                let look = self.runs[index].1.clone();
                self.runs[index].0 = at - start;
                self.runs.insert(index + 1, (start + len - at, look));
                return;
            }
            start += len;
        }
    }

    /// Join runs that look the same, and drop empty ones.
    fn merge(&mut self) {
        let mut merged: Vec<(usize, Look)> = Vec::with_capacity(self.runs.len());
        for (len, look) in self.runs.drain(..) {
            if len == 0 {
                continue;
            }
            match merged.last_mut() {
                // Pictures stay one to a run: each is from somewhere of its own.
                Some((last, same)) if *same == look && look.picture.is_none() => *last += len,
                _ => merged.push((len, look)),
            }
        }
        self.runs = merged;
    }

    /// Read `html`.
    pub(crate) fn from_html(html: &str) -> Self {
        let mut reader = Reader::default();
        let mut rest = html;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = after.split_once("-->").map_or("", |(_, after)| after);
            } else if rest.starts_with('<')
                && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
            {
                let (tag, after) = rest[1..].split_once('>').unwrap_or((&rest[1..], ""));
                rest = reader.tag(tag, after);
            } else if rest.starts_with('&') {
                let (character, after) = entity(rest);
                reader.words(character.encode_utf8(&mut [0; 4]));
                rest = after;
            } else {
                let first = rest.chars().next().map_or(1, char::len_utf8);
                let end = rest[first..]
                    .find(['<', '&'])
                    .map_or(rest.len(), |at| at + first);
                reader.words(&rest[..end]);
                rest = &rest[end..];
            }
        }
        reader.prose
    }

    /// Write it as HTML: a paragraph for each line, as the web UI's field
    /// writes it. Nothing written is no HTML at all.
    pub(crate) fn to_html(&self) -> String {
        if self.text.is_empty() {
            return String::new();
        }
        let mut html = String::with_capacity(self.text.len() * 2);
        let mut line_start = 0;
        let lines = self.text.split('\n');
        for line in lines {
            let range = line_start..line_start + line.len();
            html.push_str("<p>");
            for (run, look) in self.runs() {
                let (start, end) = (run.start.max(range.start), run.end.min(range.end));
                if start < end {
                    write_run(&mut html, &self.text[start..end], look);
                }
            }
            html.push_str("</p>");
            line_start = range.end + 1;
        }
        html
    }
}

/// Write `words`, set as `look`.
fn write_run(html: &mut String, words: &str, look: &Look) {
    if let Some(source) = &look.picture {
        for _ in words.chars() {
            html.push_str("<img src=\"");
            html.push_str(&escape(source));
            html.push_str("\">");
        }
        return;
    }
    let mut closing = Vec::new();
    if let Some(link) = &look.link {
        html.push_str("<a href=\"");
        html.push_str(&escape(link));
        html.push_str("\">");
        closing.push("</a>");
    }
    if let Some([r, g, b]) = look.color {
        html.push_str(&format!("<span style=\"color: #{r:02x}{g:02x}{b:02x}\">"));
        closing.push("</span>");
    }
    for (on, open, close) in [
        (look.bold, "<strong>", "</strong>"),
        (look.italic, "<em>", "</em>"),
        (look.underline, "<u>", "</u>"),
        (look.strike, "<s>", "</s>"),
        (look.code, "<code>", "</code>"),
    ] {
        if on {
            html.push_str(open);
            closing.push(close);
        }
    }
    html.push_str(&escape(words));
    for close in closing.into_iter().rev() {
        html.push_str(close);
    }
}

/// `text` as HTML text or an attribute's value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

/// Elements that are paragraphs of their own.
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "blockquote",
    "pre",
    "ul",
    "ol",
    "table",
    "tr",
];

/// Reads HTML into prose, an element at a time.
#[derive(Default)]
struct Reader {
    prose: Prose,
    /// How the next words are set.
    look: Look,
    /// The open elements that set words, and how words were set before each.
    open: Vec<(String, Look)>,
    /// A paragraph was closed, so whatever comes next starts a new one.
    pending: bool,
}

impl Reader {
    fn push(&mut self, text: &str, look: &Look) {
        let end = self.prose.text.len();
        self.prose.splice(end..end, text, look);
    }

    /// Start a new paragraph if one was closed, before anything is added.
    fn settle(&mut self) {
        if self.pending {
            self.pending = false;
            self.push("\n", &Look::default());
        }
    }

    /// Words as they come between elements: runs of white space are one
    /// space, and none at the start of a paragraph.
    fn words(&mut self, raw: &str) {
        let mut collapsed = String::with_capacity(raw.len());
        let mut space = false;
        for c in raw.chars() {
            if c.is_ascii_whitespace() {
                space = true;
            } else {
                if space {
                    collapsed.push(' ');
                }
                space = false;
                collapsed.push(c);
            }
        }
        if space {
            collapsed.push(' ');
        }
        let at_start = self.pending
            || self.prose.text.is_empty()
            || self.prose.text.ends_with('\n')
            || self.prose.text.ends_with(' ');
        let words = if at_start {
            collapsed.trim_start_matches(' ')
        } else {
            &collapsed
        };
        if words.is_empty() {
            return;
        }
        self.settle();
        let look = self.look.clone();
        self.push(words, &look);
    }

    /// Read the tag `tag` (between its brackets); `after` is what follows
    /// it. Returns where to read on.
    fn tag<'a>(&mut self, tag: &str, after: &'a str) -> &'a str {
        let closing = tag.starts_with('/');
        let body = tag.trim_start_matches('/').trim_end_matches('/');
        let (name, attributes) = body
            .split_once(|c: char| c.is_ascii_whitespace())
            .unwrap_or((body, ""));
        let name = name.to_ascii_lowercase();
        if !closing && matches!(name.as_str(), "script" | "style" | "head" | "title") {
            return skip_element(after, &name);
        }
        if BLOCKS.contains(&name.as_str()) {
            if closing {
                // Whatever comes next is a paragraph of its own - even after
                // an empty one, which is a line of its own.
                self.pending = true;
            } else if self.pending {
                self.settle();
            } else if !self.prose.text.is_empty() && !self.prose.text.ends_with('\n') {
                self.push("\n", &Look::default());
            }
            return after;
        }
        match name.as_str() {
            "br" => {
                self.settle();
                self.push("\n", &Look::default());
            }
            "img" if !closing => {
                if let Some(source) = attribute(attributes, "src") {
                    self.settle();
                    let look = Look {
                        picture: Some(source.into()),
                        ..self.look.clone()
                    };
                    self.push(PICTURE.encode_utf8(&mut [0; 4]), &look);
                }
            }
            _ if closing => {
                if let Some(at) = self.open.iter().rposition(|(open, _)| *open == name) {
                    self.look = self.open[at].1.clone();
                    self.open.truncate(at);
                }
            }
            _ => {
                let before = self.look.clone();
                let set = match name.as_str() {
                    "strong" | "b" => {
                        self.look.bold = true;
                        true
                    }
                    "em" | "i" => {
                        self.look.italic = true;
                        true
                    }
                    "u" | "ins" => {
                        self.look.underline = true;
                        true
                    }
                    "s" | "strike" | "del" => {
                        self.look.strike = true;
                        true
                    }
                    "code" => {
                        self.look.code = true;
                        true
                    }
                    "a" => {
                        self.look.link = attribute(attributes, "href").map(Into::into);
                        true
                    }
                    "font" => {
                        if let Some(colour) = attribute(attributes, "color").and_then(|c| color(&c))
                        {
                            self.look.color = Some(colour);
                        }
                        true
                    }
                    "span" | "mark" => {
                        if let Some(colour) =
                            attribute(attributes, "style").and_then(|style| style_color(&style))
                        {
                            self.look.color = Some(colour);
                        }
                        true
                    }
                    _ => false,
                };
                if set && !body.ends_with('/') {
                    self.open.push((name, before));
                }
            }
        }
        after
    }
}

/// The text colour a `style` attribute gives, if it gives one.
fn style_color(style: &str) -> Option<[u8; 3]> {
    style.split(';').find_map(|declaration| {
        let (property, value) = declaration.split_once(':')?;
        property
            .trim()
            .eq_ignore_ascii_case("color")
            .then(|| color(value))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> Look {
        Look {
            bold: true,
            ..Look::default()
        }
    }

    #[test]
    fn a_field_writes_what_it_reads() {
        for html in [
            "<p>plain</p>",
            "<p>a <strong>bold</strong> word</p>",
            "<p>one</p><p></p><p>three</p>",
            "<p><span style=\"color: #ff4d4d\">red</span> and <em><u>both</u></em></p>",
            "<p><a href=\"https://example.com/?a=1&amp;b=2\">link</a></p>",
            "<p>a <img src=\"data:image/png;base64,AAAA\"> picture</p>",
        ] {
            assert_eq!(Prose::from_html(html).to_html(), html, "{html}");
        }
        assert_eq!(Prose::from_html("").to_html(), "");
    }

    #[test]
    fn markup_from_elsewhere_is_read_for_what_the_field_keeps() {
        let prose = Prose::from_html(
            "<div>first<br>second</div>\n  <p>third <b>and</b>\n  <font color=\"red\">red</font></p><script>x</script>",
        );
        assert_eq!(prose.text(), "first\nsecond\nthird and red");
        let runs: Vec<_> = prose
            .runs()
            .map(|(range, look)| (range, look.clone()))
            .collect();
        assert!(
            runs.iter()
                .any(|(range, look)| look.bold && &prose.text()[range.clone()] == "and")
        );
        assert!(
            runs.iter()
                .any(|(range, look)| look.color == Some([255, 0, 0])
                    && &prose.text()[range.clone()] == "red")
        );
    }

    #[test]
    fn typing_carries_on_as_the_words_before_it() {
        let mut prose = Prose::from_html("<p><strong>bold</strong></p>");
        prose.edit("bolder", None);
        assert_eq!(prose.to_html(), "<p><strong>bolder</strong></p>");
        // A new paragraph goes on as the one it was started from.
        prose.edit("bolder\nnext", None);
        assert_eq!(
            prose.to_html(),
            "<p><strong>bolder</strong></p><p><strong>next</strong></p>"
        );
        // Unless a look is asked for: a tool pressed with nothing selected.
        prose.edit("bolder\nnext!", Some(&Look::default()));
        assert_eq!(
            prose.to_html(),
            "<p><strong>bolder</strong></p><p><strong>next</strong>!</p>"
        );
        prose.edit("bolder\nnext!?", Some(&bold()));
        assert_eq!(
            prose.to_html(),
            "<p><strong>bolder</strong></p><p><strong>next</strong>!<strong>?</strong></p>"
        );
    }

    #[test]
    fn deleting_takes_the_looks_with_the_words() {
        let mut prose = Prose::from_html("<p>a<em>b</em>c</p>");
        prose.edit("ac", None);
        assert_eq!(prose.to_html(), "<p>ac</p>");
        assert_eq!(prose.runs().count(), 1);
    }

    #[test]
    fn a_tool_turns_on_unless_all_of_it_has_it_already() {
        let mut prose = Prose::plain("one two");
        prose.toggle(0..3, Tool::Bold);
        assert_eq!(prose.to_html(), "<p><strong>one</strong> two</p>");
        prose.toggle(0..7, Tool::Bold);
        assert_eq!(prose.to_html(), "<p><strong>one two</strong></p>");
        prose.toggle(0..7, Tool::Bold);
        assert_eq!(prose.to_html(), "<p>one two</p>");
        prose.restyle(4..7, |look| look.color = Some([0x33, 0xbb, 0xff]));
        assert_eq!(prose.color_in(&(4..4)), Some([0x33, 0xbb, 0xff]));
        assert_eq!(
            prose.to_html(),
            "<p>one <span style=\"color: #33bbff\">two</span></p>"
        );
    }

    #[test]
    fn edits_stay_on_character_boundaries() {
        let mut prose = Prose::plain("ä");
        prose.edit("ö", None);
        assert_eq!(prose.text(), "ö");
        prose.edit("öö", None);
        assert_eq!(prose.text(), "öö");
    }
}
