//! Time sources.
//!
//! Everything that reasons about cooldowns, session length or "the same day"
//! takes a [`Clock`] instead of calling the OS directly. Without that seam the
//! behaviour of the companion would only be testable by waiting in real time,
//! which turns a 45-minute focus rule into an untestable claim.

use std::cell::RefCell;

/// Wall-clock and monotonic time, injected so tests can control both.
pub trait Clock {
    /// Milliseconds from an arbitrary origin. Must be monotonic and must keep
    /// counting across sleep, because session length is measured with it.
    fn monotonic_ms(&self) -> u64;

    /// Local calendar day as `YYYY-MM-DD`. Daily budgets reset on this value,
    /// so it has to follow the user's local midnight, not UTC.
    fn local_day(&self) -> String;
}

/// Real time from the operating system.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

#[cfg(windows)]
impl Clock for SystemClock {
    fn monotonic_ms(&self) -> u64 {
        // GetTickCount64 rather than Instant: it includes time spent suspended,
        // which is what a "how long has this session been running" accumulator
        // needs. It is already 64-bit, so there is no 49.7-day wrap to handle.
        unsafe { crate::context::win32::GetTickCount64() }
    }

    fn local_day(&self) -> String {
        let mut local = crate::context::win32::SystemTime::default();
        // GetLocalTime resolves the current timezone and DST for us; deriving the
        // local date from a UTC epoch would drift around midnight.
        unsafe { crate::context::win32::GetLocalTime(&mut local) };
        format!(
            "{:04}-{:02}-{:02}",
            local.year, local.month, local.day
        )
    }
}

#[cfg(not(windows))]
impl Clock for SystemClock {
    fn monotonic_ms(&self) -> u64 {
        use std::time::Instant;
        use std::sync::OnceLock;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    fn local_day(&self) -> String {
        // Portable fallback is UTC; the shipping target is Windows, where the
        // implementation above is used instead.
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        civil_from_days((secs / 86_400) as i64)
    }
}

/// Convert days since 1970-01-01 to `YYYY-MM-DD` (Howard Hinnant's algorithm).
#[cfg_attr(windows, allow(dead_code))]
fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Clone, Debug)]
struct MockClockState {
    ms: u64,
    day: String,
}

/// A clock the test drives by hand.
#[derive(Clone, Debug)]
pub struct MockClock {
    state: RefCell<MockClockState>,
}

impl MockClock {
    pub fn new(start_ms: u64, day: impl Into<String>) -> Self {
        Self {
            state: RefCell::new(MockClockState {
                ms: start_ms,
                day: day.into(),
            }),
        }
    }

    /// Start of a representative study day.
    pub fn at_midnight(day: impl Into<String>) -> Self {
        Self::new(0, day)
    }

    pub fn advance(&self, ms: u64) {
        self.state.borrow_mut().ms += ms;
    }

    pub fn advance_minutes(&self, minutes: u64) {
        self.advance(minutes * 60_000);
    }

    pub fn set_day(&self, day: impl Into<String>) {
        self.state.borrow_mut().day = day.into();
    }
}

impl Clock for MockClock {
    fn monotonic_ms(&self) -> u64 {
        self.state.borrow().ms
    }

    fn local_day(&self) -> String {
        self.state.borrow().day.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_clock_advances_only_when_told_to() {
        let clock = MockClock::at_midnight("2026-12-05");
        assert_eq!(clock.monotonic_ms(), 0);
        clock.advance_minutes(45);
        assert_eq!(clock.monotonic_ms(), 2_700_000);
        assert_eq!(clock.local_day(), "2026-12-05");
        clock.set_day("2026-12-06");
        assert_eq!(clock.local_day(), "2026-12-06");
    }

    #[test]
    fn civil_conversion_handles_leap_years_and_epoch() {
        assert_eq!(civil_from_days(0), "1970-01-01");
        assert_eq!(civil_from_days(19_723), "2024-01-01"); // leap year start
        assert_eq!(civil_from_days(19_782), "2024-02-29");
        // 2027-01-01 is 20819; day 71 of that year is 2027-03-13.
        assert_eq!(civil_from_days(20_819), "2027-01-01");
        assert_eq!(civil_from_days(20_890), "2027-03-13");
    }

    #[cfg(windows)]
    #[test]
    fn system_clock_reports_a_plausible_day_and_advances() {
        let clock = SystemClock;
        let day = clock.local_day();
        assert_eq!(day.len(), 10, "{day}");
        let parsed: Vec<u32> = day.split('-').filter_map(|p| p.parse().ok()).collect();
        assert_eq!(parsed.len(), 3, "{day}");
        assert!(parsed[0] >= 2020 && parsed[0] <= 2100, "{day}");
        assert!(parsed[1] >= 1 && parsed[1] <= 12, "{day}");
        assert!(parsed[2] >= 1 && parsed[2] <= 31, "{day}");

        let first = clock.monotonic_ms();
        std::thread::sleep(std::time::Duration::from_millis(12));
        assert!(clock.monotonic_ms() >= first);
    }
}
