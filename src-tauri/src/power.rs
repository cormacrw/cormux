//! Keeping the Mac awake while the remote runner is on, so a phone can still reach it. Idle
//! sleep only: a closed lid on battery still sleeps. On battery the Mac is kept awake only above
//! the floor the user set, so the runner can't drain it flat.

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::process::{Child, Command};

/// Once released below the floor, the battery has to climb this far past it before the Mac is
/// kept awake again, so a level hovering at the floor doesn't flap.
const HYSTERESIS: u8 = 5;

const POLL: Duration = Duration::from_secs(30);

pub const MIN_FLOOR: u8 = 5;
pub const MAX_FLOOR: u8 = 95;

/// What the Mac is running on. `percent` is `None` on a Mac with no battery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerSource {
    pub on_ac: bool,
    pub percent: Option<u8>,
}

impl PowerSource {
    /// A Mac whose power can't be read is treated as a desktop: plugged in, no battery.
    const MAINS: Self = Self {
        on_ac: true,
        percent: None,
    };
}

/// What the user sees of it, in the snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PowerStatus {
    pub keeping_awake: bool,
    pub on_ac: bool,
    /// `None` on a Mac with no battery, and until the first reading.
    pub battery_percent: Option<u8>,
}

/// Reads `pmset -g batt`:
///
/// ```text
/// Now drawing from 'Battery Power'
///  -InternalBattery-0 (id=1234)    48%; discharging; 3:45 remaining present: true
/// ```
fn parse_pmset(output: &str) -> PowerSource {
    let on_ac = !output.contains("'Battery Power'");
    let percent = output
        .lines()
        .filter(|line| line.contains("InternalBattery"))
        .find_map(|line| {
            let before = line.split('%').next()?;
            let digits: String = before
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.chars().rev().collect::<String>().parse::<u8>().ok()
        });
    PowerSource { on_ac, percent }
}

async fn read_source() -> PowerSource {
    let output = Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .stdin(Stdio::null())
        .output()
        .await;
    match output {
        Ok(output) if output.status.success() => {
            parse_pmset(&String::from_utf8_lossy(&output.stdout))
        }
        Ok(output) => {
            log::warn!("pmset exited with {}", output.status);
            PowerSource::MAINS
        }
        Err(error) => {
            log::warn!("reading the power source: {error}");
            PowerSource::MAINS
        }
    }
}

/// Whether to keep the Mac awake, given whether it is being kept awake now.
fn should_hold(holding: bool, source: PowerSource, floor: u8) -> bool {
    let Some(percent) = source.percent.filter(|_| !source.on_ac) else {
        return true;
    };
    if holding {
        percent >= floor
    } else {
        percent >= floor.saturating_add(HYSTERESIS)
    }
}

