//! The Settings window's controls in MWDesk's own look: a console of the
//! year 2050 drawn from the logo's green. Carbon panels with a lit rim,
//! one mint signal colour for what is on or chosen, pills for everything
//! that can be pressed. Each lights up under the pointer and dims a little
//! while pressed.

use crate::config::Rgba;
use crate::layout::RectF;
use crate::ui::painter::{Align, Painter, TextStyle};

/// The text's ice white, a breath of the logo's green in it.
pub const WHITE: Rgba = Rgba(0xEA, 0xFF, 0xF6, 0xFF);
/// The window's carbon, the panels on it, and the sidebar between.
pub const CARBON: Rgba = Rgba(0x04, 0x0A, 0x08, 0xFF);
pub const PANEL: Rgba = Rgba(0x0B, 0x1A, 0x15, 0xF0);
pub const SIDEBAR: Rgba = Rgba(0x06, 0x10, 0x0D, 0xFF);
/// The one bright colour: what is on, chosen or live.
pub const SIGNAL: Rgba = Rgba(0x5E, 0xF2, 0xC2, 0xFF);
/// The light behind it all, far away.
pub const ION: Rgba = Rgba(0x4C, 0xC9, 0xF0, 0xFF);
/// Words under words.
pub const FOG: Rgba = Rgba(0x86, 0xA8, 0x9B, 0xFF);

/// Ice white at `a`: on carbon, the higher the brighter.
pub fn faint(a: u8) -> Rgba {
    Rgba(WHITE.0, WHITE.1, WHITE.2, a)
}

/// The signal colour at `a`.
pub fn signal(a: u8) -> Rgba {
    Rgba(SIGNAL.0, SIGNAL.1, SIGNAL.2, a)
}

/// How a control looks: as it is, under the pointer, or pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Look {
    #[default]
    Idle,
    Hover,
    Pressed,
}

/// Where the mouse is, and whether its button is down.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Pointer {
    pub at: Option<(f32, f32)>,
    pub down: bool,
}

impl Pointer {
    /// How something at `r` looks with the pointer where it is.
    pub fn look(&self, r: RectF) -> Look {
        match self.at {
            Some((x, y)) if x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h => {
                if self.down { Look::Pressed } else { Look::Hover }
            }
            _ => Look::Idle,
        }
    }
}

/// Corners: panels, and the smaller things in them. What can be pressed is
/// a pill: its corners are half its height.
pub const R_CARD: f32 = 14.0;
pub const R_CONTROL: f32 = 10.0;
pub const R_INNER: f32 = 8.0;
/// From a panel's edge to what is in it.
pub const INSET: f32 = 20.0;

/// A panel's rim, and its top edge where the light catches it.
const RIM: Rgba = Rgba(0x5E, 0xF2, 0xC2, 0x1A);
const RIM_LIGHT: u8 = 0x30;
/// The knob of a switch that is on, dark on the signal.
const INK: Rgba = Rgba(0x03, 0x14, 0x0E, 0xFF);

/// Ice white at `a`, brighter under the pointer and a little less so while pressed.
pub fn lit(a: u8, look: Look) -> Rgba {
    faint(match look {
        Look::Idle => a,
        Look::Hover => a.saturating_add(0x0A),
        Look::Pressed => a.saturating_add(0x04),
    })
}

/// A panel: carbon green over the window, a fine rim, and a lit top edge.
pub fn card(p: &mut Painter, r: RectF) {
    p.round_rect(r, R_CARD, PANEL);
    p.sheen(r, R_CARD, SIGNAL, 0x0A);
    p.round_rect_stroke(r, R_CARD, 1.0, RIM);
    rim_light(p, r);
}

/// The light along a panel's top edge, brightest in its middle.
fn rim_light(p: &mut Painter, r: RectF) {
    let y = r.y + 0.5;
    let (a, b) = (r.x + R_CARD, r.x + r.w - R_CARD);
    if b <= a {
        return;
    }
    let mid = windows::Foundation::Numerics::Vector2 { x: (a + b) / 2.0, y };
    let pts = [windows::Foundation::Numerics::Vector2 { x: a, y }, mid];
    p.fading_stroke(&pts, 1.0, signal(RIM_LIGHT), mid, pts[0]);
    let pts = [mid, windows::Foundation::Numerics::Vector2 { x: b, y }];
    p.fading_stroke(&pts, 1.0, signal(RIM_LIGHT), mid, pts[1]);
}

