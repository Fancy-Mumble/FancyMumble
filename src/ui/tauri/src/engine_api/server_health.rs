//! How the server on show is, for a live dashboard: Starling's
//! `GET /v1/health`, reached with an operator ticket the session asks for.
//!
//! The ticket is handed back to the caller as an [`OperatorPass`] and reused
//! until shortly before it expires, so a dashboard polling every few seconds
//! asks the server for a ticket once in a while, not once per poll.

use std::time::Duration;

use serde::Deserialize;

use crate::state::operator_http;

/// The scope `/v1/health` takes.
const SCOPE: &str = "server-config:read";

/// How long one health request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);

/// How long before its expiry a pass is replaced rather than used.
const RENEW_BEFORE_MS: u64 = 30_000;

/// A ticket for `/v1/health`, and where to present it.
#[derive(Clone, PartialEq, Eq)]
pub struct OperatorPass {
    base: String,
    token: String,
    expires_at_ms: u64,
}

/// The token never reaches a log through `{:?}`.
impl std::fmt::Debug for OperatorPass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OperatorPass")
            .field("base", &self.base)
            .field("expires_at_ms", &self.expires_at_ms)
            .finish_non_exhaustive()
    }
}

impl OperatorPass {
    fn fresh_at(&self, now_ms: u64) -> bool {
        self.expires_at_ms == 0 || now_ms + RENEW_BEFORE_MS < self.expires_at_ms
    }
}

/// How one gate, service or moment stands: `ready`, `warming`, `warning`,
/// `unreachable` or `unknown`, as the server names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HealthState {
    /// Warm and answering.
    Ready,
    /// Answering, but a cache it needs is not warm yet.
    Warming,
    /// Working, with something degraded.
    Warning,
    /// Not answering.
    Unreachable,
    /// A state this client does not know.
    #[default]
    Unknown,
}

impl<'de> Deserialize<'de> for HealthState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "ready" => Self::Ready,
            "warming" => Self::Warming,
            "warning" => Self::Warning,
            "unreachable" => Self::Unreachable,
            _ => Self::Unknown,
        })
    }
}

/// One thing a service waits on before it is ready.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HealthGate {
    /// What it waits on.
    pub name: String,
    /// Whether that is done.
    pub state: HealthState,
}

/// One bounded thing a service holds. `capacity` 0 means it declares no
/// limit: show `used` and `peak` as counts, never a percentage.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HealthLoad {
    /// What the queue is.
    pub name: String,
    /// How much of it is in use now.
    pub used: u64,
    /// The most it held since the last look.
    pub peak: u64,
    /// Its limit; 0 when it declares none.
    #[serde(default)]
    pub capacity: u64,
    /// How much it has refused, all time.
    #[serde(default)]
    pub rejected: u64,
}

/// One service, as the collector last saw it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServiceHealth {
    /// The service's name.
    pub service: String,
    /// How it stands.
    pub state: HealthState,
    /// How long its health check took, in microseconds.
    #[serde(default)]
    pub latency_us: u64,
    /// Why it does not answer, when it does not.
    #[serde(default)]
    pub error: String,
    /// What it waits on before it is ready.
    #[serde(default)]
    pub gates: Vec<HealthGate>,
    /// What it holds.
    #[serde(default)]
    pub load: Vec<HealthLoad>,
}

/// One moment of the recent past.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HealthSample {
    /// When, in ms since the epoch.
    pub observed_at_ms: u64,
    /// How the server stood as a whole.
    pub state: HealthState,
    /// Services ready.
    #[serde(default)]
    pub ready: u32,
    /// Services warming up.
    #[serde(default)]
    pub warming: u32,
    /// Services with a warning.
    #[serde(default)]
    pub warning: u32,
    /// Services not answering.
    #[serde(default)]
    pub unreachable: u32,
    /// The slowest health check, in microseconds.
    #[serde(default)]
    pub worst_latency_us: u64,
    /// Which service that was.
    #[serde(default)]
    pub slowest: String,
    /// How full the fullest limited queue was.
    #[serde(default)]
    pub busiest_percent: u32,
    /// Whose queue that was.
    #[serde(default)]
    pub busiest: String,
    /// Refusals across the server.
    #[serde(default)]
    pub rejected: u64,
}

/// A heartbeat that has gone quiet, and for how long.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StaleBeat {
    /// What stopped beating.
    pub name: String,
    /// For how long.
    pub seconds: u64,
}

/// The server's health, as `/v1/health` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServerHealth {
    /// How the server stands as a whole.
    pub state: HealthState,
    /// When the collector last looked, in ms since the epoch.
    pub observed_at_ms: u64,
    /// How often the server's collector looks; a dashboard need not ask
    /// more often.
    #[serde(default)]
    pub interval_ms: u64,
    /// The recent past, oldest first.
    #[serde(default)]
    pub history: Vec<HealthSample>,
    /// Services switched off by configuration.
    #[serde(default)]
    pub disabled: Vec<String>,
    /// The process's own liveness; `None` from a server too old to say.
    #[serde(default)]
    pub live: Option<bool>,
    /// Heartbeats that have gone quiet.
    #[serde(default)]
    pub stale: Vec<StaleBeat>,
    /// Every service.
    #[serde(default)]
    pub services: Vec<ServiceHealth>,
}

