//! Markdown, as a plugin's README in the marketplace is written, turned into
//! the HTML a page of this view is read from (`crate::page`): what the web
//! client's `marked` makes of it, for what a README has.
//!
//! Headings, paragraphs, lists, quotes, rules and fenced code; inline code,
//! strong and emphasised words, struck words and links. A picture is kept
//! as a link to it, since a page fetches nothing; a table is kept as its
//! lines. Every word is escaped, and what is made is read by the page's own
//! allow-lists like any HTML a stranger writes.

/// The lines still to read.
type Lines<'a> = std::iter::Peekable<std::str::Lines<'a>>;

/// `markdown` as HTML.
#[must_use]
pub(crate) fn html(markdown: &str) -> String {
    let mut out = String::new();
    let mut lines = markdown.lines().peekable();
    let mut paragraph: Vec<&str> = Vec::new();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut out);
            continue;
        }
        if let Some(fence) = fence_of(trimmed) {
            flush(&mut paragraph, &mut out);
            out.push_str(&code_block(fence, &mut lines));
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush(&mut paragraph, &mut out);
            out.push_str(&format!("<h{level}>{}</h{level}>", inline(text)));
            continue;
        }
        if is_rule(trimmed) {
            flush(&mut paragraph, &mut out);
            out.push_str("<hr>");
            continue;
        }
        if trimmed.starts_with('>') {
            flush(&mut paragraph, &mut out);
            out.push_str(&quote_block(trimmed, &mut lines));
            continue;
        }
        if let Some(ordered) = item_of(trimmed) {
            flush(&mut paragraph, &mut out);
            out.push_str(&list_block(trimmed, ordered, &mut lines));
            continue;
        }
        paragraph.push(trimmed);
    }
    flush(&mut paragraph, &mut out);
    out
}

/// A fenced block of code, up to the fence that closes it.
fn code_block(fence: &str, lines: &mut Lines<'_>) -> String {
    let mut code = String::new();
    for inner in lines.by_ref() {
        if inner.trim_start().starts_with(fence) {
            break;
        }
        code.push_str(&escaped(inner));
        code.push('\n');
    }
    format!("<pre><code>{code}</code></pre>")
}

/// A quote from `first` on, as long as its lines are quoted.
fn quote_block(first: &str, lines: &mut Lines<'_>) -> String {
    let mut quoted = vec![quote_text(first)];
    while let Some(next) = lines.next_if(|next| next.trim_start().starts_with('>')) {
        quoted.push(quote_text(next.trim_start()));
    }
    format!("<blockquote>{}</blockquote>", html(&quoted.join("\n")))
}

/// A list from the item `first` on, as long as its items and the lines
/// that carry them on go.
fn list_block(first: &str, ordered: bool, lines: &mut Lines<'_>) -> String {
    let mut items = vec![item_text(first).to_owned()];
    while let Some(next) = lines.peek().copied() {
        let trimmed = next.trim_start();
        let carried = !trimmed.is_empty() && next.starts_with([' ', '\t']);
        match (item_of(trimmed) == Some(ordered), items.last_mut()) {
            (true, _) => items.push(item_text(trimmed).to_owned()),
            (false, Some(last)) if carried => {
                last.push(' ');
                last.push_str(trimmed);
            }
            _ => break,
        }
        let _ = lines.next();
    }
    let tag = if ordered { "ol" } else { "ul" };
    let items: String = items
        .iter()
        .map(|item| format!("<li>{}</li>", inline(item)))
        .collect();
    format!("<{tag}>{items}</{tag}>")
}

/// The paragraph gathered so far, closed.
fn flush(paragraph: &mut Vec<&str>, out: &mut String) {
    if paragraph.is_empty() {
        return;
    }
    let text = paragraph.join("\n");
    paragraph.clear();
    out.push_str(&format!("<p>{}</p>", inline(&text)));
}

/// The fence a line opens a code block with.
fn fence_of(line: &str) -> Option<&'static str> {
    if line.starts_with("```") {
        Some("```")
    } else if line.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

/// A heading's level and words.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|&c| c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &line[level..];
    if !rest.is_empty() && !rest.starts_with(' ') {
        return None;
    }
    Some((level, rest.trim().trim_end_matches('#').trim_end()))
}

/// Whether the line is a rule: three or more of one of `-`, `*`, `_`.
fn is_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|&mark| marks.chars().all(|c| c == mark))
}

/// What a quoted line says.
fn quote_text(line: &str) -> &str {
    let rest = line.strip_prefix('>').unwrap_or(line);
    rest.strip_prefix(' ').unwrap_or(rest)
}

/// Whether the line is an item of a list: `Some(true)` numbered,
/// `Some(false)` bulleted.
fn item_of(line: &str) -> Option<bool> {
    if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
        return rest.starts_with(' ').then_some(false);
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    (digits > 0 && line[digits..].starts_with(". ")).then_some(true)
}

/// What an item says, without its mark.
fn item_text(line: &str) -> &str {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = if digits > 0 {
        &line[digits + 1..]
    } else {
        &line[1..]
    };
    rest.trim_start()
}

