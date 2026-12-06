use std::time::{Duration, Instant};

const MIN_CUSTOM: u16 = 5;
const MAX_CUSTOM: u16 = 120;
const CUSTOM_STEP: i16 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Pomodoro,
    DeepWork,
    Quick,
    Custom(u16),
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Pomodoro,
        Preset::DeepWork,
        Preset::Quick,
        Preset::Custom(30),
    ];

    pub const fn focus_minutes(self) -> u16 {
        match self {
            Preset::Pomodoro => 25,
            Preset::DeepWork => 50,
            Preset::Quick => 15,
            Preset::Custom(minutes) => minutes,
        }
    }

    pub const fn break_minutes(self) -> u16 {
        match self {
            Preset::Pomodoro => 5,
            Preset::DeepWork => 10,
            Preset::Quick => 0,
            Preset::Custom(_) => 5,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Preset::Pomodoro => "25 / 5",
            Preset::DeepWork => "50 / 10",
            Preset::Quick => "15 min",
            Preset::Custom(_) => "Custom",
        }
    }

    fn seconds(self, phase: Phase) -> u64 {
        let minutes = match phase {
            Phase::Focus => self.focus_minutes(),
            Phase::Break => self.break_minutes(),
            Phase::Complete => 0,
        };
        u64::from(minutes) * 60
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Break,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Paused,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transition {
    FocusCompleted,
    BreakCompleted,
}

#[derive(Clone, Debug)]
pub struct Timer {
    preset: Preset,
    phase: Phase,
    state: State,
    remaining: u64,
    deadline: Option<Instant>,
}

impl Timer {
    pub fn new(preset: Preset) -> Self {
        Self {
            preset,
            phase: Phase::Focus,
            state: State::Ready,
            remaining: preset.seconds(Phase::Focus),
            deadline: None,
        }
    }

    pub fn preset(&self) -> Preset {
        self.preset
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_running(&self) -> bool {
        self.state == State::Running
    }

    pub fn remaining_seconds(&self, now: Instant) -> u64 {
        if self.state == State::Running {
            self.deadline.map_or(self.remaining, |deadline| {
                ceil_seconds(deadline.saturating_duration_since(now))
            })
        } else {
            self.remaining
        }
    }

    pub fn progress(&self, now: Instant) -> f32 {
        let total = self.preset.seconds(self.phase);
        if total == 0 {
            return 1.0;
        }
        1.0 - self.remaining_seconds(now) as f32 / total as f32
    }

    pub fn choose(&mut self, preset: Preset) {
        self.preset = match preset {
            Preset::Custom(minutes) => Preset::Custom(clamp_custom(minutes)),
            other => other,
        };
        self.reset();
    }

    /// Move a custom focus duration by five minutes, clamped to 5–120 minutes.
    pub fn adjust_custom(&mut self, steps: i16) -> bool {
        let Preset::Custom(minutes) = self.preset else {
            return false;
        };
        let next = (i32::from(minutes) + i32::from(steps) * i32::from(CUSTOM_STEP))
            .clamp(i32::from(MIN_CUSTOM), i32::from(MAX_CUSTOM)) as u16;
        if next == minutes {
            return false;
        }
        self.choose(Preset::Custom(next));
        true
    }

    pub fn start(&mut self, now: Instant) {
        if self.state == State::Complete {
            self.reset();
        }
        if self.state != State::Running {
            self.deadline = Some(now + Duration::from_secs(self.remaining));
            self.state = State::Running;
        }
    }

    pub fn pause(&mut self, now: Instant) -> bool {
        if self.state != State::Running {
            return false;
        }
        self.remaining = self.deadline.map_or(self.remaining, |deadline| {
            ceil_seconds(deadline.saturating_duration_since(now))
        });
        self.deadline = None;
        self.state = State::Paused;
        true
    }

    pub fn reset(&mut self) {
        self.phase = Phase::Focus;
        self.state = State::Ready;
        self.remaining = self.preset.seconds(Phase::Focus);
        self.deadline = None;
    }

    /// Advance at a scheduled deadline. If the app wakes late, the next segment retains its
    /// scheduled boundary and will be advanced on the next loop instead of drifting.
    pub fn advance(&mut self, now: Instant) -> Option<Transition> {
        if self.state != State::Running {
            return None;
        }
        let deadline = self.deadline?;
        if now < deadline {
            return None;
        }
        match self.phase {
            Phase::Focus => {
                let break_seconds = self.preset.seconds(Phase::Break);
                if break_seconds > 0 {
                    self.phase = Phase::Break;
                    self.remaining = break_seconds;
                    self.deadline = Some(deadline + Duration::from_secs(break_seconds));
                } else {
                    self.phase = Phase::Complete;
                    self.state = State::Complete;
                    self.remaining = 0;
                    self.deadline = None;
                }
                Some(Transition::FocusCompleted)
            }
            Phase::Break => {
                self.phase = Phase::Focus;
                self.state = State::Ready;
                self.remaining = self.preset.seconds(Phase::Focus);
                self.deadline = None;
                Some(Transition::BreakCompleted)
            }
            Phase::Complete => {
                self.state = State::Complete;
                self.remaining = 0;
                self.deadline = None;
                None
            }
        }
    }
}

fn ceil_seconds(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() > 0)
}

fn clamp_custom(minutes: u16) -> u16 {
    minutes.clamp(MIN_CUSTOM, MAX_CUSTOM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_the_expected_focus_and_break_lengths() {
        assert_eq!(
            (
                Preset::Pomodoro.focus_minutes(),
                Preset::Pomodoro.break_minutes()
            ),
            (25, 5)
        );
        assert_eq!(
            (
                Preset::DeepWork.focus_minutes(),
                Preset::DeepWork.break_minutes()
            ),
            (50, 10)
        );
        assert_eq!(
            (Preset::Quick.focus_minutes(), Preset::Quick.break_minutes()),
            (15, 0)
        );
    }

    #[test]
    fn pause_resume_and_reset_keep_the_countdown_consistent() {
        let now = Instant::now();
        let mut timer = Timer::new(Preset::Quick);
        timer.start(now);
        assert_eq!(timer.remaining_seconds(now + Duration::from_secs(31)), 869);
        assert!(timer.pause(now + Duration::from_secs(31)));
        assert_eq!(timer.remaining_seconds(now + Duration::from_secs(90)), 869);
        timer.start(now + Duration::from_secs(90));
        assert_eq!(timer.remaining_seconds(now + Duration::from_secs(91)), 868);
        timer.reset();
        assert_eq!(timer.remaining_seconds(now), 900);
        assert_eq!(timer.state(), State::Ready);
    }

    #[test]
    fn focus_completion_starts_the_scheduled_break_and_break_returns_ready() {
        let now = Instant::now();
        let mut timer = Timer::new(Preset::Pomodoro);
        timer.start(now);
        let focus_end = now + Duration::from_secs(25 * 60);
        assert_eq!(timer.advance(focus_end), Some(Transition::FocusCompleted));
        assert_eq!(
            (
                timer.phase(),
                timer.state(),
                timer.remaining_seconds(focus_end)
            ),
            (Phase::Break, State::Running, 300)
        );
        let break_end = focus_end + Duration::from_secs(5 * 60);
        assert_eq!(timer.advance(break_end), Some(Transition::BreakCompleted));
        assert_eq!(
            (
                timer.phase(),
                timer.state(),
                timer.remaining_seconds(break_end)
            ),
            (Phase::Focus, State::Ready, 1500)
        );
    }

    #[test]
    fn quick_preset_finishes_without_starting_a_break() {
        let now = Instant::now();
        let mut timer = Timer::new(Preset::Quick);
        timer.start(now);
        assert_eq!(
            timer.advance(now + Duration::from_secs(900)),
            Some(Transition::FocusCompleted)
        );
        assert_eq!(
            (timer.phase(), timer.state(), timer.remaining_seconds(now)),
            (Phase::Complete, State::Complete, 0)
        );
        timer.start(now + Duration::from_secs(901));
        assert_eq!(
            (
                timer.phase(),
                timer.state(),
                timer.remaining_seconds(now + Duration::from_secs(901))
            ),
            (Phase::Focus, State::Running, 900)
        );
    }

    #[test]
    fn custom_duration_is_adjustable_in_five_minute_steps_and_clamped() {
        let mut timer = Timer::new(Preset::Custom(30));
        assert!(timer.adjust_custom(1));
        assert_eq!(timer.preset(), Preset::Custom(35));
        assert!(timer.adjust_custom(-2));
        assert_eq!(timer.preset(), Preset::Custom(25));
        timer.choose(Preset::Custom(300));
        assert_eq!(timer.preset(), Preset::Custom(120));
        assert!(!timer.adjust_custom(1));
        timer.choose(Preset::Custom(0));
        assert_eq!(timer.preset(), Preset::Custom(5));
    }

    #[test]
    fn custom_adjustment_is_only_available_in_custom_mode() {
        let mut timer = Timer::new(Preset::Pomodoro);
        assert!(!timer.adjust_custom(1));
        assert_eq!(timer.preset(), Preset::Pomodoro);
    }

    #[test]
    fn late_wakeup_does_not_shift_the_break_boundary() {
        let now = Instant::now();
        let mut timer = Timer::new(Preset::Pomodoro);
        timer.start(now);
        let late = now + Duration::from_secs(26 * 60);
        assert_eq!(timer.advance(late), Some(Transition::FocusCompleted));
        assert_eq!(
            timer.advance(now + Duration::from_secs(31 * 60)),
            Some(Transition::BreakCompleted)
        );
        assert_eq!(timer.state(), State::Ready);
    }
}
