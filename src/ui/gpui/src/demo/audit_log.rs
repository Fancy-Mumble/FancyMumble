//! The demo server's audit log: a day of what a server records, answered a
//! page at a time and filtered as the server filters.

use crate::engine::{AuditEntry, AuditFacts, AuditPage, AuditQuery};

/// A moment the demo's entries are dated back from: 2026-11-01, in
/// milliseconds.
const DATED: u64 = 1_793_491_200_000;

/// The log, and how a test has it answer.
#[derive(Debug)]
pub(crate) struct Log {
    /// Newest last.
    pub entries: Vec<AuditEntry>,
    pub facts: AuditFacts,
    /// Whether it answers at all.
    pub silent: bool,
    /// Every query asked, in order.
    pub asked: Vec<AuditQuery>,
}

impl Log {
    pub(crate) fn seeded() -> Self {
        let entry = |id: u64, minutes: u64, category: &str, severity: &str| AuditEntry {
            id,
            ts: DATED + minutes * 60_000,
            source: "server".to_owned(),
            category: category.to_owned(),
            severity: severity.to_owned(),
            ..AuditEntry::default()
        };
        let entries = vec![
            AuditEntry {
                actor_user_id: Some(4),
                actor_name: Some("Ada".to_owned()),
                channel_id: Some(0),
                ..entry(1, 0, "auth.login", "info")
            },
            AuditEntry {
                actor_user_id: Some(4),
                actor_name: Some("Ada".to_owned()),
                target_user_id: Some(9),
                target_name: Some("Mallory".to_owned()),
                reason: Some("spam".to_owned()),
                ..entry(2, 30, "audit.kick", "warning")
            },
            AuditEntry {
                actor_user_id: Some(4),
                actor_name: Some("Ada".to_owned()),
                target_user_id: Some(9),
                target_name: Some("Mallory".to_owned()),
                reason: Some("raid".to_owned()),
                ..entry(3, 45, "audit.ban", "critical")
            },
            AuditEntry {
                source: "client".to_owned(),
                actor_user_id: Some(7),
                actor_name: Some("Grace".to_owned()),
                target_user_id: Some(9),
                target_name: Some("Mallory".to_owned()),
                reason: Some("flooding the lobby".to_owned()),
                ..entry(4, 50, "report.user", "notice")
            },
            AuditEntry {
                source: "plugin".to_owned(),
                detail_json: Some(r#"{"plugin":"fancy-live-doc"}"#.to_owned()),
                ..entry(5, 90, "plugin.enabled", "info")
            },
        ];
        Self {
            facts: AuditFacts {
                revision: 1,
                advanced_sql_available: true,
                chain_height: entries.len() as u64,
            },
            entries,
            silent: false,
            asked: Vec::new(),
        }
    }

    /// Answer `query`, if the log answers at all.
    pub(crate) fn answer(&mut self, query: AuditQuery) -> Option<AuditPage> {
        let page = (!self.silent).then(|| self.page(&query));
        self.asked.push(query);
        page
    }

    fn page(&self, query: &AuditQuery) -> AuditPage {
        let mut page = AuditPage {
            query_id: query.query_id.clone(),
            ..AuditPage::default()
        };
        if query.verify_chain == Some(true) {
            page.chain_ok = Some(true);
            page.chain_height = Some(self.facts.chain_height);
        }
        if query.sql.is_some() {
            if !self.facts.advanced_sql_available {
                page.error = Some("advanced SQL is not available on this server".to_owned());
                return page;
            }
            page.entries = self.entries.iter().rev().cloned().collect();
            return page;
        }
        let matching: Vec<&AuditEntry> = self
            .entries
            .iter()
            .rev()
            .filter(|entry| matches(entry, query))
            .collect();
        let limit = query.limit.map_or(usize::MAX, |limit| limit as usize);
        page.has_more = matching.len() > limit;
        page.entries = matching.into_iter().take(limit).cloned().collect();
        page.next_before_id = page
            .has_more
            .then(|| page.entries.last().map(|entry| entry.id))
            .flatten();
        page
    }
}

/// Whether `entry` is one `query` asks for, as the server filters.
fn matches(entry: &AuditEntry, query: &AuditQuery) -> bool {
    let words = |entry: &AuditEntry| {
        [
            entry.reason.as_deref(),
            entry.actor_name.as_deref(),
            entry.target_name.as_deref(),
            entry.detail_json.as_deref(),
            Some(entry.category.as_str()),
        ]
        .into_iter()
        .flatten()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
    };
    (query.categories.is_empty() || query.categories.contains(&entry.category))
        && query
            .source
            .as_ref()
            .is_none_or(|source| *source == entry.source)
        && query
            .severity
            .as_ref()
            .is_none_or(|severity| *severity == entry.severity)
        && query
            .actor_user_id
            .is_none_or(|id| entry.actor_user_id == Some(id))
        && query
            .target_user_id
            .is_none_or(|id| entry.target_user_id == Some(id))
        && query
            .channel_id
            .is_none_or(|id| entry.channel_id == Some(id))
        && query.since_ms.is_none_or(|since| entry.ts >= since)
        && query.before_id.is_none_or(|before| entry.id < before)
        && query
            .text
            .as_ref()
            .is_none_or(|text| words(entry).contains(&text.to_lowercase()))
}