/// A row of a panel under the pointer: a faint signal wash. Pressed looks
/// the same: a whole row changing shade under a click reads as a blink; the
/// switch on it shows the press instead.
pub fn card_lit(p: &mut Painter, r: RectF, look: Look) {
    if look != Look::Idle {
        p.round_rect(r, R_INNER, signal(0x0A));
    }
}

/// A thin line between the rows of a panel.
pub fn hairline(p: &mut Painter, x: f32, y: f32, w: f32) {
    p.round_rect(RectF { x, y, w, h: 1.0 }, 0.0, signal(0x12));
}

/// A page's icon: its glyph in its colour, on a dark tile that glows with it.
pub fn tile(p: &mut Painter, r: RectF, colour: Rgba, glyph: char) {
    let radius = r.h * 0.32;
    p.glow(r.x + r.w / 2.0, r.y + r.h / 2.0, r.w * 0.9, Rgba(colour.0, colour.1, colour.2, 0x30));
    p.round_rect(r, radius, Rgba(0x08, 0x16, 0x11, 0xFF));
    p.round_rect_stroke(r, radius, 1.0, Rgba(colour.0, colour.1, colour.2, 0x60));
    p.icon(glyph, r, r.h * 0.46, colour);
}

pub const SWITCH_W: f32 = 44.0;
const SWITCH_H: f32 = 24.0;

/// An on/off switch with its right edge at `right`; returns its rect.
pub fn switch(p: &mut Painter, right: f32, cy: f32, on: bool) -> RectF {
    switch_as(p, right, cy, on, Look::Idle)
}

/// How long a flipped switch takes to slide across.
pub const SWITCH_MS: u64 = 180;

