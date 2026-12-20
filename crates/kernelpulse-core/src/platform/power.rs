//! Whether the computer runs on its battery, for the tasks that only run while plugged in.
//!
//! Windows asks `GetSystemPowerStatus`; Linux reads `/sys/class/power_supply`, whose logic is a
//! pure function ([`on_battery_from`]) fed by [`read_supplies`], so that it is tested on every
//! OS. Anywhere else the answer is "unknown". The Linux reading is reused for two seconds
//! ([`Memo`]): the callers ask several times a second.

use std::path::Path;

/// One entry of `/sys/class/power_supply`, as far as the decision needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Supply {
    /// The `type` file: `Mains`, `Battery`, `USB`, ...
    pub kind: String,
    /// The `online` file of a supply that feeds the machine.
    pub online: Option<bool>,
    /// The `status` file of a battery: `Charging`, `Discharging`, `Full`, `Not charging`.
    pub status: Option<String>,
    /// The `scope` file says `Device`: the battery of a peripheral (mouse, headset), not the
    /// machine's.
    pub device_scope: bool,
}

/// `Some(true)` on battery, `Some(false)` plugged in, `None` when the machine cannot tell (no
/// source of power information, a desktop without entries, another platform).
pub fn on_battery() -> Option<bool> {
    imp::on_battery()
}

/// The decision over the entries of the power supply folder. Plugged in as soon as one
/// external supply is online; on battery when a battery discharges (or when external supplies
/// exist, none is online, and a battery exists); a battery that charges or is full means
/// plugged in. No supply that counts: unknown.
pub fn on_battery_from(supplies: &[Supply]) -> Option<bool> {
    let ours = || supplies.iter().filter(|s| !s.device_scope);
    let is_battery = |s: &Supply| s.kind.eq_ignore_ascii_case("battery");
    let external = || ours().filter(|s| !is_battery(s));
    let batteries = || ours().filter(|s| is_battery(s));
    let status_is = |s: &Supply, wanted: &[&str]| {
        s.status
            .as_deref()
            .is_some_and(|status| wanted.iter().any(|w| status.eq_ignore_ascii_case(w)))
    };

    if external().any(|s| s.online == Some(true)) {
        return Some(false);
    }
    if batteries().any(|s| status_is(s, &["Discharging"])) {
        return Some(true);
    }
    if batteries().any(|s| status_is(s, &["Charging", "Full", "Not charging"])) {
        return Some(false);
    }
    // Every external supply is offline and a battery exists, whatever it says about itself.
    if external().any(|s| s.online == Some(false)) && batteries().next().is_some() {
        return Some(true);
    }
    None
}

/// Reads the entries of a power supply folder (`/sys/class/power_supply` on Linux). An entry
/// that cannot be read is skipped, a missing folder gives no entry.
pub fn read_supplies(dir: &Path) -> Vec<Supply> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let folder = entry.path();
            let read = |name: &str| {
                std::fs::read_to_string(folder.join(name))
                    .ok()
                    .map(|text| text.trim().to_string())
            };
            Some(Supply {
                kind: read("type")?,
                online: read("online").and_then(|v| match v.as_str() {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                }),
                status: read("status"),
                device_scope: read("scope").is_some_and(|s| s.eq_ignore_ascii_case("device")),
            })
        })
        .collect()
}

/// How long the reading of the supplies is reused (seconds): the callers ask several times a
/// second, and the folder is a handful of small files.
pub const SUPPLY_TTL_SECS: f64 = 2.0;

/// The last answer, reused for `ttl` seconds. The clock is an argument, so that it is tested
/// without waiting.
#[derive(Debug)]
pub struct Memo {
    ttl: f64,
    last: Option<(f64, Option<bool>)>,
}

impl Memo {
    pub const fn new(ttl: f64) -> Self {
        Self { ttl, last: None }
    }

