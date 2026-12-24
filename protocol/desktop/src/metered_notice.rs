//! The word at a stream's start that this network may charge for data, on iPhone and iPad (cellular,
//! a phone's hotspot, Low Data Mode) as on the other desktops. When it is said and whether it names the
//! limit or a lower bitrate is `nightjar_policy::metered`'s, as on Android.

use std::path::Path;

use nightjar_policy::metered::{Notice, Start, at_start};

use crate::network_types::Network;
use crate::strings::{tr, trf};

const TOLD_AT: &str = "metered-told-at.txt";

/// The notice for a stream that starts now, or `None`; it counts as told. `dir` keeps when that was,
/// `cap_kbps` is the mobile data limit, 0 for none, and `lowered` whether the stream starts at a
/// lower bitrate because of the network.
pub(crate) fn take(dir: &Path, network: &Network, cap_kbps: u32, lowered: bool) -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    take_at(
        dir,
        network,
        cap_kbps,
        lowered,
        now,
        crate::startup::utc_offset(now),
    )
}

fn take_at(
    dir: &Path,
    network: &Network,
    cap_kbps: u32,
    lowered: bool,
    now: u64,
    offset: i64,
) -> Option<String> {
    let file = dir.join(TOLD_AT);
    let told_at_ms = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let now_ms = i64::try_from(now).unwrap_or(0).saturating_mul(1000);
    // The limit counts on every such network here (`Network::kind`), and Settings show it there, but
    // not on an Apple TV.
    let metered = network.cellular || network.metered;
    let notice = at_start(Start {
        metered,
        on_mobile_data: metered,
        cap_kbps: i32::try_from(cap_kbps).unwrap_or(i32::MAX),
        cap_shown: !cfg!(target_os = "tvos"),
        lowered,
        told_at_ms,
        now_ms,
        utc_offset_ms: offset.saturating_mul(1000),
    })?;
    // Best effort: a failed write only means the next stream says it again.
    if let Err(e) = std::fs::write(&file, now_ms.to_string()) {
        eprintln!("nightjar: mobile data notice: {}: {e}", file.display());
    }
    let text = tr("This network may charge for data, and streaming uses a lot of it.");
    Some(match notice {
        Notice::Metered => text.to_owned(),
        Notice::NameTheCap => format!(
            "{text} {}",
            trf(
                "“{}” in Settings limits how much.",
                &[&tr("Mobile data bitrate cap")]
            )
        ),
        Notice::LowerBitrate => format!(
            "{text} {}",
            trf(
                "So the bitrate is lower here. “{}” in Settings changes it.",
                // The Bitrate row shows only once this is off.
                &[&tr("Automatic bitrate")]
            )
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 21 December 2026, 12:00 UTC.
    const NOON: u64 = 1_797_854_400;
    const HOUR: u64 = 3600;

    #[test]
    fn mobile_data_is_told_of_once_a_day_and_the_limit_is_named_until_it_is_set() {
        let dir = std::env::temp_dir().join(format!("nightjar-metered-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join(TOLD_AT));
        let wifi = Network {
            wifi: true,
            ..Default::default()
        };
        let cellular = Network {
            cellular: true,
            ..Default::default()
        };
        // Low Data Mode, or another phone's hotspot.
        let hotspot = Network {
            metered: true,
            ..wifi.clone()
        };
        assert_eq!(take_at(&dir, &wifi, 0, false, NOON, 0), None);
        let told = take_at(&dir, &cellular, 0, false, NOON, 0).unwrap();
        assert!(told.contains("may charge for data"), "{told}");
        assert!(told.contains("Mobile data bitrate cap"), "{told}");
        assert_eq!(take_at(&dir, &hotspot, 0, true, NOON + HOUR, 0), None);
        // 02:00 of the next day where the player is, and still the same day in UTC.
        let limited = take_at(
            &dir,
            &hotspot,
            10_000,
            false,
            NOON + 4 * HOUR,
            10 * HOUR as i64,
        )
        .unwrap();
        assert!(!limited.contains("bitrate cap"), "{limited}");
        assert!(!limited.contains("lower here"), "{limited}");
        let _ = std::fs::remove_file(dir.join(TOLD_AT));
        let lowered = take_at(&dir, &hotspot, 0, true, NOON, 0).unwrap();
        assert!(lowered.contains("may charge for data"), "{lowered}");
        assert!(lowered.contains("lower here"), "{lowered}");
        assert!(
            lowered.contains("“Automatic bitrate” in Settings"),
            "{lowered}"
        );
        // What the file holds is no time.
        std::fs::write(dir.join(TOLD_AT), "x").unwrap();
        assert!(take_at(&dir, &cellular, 0, false, NOON, 0).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
