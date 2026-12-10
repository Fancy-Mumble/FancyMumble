//! What the sheet of what the server knows of somebody shows, decided apart
//! from drawing it: the loss figure, the readings the charts keep, what a
//! member is told that an administrator is told more of, the bans on record
//! against them. The web UI's `userInfoModel`.

use std::collections::VecDeque;
use std::net::IpAddr;

use gpui::SharedString;
use mumble_tauri_lib::engine_api::{PacketCounts, UserStats};

use crate::engine::{Acl, Ban};

/// How many readings the charts keep: one a second, the last 45 seconds.
pub(crate) const WINDOW: usize = 45;

/// One reading of the connection, taken each time the server answers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    /// The voice channel's round trip, in milliseconds.
    pub udp_ms: f32,
    /// The control channel's.
    pub tcp_ms: f32,
    /// Bytes a second, where the server said.
    pub bandwidth: Option<u32>,
    /// Packets late or lost, in percent of those sent, where it counted.
    pub loss: Option<f32>,
}

/// Microseconds, in milliseconds.
#[expect(
    clippy::cast_precision_loss,
    reason = "a round trip is far under the 2^24 µs an f32 holds exactly"
)]
pub(crate) fn ms(us: u32) -> f32 {
    us as f32 / 1000.0
}

/// Bytes a second, as a bar's height is reckoned.
#[expect(clippy::cast_precision_loss, reason = "a bar a few pixels tall")]
pub(crate) fn rate(bytes_per_sec: u32) -> f32 {
    bytes_per_sec as f32
}

/// Late and lost packets as a percentage of everything the client sent.
///
/// The server's rolling window is preferred to the totals since connecting:
/// a burst an hour ago is not loss now, and now is what a live figure
/// claims to be.
#[expect(
    clippy::cast_precision_loss,
    reason = "a percentage, read to two places"
)]
pub(crate) fn loss_percent(stats: &UserStats) -> Option<f32> {
    let counts: PacketCounts = stats
        .rolling
        .map(|rolling| rolling.from_client)
        .or(stats.from_client)?;
    let bad = u64::from(counts.late) + u64::from(counts.lost);
    let total = u64::from(counts.good) + bad;
    if total == 0 {
        return Some(0.0);
    }
    Some(bad as f32 / total as f32 * 100.0)
}

/// The reading `stats` make.
pub(crate) fn sample_of(stats: &UserStats) -> Sample {
    Sample {
        udp_ms: ms(stats.udp.average_us),
        tcp_ms: ms(stats.tcp.average_us),
        bandwidth: stats.bandwidth,
        loss: loss_percent(stats),
    }
}

/// Keep `sample`, and lose the oldest once the window is full.
pub(crate) fn keep(samples: &mut VecDeque<Sample>, sample: Sample) {
    samples.push_back(sample);
    while samples.len() > WINDOW {
        let _ = samples.pop_front();
    }
}

/// The stats as the server would have sent them to a member without
/// rights: no address, no devices, and the certificate and codec only to
/// the person themselves. Nothing is made up and nothing everybody is told
/// is taken away, so the preview shows exactly what a member sees.
pub(crate) fn as_member(stats: &UserStats, own: bool) -> UserStats {
    UserStats {
        address: None,
        devices: Vec::new(),
        strong_certificate: stats.strong_certificate.filter(|_| own),
        opus: stats.opus.filter(|_| own),
        ..stats.clone()
    }
}

/// A length of time in its two largest units, as the web UI's
/// `formatDuration` writes it: `7h 9m`, `4s`.
pub(crate) fn duration(secs: u32) -> String {
    let (days, hours, minutes, seconds) = (
        secs / 86_400,
        secs % 86_400 / 3600,
        secs % 3600 / 60,
        secs % 60,
    );
    let mut parts = Vec::new();
    for (count, unit) in [(days, "d"), (hours, "h"), (minutes, "m")] {
        if count > 0 {
            parts.push(format!("{count}{unit}"));
        }
    }
    if parts.is_empty() || seconds > 0 {
        parts.push(format!("{seconds}s"));
    }
    parts.truncate(2);
    parts.join(" ")
}

