//! The audit log's search, as the web client's `auditQuery.ts` (audit spec
//! section 10.3): one search, two front ends onto the same query.
//!
//! - **Simple mode**, a small `field = value and ...` language that lowers
//!   to the structured query the wire understands. [`parse`] reads it;
//!   [`serialize`] writes canonical text back from the filters.
//! - **Advanced mode**: anything starting with `SELECT` or `WITH` goes to
//!   the server as it is, as read-only SQL. The server is the security
//!   boundary; the client only routes it.
//!
//! Simple-mode grammar (conjunctive only; `or` and `not` need SQL mode):
//!
//! ```text
//! query    := term (("and" | ",") term)*
//! term     := field op value | field "in" "(" value ("," value)* ")" | word
//! field    := category | source | severity | actor | target | channel | text | ts
//! op       := "=" | "!=" | "~" | ">" | ">=" | "<" | "<="
//! value    := quoted string | number | duration | word
//! duration := "now" | "now-" number ("m"|"h"|"d"|"w")
//! ```
//!
//! Bare words become free text. `actor` and `target` take a numeric user id
//! or a name a resolver turns into one (the wire carries only ids).
//! `ts > now-7d` becomes `since_ms`.

use crate::engine::AuditQuery;

/// The filters the search stands for: a superset of what the text says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    /// Exact categories (`category = x`, `in (...)`).
    pub categories: Vec<String>,
    /// Parts of categories (`category ~ x`). The server matches categories
    /// only exactly, so these are widened against the known ones when the
    /// query is lowered: `~ kick` finds `audit.kick`.
    pub category_contains: Vec<String>,
    pub source: String,
    pub severity: String,
    /// A display name or a numeric id, as typed.
    pub actor: String,
    pub target: String,
    pub channel: String,
    pub text: String,
    /// A duration (`7d`), or empty for no lower bound.
    pub since: String,
}

/// Why the search could not be read, in the words the web client says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueryError(pub String);

impl std::fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn error<T>(message: impl Into<String>) -> Result<T, QueryError> {
    Err(QueryError(message.into()))
}

