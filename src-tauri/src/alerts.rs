//! Alert rules. Conservative by design: conditions must persist, and each kind stays quiet
//! for hours after firing, because an alert people learn to ignore is worse than none.

use std::collections::{HashMap, VecDeque};

use serde::Serialize;

use crate::advisor::gb;
use crate::settings::Settings;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const QUIET: i64 = 6 * HOUR;
const GROWTH_BYTES: u64 = 5_000_000_000;
const PRESSURE_FOR: i64 = 5 * MINUTE;
const RUNAWAY_FOR: i64 = 10 * MINUTE;
const RUNAWAY_CPU: f32 = 90.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub id: i64,
    pub ts: i64,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub route: String,
}

pub struct Reading {
    pub ts: i64,
    pub total: u64,
    pub available: u64,
    pub pressure: String,
    /// The busiest processes: pid, start time, name and CPU percent of one core.
    pub busy: Vec<(u32, u64, String, f32)>,
}

#[derive(Default)]
pub struct Engine {
    fired: HashMap<&'static str, i64>,
    space: VecDeque<(i64, u64)>,
    pressure_since: Option<i64>,
    busy_since: HashMap<(u32, u64), i64>,
    low_armed: bool,
    started: bool,
}

impl Engine {
    fn quiet(&self, kind: &str, now: i64) -> bool {
        self.fired.get(kind).is_some_and(|t| now - t < QUIET)
    }

    pub fn evaluate(&mut self, r: &Reading, settings: &Settings) -> Vec<Alert> {
        if !self.started {
            self.started = true;
            self.low_armed = true;
        }
        let mut found: Vec<(&'static str, String, String, &str)> = Vec::new();

        let free = if r.total > 0 { r.available as f64 / r.total as f64 * 100.0 } else { 100.0 };
        let limit = f64::from(settings.alert_free_percent);
        // Re-arms only after a real recovery, so hovering at the limit fires once.
        if free > limit + 3.0 {
            self.low_armed = true;
        }
        if settings.alert_low_space && free < limit && self.low_armed && !self.quiet("low-space", r.ts) {
            self.low_armed = false;
            found.push(("low-space", "Disk space is low".into(),
                format!("{} free ({free:.0}%). See what is safe to remove.", gb(r.available)), "cleaner"));
        }

        self.space.push_back((r.ts, r.available));
        while self.space.front().is_some_and(|(t, _)| r.ts - t > HOUR) {
            self.space.pop_front();
        }
        let peak = self.space.iter().map(|(_, a)| *a).max().unwrap_or(r.available);
        let dropped = peak.saturating_sub(r.available);
        if settings.alert_growth && dropped >= GROWTH_BYTES && !self.quiet("growth", r.ts) {
            found.push(("growth", "Something is filling your disk".into(),
                format!("{} used in the last hour. Scan to see where it went.", gb(dropped)), "changes"));
            self.space.clear();
        }

        self.pressure_since = if r.pressure == "critical" { self.pressure_since.or(Some(r.ts)) } else { None };
        if settings.alert_pressure && self.pressure_since.is_some_and(|t| r.ts - t >= PRESSURE_FOR) && !self.quiet("pressure", r.ts) {
            found.push(("pressure", "Memory is under heavy pressure".into(),
                "It has been critical for five minutes. Closing a large app will help.".into(), "performance"));
        }

        let busy: HashMap<(u32, u64), &(u32, u64, String, f32)> =
            r.busy.iter().filter(|p| p.3 >= RUNAWAY_CPU).map(|p| ((p.0, p.1), p)).collect();
        self.busy_since.retain(|key, _| busy.contains_key(key));
        for key in busy.keys() {
            self.busy_since.entry(*key).or_insert(r.ts);
        }
        let runaway = self.busy_since.iter().find(|(_, since)| r.ts - **since >= RUNAWAY_FOR);
        if let (true, Some((key, _)), false) = (settings.alert_runaway, runaway, self.quiet("runaway", r.ts)) {
            let process = busy[key];
            found.push(("runaway", format!("{} is working hard", process.2),
                format!("It has used about {:.0}% of a core for ten minutes.", process.3), "performance"));
        }

        found
            .into_iter()
            .map(|(kind, title, detail, route)| {
                self.fired.insert(kind, r.ts);
                Alert { id: 0, ts: r.ts, kind: kind.into(), title, detail, route: route.into() }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn at(minute: i64, free_gb: u64) -> Reading {
        Reading { ts: 1_000_000_000 + minute * MINUTE, total: 500 * GB, available: free_gb * GB, pressure: "normal".into(), busy: Vec::new() }
    }

    fn kinds(alerts: &[Alert]) -> Vec<&str> {
        alerts.iter().map(|a| a.kind.as_str()).collect()
    }

    #[test]
    fn low_space_fires_once_and_rearms_only_after_recovery() {
        let (mut e, s) = (Engine::default(), Settings::default());
        assert_eq!(kinds(&e.evaluate(&at(0, 40), &s)), ["low-space"]);
        assert!(e.evaluate(&at(1, 39), &s).is_empty());
        assert!(e.evaluate(&at(60 * 24, 40), &s).is_empty());
        e.evaluate(&at(60 * 24 + 1, 200), &s);
        let later = e.evaluate(&at(60 * 48, 40), &s);
        assert!(kinds(&later).contains(&"low-space"));
    }

    #[test]
    fn sudden_growth_fires_but_slow_growth_does_not() {
        let s = Settings::default();
        let mut fast = Engine::default();
        fast.evaluate(&at(0, 300), &s);
        assert_eq!(kinds(&fast.evaluate(&at(20, 294), &s)), ["growth"]);
        let mut slow = Engine::default();
        for hour in 0..20 {
            assert!(slow.evaluate(&at(hour * 61, 300 - hour as u64 * 4), &s).is_empty());
        }
    }

    #[test]
    fn freeing_space_is_never_growth() {
        let (mut e, s) = (Engine::default(), Settings::default());
        e.evaluate(&at(0, 100), &s);
        assert!(e.evaluate(&at(5, 200), &s).is_empty());
    }

    #[test]
    fn pressure_must_persist() {
        let (mut e, s) = (Engine::default(), Settings::default());
        let tight = |m| Reading { pressure: "critical".into(), ..at(m, 300) };
        assert!(e.evaluate(&tight(0), &s).is_empty());
        e.evaluate(&at(3, 300), &s);
        assert!(e.evaluate(&tight(6), &s).is_empty());
        assert_eq!(kinds(&e.evaluate(&tight(11), &s)), ["pressure"]);
    }

    #[test]
    fn a_reused_pid_does_not_inherit_another_processs_time() {
        let (mut e, s) = (Engine::default(), Settings::default());
        let busy = |m, start| Reading { busy: vec![(9, start, "tool".into(), 120.0)], ..at(m, 300) };
        e.evaluate(&busy(0, 1), &s);
        assert!(e.evaluate(&busy(11, 2), &s).is_empty());
        assert_eq!(kinds(&e.evaluate(&busy(22, 2), &s)), ["runaway"]);
    }

    #[test]
    fn disabled_alerts_stay_silent() {
        let mut e = Engine::default();
        let s = Settings { alert_low_space: false, ..Settings::default() };
        assert!(e.evaluate(&at(0, 5), &s).is_empty());
    }
}
