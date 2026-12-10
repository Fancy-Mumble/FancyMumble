//! What the demo's server says it measured of somebody's connection: made
//! up, but moving, so the sheet that charts it has something to chart.

use std::sync::atomic::{AtomicU32, Ordering};

use mumble_tauri_lib::engine_api::{PacketCounts, RollingCounts, RoundTrips, UserStats};

use crate::engine::Session;

/// How many times anybody's figures were asked for: what moves them.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// A wobble of `spread` either side of nothing, the same for the same
/// `tick` and `seed`.
fn wobble(tick: u32, seed: u32, spread: u32) -> i64 {
    let mixed = tick
        .wrapping_mul(2_654_435_761)
        .wrapping_add(seed.wrapping_mul(40_503))
        .rotate_left(13);
    i64::from(mixed % (2 * spread + 1)) - i64::from(spread)
}

/// `base` milliseconds, wobbled, in microseconds.
fn around(base_ms: u32, tick: u32, seed: u32) -> u32 {
    let us = i64::from(base_ms) * 1000 + wobble(tick, seed, 4) * 700;
    u32::try_from(us.max(1000)).unwrap_or(u32::MAX)
}

/// What the server measured of `session` this time. As an administrator
/// is told it, which the demo's local user is: the address, the
/// certificate and the codec included.
pub(super) fn measured(session: Session) -> UserStats {
    let tick = ASKED.fetch_add(1, Ordering::Relaxed);
    let base = 18 + (session % 5) * 9;
    let sent = 4_000 + tick * 50;
    let lost = (tick / 7) % 3;
    UserStats {
        session,
        tcp_ping_ms: base + 3,
        udp_ping_ms: base,
        online_secs: Some(25_740 + tick),
        idle_secs: Some(4 + tick % 30),
        version: Some("1.5.939".to_owned()),
        os: Some("Linux Ubuntu Core 24 [x64]".to_owned()),
        address: Some(format!("192.0.2.{}", 10 + session % 200)),
        tcp: RoundTrips {
            packets: 900 + tick,
            average_us: around(base + 3, tick, session),
            deviation_us: 2_400,
        },
        udp: RoundTrips {
            packets: 880 + tick,
            average_us: around(base, tick, session + 1),
            deviation_us: 1_100,
        },
        bandwidth: Some(u32::try_from(5_400 + wobble(tick, session, 900)).unwrap_or(5_400)),
        strong_certificate: Some(session % 4 != 3),
        opus: Some(true),
        from_client: Some(PacketCounts {
            good: sent,
            late: 3,
            lost: 12 + tick / 7,
            resync: 0,
        }),
        from_server: Some(PacketCounts {
            good: sent + 40,
            late: 1,
            lost: 4,
            resync: 0,
        }),
        rolling: Some(RollingCounts {
            window_secs: 300,
            from_client: PacketCounts {
                good: 1_500,
                late: 0,
                lost,
                resync: 0,
            },
            from_server: PacketCounts {
                good: 1_500,
                late: 0,
                lost: 0,
                resync: 0,
            },
        }),
        ..UserStats::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_figures_move_but_stay_believable() {
        let (first, second) = (measured(2), measured(2));
        assert_eq!(first.session, 2);
        assert!(first.address.is_some(), "told as an administrator is");
        for stats in [&first, &second] {
            assert!((1_000..80_000).contains(&stats.udp.average_us));
            assert!(stats.from_client.is_some() && stats.rolling.is_some());
        }
        assert_ne!(
            first.online_secs, second.online_secs,
            "asked again, it is later"
        );
    }
}
