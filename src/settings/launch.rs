//! Settings' Quick launch page: the tab's apps, each taken away by its ×,
//! and the apps on this PC to add, filed by their first letter (Settings
//! has no typing, and a PC lists a few hundred).

use std::sync::atomic::{AtomicU32, Ordering};

use super::apps::{self, BOTTOM, GAP, LINE_H, TOP, chip_at, grid_h, note};
use super::widgets::{self, INSET, Pointer};
use crate::config::Config;
use crate::i18n::tr;
use crate::launch::{self, State};
use crate::layout::RectF;
use crate::ui::painter::Painter;

/// What a press does here.
#[derive(Clone, Debug, PartialEq)]
pub enum LaunchHit {
    /// Takes the app number `n` out of the tab.
    Remove(usize),
    /// Shows the apps under this letter.
    Letter(char),
    /// Adds the app Start lists as (name, AppUserModelID).
    Add(String, String),
}

/// The letter whose apps show (0: the first there is). Kept here, as the
/// card's height is asked for without the window.
static LETTER: AtomicU32 = AtomicU32::new(0);

pub fn choose(letter: char) {
    LETTER.store(letter as u32, Ordering::Relaxed);
}

fn chosen() -> Option<char> {
    char::from_u32(LETTER.load(Ordering::Relaxed)).filter(|c| *c != '\0')
}

const LETTER_W: f32 = 34.0;
const LETTER_H: f32 = 30.0;
const LETTER_GAP: f32 = 6.0;

// --- The tab's apps -----------------------------------------------------

pub fn mine_height(cfg: &Config, w: f32) -> f32 {
    let n = cfg.launch.apps.len();
    TOP + if n == 0 { LINE_H } else { grid_h(n, w) } + BOTTOM
}

/// Each app with ×; one this PC hasn't got says so.
pub fn draw_mine(p: &mut Painter, ptr: &Pointer, r: RectF, cfg: &Config, hits: &mut Vec<(RectF, LaunchHit)>) {
    let top = r.y + TOP;
    let items = &cfg.launch.apps;
    if items.is_empty() {
        note(p, r, top, tr("None yet: add some below."));
        return;
    }
    let found = apps::list().map(|list| launch::resolve(items, &list, |p| std::path::Path::new(p).is_file()));
    for (i, item) in items.iter().enumerate() {
        let chip = chip_at(r, top, i);
        let missing = found.as_ref().and_then(|t| t.get(i)).is_some_and(|t| t.state == State::Missing);
        let sub = missing.then(|| tr("Not on this PC"));
        widgets::own_chip(p, ptr, chip, item.name(), sub);
        let x = RectF { x: chip.x + chip.w - 30.0, w: 26.0, ..chip };
        widgets::cross(p, ptr, x, 9.0);
        hits.push((x, LaunchHit::Remove(i)));
    }
}

// --- Adding ---------------------------------------------------------------

/// What the adding card shows: letters and apps, or a line saying why not.
enum Part {
    Apps { letters: Vec<char>, chosen: char, apps: Vec<(String, String)> },
    Words(&'static str),
}

fn part(cfg: &Config, letter: Option<char>) -> Part {
    if !launch::has_room(&cfg.launch.apps) {
        return Part::Words(k!("Quick launch is full: remove one to add another."));
    }
    let Some(list) = apps::list() else { return Part::Words(k!("Looking for apps on this PC\u{2026}")) };
    let can = launch::addable(&list, &cfg.launch.apps);
    let letters = launch::letters(&can);
    let Some(&first) = letters.first() else { return Part::Words(k!("Every app on this PC is in Quick launch already.")) };
    let chosen = letter.filter(|l| letters.contains(l)).unwrap_or(first);
    let apps = can.into_iter().filter(|(n, _)| launch::letter_of(n) == chosen).cloned().collect();
    Part::Apps { letters, chosen, apps }
}

fn letters_in_row(w: f32) -> usize {
    ((w - 2.0 * INSET + LETTER_GAP) / (LETTER_W + LETTER_GAP)).max(1.0) as usize
}

fn letter_at(r: RectF, top: f32, i: usize) -> RectF {
    let n = letters_in_row(r.w);
    RectF { x: r.x + INSET + (i % n) as f32 * (LETTER_W + LETTER_GAP), y: top + (i / n) as f32 * (LETTER_H + LETTER_GAP), w: LETTER_W, h: LETTER_H }
}

fn letters_h(count: usize, w: f32) -> f32 {
    count.div_ceil(letters_in_row(w)) as f32 * (LETTER_H + LETTER_GAP) - LETTER_GAP
}

pub fn add_height(cfg: &Config, w: f32) -> f32 {
    let body = match part(cfg, chosen()) {
        Part::Apps { letters, apps, .. } => letters_h(letters.len(), w) + GAP + grid_h(apps.len(), w),
        Part::Words(_) => LINE_H,
    };
    TOP + body + BOTTOM
}

/// The letters, the chosen one lit, then its apps to click.
pub fn draw_add(p: &mut Painter, ptr: &Pointer, r: RectF, cfg: &Config, hits: &mut Vec<(RectF, LaunchHit)>) {
    let top = r.y + TOP;
    match part(cfg, chosen()) {
        Part::Words(w) => note(p, r, top, tr(w)),
        Part::Apps { letters, chosen, apps } => {
            for (i, l) in letters.iter().enumerate() {
                let b = letter_at(r, top, i);
                widgets::key(p, ptr, b, &l.to_string(), *l == chosen);
                hits.push((b, LaunchHit::Letter(*l)));
            }
            let under = top + letters_h(letters.len(), r.w) + GAP;
            for (i, (name, id)) in apps.iter().enumerate() {
                let chip = chip_at(r, under, i);
                widgets::chip(p, ptr, chip, name, Some(tr("Click to add")), false);
                hits.push((chip, LaunchHit::Add(name.clone(), id.clone())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_stay_inside_the_card_and_wrap() {
        let r = RectF { x: 0.0, y: 0.0, w: 520.0, h: 400.0 };
        let n = letters_in_row(r.w);
        assert!(n >= 10);
        for i in 0..30 {
            let b = letter_at(r, 0.0, i);
            assert!(b.x >= INSET - 0.01 && b.x + b.w <= r.w - INSET + 0.01, "{i}");
        }
        assert_eq!(letter_at(r, 0.0, n).y, LETTER_H + LETTER_GAP, "the next row");
        assert_eq!(letters_h(n, r.w), LETTER_H);
    }

    #[test]
    fn the_list_of_ones_own_grows_with_it_and_has_a_line_when_empty() {
        let mut cfg = Config::default();
        cfg.launch.apps.clear();
        let empty = mine_height(&cfg, 600.0);
        assert_eq!(empty, TOP + LINE_H + BOTTOM);
        cfg.launch.apps = Config::default().launch.apps;
        assert!(mine_height(&cfg, 600.0) > empty);
    }
}
