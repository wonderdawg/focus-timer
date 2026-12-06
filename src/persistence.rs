use std::{fs, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub revision: u64,
    pub completed: u32,
    pub streak: u32,
    /// Local calendar day as days since 1970-01-01; -1 means no completed session yet.
    pub last_day: i64,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            revision: 0,
            completed: 0,
            streak: 0,
            last_day: -1,
        }
    }
}

impl Stats {
    pub fn record_focus(&mut self, local_day: i64) {
        self.completed = self.completed.saturating_add(1);
        if self.last_day < 0 {
            self.streak = 1;
            self.last_day = local_day;
        } else if local_day == self.last_day {
            // Another session today counts, but doesn't lengthen the streak.
        } else if local_day > self.last_day {
            self.streak = if local_day == self.last_day + 1 {
                self.streak.saturating_add(1)
            } else {
                1
            };
            self.last_day = local_day;
        }
        // A clock/city change into an earlier day must not rewind saved progress.
    }

    fn encode(self) -> String {
        format!(
            "FT1\n{}\n{}\n{}\n{}\n",
            self.revision, self.completed, self.streak, self.last_day
        )
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != "FT1" {
            return None;
        }
        let stats = Self {
            revision: lines.next()?.parse().ok()?,
            completed: lines.next()?.parse().ok()?,
            streak: lines.next()?.parse().ok()?,
            last_day: lines.next()?.parse().ok()?,
        };
        if lines.next().is_some()
            || stats.last_day < -1
            || (stats.completed == 0 && stats.streak > 0)
        {
            return None;
        }
        Some(stats)
    }
}

pub struct Store {
    base: String,
    pub stats: Stats,
}

impl Store {
    pub fn empty(base: impl Into<String>) -> Self {
        Self {
            base: base.into(),
            stats: Stats {
                last_day: -1,
                ..Stats::default()
            },
        }
    }

    pub fn open(base: impl Into<String>) -> io::Result<Self> {
        let base = base.into();
        let mut best: Option<Stats> = None;
        let mut saw_file = false;
        for slot in 0..2 {
            match fs::read_to_string(format!("{base}.{slot}")) {
                Ok(text) => {
                    saw_file = true;
                    if let Some(stats) = Stats::decode(&text) {
                        if best.is_none_or(|saved| stats.revision > saved.revision) {
                            best = Some(stats);
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let stats = match (best, saw_file) {
            (Some(stats), _) => stats,
            (None, false) => Stats {
                last_day: -1,
                ..Stats::default()
            },
            (None, true) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "both saved timer records are invalid",
                ))
            }
        };
        Ok(Self { base, stats })
    }

    pub fn save(&mut self) -> io::Result<()> {
        let revision = self
            .stats
            .revision
            .checked_add(1)
            .ok_or_else(|| io::Error::other("revision overflow"))?;
        let next = Stats {
            revision,
            ..self.stats
        };
        let slot = revision % 2;
        fs::write(format!("{}.{}", self.base, slot), next.encode())?;
        self.stats = next;
        Ok(())
    }

    pub fn record_focus(&mut self, local_day: i64) -> io::Result<()> {
        self.stats.record_focus(local_day);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_base() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("violet-focus-test-{}-{nonce}", std::process::id()))
    }

    fn clean(base: &PathBuf) {
        let _ = fs::remove_file(format!("{}.0", base.display()));
        let _ = fs::remove_file(format!("{}.1", base.display()));
    }

    #[test]
    fn a_session_starts_and_extends_a_streak_only_on_the_next_day() {
        let mut stats = Stats {
            last_day: -1,
            ..Stats::default()
        };
        stats.record_focus(20_000);
        assert_eq!(
            (stats.completed, stats.streak, stats.last_day),
            (1, 1, 20_000)
        );
        stats.record_focus(20_000);
        assert_eq!(
            (stats.completed, stats.streak, stats.last_day),
            (2, 1, 20_000)
        );
        stats.record_focus(20_001);
        assert_eq!(
            (stats.completed, stats.streak, stats.last_day),
            (3, 2, 20_001)
        );
        stats.record_focus(20_004);
        assert_eq!(
            (stats.completed, stats.streak, stats.last_day),
            (4, 1, 20_004)
        );
    }

    #[test]
    fn an_earlier_local_day_does_not_rewind_a_saved_streak() {
        let mut stats = Stats {
            completed: 3,
            streak: 2,
            last_day: 20_001,
            ..Stats::default()
        };
        stats.record_focus(20_000);
        assert_eq!(
            (stats.completed, stats.streak, stats.last_day),
            (4, 2, 20_001)
        );
    }

    #[test]
    fn record_round_trips_and_chooses_the_newest_valid_slot() {
        let base = temp_base();
        let mut store = Store::open(base.to_string_lossy().into_owned()).unwrap();
        store.record_focus(20_000).unwrap();
        store.record_focus(20_001).unwrap();
        let restored = Store::open(base.to_string_lossy().into_owned()).unwrap();
        assert_eq!(restored.stats, store.stats);
        assert_eq!(restored.stats.revision, 2);
        clean(&base);
    }

    #[test]
    fn one_damaged_slot_falls_back_to_the_previous_good_revision() {
        let base = temp_base();
        let mut store = Store::open(base.to_string_lossy().into_owned()).unwrap();
        store.record_focus(20_000).unwrap();
        store.record_focus(20_001).unwrap();
        fs::write(format!("{}.0", base.display()), "partial write").unwrap();
        let restored = Store::open(base.to_string_lossy().into_owned()).unwrap();
        assert_eq!(restored.stats.revision, 1);
        assert_eq!((restored.stats.completed, restored.stats.streak), (1, 1));
        clean(&base);
    }

    #[test]
    fn encoding_rejects_inconsistent_or_trailing_data() {
        assert!(Stats::decode("FT1\n1\n0\n1\n20000\n").is_none());
        assert!(Stats::decode("FT1\n1\n1\n1\n20000\nextra\n").is_none());
    }
}
