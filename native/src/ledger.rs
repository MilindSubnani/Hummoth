// how much internet each of the last days took, on wi-fi and on mobile data

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SAVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Ledger {
    // bytes on wi-fi and on mobile data by day, like 2026-12-30
    days: BTreeMap<String, [u64; 2]>,
    saved: Option<Instant>,
    changed: bool,
}

fn path() -> PathBuf {
    mochy_core::profiles::base_dir().join("internet.json")
}

fn day(back: i64) -> chrono::NaiveDate {
    chrono::Local::now().date_naive() - chrono::Duration::days(back)
}

impl Ledger {
    pub fn load() -> Self {
        let kept: Value = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let days = kept.as_object().into_iter().flatten().filter_map(|(day, v)| Some((day.clone(), [v[0].as_u64()?, v[1].as_u64()?]))).collect();
        Self { days, ..Self::default() }
    }

    pub fn tick(&mut self, mobile: bool) {
        self.note(mochy_core::usage::take(), mobile);
        if self.changed && self.saved.is_none_or(|at| at.elapsed() >= SAVE_EVERY) {
            self.saved = Some(Instant::now());
            self.changed = false;
            let all: serde_json::Map<String, Value> = self.days.iter().map(|(day, v)| (day.clone(), json!(v))).collect();
            let _ = std::fs::write(path(), Value::Object(all).to_string());
        }
    }

    fn note(&mut self, bytes: u64, mobile: bool) {
        if bytes == 0 {
            return;
        }
        self.days.entry(day(0).to_string()).or_default()[mobile as usize] += bytes;
        while self.days.len() > 31 {
            self.days.pop_first();
        }
        self.changed = true;
    }

    // the last seven days, today last, each with its short name and what it took on wi-fi and on mobile data
    pub fn week(&self) -> [(String, [u64; 2]); 7] {
        std::array::from_fn(|i| {
            let day = day(6 - i as i64);
            (day.format("%a").to_string(), self.days.get(&day.to_string()).copied().unwrap_or_default())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_day_keeps_its_own_count() {
        let mut l = Ledger::default();
        l.note(5, false);
        l.note(7, true);
        l.note(1, true);
        l.days.insert(day(3).to_string(), [2, 0]);
        l.days.insert(day(9).to_string(), [9, 9]);
        let week = l.week();
        assert_eq!((week[6].1, week[3].1, week[5].1), ([5, 8], [2, 0], [0, 0]));
        assert_eq!(week.iter().map(|d| d.1[0] + d.1[1]).sum::<u64>(), 15);
        for i in 0..40 {
            l.days.insert(format!("2020-01-{i:02}"), [1, 1]);
        }
        l.note(1, false);
        assert_eq!((l.days.len(), l.week()[6].1), (31, [6, 8]));
    }
}