/// The assertion itself: macOS's own `caffeinate`, told to leave with this process so a crash
/// can't keep the Mac awake for good.
fn caffeinate() -> std::io::Result<Child> {
    Command::new("/usr/bin/caffeinate")
        .args(["-i", "-w", &std::process::id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
}

#[derive(Clone, Default)]
pub struct Power(Arc<Mutex<PowerStatus>>);

impl Power {
    pub fn status(&self) -> PowerStatus {
        *crate::sync::lock(&self.0)
    }

    /// Stores `status`, and says whether it moved.
    fn set(&self, status: PowerStatus) -> bool {
        let mut current = crate::sync::lock(&self.0);
        let moved = *current != status;
        *current = status;
        moved
    }
}

/// What the keeper is asked for, read fresh on each pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    /// The runner is on, so a phone may show the power source. While it's off nothing reads
    /// it, and the keeper sleeps until a setting changes rather than spawning `pmset`.
    pub watch: bool,
    pub keep_awake: bool,
    pub floor: u8,
}

/// Follows the power source for the life of the app, holding the Mac awake while `wanted` asks
/// for it and the battery allows. `wake` ends a wait early (a setting changed); `changed` runs
/// when what the user sees of it moved.
pub fn start(
    power: Power,
    wake: Arc<tokio::sync::Notify>,
    wanted: impl Fn() -> Wanted + Send + 'static,
    changed: impl Fn() + Send + 'static,
) {
    tauri::async_runtime::spawn(keep(power, wake, wanted, changed, read_source));
}

async fn keep<Read, Reading>(
    power: Power,
    wake: Arc<tokio::sync::Notify>,
    wanted: impl Fn() -> Wanted,
    changed: impl Fn(),
    read_source: Read,
) where
    Read: Fn() -> Reading,
    Reading: Future<Output = PowerSource>,
{
    let mut held: Option<Child> = None;
    loop {
        let wanted = wanted();
        if !wanted.watch {
            // Nothing to keep awake for, and nobody to show the battery to.
            held = None;
            if power.set(PowerStatus {
                keeping_awake: false,
                ..power.status()
            }) {
                changed();
            }
            wake.notified().await;
            continue;
        }
        let source = read_source().await;
        // A caffeinate that died on its own isn't holding anything.
        if let Some(child) = &mut held
            && !matches!(child.try_wait(), Ok(None))
        {
            held = None;
        }
        let hold = wanted.keep_awake && should_hold(held.is_some(), source, wanted.floor);
        if hold && held.is_none() {
            match caffeinate() {
                Ok(child) => held = Some(child),
                Err(error) => log::warn!("keeping the Mac awake: {error}"),
            }
        } else if !hold {
            held = None;
        }
        let moved = power.set(PowerStatus {
            keeping_awake: held.is_some(),
            on_ac: source.on_ac,
            battery_percent: source.percent,
        });
        if moved {
            changed();
        }
        tokio::select! {
            () = tokio::time::sleep(POLL) => {}
            () = wake.notified() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: u8) -> PowerSource {
        PowerSource {
            on_ac: false,
            percent: Some(percent),
        }
    }

    /// Bug: with the runner off, `pmset` was still spawned every 30 seconds for a reading
    /// nothing showed. Now the keeper sleeps until a setting changes.
    #[tokio::test(start_paused = true)]
    async fn with_the_runner_off_the_power_source_is_not_read() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let reads = Arc::new(AtomicUsize::new(0));
        let on = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(tokio::sync::Notify::new());
        let power = Power::default();
        tokio::spawn(keep(
            power.clone(),
            wake.clone(),
            {
                let on = on.clone();
                move || Wanted {
                    watch: on.load(Ordering::SeqCst),
                    keep_awake: false,
                    floor: 20,
                }
            },
            || {},
            {
                let reads = reads.clone();
                move || {
                    reads.fetch_add(1, Ordering::SeqCst);
                    std::future::ready(battery(48))
                }
            },
        ));

        tokio::time::sleep(POLL * 10).await;
        assert_eq!(reads.load(Ordering::SeqCst), 0, "off: never read");

        on.store(true, Ordering::SeqCst);
        wake.notify_one();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(reads.load(Ordering::SeqCst), 1, "turned on: read at once");
        assert_eq!(power.status().battery_percent, Some(48));
        tokio::time::sleep(POLL * 2 + Duration::from_millis(1)).await;
        assert_eq!(reads.load(Ordering::SeqCst), 3, "on: read every POLL");

        on.store(false, Ordering::SeqCst);
        wake.notify_one();
        tokio::time::sleep(POLL * 10).await;
        assert_eq!(reads.load(Ordering::SeqCst), 3, "off again: not read");
    }

    #[test]
    fn reads_a_laptop_on_battery() {
        let source = parse_pmset(
            "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=21889123)\t48%; discharging; 3:45 remaining present: true\n",
        );
        assert_eq!(source, battery(48));
    }

    #[test]
    fn reads_a_laptop_on_the_charger() {
        let source = parse_pmset(
            "Now drawing from 'AC Power'\n -InternalBattery-0 (id=21889123)\t100%; charged; 0:00 remaining present: true\n",
        );
        assert_eq!(
            source,
            PowerSource {
                on_ac: true,
                percent: Some(100)
            }
        );
    }

    #[test]
    fn a_mac_with_no_battery_is_on_mains() {
        assert_eq!(
            parse_pmset("Now drawing from 'AC Power'\n"),
            PowerSource::MAINS
        );
    }

    #[test]
    fn plugged_in_stays_awake_whatever_the_battery_says() {
        let charging = PowerSource {
            on_ac: true,
            percent: Some(3),
        };
        assert!(should_hold(false, charging, 30));
        assert!(should_hold(false, PowerSource::MAINS, 30));
    }

    #[test]
    fn on_battery_it_lets_go_below_the_floor() {
        assert!(should_hold(true, battery(30), 30));
        assert!(!should_hold(true, battery(29), 30));
    }

    /// A level sitting at the floor would otherwise take and drop the assertion every reading.
    #[test]
    fn once_let_go_it_waits_for_the_battery_to_climb_past_the_floor() {
        assert!(!should_hold(false, battery(30), 30));
        assert!(!should_hold(false, battery(34), 30));
        assert!(should_hold(false, battery(35), 30));
    }
}