/// Bytes a second, in bits a second as the web UI's `formatBandwidth`
/// writes them.
#[expect(clippy::cast_precision_loss, reason = "a rate, read to one place")]
pub(crate) fn bandwidth(bytes_per_sec: u32) -> String {
    let bits = u64::from(bytes_per_sec) * 8;
    if bits >= 1_000_000 {
        format!("{:.1} Mbit/s", bits as f64 / 1_000_000.0)
    } else if bits >= 1_000 {
        format!("{:.0} kbit/s", bits as f64 / 1_000.0)
    } else {
        format!("{bits} bit/s")
    }
}

/// Whether `ban` covers `address`: the bits of it that count are the
/// address's own.
pub(crate) fn covers(ban: &Ban, address: &str) -> bool {
    let (Ok(banned), Ok(address)) = (ban.address.parse::<IpAddr>(), address.parse::<IpAddr>())
    else {
        return false;
    };
    let leading = |bits: u128, width: u32| {
        let counted = ban.mask.min(width);
        if counted == 0 {
            0
        } else {
            bits >> (width - counted)
        }
    };
    match (banned, address) {
        (IpAddr::V4(banned), IpAddr::V4(address)) => {
            leading(u128::from(u32::from(banned)), 32)
                == leading(u128::from(u32::from(address)), 32)
        }
        (IpAddr::V6(banned), IpAddr::V6(address)) => {
            leading(u128::from(banned), 128) == leading(u128::from(address), 128)
        }
        _ => false,
    }
}

/// When a ban started, as the server writes it (`2026-06-12T09:30:00`, or
/// the date alone), in seconds since the epoch, read as UTC.
pub(crate) fn started(written: &str) -> Option<i64> {
    let (date, time) = written
        .trim()
        .trim_end_matches('Z')
        .split_once(['T', ' '])
        .unwrap_or((written.trim(), ""));
    let mut ymd = date.split('-').map(str::parse::<u32>);
    let (year, month, day) = (ymd.next()?.ok()?, ymd.next()?.ok()?, ymd.next()?.ok()?);
    let day = chrono::NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    let mut hms = time
        .split(':')
        .map(|part| part.split('.').next().unwrap_or(part).parse::<u32>());
    let mut next = || hms.next().and_then(Result::ok).unwrap_or(0);
    let at = day.and_hms_opt(next(), next(), next())?;
    Some(at.and_utc().timestamp())
}

/// `12 Jun`: a date without its year, since bans are recent news.
fn short_date(epoch_secs: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    chrono::DateTime::from_timestamp(epoch_secs, 0).map_or_else(String::new, |at| {
        use chrono::Datelike;
        let month = MONTHS[at.month0() as usize % 12];
        format!("{} {month}", at.day())
    })
}

/// What became of the latest of the bans on record against somebody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BanNote {
    /// Its start could not be read: only that it is there.
    OnRecord,
    /// It lasts for good.
    Permanent,
    /// It ran out on this date.
    Expired(String),
    /// It runs out on this date.
    Expires(String),
}

/// The bans on record against somebody with the certificate `hash`, at
/// `address`: how many, and what became of the latest.
///
/// Matched on the certificate where the ban names one and on the address,
/// network and all, otherwise: how the server itself matches them. A ban
/// whose start cannot be read still counts; the count is what matters.
pub(crate) fn bans_against(
    bans: &[Ban],
    hash: Option<&str>,
    address: Option<&str>,
    now_secs: i64,
) -> Option<(usize, BanNote)> {
    let matching: Vec<&Ban> = bans
        .iter()
        .filter(|ban| {
            hash.is_some_and(|hash| !hash.is_empty() && ban.hash.as_ref() == hash)
                || address.is_some_and(|address| !ban.address.is_empty() && covers(ban, address))
        })
        .collect();
    let latest = matching
        .iter()
        .max_by_key(|ban| started(&ban.start).unwrap_or(i64::MIN))?;
    let note = match (latest.duration_secs, started(&latest.start)) {
        (0, _) => BanNote::Permanent,
        (_, None) => BanNote::OnRecord,
        (lasts, Some(start)) => {
            let end = start + i64::from(lasts);
            if end <= now_secs {
                BanNote::Expired(short_date(end))
            } else {
                BanNote::Expires(short_date(end))
            }
        }
    };
    Some((matching.len(), note))
}