/// `text` with what HTML would read as its own escaped.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// The marks within a line: code, strong, emphasised and struck words,
/// links and pictures.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let mut after_word = false;
    while let Some(c) = rest.chars().next() {
        if let Some((made, used)) = marked(rest, after_word) {
            out.push_str(&made);
            rest = &rest[used..];
            after_word = false;
            continue;
        }
        after_word = c.is_alphanumeric();
        match c {
            '\n' => out.push(' '),
            '\\' if rest.len() > 1 => {
                let next = rest[1..].chars().next().unwrap_or('\\');
                out.push_str(&escaped(&next.to_string()));
                rest = &rest[1 + next.len_utf8()..];
                continue;
            }
            _ => out.push_str(&escaped(&c.to_string())),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The mark `text` starts with, as HTML, and how much of `text` it took.
/// An underscore within a word marks nothing (`snake_case`).
fn marked(text: &str, after_word: bool) -> Option<(String, usize)> {
    if let Some(inner) = text.strip_prefix('`') {
        let end = inner.find('`')?;
        return Some((format!("<code>{}</code>", escaped(&inner[..end])), end + 2));
    }
    for (mark, tag) in [
        ("**", "strong"),
        ("__", "strong"),
        ("~~", "del"),
        ("*", "em"),
        ("_", "em"),
    ] {
        if after_word && mark.starts_with('_') {
            continue;
        }
        if let Some(found) = wrapped(text, mark, tag) {
            return Some(found);
        }
    }
    if let Some(after) = text.strip_prefix("![") {
        let (alt, url, used) = link_parts(after)?;
        let alt = if alt.is_empty() { url } else { alt };
        return Some((link(url, &escaped(alt)), used + 2));
    }
    if let Some(after) = text.strip_prefix('[') {
        let (words, url, used) = link_parts(after)?;
        return Some((link(url, &inline(words)), used + 1));
    }
    None
}

/// `text` opening with `mark`, closed by it again later, as `tag`.
fn wrapped(text: &str, mark: &str, tag: &str) -> Option<(String, usize)> {
    let inner = text.strip_prefix(mark)?;
    if inner.starts_with(' ') || inner.starts_with(mark) {
        return None;
    }
    let end = inner.find(mark)?;
    if end == 0 || inner[..end].ends_with(' ') {
        return None;
    }
    let closes_word = inner[end + mark.len()..]
        .chars()
        .next()
        .is_some_and(char::is_alphanumeric);
    if mark.starts_with('_') && closes_word {
        return None;
    }
    Some((
        format!("<{tag}>{}</{tag}>", inline(&inner[..end])),
        mark.len() * 2 + end,
    ))
}

/// `words](url)`, after the opening bracket: the words, the address, and
/// how much was taken.
fn link_parts(after: &str) -> Option<(&str, &str, usize)> {
    let close = after.find("](")?;
    let tail = &after[close + 2..];
    let end = tail.find(')')?;
    let url = tail[..end].split_whitespace().next().unwrap_or_default();
    Some((&after[..close], url, close + 2 + end + 1))
}

/// A link to `url`, saying `words`. Only an address of the web is linked.
fn link(url: &str, words: &str) -> String {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
    {
        format!("<a href=\"{}\">{words}</a>", escaped(url))
    } else {
        words.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::html;

    #[test]
    fn blocks_are_read_as_marked_reads_them() {
        assert_eq!(
            html("# Title\n\nSome words\nand more."),
            "<h1>Title</h1><p>Some words and more.</p>"
        );
        assert_eq!(
            html("- one\n- two\n  carried"),
            "<ul><li>one</li><li>two carried</li></ul>"
        );
        assert_eq!(
            html("1. first\n2. second"),
            "<ol><li>first</li><li>second</li></ol>"
        );
        assert_eq!(
            html("> quoted\n> on"),
            "<blockquote><p>quoted on</p></blockquote>"
        );
        assert_eq!(html("---"), "<hr>");
        assert_eq!(
            html("```ini\n[plugin]\nkey = <v>\n```\nafter"),
            "<pre><code>[plugin]\nkey = &lt;v&gt;\n</code></pre><p>after</p>"
        );
    }

    #[test]
    fn marks_within_a_line_are_read() {
        assert_eq!(
            html("**strong** and *soft* and `x < y` and ~~gone~~"),
            "<p><strong>strong</strong> and <em>soft</em> and <code>x &lt; y</code> and <del>gone</del></p>"
        );
        assert_eq!(
            html("see [the docs](https://example.com/docs \"t\")"),
            "<p>see <a href=\"https://example.com/docs\">the docs</a></p>"
        );
        // A picture is a link to it; an address that is not the web's is
        // only its words.
        assert_eq!(
            html("![shot](https://example.com/a.png) [x](javascript:alert(1))"),
            "<p><a href=\"https://example.com/a.png\">shot</a> x)</p>"
        );
        assert_eq!(
            html("2 * 3 * 4 and snake_case_name"),
            "<p>2 * 3 * 4 and snake_case_name</p>"
        );
    }

    #[test]
    fn what_html_would_read_is_escaped() {
        assert_eq!(
            html("<script>alert(1)</script> & \\*not\\*"),
            "<p>&lt;script&gt;alert(1)&lt;/script&gt; &amp; *not*</p>"
        );
    }
}
