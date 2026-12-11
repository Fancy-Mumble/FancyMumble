//! How the demo server says it is: a Starling-shaped `/v1/health`, moving a
//! little on every ask so its dashboard has something live to show.

use gpui::SharedString;

use crate::engine::{
    HealthGate, HealthLoad, HealthSample, HealthState, ServerHealth, ServiceHealth, StaleBeat,
};

/// The services the demo server runs, and the gates each waits on.
const SERVICES: [(&str, &[&str]); 12] = [
    ("audit", &[]),
    ("files", &[]),
    ("gateway", &["listener"]),
    ("metadata", &["tree loaded"]),
    ("moderation", &[]),
    ("pchat", &[]),
    ("permissions", &[]),
    ("push", &["session view"]),
    ("server-config", &["settings loaded"]),
    ("session-view", &[]),
    ("text", &[]),
    ("voice", &["udp socket", "session view"]),
];

/// The demo server's health, and how a test has it answer.
#[derive(Debug)]
pub(crate) struct Health {
    /// Asks so far, which is what moves the numbers.
    ticks: u64,
    /// The recent past, oldest first.
    history: Vec<HealthSample>,
    /// What it refuses the next ask with, once.
    pub refuse_next: Option<String>,
    /// A service it reports unreachable, to show a server in trouble.
    pub down: Option<&'static str>,
    /// How many times it has been asked.
    pub asks: u32,
}

/// How often the demo collector looks.
const INTERVAL_MS: u64 = 5_000;

/// How much of the past it keeps: an hour.
const KEPT: usize = 720;

impl Health {
    pub(crate) fn seeded() -> Self {
        let mut health = Self {
            ticks: 0,
            history: Vec::new(),
            refuse_next: None,
            down: None,
            asks: 0,
        };
        // An hour already behind it, so the chart is full from the first ask.
        for _ in 0..KEPT {
            health.step();
        }
        health
    }

    /// Answer one ask.
    pub(crate) fn answer(&mut self) -> Result<ServerHealth, SharedString> {
        self.asks += 1;
        if let Some(reason) = self.refuse_next.take() {
            return Err(reason.into());
        }
        self.step();
        let services: Vec<ServiceHealth> = SERVICES
            .iter()
            .enumerate()
            .map(|(index, (name, gates))| self.service(index, name, gates))
            .collect();
        let state = overall(&services);
        Ok(ServerHealth {
            state,
            observed_at_ms: now_ms(),
            interval_ms: INTERVAL_MS,
            history: self.history.clone(),
            disabled: vec!["render".to_owned()],
            live: Some(self.down.is_none()),
            stale: self
                .down
                .map(|down| {
                    vec![StaleBeat {
                        name: format!("gateway attachment to {down}"),
                        seconds: 130,
                    }]
                })
                .unwrap_or_default(),
            services,
        })
    }

    /// Move time on by one look of the collector.
    fn step(&mut self) {
        self.ticks += 1;
        let tick = self.ticks;
        let worst = 600 + wave(tick, 37) * 9 + if tick.is_multiple_of(97) { 4_000 } else { 0 };
        let down = u32::from(self.down.is_some());
        self.history.push(HealthSample {
            observed_at_ms: now_ms()
                .saturating_sub((KEPT as u64).saturating_sub(tick.min(KEPT as u64)) * INTERVAL_MS),
            state: if down > 0 {
                HealthState::Unreachable
            } else {
                HealthState::Ready
            },
            ready: SERVICES.len() as u32 - down,
            warming: 0,
            warning: 0,
            unreachable: down,
            worst_latency_us: worst,
            slowest: SERVICES[(tick % SERVICES.len() as u64) as usize]
                .0
                .to_owned(),
            busiest_percent: (wave(tick, 53) / 4) as u32,
            busiest: "text".to_owned(),
            rejected: 0,
        });
        if self.history.len() > KEPT {
            let _ = self.history.remove(0);
        }
    }

    fn service(&self, index: usize, name: &str, gates: &[&str]) -> ServiceHealth {
        let down = self.down == Some(name);
        let tick = self.ticks + index as u64 * 11;
        ServiceHealth {
            service: name.to_owned(),
            state: if down {
                HealthState::Unreachable
            } else {
                HealthState::Ready
            },
            latency_us: if down { 0 } else { 90 + wave(tick, 29) * 3 },
            error: if down {
                "the attachment ended and has not come back".to_owned()
            } else {
                String::new()
            },
            gates: gates
                .iter()
                .map(|gate| HealthGate {
                    name: (*gate).to_owned(),
                    state: HealthState::Ready,
                })
                .collect(),
            load: vec![HealthLoad {
                name: "inflight".to_owned(),
                used: wave(tick, 7) / 25,
                peak: 3 + wave(tick, 13) / 20,
                capacity: if name == "gateway" { 1024 } else { 0 },
                rejected: 0,
            }],
        }
    }
}

/// The worst of the services' states.
fn overall(services: &[ServiceHealth]) -> HealthState {
    let any = |state| services.iter().any(|service| service.state == state);
    if any(HealthState::Unreachable) {
        HealthState::Unreachable
    } else if any(HealthState::Warming) {
        HealthState::Warming
    } else if any(HealthState::Warning) {
        HealthState::Warning
    } else {
        HealthState::Ready
    }
}

/// A slow triangle wave from 0 to 100, `period` asks long.
fn wave(tick: u64, period: u64) -> u64 {
    let phase = (tick % period) * 200 / period;
    if phase > 100 { 200 - phase } else { phase }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