/// Whether the text goes to the server as SQL.
pub(crate) fn is_sql(text: &str) -> bool {
    let lead = text.trim_start();
    ["select", "with"].iter().any(|word| {
        lead.len() >= word.len()
            && lead[..word.len()].eq_ignore_ascii_case(word)
            && !lead[word.len()..]
                .chars()
                .next()
                .is_some_and(|after| after.is_ascii_alphanumeric() || after == '_')
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Text(String),
    Op(&'static str),
    Punct(char),
}

/// A letter of a word: JavaScript's `[\w.\-*]`.
fn wordy(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || matches!(letter, '_' | '.' | '-' | '*')
}

fn tokenize(input: &str) -> Result<Vec<Token>, QueryError> {
    const OPS: [&str; 7] = ["=", "!=", "~", ">", "<", ">=", "<="];
    let letters: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let letter = letters[at];
        if letter.is_whitespace() {
            at += 1;
        } else if letter == '"' || letter == '\'' {
            let Some(end) = letters[at + 1..].iter().position(|&c| c == letter) else {
                let start: String = letters[at..].iter().take(12).collect();
                return error(format!("Unterminated string starting at \"{start}\""));
            };
            tokens.push(Token::Text(letters[at + 1..at + 1 + end].iter().collect()));
            at += end + 2;
        } else if matches!(letter, '(' | ')' | ',') {
            tokens.push(Token::Punct(letter));
            at += 1;
        } else if matches!(letter, '=' | '!' | '~' | '<' | '>') {
            let two: String = letters[at..].iter().take(2).collect();
            let op = if ["!=", ">=", "<="].contains(&two.as_str()) {
                two
            } else {
                letter.to_string()
            };
            let Some(known) = OPS.iter().find(|known| **known == op) else {
                return error(format!("Unknown operator \"{op}\""));
            };
            tokens.push(Token::Op(known));
            at += op.len();
        } else if wordy(letter) {
            let word: String = letters[at..].iter().take_while(|&&c| wordy(c)).collect();
            at += word.chars().count();
            tokens.push(Token::Word(word));
        } else {
            return error(format!("Unexpected character \"{letter}\""));
        }
    }
    Ok(tokens)
}

/// Milliseconds in one of a duration's units.
fn unit_ms(unit: char) -> Option<u64> {
    match unit {
        'm' => Some(60_000),
        'h' => Some(3_600_000),
        'd' => Some(86_400_000),
        'w' => Some(7 * 86_400_000),
        _ => None,
    }
}

/// The digits and unit of `now-<number><unit>`.
fn helper_parts(value: &str) -> Option<(u64, char)> {
    let rest = value.strip_prefix("now-")?;
    let unit = rest.chars().last()?;
    let digits = &rest[..rest.len() - unit.len_utf8()];
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let _ = unit_ms(unit)?;
    Some((digits.parse().ok()?, unit))
}

/// `now` or `now-7d` as milliseconds since 1970, against `now_ms`.
fn time_helper(value: &str, now_ms: u64) -> Option<u64> {
    if value == "now" {
        return Some(now_ms);
    }
    let (count, unit) = helper_parts(value)?;
    Some(now_ms.saturating_sub(count.saturating_mul(unit_ms(unit)?)))
}

/// The `since` of a `ts > now-7d` term: `7d`.
fn helper_token(value: &str) -> Option<String> {
    let _ = helper_parts(value)?;
    value.strip_prefix("now-").map(str::to_owned)
}

const KNOWN_FIELDS: [&str; 13] = [
    "category",
    "source",
    "severity",
    "actor",
    "target",
    "channel",
    "text",
    "ts",
    // The dotted spellings of the design doc's examples.
    "actor.name",
    "actor.id",
    "target.name",
    "target.id",
    "channel.id",
];

fn value_of(token: Option<Token>) -> Result<String, QueryError> {
    match token {
        Some(Token::Word(value) | Token::Text(value)) => Ok(value),
        _ => error("Expected a value"),
    }
}

/// Read simple-mode text into filters.
///
/// # Errors
///
/// What the simple mode cannot say, in words that point at SQL mode where
/// that is the way.
pub(crate) fn parse(input: &str) -> Result<Filters, QueryError> {
    let mut filters = Filters::default();
    let mut tokens = tokenize(input)?.into_iter().peekable();
    let mut free = Vec::new();
    while let Some(token) = tokens.next() {
        match &token {
            Token::Word(word) if word.eq_ignore_ascii_case("and") => continue,
            Token::Punct(',') => continue,
            Token::Word(word)
                if word.eq_ignore_ascii_case("or") || word.eq_ignore_ascii_case("not") =>
            {
                return error(format!(
                    "\"{word}\" is not supported in simple mode - switch to SQL mode for boolean logic"
                ));
            }
            _ => {}
        }
        let field = match &token {
            Token::Word(word) if KNOWN_FIELDS.contains(&word.to_lowercase().as_str()) => {
                Some(word.to_lowercase())
            }
            _ => None,
        };
        let follows = tokens.peek().cloned();
        if let Some(field) = field {
            match follows {
                Some(Token::Word(word)) if word.eq_ignore_ascii_case("in") => {
                    let _ = tokens.next();
                    if field != "category" {
                        return error("\"in\" is only supported for category in simple mode");
                    }
                    filters.categories.extend(in_list(&mut tokens)?);
                    continue;
                }
                Some(Token::Op(op)) => {
                    let _ = tokens.next();
                    let value = value_of(tokens.next())?;
                    apply(&mut filters, &field, op, value)?;
                    continue;
                }
                _ => {}
            }
        }
        // A bare term: free text.
        match token {
            Token::Word(word) | Token::Text(word) => free.push(word),
            Token::Op(op) => free.push(op.to_owned()),
            Token::Punct(punct) => free.push(punct.to_string()),
        }
    }
    if !free.is_empty() {
        filters.text = joined(std::iter::once(filters.text.clone()).chain(free));
    }
    Ok(filters)
}

/// The non-empty parts, space between, trimmed.
fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

/// The `( v, v, ... )` after an `in`.
fn in_list(
    tokens: &mut std::iter::Peekable<std::vec::IntoIter<Token>>,
) -> Result<Vec<String>, QueryError> {
    if tokens.next() != Some(Token::Punct('(')) {
        return error("Expected \"(\" after \"in\"");
    }
    let mut values = Vec::new();
    loop {
        match tokens.next() {
            None => return error("Unterminated \"in (...)\" list"),
            Some(Token::Punct(')')) => return Ok(values),
            Some(Token::Punct(',')) => {}
            token => values.push(value_of(token)?),
        }
    }
}

fn apply(filters: &mut Filters, field: &str, op: &str, value: String) -> Result<(), QueryError> {
    let equal_only = || {
        if op == "=" || op == "~" {
            Ok(())
        } else {
            error(format!(
                "Operator \"{op}\" is not supported for {field} in simple mode"
            ))
        }
    };
    match field {
        // `=` is a category exactly; `~` a part of one, widened against the
        // known ones when lowered.
        "category" => match op {
            "~" => filters.category_contains.push(value),
            "=" => filters.categories.push(value),
            _ => {
                return error(format!(
                    "Operator \"{op}\" is not supported for category in simple mode"
                ));
            }
        },
        "source" => {
            equal_only()?;
            filters.source = value;
        }
        "severity" => {
            equal_only()?;
            filters.severity = value;
        }
        "actor" | "actor.name" | "actor.id" => {
            equal_only()?;
            filters.actor = value;
        }
        "target" | "target.name" | "target.id" => {
            equal_only()?;
            filters.target = value;
        }
        "channel" | "channel.id" => {
            equal_only()?;
            filters.channel = value;
        }
        "text" => {
            equal_only()?;
            filters.text = joined([filters.text.clone(), value]);
        }
        "ts" => {
            if op != ">" && op != ">=" {
                return error(
                    "Only \"ts > now-<duration>\" is supported in simple mode - use the until picker or SQL mode",
                );
            }
            let Some(since) = helper_token(&value) else {
                return error(format!(
                    "Expected a time helper like now-7d, got \"{value}\""
                ));
            };
            filters.since = since;
        }
        _ => return error(format!("Unknown field \"{field}\"")),
    }
    Ok(())
}

/// `value` as a word, or quoted when it is not one.
fn quoted(value: &str) -> String {
    if !value.is_empty() && value.chars().all(wordy) {
        value.to_owned()
    } else {
        format!("\"{}\"", value.replace('"', ""))
    }
}

/// Canonical simple-mode text for `filters`.
pub(crate) fn serialize(filters: &Filters) -> String {
    let mut terms = Vec::new();
    match filters.categories.as_slice() {
        [] => {}
        [one] => terms.push(format!("category = {}", quoted(one))),
        many => terms.push(format!(
            "category in ({})",
            many.iter()
                .map(|c| quoted(c))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
    for part in &filters.category_contains {
        terms.push(format!("category ~ {}", quoted(part)));
    }
    if !filters.source.is_empty() {
        terms.push(format!("source = {}", quoted(&filters.source)));
    }
    if !filters.severity.is_empty() {
        terms.push(format!("severity = {}", quoted(&filters.severity)));
    }
    if !filters.actor.is_empty() {
        terms.push(format!("actor = {}", quoted(&filters.actor)));
    }
    if !filters.target.is_empty() {
        terms.push(format!("target = {}", quoted(&filters.target)));
    }
    if !filters.channel.is_empty() {
        terms.push(format!("channel = {}", filters.channel));
    }
    if !filters.since.is_empty() {
        terms.push(format!("ts > now-{}", filters.since));
    }
    if !filters.text.is_empty() {
        terms.push(quoted(&filters.text));
    }
    terms.join(" and ")
}

/// The filters as the wire query.
///
/// `resolve` turns a display name into a user id for `actor` and `target`;
/// a number is taken as it is. A name nobody has fails, so the page can say
/// so rather than quietly returning everything. `known` is the categories
/// a `~` part is widened against; `now_ms` is what `now-7d` counts back
/// from.
///
/// # Errors
///
/// A channel that is not a number, or a name that resolves to nobody.
pub(crate) fn lower(
    filters: &Filters,
    resolve: impl Fn(&str) -> Option<u32>,
    limit: Option<u32>,
    known: &[&str],
    now_ms: u64,
) -> Result<AuditQuery, QueryError> {
    let mut query = AuditQuery::default();
    // Exact ones pass through; a part is widened against the known ones,
    // and one that matches none is kept as it is, so the query is honest
    // about matching nothing.
    let mut categories: Vec<String> = Vec::new();
    let mut add = |category: String| {
        if !categories.contains(&category) {
            categories.push(category);
        }
    };
    for category in &filters.categories {
        add(category.clone());
    }
    for part in &filters.category_contains {
        let needle = part.to_lowercase();
        let hits: Vec<&&str> = known
            .iter()
            .filter(|known| known.to_lowercase().contains(&needle))
            .collect();
        if hits.is_empty() {
            add(part.clone());
        } else {
            for hit in hits {
                add((*hit).to_owned());
            }
        }
    }
    query.categories = categories;
    query.source = Some(filters.source.clone()).filter(|value| !value.is_empty());
    query.severity = Some(filters.severity.clone()).filter(|value| !value.is_empty());
    if !filters.channel.is_empty() {
        let id = filters
            .channel
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|id| id.fract() == 0.0 && *id >= 0.0 && *id <= f64::from(u32::MAX));
        let Some(id) = id else {
            return error(format!(
                "Channel must be a numeric id, got \"{}\"",
                filters.channel
            ));
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked whole and within a u32 just above"
        )]
        let id = id as u32;
        query.channel_id = Some(id);
    }
    let user = |raw: &str, label: &str| -> Result<u32, QueryError> {
        if !raw.is_empty()
            && raw.chars().all(|c| c.is_ascii_digit())
            && let Ok(id) = raw.parse()
        {
            return Ok(id);
        }
        resolve(raw).map_or_else(
            || error(format!("Unknown {label} \"{raw}\" - use a numeric user id")),
            Ok,
        )
    };
    if !filters.actor.is_empty() {
        query.actor_user_id = Some(user(&filters.actor, "actor")?);
    }
    if !filters.target.is_empty() {
        query.target_user_id = Some(user(&filters.target, "target")?);
    }
    query.text = Some(filters.text.clone()).filter(|value| !value.is_empty());
    if !filters.since.is_empty() {
        let Some(since) = time_helper(&format!("now-{}", filters.since), now_ms) else {
            return error(format!("Bad duration \"{}\"", filters.since));
        };
        query.since_ms = Some(since);
    }
    query.limit = limit;
    Ok(query)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Filters {
        parse(text).unwrap_or_else(|why| panic!("{text}: {why}"))
    }

    fn refused(text: &str) -> String {
        parse(text).expect_err(text).0
    }

    #[test]
    fn sql_is_told_by_its_first_word() {
        assert!(is_sql("SELECT * FROM audit_entries"));
        assert!(is_sql("  with x as (select 1) select * from x"));
        assert!(!is_sql("selected = 1"));
        assert!(!is_sql("category = audit.kick"));
    }

    #[test]
    fn terms_become_filters() {
        let filters = parsed(
            "category = audit.kick and severity = warning, actor = \"Ada Lovelace\" channel = 3 ts > now-7d",
        );
        assert_eq!(filters.categories, ["audit.kick"]);
        assert_eq!(filters.severity, "warning");
        assert_eq!(filters.actor, "Ada Lovelace");
        assert_eq!(filters.channel, "3");
        assert_eq!(filters.since, "7d");
        assert_eq!(
            parsed("category in (audit.ban, 'audit.kick')").categories,
            ["audit.ban", "audit.kick"]
        );
        assert_eq!(parsed("category ~ kick").category_contains, ["kick"]);
        assert_eq!(parsed("actor.id = 4").actor, "4");
    }

    #[test]
    fn bare_words_are_free_text() {
        assert_eq!(parsed("spam bot").text, "spam bot");
        assert_eq!(
            parsed("text = flood and \"raid alert\"").text,
            "flood raid alert"
        );
        // A field without an operator is a word like any other.
        assert_eq!(parsed("actor").text, "actor");
    }

    #[test]
    fn what_simple_mode_cannot_say_is_refused_in_the_webs_words() {
        assert_eq!(
            refused("severity = warning or severity = critical"),
            "\"or\" is not supported in simple mode - switch to SQL mode for boolean logic"
        );
        assert_eq!(
            refused("source in (server)"),
            "\"in\" is only supported for category in simple mode"
        );
        assert_eq!(
            refused("severity > info"),
            "Operator \">\" is not supported for severity in simple mode"
        );
        assert_eq!(
            refused("category != audit.kick"),
            "Operator \"!=\" is not supported for category in simple mode"
        );
        assert_eq!(
            refused("ts < now-1d"),
            "Only \"ts > now-<duration>\" is supported in simple mode - use the until picker or SQL mode"
        );
        assert_eq!(
            refused("ts > yesterday"),
            "Expected a time helper like now-7d, got \"yesterday\""
        );
        assert_eq!(
            refused("actor = \"Ada"),
            "Unterminated string starting at \"\"Ada\""
        );
        assert_eq!(refused("a ! b"), "Unknown operator \"!\"");
        assert_eq!(refused("a # b"), "Unexpected character \"#\"");
        assert_eq!(
            refused("category in (a, b"),
            "Unterminated \"in (...)\" list"
        );
        assert_eq!(refused("category in a"), "Expected \"(\" after \"in\"");
        assert_eq!(refused("severity ="), "Expected a value");
    }

    #[test]
    fn filters_are_written_back_canonically_and_read_again_the_same() {
        let filters = Filters {
            categories: vec!["audit.ban".to_owned(), "audit.kick".to_owned()],
            category_contains: vec!["mute".to_owned()],
            source: "server".to_owned(),
            severity: "warning".to_owned(),
            actor: "Ada Lovelace".to_owned(),
            target: "7".to_owned(),
            channel: "3".to_owned(),
            text: "raid".to_owned(),
            since: "24h".to_owned(),
        };
        let text = serialize(&filters);
        assert_eq!(
            text,
            "category in (audit.ban, audit.kick) and category ~ mute and source = server and severity = warning and actor = \"Ada Lovelace\" and target = 7 and channel = 3 and ts > now-24h and raid"
        );
        assert_eq!(parsed(&text), filters);
        assert_eq!(serialize(&Filters::default()), "");
    }

    #[test]
    fn filters_lower_to_the_wire_query() {
        const NOW: u64 = 1_000 * 86_400_000;
        let ada = |name: &str| (name == "Ada").then_some(4);
        let filters = Filters {
            category_contains: vec!["kick".to_owned(), "nothing".to_owned()],
            actor: "Ada".to_owned(),
            target: "12".to_owned(),
            channel: "3".to_owned(),
            since: "7d".to_owned(),
            ..Filters::default()
        };
        let known = ["audit.kick", "audit.ban", "voice.kick_self"];
        let query = lower(&filters, ada, Some(200), &known, NOW).expect("lowered");
        assert_eq!(
            query.categories,
            ["audit.kick", "voice.kick_self", "nothing"]
        );
        assert_eq!(query.actor_user_id, Some(4));
        assert_eq!(query.target_user_id, Some(12));
        assert_eq!(query.channel_id, Some(3));
        assert_eq!(query.since_ms, Some(NOW - 7 * 86_400_000));
        assert_eq!(query.limit, Some(200));
        assert_eq!(query.text, None);

        let nobody = Filters {
            actor: "Grace".to_owned(),
            ..Filters::default()
        };
        assert_eq!(
            lower(&nobody, ada, None, &[], NOW).expect_err("unknown").0,
            "Unknown actor \"Grace\" - use a numeric user id"
        );
        let lobby = Filters {
            channel: "lobby".to_owned(),
            ..Filters::default()
        };
        assert_eq!(
            lower(&lobby, ada, None, &[], NOW)
                .expect_err("not a number")
                .0,
            "Channel must be a numeric id, got \"lobby\""
        );
        let ages = Filters {
            since: "7y".to_owned(),
            ..Filters::default()
        };
        assert_eq!(
            lower(&ages, ada, None, &[], NOW).expect_err("bad").0,
            "Bad duration \"7y\""
        );
    }
}