impl super::EngineHandle {
    /// Ask the connected server how it is, reusing `pass` while it is good.
    ///
    /// Returns the health and the pass to hand back next time.
    ///
    /// # Errors
    ///
    /// When not connected, when the server grants no ticket for its health
    /// or names no operator address, or when the request fails; the text
    /// says which.
    pub async fn server_health(
        &self,
        pass: Option<OperatorPass>,
    ) -> Result<(ServerHealth, OperatorPass), String> {
        let now = now_ms();
        let reused = pass.filter(|pass| pass.fresh_at(now));
        let was_reused = reused.is_some();
        let pass = match reused {
            Some(pass) => pass,
            None => self.health_pass().await?,
        };
        match fetch(&pass).await {
            Ok(health) => Ok((health, pass)),
            // A pass the server stopped honouring (revoked, or a restart that
            // forgot it) is asked for again once, not reported.
            Err(_) if was_reused => {
                let pass = self.health_pass().await?;
                fetch(&pass).await.map(|health| (health, pass))
            }
            Err(error) => Err(error),
        }
    }

    async fn health_pass(&self) -> Result<OperatorPass, String> {
        let ticket = self.state.operator_ticket(vec![SCOPE.to_owned()]).await?;
        if !ticket.granted_scopes.iter().any(|granted| granted == SCOPE) {
            return Err(if ticket.denied_reason.is_empty() {
                "the server did not let this session read its health".to_owned()
            } else {
                format!("the server did not let this session read its health: {}", ticket.denied_reason)
            });
        }
        if ticket.base_url.trim().is_empty() {
            return Err(
                "this server publishes no operator API address, so its health cannot be read \
                 from a client; the operator needs to set [services.operator-api].public_url"
                    .to_owned(),
            );
        }
        Ok(OperatorPass {
            base: operator_http::base(&ticket.base_url)?,
            token: ticket.token,
            expires_at_ms: ticket.expires_at_ms,
        })
    }
}

async fn fetch(pass: &OperatorPass) -> Result<ServerHealth, String> {
    let url = format!("{}/v1/health", pass.base);
    let response = operator_http::client()?
        .get(&url)
        .bearer_auth(&pass.token)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|error| format!("could not reach {url}: {error}"))?;
    let body = operator_http::body(response, &url).await?;
    parse(&body)
}

fn parse(body: &str) -> Result<ServerHealth, String> {
    serde_json::from_str(body).map_err(|error| format!("the server's health did not read: {error}"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_answer_reads() {
        let health = parse(
            r#"{"state":"ready","observed_at_ms":1750000000000,"interval_ms":5000,
             "history":[{"observed_at_ms":1,"state":"ready","ready":21,"warming":0,
                         "warning":0,"unreachable":0,"worst_latency_us":812,
                         "slowest":"metadata","busiest_percent":4,"busiest":"text",
                         "rejected":0}],
             "disabled":[], "live":false, "stale":[{"name":"text background task","seconds":700}],
             "services":[{"service":"userdata","state":"warming","latency_us":140,"error":"",
                          "gates":[{"name":"schema","state":"ready"}],
                          "load":[{"name":"inflight","used":0,"peak":3,
                                   "capacity":64,"rejected":0}]}]}"#,
        )
        .expect("reads");
        assert_eq!(health.state, HealthState::Ready);
        assert_eq!(health.live, Some(false));
        assert_eq!(health.stale[0].seconds, 700);
        assert_eq!(health.services[0].state, HealthState::Warming);
        assert_eq!(health.services[0].load[0].capacity, 64);
        assert_eq!(health.history[0].busiest, "text");
    }

    #[test]
    fn an_older_server_without_liveness_still_reads() {
        let health = parse(r#"{"state":"warming","observed_at_ms":1,"services":[]}"#).expect("reads");
        assert_eq!(health.live, None);
        assert!(health.stale.is_empty());
    }

    #[test]
    fn a_state_this_client_does_not_know_is_unknown_not_an_error() {
        let health = parse(r#"{"state":"sleepy","observed_at_ms":1}"#).expect("reads");
        assert_eq!(health.state, HealthState::Unknown);
    }

    #[test]
    fn a_pass_is_replaced_before_it_expires() {
        let pass = OperatorPass {
            base: "https://op.example".to_owned(),
            token: "secret".to_owned(),
            expires_at_ms: 100_000,
        };
        assert!(pass.fresh_at(10_000));
        assert!(!pass.fresh_at(80_000), "within the renewal window");
        assert!(!format!("{pass:?}").contains("secret"), "never logged");
    }
}
