mod persistence;
mod session;

use std::{
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

use persistence::{Stats, Store};
use session::{Phase, Preset, State, Timer, Transition};
use violet::{
    device,
    faceplate::{
        self as fp,
        parts::{self, Tone},
        tokens::{device::HANDSET, layout},
    },
    Canvas, Screen,
};

const W: f32 = HANDSET.width;
const PRESET_Y: f32 = 104.0;
const PRESET_H: f32 = 44.0;
const PRESET_GAP: f32 = 4.0;
const CUSTOM_Y: f32 = 174.0;
const DIAL_CX: f32 = W / 2.0;
const DIAL_CY: f32 = 398.0;
const DIAL_RADIUS: f32 = 110.0;
const START_BOX: (f32, f32, f32, f32) = (24.0, 584.0, 204.0, 56.0);
const RESET_BOX: (f32, f32, f32, f32) = (240.0, 584.0, 96.0, 56.0);
const STATS_PATH: &str = "/data/focus-timer.state";
const TICK: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Preset(usize),
    Less,
    More,
    Toggle,
    Reset,
}

fn preset_box(index: usize) -> (f32, f32, f32, f32) {
    let x = layout::MARGIN;
    let width = (W - 2.0 * x - 3.0 * PRESET_GAP) / 4.0;
    (
        x + index as f32 * (width + PRESET_GAP),
        PRESET_Y,
        width,
        PRESET_H,
    )
}

fn contains(box_: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    let (left, top, width, height) = box_;
    x >= left && x < left + width && y >= top && y < top + height
}

fn preset_for_tab(index: usize, current: Preset) -> Option<Preset> {
    match index {
        0 => Some(Preset::Pomodoro),
        1 => Some(Preset::DeepWork),
        2 => Some(Preset::Quick),
        3 => Some(match current {
            Preset::Custom(minutes) => Preset::Custom(minutes),
            _ => Preset::Custom(30),
        }),
        _ => None,
    }
}

fn preset_selected(index: usize, selected: Preset) -> bool {
    match index {
        0 => selected == Preset::Pomodoro,
        1 => selected == Preset::DeepWork,
        2 => selected == Preset::Quick,
        3 => matches!(selected, Preset::Custom(_)),
        _ => false,
    }
}

fn hit_at(x: f32, y: f32) -> Option<Hit> {
    for index in 0..Preset::ALL.len() {
        if contains(preset_box(index), x, y) {
            return Some(Hit::Preset(index));
        }
    }
    if contains((78.0, CUSTOM_Y - 3.0, 44.0, 44.0), x, y) {
        return Some(Hit::Less);
    }
    if contains((W - 122.0, CUSTOM_Y - 3.0, 44.0, 44.0), x, y) {
        return Some(Hit::More);
    }
    if contains(START_BOX, x, y) {
        return Some(Hit::Toggle);
    }
    if contains(RESET_BOX, x, y) {
        return Some(Hit::Reset);
    }
    None
}

fn local_day() -> i64 {
    let utc = violet::time::now_utc();
    let city = violet::sys("get time.city").parse::<usize>().unwrap_or(0);
    violet::time::local(violet::time::zone(city), utc)
        .map(|local| violet::time::days_from_civil(local.year, local.month, local.day))
        .unwrap_or_else(|| utc.div_euclid(86_400))
}

fn clock_text(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn phase_label(timer: &Timer) -> &'static str {
    match timer.state() {
        State::Paused => "PAUSED",
        State::Complete => "DONE",
        _ => match timer.phase() {
            Phase::Focus => "FOCUS",
            Phase::Break => "REST",
            Phase::Complete => "DONE",
        },
    }
}

