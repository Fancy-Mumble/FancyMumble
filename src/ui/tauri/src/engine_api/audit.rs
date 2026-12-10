//! The server's audit log, for a view that is not the web page: what the
//! web client's `query_audit_log` and `get_audit_config` commands do.
//!
//! A query is answered later, as [`super::EngineEvent::AuditPage`]; a live
//! tail pushes each new entry as [`super::EngineEvent::AuditEntry`], and the
//! server's audit configuration arrives as
//! [`super::EngineEvent::AuditConfig`].

use super::EngineHandle;
use crate::state::AuditResponsePayload;
use crate::state::types::{AuditConfigSnapshot, AuditEntryPayload, AuditQueryArgs};

/// One entry of the log. The names are the server's, taken when it was
/// recorded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditEntry {
    /// Monotonic per server; what the next page starts before.
    pub id: u64,
    /// When, in milliseconds since 1970.
    pub ts: u64,
    /// `server`, `client` or `plugin`.
    pub source: String,
    /// What happened, as `audit.kick`.
    pub category: String,
    /// `info`, `notice`, `warning` or `critical`.
    pub severity: String,
    /// Who did it: their account.
    pub actor_user_id: Option<u32>,
    /// Their certificate's hash.
    pub actor_hash: Option<String>,
    /// What they were called.
    pub actor_name: Option<String>,
    /// To whom: their account.
    pub target_user_id: Option<u32>,
    /// Their certificate's hash.
    pub target_hash: Option<String>,
    /// What they were called.
    pub target_name: Option<String>,
    /// Where.
    pub channel_id: Option<u32>,
    /// Why, where somebody said.
    pub reason: Option<String>,
    /// What else the category records, as JSON.
    pub detail_json: Option<String>,
    /// The earlier entry this one is about: an unban points at its ban.
    pub relates_to: Option<u64>,
    /// The entry's link in the hash chain, as hex.
    pub entry_hash: Option<String>,
}

impl From<AuditEntryPayload> for AuditEntry {
    fn from(entry: AuditEntryPayload) -> Self {
        Self {
            id: entry.id,
            ts: entry.ts,
            source: entry.source,
            category: entry.category,
            severity: entry.severity,
            actor_user_id: entry.actor_user_id,
            actor_hash: entry.actor_hash,
            actor_name: entry.actor_name,
            target_user_id: entry.target_user_id,
            target_hash: entry.target_hash,
            target_name: entry.target_name,
            channel_id: entry.channel_id,
            reason: entry.reason,
            detail_json: entry.detail_json,
            relates_to: entry.relates_to,
            entry_hash: entry.entry_hash,
        }
    }
}

/// A page of entries, in answer to a query.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditPage {
    /// The id the query was sent with.
    pub query_id: Option<String>,
    /// Newest first.
    pub entries: Vec<AuditEntry>,
    /// Whether there are more before the last.
    pub has_more: bool,
    /// What the next page starts before.
    pub next_before_id: Option<u64>,
    /// Why the query failed, where it did.
    pub error: Option<String>,
    /// Whether the hash chain held, where it was asked to be checked.
    pub chain_ok: Option<bool>,
    /// How long the chain is.
    pub chain_height: Option<u64>,
    /// Where the chain broke.
    pub chain_error: Option<String>,
}

impl From<AuditResponsePayload> for AuditPage {
    fn from(page: AuditResponsePayload) -> Self {
        Self {
            query_id: page.query_id,
            entries: page.entries.into_iter().map(AuditEntry::from).collect(),
            has_more: page.has_more,
            next_before_id: page.next_before_id,
            error: page.error,
            chain_ok: page.chain_ok,
            chain_height: page.chain_height,
            chain_error: page.chain_error,
        }
    }
}

/// What the server says of its audit log to who may read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AuditFacts {
    /// Rises with every change; an older one is stale.
    pub revision: u64,
    /// Whether read-only SQL passed the server's own check.
    pub advanced_sql_available: bool,
    /// How long the hash chain is.
    pub chain_height: u64,
}

impl From<&AuditConfigSnapshot> for AuditFacts {
    fn from(config: &AuditConfigSnapshot) -> Self {
        Self {
            revision: config.revision,
            advanced_sql_available: config.advanced_sql_available,
            chain_height: config.chain_height,
        }
    }
}

/// A query of the log: the web client's `AuditQueryArgs`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditQuery {
    /// Echoed on the answer.
    pub query_id: Option<String>,
    /// Any of these categories, exactly.
    pub categories: Vec<String>,
    /// From this source.
    pub source: Option<String>,
    /// Of this severity.
    pub severity: Option<String>,
    /// Done by this account.
    pub actor_user_id: Option<u32>,
    /// Done to this account.
    pub target_user_id: Option<u32>,
    /// In this channel.
    pub channel_id: Option<u32>,
    /// Holding these words.
    pub text: Option<String>,
    /// No older than this, in milliseconds since 1970.
    pub since_ms: Option<u64>,
    /// No newer than this.
    pub until_ms: Option<u64>,
    /// At most this many.
    pub limit: Option<u32>,
    /// Older than this entry: the next page.
    pub before_id: Option<u64>,
    /// Keep sending what matches as it happens.
    pub subscribe: Option<bool>,
    /// A read-only SELECT, run as the server allows.
    pub sql: Option<String>,
    /// Check the hash chain and say how it held.
    pub verify_chain: Option<bool>,
}

impl From<AuditQuery> for AuditQueryArgs {
    fn from(query: AuditQuery) -> Self {
        Self {
            query_id: query.query_id,
            categories: query.categories,
            source: query.source,
            severity: query.severity,
            actor_user_id: query.actor_user_id,
            target_user_id: query.target_user_id,
            channel_id: query.channel_id,
            text: query.text,
            since_ms: query.since_ms,
            until_ms: query.until_ms,
            limit: query.limit,
            before_id: query.before_id,
            subscribe: query.subscribe,
            sql: query.sql,
            verify_chain: query.verify_chain,
        }
    }
}

impl EngineHandle {
    /// Ask the log. The answer arrives as [`super::EngineEvent::AuditPage`].
    ///
    /// # Errors
    ///
    /// When there is no connection to ask on.
    pub async fn query_audit(&self, query: AuditQuery) -> Result<(), String> {
        self.state.query_audit_log(query.into()).await
    }

    /// What the server last said of its audit log, if it said anything:
    /// a server that does not let this user read it says nothing.
    pub fn audit_facts(&self) -> Option<AuditFacts> {
        self.state.get_audit_config().as_ref().map(AuditFacts::from)
    }
}