    /// The answer read at `now` (seconds, any steady clock), or the one read less than `ttl`
    /// before: `read` is called only when there is none. A clock that went back reads again.
    pub fn get(&mut self, now: f64, read: impl FnOnce() -> Option<bool>) -> Option<bool> {
        if let Some((at, answer)) = self.last
            && (0.0..self.ttl).contains(&(now - at))
        {
            return answer;
        }
        let answer = read();
        self.last = Some((now, answer));
        answer
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    /// `ACLineStatus`: 0 offline, 1 online, 255 unknown.
    pub fn on_battery() -> Option<bool> {
        let mut status = SYSTEM_POWER_STATUS {
            ACLineStatus: 255,
            BatteryFlag: 0,
            BatteryLifePercent: 0,
            SystemStatusFlag: 0,
            BatteryLifeTime: 0,
            BatteryFullLifeTime: 0,
        };
        // SAFETY: `status` is a valid SYSTEM_POWER_STATUS that the call fills in; it keeps no
        // pointer to it.
        let ok = unsafe { GetSystemPowerStatus(&mut status) };
        if ok == 0 {
            return None;
        }
        match status.ACLineStatus {
            0 => Some(true),
            1 => Some(false),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    /// Several callers ask several times a second: the folder is read once in a while.
    pub fn on_battery() -> Option<bool> {
        static MEMO: Mutex<super::Memo> = Mutex::new(super::Memo::new(super::SUPPLY_TTL_SECS));
        static START: OnceLock<Instant> = OnceLock::new();
        let now = START.get_or_init(Instant::now).elapsed().as_secs_f64();
        let mut memo = MEMO.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        memo.get(now, || {
            super::on_battery_from(&super::read_supplies(Path::new("/sys/class/power_supply")))
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub fn on_battery() -> Option<bool> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mains(online: bool) -> Supply {
        Supply {
            kind: "Mains".into(),
            online: Some(online),
            ..Supply::default()
        }
    }

    fn battery(status: &str) -> Supply {
        Supply {
            kind: "Battery".into(),
            status: Some(status.into()),
            ..Supply::default()
        }
    }

    #[test]
    fn plugged_in_when_a_mains_supply_is_online() {
        assert_eq!(
            on_battery_from(&[mains(true), battery("Charging")]),
            Some(false)
        );
        // A full battery on a plugged laptop reports "Not charging" or "Full".
        assert_eq!(
            on_battery_from(&[mains(true), battery("Not charging")]),
            Some(false)
        );
    }

    #[test]
    fn on_battery_when_the_battery_discharges() {
        assert_eq!(
            on_battery_from(&[mains(false), battery("Discharging")]),
            Some(true)
        );
        assert_eq!(on_battery_from(&[battery("Discharging")]), Some(true));
    }

    #[test]
    fn a_battery_alone_that_charges_or_is_full_means_plugged_in() {
        assert_eq!(on_battery_from(&[battery("Charging")]), Some(false));
        assert_eq!(on_battery_from(&[battery("Full")]), Some(false));
    }

    #[test]
    fn offline_mains_with_a_battery_of_unknown_status_is_on_battery() {
        let unknown = Supply {
            kind: "Battery".into(),
            status: Some("Unknown".into()),
            ..Supply::default()
        };
        assert_eq!(on_battery_from(&[mains(false), unknown]), Some(true));
    }

    #[test]
    fn usb_power_delivery_counts_as_an_external_supply() {
        let usb = Supply {
            kind: "USB".into(),
            online: Some(true),
            ..Supply::default()
        };
        assert_eq!(on_battery_from(&[usb, battery("Charging")]), Some(false));
    }

    #[test]
    fn the_battery_of_a_peripheral_does_not_count() {
        let mouse = Supply {
            kind: "Battery".into(),
            status: Some("Discharging".into()),
            device_scope: true,
            ..Supply::default()
        };
        assert_eq!(on_battery_from(std::slice::from_ref(&mouse)), None);
        assert_eq!(on_battery_from(&[mouse, mains(true)]), Some(false));
    }

    #[test]
    fn no_supply_is_unknown_not_plugged_in() {
        assert_eq!(on_battery_from(&[]), None);
        // Offline mains and no battery: nothing says the machine runs on a battery.
        assert_eq!(on_battery_from(&[mains(false)]), None);
    }

    fn write_supply(dir: &Path, name: &str, files: &[(&str, &str)]) {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join(file), text).unwrap();
        }
    }

    #[test]
    fn supplies_are_read_from_the_folder_as_the_kernel_writes_them() {
        let dir = tempfile::tempdir().unwrap();
        write_supply(dir.path(), "AC", &[("type", "Mains\n"), ("online", "1\n")]);
        write_supply(
            dir.path(),
            "BAT0",
            &[
                ("type", "Battery\n"),
                ("status", "Discharging\n"),
                ("scope", "System\n"),
            ],
        );
        write_supply(
            dir.path(),
            "hid-mouse",
            &[
                ("type", "Battery\n"),
                ("status", "Discharging\n"),
                ("scope", "Device\n"),
            ],
        );
        let mut supplies = read_supplies(dir.path());
        supplies.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then(a.device_scope.cmp(&b.device_scope))
        });
        assert_eq!(supplies.len(), 3);
        assert_eq!(supplies[0].kind, "Battery");
        assert!(!supplies[0].device_scope);
        assert_eq!(supplies[0].status.as_deref(), Some("Discharging"));
        assert!(supplies[1].device_scope);
        assert_eq!(supplies[2].kind, "Mains");
        assert_eq!(supplies[2].online, Some(true));
        // The plugged-in mains wins over the battery that reads "Discharging" on a stale status.
        assert_eq!(on_battery_from(&supplies), Some(false));
    }

    #[test]
    fn a_missing_folder_and_unreadable_entries_give_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_supplies(&dir.path().join("absent")).is_empty());
        // An entry without a `type` file is not a supply.
        write_supply(dir.path(), "odd", &[("online", "1")]);
        assert!(read_supplies(dir.path()).is_empty());
    }

    #[test]
    fn a_reading_is_reused_until_its_time_is_up() {
        let mut memo = Memo::new(2.0);
        let reads = std::cell::Cell::new(0);
        let read = |answer| {
            reads.set(reads.get() + 1);
            answer
        };
        assert_eq!(memo.get(10.0, || read(Some(true))), Some(true));
        // Within the delay the machine is not asked again, even if it changed.
        assert_eq!(memo.get(11.9, || read(Some(false))), Some(true));
        assert_eq!(reads.get(), 1);
        // Past it, it is.
        assert_eq!(memo.get(12.0, || read(Some(false))), Some(false));
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn an_unknown_reading_is_reused_too_and_a_clock_that_goes_back_asks_again() {
        let mut memo = Memo::new(2.0);
        let reads = std::cell::Cell::new(0);
        let read = |answer| {
            reads.set(reads.get() + 1);
            answer
        };
        assert_eq!(memo.get(5.0, || read(None)), None);
        assert_eq!(memo.get(6.0, || read(Some(true))), None);
        assert_eq!(reads.get(), 1);
        // A clock that went back cannot say how old the reading is.
        assert_eq!(memo.get(1.0, || read(Some(true))), Some(true));
        assert_eq!(reads.get(), 2);
    }
}