fn main() {
    let mut screen = Screen::open().expect("screen");
    let events = violet::events().expect("events");
    let mut canvas = screen.canvas();
    let fonts = fp::Typography::load();
    fp::refresh();

    let (mut stats, mut stats_error) = match Store::open(STATS_PATH) {
        Ok(store) => (store, false),
        Err(error) => {
            eprintln!("focus timer: saved stats unavailable: {error}");
            (Store::empty(STATS_PATH), true)
        }
    };
    let mut timer = Timer::new(Preset::Pomodoro);
    let mut in_front = true;
    draw(
        &mut canvas,
        &fonts,
        &timer,
        &stats.stats,
        Instant::now(),
        stats_error,
    );
    screen.show_all(&canvas);
    println!("focus timer: ready");

    loop {
        let event = if timer.is_running() {
            match events.recv_timeout(TICK) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match events.recv() {
                Ok(event) => Some(event),
                Err(_) => return,
            }
        };

        let now = Instant::now();
        let mut redraw = false;
        if let Some(transition) = timer.advance(now) {
            match transition {
                Transition::FocusCompleted => {
                    stats_error = stats.record_focus(local_day()).is_err();
                    fp::feel::haptic("success");
                }
                Transition::BreakCompleted => {}
            }
            redraw = true;
        }

        if let Some(event) = event {
            if event.kind == device::LIFECYCLE && event.value == device::QUIT {
                return;
            }
            if event.focus_gained() {
                in_front = true;
                if fp::refresh() {
                    redraw = true;
                }
            } else if event.kind == device::LIFECYCLE && event.value == device::FOCUS_LOST {
                in_front = false;
            } else if event.kind == device::TOUCH_UP && in_front {
                let x = event.x as f32 / fp::SCALE;
                let y = event.y as f32 / fp::SCALE;
                match hit_at(x, y) {
                    Some(Hit::Preset(index)) => {
                        if let Some(preset) = preset_for_tab(index, timer.preset()) {
                            if preset != timer.preset() {
                                timer.choose(preset);
                                fp::feel::haptic("tick");
                                redraw = true;
                            }
                        }
                    }
                    Some(Hit::Less) => {
                        if timer.adjust_custom(-1) {
                            fp::feel::haptic("tick");
                            redraw = true;
                        }
                    }
                    Some(Hit::More) => {
                        if timer.adjust_custom(1) {
                            fp::feel::haptic("tick");
                            redraw = true;
                        }
                    }
                    Some(Hit::Toggle) if timer.is_running() => {
                        if timer.pause(now) {
                            fp::feel::haptic("press");
                            redraw = true;
                        }
                    }
                    Some(Hit::Toggle) => {
                        timer.start(now);
                        fp::feel::haptic("press");
                        redraw = true;
                    }
                    Some(Hit::Reset) => {
                        timer.reset();
                        fp::feel::haptic("tick");
                        redraw = true;
                    }
                    None => {}
                }
            }
        }

        if event.is_none() && timer.is_running() && in_front {
            redraw = true;
        }
        if redraw && in_front {
            draw(
                &mut canvas,
                &fonts,
                &timer,
                &stats.stats,
                Instant::now(),
                stats_error,
            );
            screen.show_all(&canvas);
        }
    }
}

fn draw(
    canvas: &mut Canvas,
    fonts: &fp::Typography,
    timer: &Timer,
    stats: &Stats,
    now: Instant,
    stats_error: bool,
) {
    parts::ground(canvas);
    parts::title(canvas, fonts, "Focus", false);
    draw_presets(canvas, fonts, timer.preset());
    draw_custom(canvas, fonts, timer.preset());
    draw_dial(canvas, fonts, timer, now);
    draw_controls(canvas, fonts, timer);
    draw_stats(canvas, fonts, stats, stats_error);
    fp::home_indicator(canvas);
}

fn draw_presets(canvas: &mut Canvas, fonts: &fp::Typography, selected: Preset) {
    for (index, preset) in Preset::ALL.into_iter().enumerate() {
        let (x, y, width, height) = preset_box(index);
        let tone = if preset_selected(index, selected) {
            Tone::Strong
        } else {
            Tone::Key
        };
        parts::key(
            canvas,
            fonts,
            x,
            y,
            width,
            height,
            preset.label(),
            None,
            tone,
            false,
        );
    }
}

fn draw_custom(canvas: &mut Canvas, fonts: &fp::Typography, selected: Preset) {
    match selected {
        Preset::Custom(minutes) => {
            parts::key(
                canvas,
                fonts,
                78.0,
                CUSTOM_Y - 3.0,
                44.0,
                44.0,
                "−",
                None,
                Tone::Well,
                false,
            );
            fonts.label_mid(
                canvas,
                fp::t().label,
                &format!("{minutes} MIN"),
                128.0,
                W - 128.0,
                CUSTOM_Y + 8.0,
                fp::g().ink_1,
            );
            parts::key(
                canvas,
                fonts,
                W - 122.0,
                CUSTOM_Y - 3.0,
                44.0,
                44.0,
                "+",
                None,
                Tone::Well,
                false,
            );
        }
        _ => {
            let text = format!(
                "{} FOCUS  ·  {} REST",
                selected.focus_minutes(),
                selected.break_minutes()
            );
            fonts.label_mid(
                canvas,
                fp::t().caption,
                &text,
                layout::INSET,
                W - layout::INSET,
                CUSTOM_Y + 10.0,
                fp::g().ink_2,
            );
        }
    }
}

