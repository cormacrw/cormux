//! The app's own session for the usage log: when it started, how long its window had focus, and
//! when it quit. One per process, so it lives in a static rather than in `AppState`.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::UsageEvent;
use crate::store::Store;

struct Clock {
    started: Instant,
    /// Since when the window has had focus, while it has.
    focused_since: Option<Instant>,
    focused: Duration,
    quit: bool,
}

impl Clock {
    fn focus(&mut self, focused: bool, now: Instant) {
        match (focused, self.focused_since) {
            (true, None) => self.focused_since = Some(now),
            (false, Some(since)) => {
                self.focused += now.saturating_duration_since(since);
                self.focused_since = None;
            }
            _ => {}
        }
    }

    /// The quit's event, the first time it's asked for.
    fn quit(&mut self, now: Instant) -> Option<UsageEvent> {
        if std::mem::replace(&mut self.quit, true) {
            return None;
        }
        self.focus(false, now);
        Some(UsageEvent::AppQuit {
            uptime_ms: millis(now.saturating_duration_since(self.started)),
            focused_ms: millis(self.focused),
        })
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

static CLOCK: OnceLock<Mutex<Clock>> = OnceLock::new();

fn clock() -> &'static Mutex<Clock> {
    CLOCK.get_or_init(|| {
        Mutex::new(Clock {
            started: Instant::now(),
            // The window starts focused, as `WindowActivity` assumes.
            focused_since: Some(Instant::now()),
            focused: Duration::ZERO,
            quit: false,
        })
    })
}

pub fn started(store: &Store) {
    let _ = clock();
    super::record(
        store,
        UsageEvent::AppStarted {
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        },
    );
}

pub fn focus_changed(focused: bool) {
    if let Ok(mut clock) = clock().lock() {
        clock.focus(focused, Instant::now());
    }
}

/// How long the window has had focus this session, which the log only gets once the app quits.
pub fn focused_so_far() -> u64 {
    clock().lock().map_or(0, |clock| {
        let current = clock
            .focused_since
            .map_or(Duration::ZERO, |since| since.elapsed());
        millis(clock.focused + current)
    })
}

/// Records the quit once, however many times the app is asked to exit.
pub fn quit(store: &Store) {
    let event = clock()
        .lock()
        .ok()
        .and_then(|mut clock| clock.quit(Instant::now()));
    if let Some(event) = event {
        super::record(store, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_time_adds_up_the_spells_the_window_had_focus_and_quit_counts_once() {
        let start = Instant::now();
        let mut clock = Clock {
            started: start,
            focused_since: Some(start),
            focused: Duration::ZERO,
            quit: false,
        };
        let at = |secs| start + Duration::from_secs(secs);
        clock.focus(false, at(10));
        clock.focus(false, at(12));
        clock.focus(true, at(20));
        clock.focus(true, at(25));
        assert_eq!(
            clock.quit(at(30)),
            Some(UsageEvent::AppQuit {
                uptime_ms: 30_000,
                focused_ms: 20_000,
            })
        );
        assert_eq!(clock.quit(at(40)), None);
    }
}
