//! Whether the island should be hidden, slim or normal, and hover dwell.
//! Pure logic; the Win32 side lives in `app.rs`.

use crate::config::{Dodge, Idle, IslandCfg};
use crate::layout::{RectI, SizeClass};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Presence {
    /// Not shown at all (fullscreen app, with `hide_in_fullscreen`).
    Hidden,
    /// A thin line at the top edge (a maximized window is under the island).
    Slim,
    Normal,
}

/// Decides how the island shows given what is on its monitor.
pub fn presence(fullscreen: bool, maximized: bool, cfg: &IslandCfg) -> Presence {
    if fullscreen && cfg.hide_in_fullscreen {
        return Presence::Hidden;
    }
    // A fixed notch is always the pill, like a phone's.
    if (fullscreen || maximized) && cfg.dodge == Dodge::Slim && !cfg.fixed {
        return Presence::Slim;
    }
    Presence::Normal
}

/// The size the island takes while closed; `live` is whether something
/// (music) is going on, and `music_line` keeps the thin line through it.
/// A `fixed` notch never becomes the thin line.
pub fn rest_size(presence: Presence, live: bool, idle: Idle, music_line: bool, music_title: bool, fixed: bool) -> SizeClass {
    if fixed {
        return match (live, idle) {
            (true, _) if music_title => SizeClass::Music,
            (false, Idle::Clock) => SizeClass::Idle,
            _ => SizeClass::Collapsed,
        };
    }
    match (presence, live, idle) {
        (Presence::Slim, _, _) | (_, false, Idle::Line) => SizeClass::Slim,
        (_, true, _) if music_line => SizeClass::Slim,
        (_, true, _) if music_title => SizeClass::Music,
        (_, false, Idle::Clock) => SizeClass::Idle,
        _ => SizeClass::Collapsed,
    }
}

/// Tracks how long the pointer has rested on the closed island.
#[derive(Default)]
pub struct HoverDwell {
    since: Option<u64>,
    fired: bool,
    /// Set after the island closes: the pointer must leave before it can
    /// open again (otherwise a pointer resting on the closed island would
    /// reopen it straight away, over and over).
    blocked: bool,
}

impl HoverDwell {
    /// Feed the pointer state at `now_ms`; returns true once per stay, when
    /// the pointer has been inside for at least `delay_ms`.
    pub fn update(&mut self, inside: bool, now_ms: u64, delay_ms: u32) -> bool {
        if !inside {
            *self = Self::default();
            return false;
        }
        if self.blocked {
            return false;
        }
        let since = *self.since.get_or_insert(now_ms);
        if !self.fired && now_ms - since >= delay_ms as u64 {
            self.fired = true;
            return true;
        }
        false
    }

    pub fn block_until_leave(&mut self) {
        self.blocked = true;
    }
}

/// The area that counts as "on the island" while it is open: its window
/// plus the strip above it up to the monitor's top edge (where the slim line
/// and the screen edge are), so resting there doesn't close it.
pub fn hover_zone(window: RectI, monitor_top: i32) -> RectI {
    RectI { top: monitor_top.min(window.top), ..window }
}

/// The area that counts as "on" the closed island. At the screen's top edge
/// that is the island: the edge stops the pointer on it. Below a bar
/// (`area_top` lower than `monitor_top`) nothing stops it there, and the slim
/// line is a few px tall, so the strip runs from the bar's edge (`clear` px
/// up) to at least `catch` px below the island's top.
pub fn catch_zone(island: RectI, area_top: i32, monitor_top: i32, clear: i32, catch: i32) -> RectI {
    if area_top <= monitor_top {
        return island;
    }
    RectI { top: area_top - clear, bottom: island.bottom.max(area_top + catch), ..island }
}

/// Where the pointer calls a hidden island: its closed zone, up to the top
/// of the space it has. A floating island sits a few px below the screen's
/// edge, and the edge is where the pointer stops.
pub fn tuck_zone(zone: RectI, area_top: i32) -> RectI {
    RectI { top: zone.top.min(area_top), ..zone }
}

/// How long a hidden island stays in sight after the pointer left it, so
/// it can shrink back to its closed size where it is seen.
pub const TUCK_AFTER_MS: u64 = 700;

/// Whether an island that hides (`island.autohide`) can be seen now.
#[derive(Default)]
pub struct Tuck {
    left_at: Option<u64>,
}