fn draw_dial(canvas: &mut Canvas, fonts: &fp::Typography, timer: &Timer, now: Instant) {
    let progress = timer.progress(now).clamp(0.0, 1.0);
    let lit = ((1.0 - progress) * 60.0).ceil() as usize;
    for index in 0..60 {
        let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * index as f32 / 60.0;
        let x = (DIAL_CX + DIAL_RADIUS * angle.cos()) * fp::SCALE;
        let y = (DIAL_CY + DIAL_RADIUS * angle.sin()) * fp::SCALE;
        let color = if index < lit {
            fp::g().accent
        } else {
            fp::g().line
        };
        canvas.circle(x, y, 2.0 * fp::SCALE, color);
    }
    let status = phase_label(timer);
    fonts.label_mid(
        canvas,
        fp::t().caption,
        status,
        DIAL_CX - 64.0,
        DIAL_CX + 64.0,
        DIAL_CY - 30.0,
        fp::g().ink_2,
    );
    let text = clock_text(timer.remaining_seconds(now));
    let style = fp::t().readout_lg;
    fonts.label_mid(
        canvas,
        style,
        &text,
        22.0,
        W - 22.0,
        DIAL_CY - 1.0,
        fp::g().ink_1,
    );
}

fn draw_controls(canvas: &mut Canvas, fonts: &fp::Typography, timer: &Timer) {
    let start = match timer.state() {
        State::Running => "PAUSE",
        State::Paused => "RESUME",
        State::Complete => "AGAIN",
        State::Ready => "START",
    };
    parts::key(
        canvas,
        fonts,
        START_BOX.0,
        START_BOX.1,
        START_BOX.2,
        START_BOX.3,
        start,
        None,
        Tone::Accent,
        false,
    );
    parts::key(
        canvas,
        fonts,
        RESET_BOX.0,
        RESET_BOX.1,
        RESET_BOX.2,
        RESET_BOX.3,
        "RESET",
        None,
        Tone::Well,
        false,
    );
}

fn draw_stats(canvas: &mut Canvas, fonts: &fp::Typography, stats: &Stats, stats_error: bool) {
    let style = fp::t().caption;
    let left = format!("{} sessions", stats.completed);
    let right = format!("{} day streak", stats.streak);
    fonts.label_mid(
        canvas,
        style,
        &left,
        24.0,
        W / 2.0 - 8.0,
        694.0,
        fp::g().ink_2,
    );
    fonts.label_mid(
        canvas,
        style,
        &right,
        W / 2.0 + 8.0,
        W - 24.0,
        694.0,
        fp::g().ink_2,
    );
    if stats_error {
        fonts.label_mid(
            canvas,
            fp::t().fine,
            "STATS NOT SAVED",
            24.0,
            W - 24.0,
            730.0,
            fp::g().ink_3,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_has_a_separate_touch_target() {
        for index in 0..4 {
            let (x, y, width, height) = preset_box(index);
            assert_eq!(
                hit_at(x + width / 2.0, y + height / 2.0),
                Some(Hit::Preset(index))
            );
        }
    }

    #[test]
    fn custom_controls_and_main_buttons_are_reachable_and_gaps_are_not() {
        assert_eq!(hit_at(100.0, CUSTOM_Y + 10.0), Some(Hit::Less));
        assert_eq!(hit_at(W - 100.0, CUSTOM_Y + 10.0), Some(Hit::More));
        assert_eq!(hit_at(100.0, 610.0), Some(Hit::Toggle));
        assert_eq!(hit_at(280.0, 610.0), Some(Hit::Reset));
        assert_eq!(hit_at(232.0, 610.0), None);
        assert_eq!(hit_at(180.0, 560.0), None);
    }

    #[test]
    fn custom_tab_stays_selected_and_preserves_its_adjusted_duration() {
        let selected = Preset::Custom(35);
        assert!(preset_selected(3, selected));
        assert_eq!(preset_for_tab(3, selected), Some(selected));
        assert_eq!(preset_for_tab(3, Preset::Quick), Some(Preset::Custom(30)));
    }

    #[test]
    fn countdown_readout_has_minutes_and_seconds() {
        assert_eq!(clock_text(25 * 60), "25:00");
        assert_eq!(clock_text(59), "00:59");
        assert_eq!(clock_text(120 * 60), "120:00");
    }
}