/// The root's groups that have the account `account` among their members.
pub(crate) fn groups_of(acl: &Acl, account: u32) -> Vec<SharedString> {
    acl.groups
        .iter()
        .filter(|group| {
            (group.inherited.contains(&account) || group.added.contains(&account))
                && !group.removed.contains(&account)
        })
        .map(|group| group.name.clone())
        .collect()
}

/// Whether to ask the resolver for a name for `address`: not for one that
/// cannot have one, nor for the addresses set aside for examples, which a
/// resolver would only be asked about in vain.
pub(crate) fn worth_resolving(address: &str) -> bool {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            let [a, b, c, _] = v4.octets();
            let example = matches!((a, b, c), (192, 0, 2) | (198, 51, 100) | (203, 0, 113));
            !(v4.is_unspecified() || v4.is_loopback() || v4.is_broadcast() || example)
        }
        Ok(IpAddr::V6(v6)) => {
            let example = v6.segments()[..2] == [0x2001, 0x0db8];
            !(v6.is_unspecified() || v6.is_loopback() || example)
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::AclGroup;
    use mumble_tauri_lib::engine_api::RollingCounts;

    fn counts(good: u32, late: u32, lost: u32) -> PacketCounts {
        PacketCounts {
            good,
            late,
            lost,
            resync: 0,
        }
    }

    fn ban(address: &str, mask: u32, hash: &str, start: &str, lasts: u32) -> Ban {
        Ban {
            address: address.to_owned().into(),
            mask,
            name: SharedString::default(),
            hash: hash.to_owned().into(),
            reason: SharedString::default(),
            start: start.to_owned().into(),
            duration_secs: lasts,
        }
    }

    #[test]
    fn loss_is_read_off_the_rolling_window_before_the_totals() {
        let mut stats = UserStats {
            from_client: Some(counts(90, 5, 5)),
            ..UserStats::default()
        };
        assert_eq!(loss_percent(&stats), Some(10.0));
        stats.rolling = Some(RollingCounts {
            window_secs: 300,
            from_client: counts(100, 0, 0),
            from_server: counts(0, 0, 0),
        });
        assert_eq!(loss_percent(&stats), Some(0.0), "the burst is in the past");
        assert_eq!(loss_percent(&UserStats::default()), None, "nothing counted");
        stats.rolling = None;
        stats.from_client = Some(counts(0, 0, 0));
        assert_eq!(loss_percent(&stats), Some(0.0), "nothing sent is no loss");
    }

    #[test]
    fn the_window_keeps_the_last_45_readings() {
        let mut samples = VecDeque::new();
        for at in 0..50_u8 {
            keep(
                &mut samples,
                Sample {
                    udp_ms: f32::from(at),
                    tcp_ms: 0.0,
                    bandwidth: None,
                    loss: None,
                },
            );
        }
        assert_eq!(samples.len(), WINDOW);
        assert!((samples[0].udp_ms - 5.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_member_is_told_less_and_a_member_about_themselves_more() {
        let stats = UserStats {
            address: Some("198.51.100.4".to_owned()),
            strong_certificate: Some(true),
            opus: Some(true),
            devices: vec![UserStats::default()],
            online_secs: Some(60),
            ..UserStats::default()
        };
        let other = as_member(&stats, false);
        assert_eq!(
            (other.address, other.strong_certificate, other.opus),
            (None, None, None)
        );
        assert!(other.devices.is_empty());
        assert_eq!(other.online_secs, Some(60), "what everybody is told stays");
        let own = as_member(&stats, true);
        assert_eq!((own.strong_certificate, own.opus), (Some(true), Some(true)));
        assert_eq!(own.address, None);
    }

    #[test]
    fn durations_and_rates_read_as_the_web_ui_writes_them() {
        assert_eq!(duration(0), "0s");
        assert_eq!(duration(4), "4s");
        assert_eq!(duration(25_740), "7h 9m");
        assert_eq!(duration(90_061), "1d 1h");
        assert_eq!(duration(61), "1m 1s");
        assert_eq!(bandwidth(5_400), "43 kbit/s");
        assert_eq!(bandwidth(100), "800 bit/s");
        assert_eq!(bandwidth(250_000), "2.0 Mbit/s");
    }

    #[test]
    fn a_ban_covers_its_network_and_nothing_of_the_other_kind() {
        assert!(covers(&ban("203.0.113.0", 24, "", "", 0), "203.0.113.77"));
        assert!(!covers(&ban("203.0.113.0", 24, "", "", 0), "203.0.114.1"));
        assert!(covers(&ban("203.0.113.7", 32, "", "", 0), "203.0.113.7"));
        assert!(!covers(&ban("203.0.113.7", 32, "", "", 0), "203.0.113.8"));
        assert!(covers(&ban("2001:db8::", 32, "", "", 0), "2001:db8:1::5"));
        assert!(!covers(&ban("203.0.113.7", 32, "", "", 0), "::1"));
    }

    #[test]
    fn the_bans_against_somebody_are_counted_and_the_latest_described() {
        let now = started("2026-12-10T12:00:00").expect("a time");
        let bans = [
            ban("203.0.113.7", 32, "", "2026-06-01T10:00:00", 3600),
            ban("198.51.100.1", 32, "abc", "2026-12-09T12:00:00", 7 * 86_400),
            ban("192.0.2.1", 32, "", "2026-12-09T12:00:00", 0),
        ];
        let against = bans_against(&bans, Some("abc"), Some("203.0.113.7"), now);
        assert_eq!(against, Some((2, BanNote::Expires("16 Dec".to_owned()))));
        let old = bans_against(&bans[..1], None, Some("203.0.113.7"), now);
        assert_eq!(old, Some((1, BanNote::Expired("1 Jun".to_owned()))));
        let good = bans_against(&bans, None, Some("192.0.2.1"), now);
        assert_eq!(good, Some((1, BanNote::Permanent)));
        assert_eq!(bans_against(&bans, None, Some("192.0.2.200"), now), None);
        let unread = [ban("192.0.2.9", 32, "", "whenever", 60)];
        assert_eq!(
            bans_against(&unread, None, Some("192.0.2.9"), now),
            Some((1, BanNote::OnRecord))
        );
        assert_eq!(started("2026-01-02"), started("2026-01-02T00:00:00"));
    }

    #[test]
    fn an_account_is_in_the_groups_that_have_it_and_did_not_take_it_out() {
        let group =
            |name: &str, inherited: Vec<u32>, added: Vec<u32>, removed: Vec<u32>| AclGroup {
                name: name.to_owned().into(),
                inherited,
                added,
                removed,
                from_parent: false,
                inherit: true,
                inheritable: true,
                look: crate::engine::GroupLook::default(),
            };
        let acl = Acl {
            channel: 0,
            inherit: false,
            groups: vec![
                group("admin", vec![], vec![7], vec![]),
                group("mods", vec![7], vec![], vec![7]),
                group("friends", vec![7], vec![], vec![]),
                group("others", vec![], vec![8], vec![]),
            ],
            rules: Vec::new(),
        };
        assert_eq!(groups_of(&acl, 7), ["admin", "friends"]);
    }

    #[test]
    fn only_an_address_that_can_have_a_name_is_looked_up() {
        assert!(worth_resolving("193.83.27.135"));
        assert!(worth_resolving("10.0.0.4"), "a LAN's resolver may know it");
        assert!(!worth_resolving("192.0.2.7"));
        assert!(!worth_resolving("127.0.0.1"));
        assert!(!worth_resolving("2001:db8::1"));
        assert!(!worth_resolving("not an address"));
    }
}