/// How far a switch flipped `ms` ago has slid toward its new side, from 0
/// to 1: fast at first, easing into place.
pub fn slide(ms: u64) -> f32 {
    let t = (ms as f32 / SWITCH_MS as f32).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

/// `a` to `b`, `t` of the way.
fn mid(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `a` to `b`, `t` of the way, channel by channel.
fn blend(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let c = |x: u8, y: u8| mid(x as f32, y as f32, t).round() as u8;
    Rgba(c(a.0, b.0), c(a.1, b.1), c(a.2, b.2), c(a.3, b.3))
}

/// `c` with its alpha scaled by `t`.
fn fade(c: Rgba, t: f32) -> Rgba {
    Rgba(c.0, c.1, c.2, (c.3 as f32 * t).round() as u8)
}

/// The same, looking as `look` says.
pub fn switch_as(p: &mut Painter, right: f32, cy: f32, on: bool, look: Look) -> RectF {
    switch_at(p, right, cy, if on { 1.0 } else { 0.0 }, look)
}

/// A switch `on` of the way from off (0) to on (1), for the slide between:
/// an outlined pill that fills with the signal and glows a little.
pub fn switch_at(p: &mut Painter, right: f32, cy: f32, on: f32, look: Look) -> RectF {
    let on = on.clamp(0.0, 1.0);
    let t = RectF { x: right - SWITCH_W, y: cy - SWITCH_H / 2.0, w: SWITCH_W, h: SWITCH_H };
    let r = SWITCH_H / 2.0;
    // The off track fades out as the signal fades in.
    if on < 1.0 {
        let fill = match look {
            Look::Idle => 0x06,
            Look::Hover => 0x10,
            Look::Pressed => 0x0A,
        };
        p.round_rect(t, r, fade(faint(fill), 1.0 - on));
        p.round_rect_stroke(t, r, 1.2, fade(faint(if look == Look::Idle { 0x5A } else { 0x90 }), 1.0 - on));
    }
    if on > 0.0 {
        let accent = SIGNAL;
        p.glow(t.x + t.w - r, cy, SWITCH_H, fade(Rgba(accent.0, accent.1, accent.2, 0x48), on));
        let fill = match look {
            Look::Idle => accent,
            Look::Hover => blend(accent, WHITE, 0.15),
            Look::Pressed => blend(accent, Rgba(0, 0, 0, 0xFF), 0.2),
        };
        p.round_rect(t, r, fade(fill, on));
    }
    let (k, kr) = knob(t, on, look);
    let off = faint(if look == Look::Idle { 0xA0 } else { 0xD8 });
    p.round_rect(k, kr, blend(off, INK, on));
    t
}

/// The words beside a switch, "On" or "Off": the signal's when on.
pub fn switch_words(p: &mut Painter, right: f32, cy: f32, words: &str) {
    switch_words_as(p, right, cy, words, false);
}

/// The same, in the signal's colour when `on`.
pub fn switch_words_as(p: &mut Painter, right: f32, cy: f32, words: &str, on: bool) {
    let st = TextStyle { size: 13.0, weight: if on { 600 } else { 400 }, color: if on { SIGNAL } else { FOG }, align: Align::Right, ..TextStyle::default() };
    let w = 60.0;
    p.text(words, RectF { x: right - SWITCH_W - SWITCH_WORDS_GAP - w, y: cy - 10.0, w, h: 20.0 }, &st);
}

/// Between a switch and its words.
pub const SWITCH_WORDS_GAP: f32 = 12.0;

/// A switch's knob on `track`, `on` of the way across, and its radius: the
/// same size at either end, a little bigger under the pointer, stretching
/// toward the middle while pressed.
fn knob(track: RectF, on: f32, look: Look) -> (RectF, f32) {
    let r = track.h / 2.0;
    let kr = if look == Look::Idle { 7.0 } else { 8.0 };
    let stretch = if look == Look::Pressed { 4.0 } else { 0.0 };
    let left = track.x + r - kr;
    let right = track.x + track.w - r - kr - stretch;
    let cy = track.y + r;
    (RectF { x: mid(left, right, on), y: cy - kr, w: 2.0 * kr + stretch, h: 2.0 * kr }, kr)
}

const SEG_H: f32 = 34.0;
/// Between the control's edge and its segments.
const SEG_PAD: f32 = 3.0;
/// Room on each side of a segment's words.
const SEG_ROOM: f32 = 15.0;

fn seg_style(on: bool, accent: Rgba) -> TextStyle {
    TextStyle { size: 13.0, weight: if on { 600 } else { 400 }, color: if on { accent } else { faint(0xB8) }, align: Align::Center, ..TextStyle::default() }
}

fn segment_widths(p: &Painter, labels: &[&str]) -> Vec<f32> {
    // Measured in bold, so a segment doesn't change size when chosen.
    labels.iter().map(|l| p.text_width(l, &seg_style(true, WHITE)).ceil() + 2.0 * SEG_ROOM).collect()
}

/// How wide `segments` draws these.
pub fn segments_width(p: &Painter, labels: &[&str]) -> f32 {
    segment_widths(p, labels).iter().sum::<f32>() + 2.0 * SEG_PAD
}

/// A pill of choices from `x`, centred on `cy`, the `chosen` one lit in the
/// signal colour; returns where each segment is.
pub fn segments(p: &mut Painter, ptr: &Pointer, x: f32, cy: f32, labels: &[&str], chosen: Option<usize>) -> Vec<RectF> {
    let widths = segment_widths(p, labels);
    let bg = RectF { x, y: cy - SEG_H / 2.0, w: widths.iter().sum::<f32>() + 2.0 * SEG_PAD, h: SEG_H };
    p.round_rect(bg, SEG_H / 2.0, Rgba(0x02, 0x08, 0x06, 0xC0));
    p.round_rect_stroke(bg, SEG_H / 2.0, 1.0, faint(0x14));
    let accent = SIGNAL;
    let mut sx = bg.x + SEG_PAD;
    let mut out = Vec::with_capacity(labels.len());
    for (i, (label, w)) in labels.iter().zip(widths).enumerate() {
        let s = RectF { x: sx, y: bg.y + SEG_PAD, w, h: SEG_H - 2.0 * SEG_PAD };
        let on = chosen == Some(i);
        let look = ptr.look(s);
        if on {
            raised(p, s, look);
        } else if look != Look::Idle {
            p.round_rect(s, s.h / 2.0, lit(0x04, look));
        }
        p.text(label, s, &seg_style(on, accent));
        out.push(s);
        sx += w;
    }
    out
}

/// A chosen segment: a pill of the signal, faint inside, lit at its rim.
fn raised(p: &mut Painter, s: RectF, look: Look) {
    let a = SIGNAL;
    let fill = match look {
        Look::Idle => 0x1E,
        Look::Hover => 0x28,
        Look::Pressed => 0x14,
    };
    p.round_rect(s, s.h / 2.0, Rgba(a.0, a.1, a.2, fill));
    p.round_rect_stroke(s, s.h / 2.0, 1.0, Rgba(a.0, a.1, a.2, 0x70));
}

/// Radius of a slider's thumb, and of the ring round it.
const THUMB_R: f32 = 7.0;

/// A slider along `track` at `frac` (0..=1): a thin line that fills with
/// the signal up to a glowing thumb.
pub fn slider(p: &mut Painter, track: RectF, frac: f32, look: Look) {
    let accent = SIGNAL;
    let cy = track.y + track.h / 2.0;
    let bar = RectF { x: track.x, y: cy - 1.5, w: track.w, h: 3.0 };
    p.round_rect(bar, 1.5, faint(0x1E));
    let x = track.x + track.w * frac.clamp(0.0, 1.0);
    p.round_rect(RectF { w: (x - track.x).max(3.0), ..bar }, 1.5, accent);
    let (halo, r) = match look {
        Look::Idle => (0x40, THUMB_R),
        Look::Hover => (0x60, THUMB_R + 1.0),
        Look::Pressed => (0x80, THUMB_R - 1.0),
    };
    p.glow(x, cy, 3.0 * r, Rgba(accent.0, accent.1, accent.2, halo));
    p.circle(x, cy, r + 2.0, INK);
    p.circle(x, cy, r, accent);
}

const BUTTON_H: f32 = 32.0;
/// Room on each side of a button's words.
const BUTTON_ROOM: f32 = 18.0;

/// A button at (`x`, `y`): a pill outlined in the signal; returns where it is.
pub fn button(p: &mut Painter, ptr: &Pointer, x: f32, y: f32, label: &str) -> RectF {
    let accent = SIGNAL;
    let st = TextStyle { size: 13.0, weight: 600, color: accent, align: Align::Center, ..TextStyle::default() };
    let b = RectF { x, y, w: p.text_width(label, &st).ceil() + 2.0 * BUTTON_ROOM, h: BUTTON_H };
    let look = ptr.look(b);
    let fill = match look {
        Look::Idle => 0x10,
        Look::Hover => 0x22,
        Look::Pressed => 0x08,
    };
    p.round_rect(b, BUTTON_H / 2.0, Rgba(accent.0, accent.1, accent.2, fill));
    p.round_rect_stroke(b, BUTTON_H / 2.0, 1.0, Rgba(accent.0, accent.1, accent.2, if look == Look::Idle { 0x58 } else { 0x90 }));
    let words = if look == Look::Pressed { TextStyle { color: Rgba(accent.0, accent.1, accent.2, 0xB0), ..st } } else { st };
    p.text(label, b, &words);
    b
}

/// The colour of the user's own entries, so they stand apart from the
/// built-in ones in the signal colour.
pub const OWN: Rgba = Rgba(0x9C, 0x8C, 0xFF, 0xFF);

/// A choice among many, as a chip of a grid: `name`, and under it `sub`
/// if any; the chosen one is in the accent colour with a check mark.
pub fn chip(p: &mut Painter, ptr: &Pointer, r: RectF, name: &str, sub: Option<&str>, on: bool) {
    chip_as(p, ptr, r, name, sub, on.then_some(SIGNAL), on)
}

/// The user's own entry: marked in its own colour, without a check mark
/// (the × beside it takes it away).
pub fn own_chip(p: &mut Painter, ptr: &Pointer, r: RectF, name: &str, sub: Option<&str>) {
    chip_as(p, ptr, r, name, sub, Some(OWN), false)
}

fn chip_as(p: &mut Painter, ptr: &Pointer, r: RectF, name: &str, sub: Option<&str>, tone: Option<Rgba>, tick: bool) {
    let look = ptr.look(r);
    let marked = tone.is_some();
    match tone {
        Some(t) => {
            p.round_rect(r, R_CONTROL, Rgba(t.0, t.1, t.2, if look == Look::Pressed { 0x12 } else { 0x1C }));
            p.round_rect_stroke(r, R_CONTROL, 1.2, Rgba(t.0, t.1, t.2, 0xB0));
        }
        None => {
            p.round_rect(r, R_CONTROL, lit(0x05, look));
            p.round_rect_stroke(r, R_CONTROL, 1.0, faint(if look == Look::Idle { 0x12 } else { 0x28 }));
        }
    }
    // The check mark sits at the end of the last line, which leaves it room.
    let check = if tick { 22.0 } else { 0.0 };
    let words = RectF { x: r.x + 12.0, w: r.w - 24.0, ..r };
    let short = RectF { w: words.w - check, ..words };
    let st = TextStyle { size: 12.5, weight: if marked { 600 } else { 400 }, color: if marked { WHITE } else { faint(0xDC) }, ..TextStyle::default() };
    match sub {
        Some(sub) => {
            p.text(name, RectF { y: r.y + r.h / 2.0 - 16.0, h: 17.0, ..short }, &st);
            let small = TextStyle { size: 11.0, color: FOG, ..TextStyle::default() };
            let line = RectF { y: r.y + r.h / 2.0 + 1.0, h: 15.0, ..short };
            p.text(sub, line, &small);
        }
        None => p.text(name, short, &st),
    }
    if tick
        && let Some(t) = tone
    {
        p.icon('\u{E73E}', tick_cell(r), 12.0, t);
    }
}

/// Where a chosen card's check mark goes: at its end, halfway down.
fn tick_cell(r: RectF) -> RectF {
    RectF { x: r.x + r.w - 30.0, w: 22.0, ..r }
}

/// A small round × in `r` that lights up under the pointer.
pub fn cross(p: &mut Painter, ptr: &Pointer, r: RectF, size: f32) {
    let look = ptr.look(r);
    if look != Look::Idle {
        p.circle(r.x + r.w / 2.0, r.y + r.h / 2.0, r.h.min(r.w) / 2.0 - 3.0, lit(0x10, look));
    }
    p.icon('\u{E711}', r, size, faint(if look == Look::Idle { 0xA8 } else { 0xFF }));
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: RectF = RectF { x: 10.0, y: 10.0, w: 40.0, h: 20.0 };

    #[test]
    fn a_switch_slides_quickly_then_eases_into_place() {
        assert_eq!(slide(0), 0.0);
        assert_eq!(slide(SWITCH_MS), 1.0);
        assert_eq!(slide(SWITCH_MS * 4), 1.0);
        assert!(slide(SWITCH_MS / 2) > 0.7, "most of the way by halfway");
        let steps: Vec<f32> = (0..=SWITCH_MS).map(slide).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0]), "never slides back");
    }

    #[test]
    fn a_switch_knob_travels_from_the_left_end_to_the_right() {
        let track = RectF { x: 0.0, y: 0.0, w: SWITCH_W, h: SWITCH_H };
        let (off, _) = knob(track, 0.0, Look::Idle);
        let (on, kr) = knob(track, 1.0, Look::Idle);
        let (half, _) = knob(track, 0.5, Look::Idle);
        let r = SWITCH_H / 2.0;
        assert_eq!(off.x, r - off.w / 2.0, "off: centred on the left end");
        assert_eq!(on.x + on.w, SWITCH_W - r + kr, "on: centred on the right end");
        assert!(off.x < half.x && half.x < on.x);
        // Windows' knob is the same size at either end, bigger under the pointer.
        assert_eq!(off.w, on.w);
        assert!(knob(track, 0.0, Look::Hover).0.w > off.w);
    }

    #[test]
    fn a_chosen_cards_tick_sits_halfway_down_at_its_end() {
        let card = RectF { x: 0.0, y: 100.0, w: 240.0, h: 48.0 };
        let t = tick_cell(card);
        assert_eq!(t.y + t.h / 2.0, card.y + card.h / 2.0);
        assert!(t.x + t.w <= card.x + card.w);
    }

    #[test]
    fn a_control_lights_under_the_pointer_and_dims_while_pressed() {
        assert_eq!(Pointer::default().look(R), Look::Idle);
        assert_eq!(Pointer { at: Some((5.0, 15.0)), down: false }.look(R), Look::Idle);
        assert_eq!(Pointer { at: Some((5.0, 15.0)), down: true }.look(R), Look::Idle);
        assert_eq!(Pointer { at: Some((30.0, 15.0)), down: false }.look(R), Look::Hover);
        assert_eq!(Pointer { at: Some((30.0, 15.0)), down: true }.look(R), Look::Pressed);
        // The edges count, as they do for a press.
        assert_eq!(Pointer { at: Some((50.0, 30.0)), down: false }.look(R), Look::Hover);
    }
}
