//! Wrong notes passwords, counted in `data\notes-tries.json`, so a restart
//! doesn't give a guesser a fresh start.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::log;

/// Wrong tries that cost nothing; the one after the last of them waits.
pub const FREE: u32 = 5;
pub const FIRST_WAIT_MS: i64 = 30_000;
pub const LONGEST_WAIT_MS: i64 = 3_600_000;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Tries {
    pub wrong: u32,
    /// When the next try is allowed (ms since 1970).
    pub until_ms: i64,
}

impl Tries {
    /// How long until another try is allowed. Never more than the longest
    /// wait, so a clock set back can't lock the notes for good.
    pub fn left_ms(&self, now_ms: i64) -> i64 {
        (self.until_ms - now_ms).clamp(0, LONGEST_WAIT_MS)
    }

    pub fn failed(&mut self, now_ms: i64) {
        self.wrong = self.wrong.saturating_add(1);
        if self.wrong >= FREE {
            // After 7 doublings it is over an hour anyway; the cap keeps the shift small.
            let doublings = (self.wrong - FREE).min(20);
            let wait = (FIRST_WAIT_MS << doublings).min(LONGEST_WAIT_MS);
            self.until_ms = now_ms.saturating_add(wait);
        }
    }

    pub fn passed(&mut self) {
        *self = Tries::default();
    }
}

pub fn load(file: &Path) -> Tries {
    crate::kept::load(file)
}

pub fn save(file: &Path, t: &Tries) {
    if let Err(e) = crate::kept::save(file, t) {
        log::debug(&format!("keeping the tries failed: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_wrong_tries_cost_nothing_the_sixth_waits_half_a_minute() {
        let mut t = Tries::default();
        for _ in 0..4 { t.failed(0); assert_eq!(t.left_ms(0), 0); }
        t.failed(0);
        assert_eq!(t.left_ms(0), 30_000);
    }

    #[test]
    fn each_further_wrong_try_doubles_the_wait_up_to_an_hour() {
        let mut t = Tries::default();
        let waits: Vec<i64> = (0..14).map(|_| { t.failed(0); t.left_ms(0) }).collect();
        assert_eq!(&waits[4..9], &[30_000, 60_000, 120_000, 240_000, 480_000]);
        assert_eq!(*waits.last().unwrap(), 3_600_000);
    }

    #[test]
    fn the_wait_runs_out() {
        let mut t = Tries::default();
        (0..5).for_each(|_| t.failed(1_000));
        assert_eq!(t.left_ms(21_000), 10_000);
        assert_eq!(t.left_ms(31_000), 0);
    }

    #[test]
    fn a_right_answer_clears_everything() {
        let mut t = Tries::default();
        (0..7).for_each(|_| t.failed(0));
        t.passed();
        assert_eq!(t, Tries::default());
    }

    #[test]
    fn a_clock_set_back_never_waits_more_than_an_hour() {
        let mut t = Tries::default();
        (0..5).for_each(|_| t.failed(10_000_000));
        assert_eq!(t.left_ms(0), LONGEST_WAIT_MS);
    }

    #[test]
    fn the_count_survives_a_restart() {
        let file = crate::kept::test_file("notes-tries");
        let mut t = Tries::default();
        (0..6).for_each(|_| t.failed(5));
        save(&file, &t);
        assert_eq!(load(&file), t);
        std::fs::remove_file(&file).unwrap();
    }
}