impl Tuck {
    /// `at_rest`: closed, without a popup. `inside`: the pointer is on its
    /// place. Open, with a popup or under the pointer it shows; at rest it
    /// goes `TUCK_AFTER_MS` after the pointer left.
    pub fn shows(&mut self, at_rest: bool, inside: bool, now_ms: u64) -> bool {
        if !at_rest || inside {
            self.left_at = None;
            return true;
        }
        let since = *self.left_at.get_or_insert(now_ms);
        now_ms - since < TUCK_AFTER_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_island_shows_under_the_pointer_and_goes_a_moment_after_it_left() {
        let mut t = Tuck::default();
        assert!(t.shows(true, true, 0), "the pointer is on its place");
        assert!(t.shows(true, false, 100), "it has just left: the island shrinks in sight");
        assert!(t.shows(true, false, 100 + TUCK_AFTER_MS - 1));
        assert!(!t.shows(true, false, 100 + TUCK_AFTER_MS));
        assert!(t.shows(true, true, 2000), "back again");
    }

    #[test]
    fn a_hidden_island_shows_while_it_is_open_or_has_a_popup() {
        let mut t = Tuck::default();
        assert!(t.shows(true, false, 0));
        assert!(!t.shows(true, false, TUCK_AFTER_MS), "at rest and the pointer elsewhere: hidden");
        assert!(t.shows(false, false, 5000), "open or a popup, wherever the pointer is");
        // Closed again: the moment counts from then, not from before.
        assert!(t.shows(true, false, 5100));
        assert!(!t.shows(true, false, 5100 + TUCK_AFTER_MS));
    }

    #[test]
    fn a_hidden_island_is_called_from_the_screens_edge_even_when_it_floats_below_it() {
        let floating = RectI { left: 860, top: 8, right: 1060, bottom: 42 };
        assert_eq!(tuck_zone(floating, 0), RectI { top: 0, ..floating });
        // Below a bar the zone already starts at the bar.
        let below = RectI { left: 860, top: 48, right: 1060, bottom: 88 };
        assert_eq!(tuck_zone(below, 53), below);
    }

    #[test]
    fn below_a_bar_the_closed_island_catches_the_pointer_in_a_taller_strip() {
        let line = RectI { left: 900, top: 53, right: 1020, bottom: 57 };
        // At the screen's top edge the edge stops the pointer: the island as it is.
        assert_eq!(catch_zone(line, 0, 0, 5, 35), line);
        // Below a bar: from the bar's edge down to `catch` below it.
        assert_eq!(catch_zone(line, 53, 0, 5, 35), RectI { top: 48, bottom: 88, ..line });
        // An island taller than that keeps its own height.
        let tall = RectI { bottom: 120, ..line };
        assert_eq!(catch_zone(tall, 53, 0, 5, 35), RectI { top: 48, ..tall });
    }

    fn cfg(hide: bool, dodge: Dodge) -> IslandCfg {
        IslandCfg { hide_in_fullscreen: hide, dodge, fixed: false, ..IslandCfg::default() }
    }

    #[test]
    fn fullscreen_hides_when_enabled() {
        assert_eq!(presence(true, false, &cfg(true, Dodge::Slim)), Presence::Hidden);
    }

    #[test]
    fn fullscreen_without_hide_falls_back_to_dodge() {
        assert_eq!(presence(true, false, &cfg(false, Dodge::Slim)), Presence::Slim);
        assert_eq!(presence(true, false, &cfg(false, Dodge::Off)), Presence::Normal);
    }

    #[test]
    fn with_nothing_going_on_the_empty_pill_goes() {
        assert_eq!(rest_size(Presence::Normal, false, Idle::Clock, false, false, false), SizeClass::Idle);
        assert_eq!(rest_size(Presence::Normal, false, Idle::Line, false, false, false), SizeClass::Slim);
        assert_eq!(rest_size(Presence::Normal, false, Idle::Pill, false, false, false), SizeClass::Collapsed);
        assert_eq!(rest_size(Presence::Normal, true, Idle::Line, false, false, false), SizeClass::Collapsed);
        assert_eq!(rest_size(Presence::Slim, true, Idle::Clock, false, false, false), SizeClass::Slim);
    }

    #[test]
    fn music_can_keep_the_thin_line() {
        assert_eq!(rest_size(Presence::Normal, true, Idle::Line, true, false, false), SizeClass::Slim);
        assert_eq!(rest_size(Presence::Normal, true, Idle::Clock, true, false, false), SizeClass::Slim);
        // Without music the idle choice still decides.
        assert_eq!(rest_size(Presence::Normal, false, Idle::Clock, true, false, false), SizeClass::Idle);
        assert_eq!(rest_size(Presence::Normal, true, Idle::Line, false, false, false), SizeClass::Collapsed);
    }

    #[test]
    fn music_can_show_its_title_on_a_wider_closed_island() {
        assert_eq!(rest_size(Presence::Normal, true, Idle::Clock, false, true, false), SizeClass::Music);
        assert_eq!(rest_size(Presence::Normal, true, Idle::Pill, false, true, false), SizeClass::Music);
        // The thin line, asked for, still wins; and without music nothing changes.
        assert_eq!(rest_size(Presence::Normal, true, Idle::Clock, true, true, false), SizeClass::Slim);
        assert_eq!(rest_size(Presence::Normal, false, Idle::Pill, false, true, false), SizeClass::Collapsed);
        assert_eq!(rest_size(Presence::Slim, true, Idle::Clock, false, true, false), SizeClass::Slim);
    }

    #[test]
    fn a_fixed_notch_never_becomes_the_thin_line() {
        let fixed = IslandCfg { dodge: Dodge::Slim, fixed: true, ..IslandCfg::default() };
        assert_eq!(presence(false, true, &fixed), Presence::Normal, "over a maximised window");
        assert_eq!(presence(true, false, &fixed), Presence::Hidden, "fullscreen still hides it");
        let no_hide = IslandCfg { hide_in_fullscreen: false, ..fixed };
        assert_eq!(presence(true, false, &no_hide), Presence::Normal);
        for idle in [Idle::Clock, Idle::Line, Idle::Pill, Idle::Lens] {
            for live in [false, true] {
                for presence in [Presence::Normal, Presence::Slim] {
                    assert_ne!(rest_size(presence, live, idle, true, false, true), SizeClass::Slim, "{idle:?} {live} {presence:?}");
                }
            }
        }
        assert_eq!(rest_size(Presence::Normal, false, Idle::Line, false, false, true), SizeClass::Collapsed);
        assert_eq!(rest_size(Presence::Normal, false, Idle::Clock, false, false, true), SizeClass::Idle);
        assert_eq!(rest_size(Presence::Normal, true, Idle::Clock, true, true, true), SizeClass::Music);
    }

    #[test]
    fn maximized_goes_slim_unless_dodge_off() {
        assert_eq!(presence(false, true, &cfg(true, Dodge::Slim)), Presence::Slim);
        assert_eq!(presence(false, true, &cfg(true, Dodge::Off)), Presence::Normal);
        assert_eq!(presence(false, false, &cfg(true, Dodge::Slim)), Presence::Normal);
    }

    #[test]
    fn dwell_fires_once_after_delay_and_resets_on_leave() {
        let mut d = HoverDwell::default();
        assert!(!d.update(true, 1000, 250));
        assert!(!d.update(true, 1200, 250));
        assert!(d.update(true, 1250, 250));
        assert!(!d.update(true, 1400, 250), "fires once per stay");
        assert!(!d.update(false, 1500, 250));
        assert!(!d.update(true, 1600, 250));
        assert!(d.update(true, 1850, 250));
    }

    #[test]
    fn blocked_dwell_needs_a_leave_before_firing_again() {
        let mut d = HoverDwell::default();
        d.block_until_leave();
        assert!(!d.update(true, 0, 0));
        assert!(!d.update(true, 1000, 250), "still blocked while the pointer never left");
        assert!(!d.update(false, 1100, 250));
        assert!(!d.update(true, 1200, 250));
        assert!(d.update(true, 1450, 250));
    }

    #[test]
    fn hover_zone_reaches_the_monitor_top() {
        let w = RectI { left: 600, top: 10, right: 1300, bottom: 335 };
        let z = hover_zone(w, 0);
        assert_eq!(z, RectI { left: 600, top: 0, right: 1300, bottom: 335 });
        assert!(z.contains(900, 3), "pointer on the slim line counts as inside the open island");
    }

    #[test]
    fn zero_delay_fires_immediately() {
        let mut d = HoverDwell::default();
        assert!(d.update(true, 5, 0));
    }
}
