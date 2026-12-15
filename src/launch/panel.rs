//! A tile for every app of the Quick launch tab; a greyed one for those not
//! found on this PC.

use super::{State, Tile, looking};
use crate::config::Rgba;
use crate::events::AppEvent;
use crate::i18n::tr;
use crate::layout::RectF;
use crate::panels::{Ctx, Panel, PanelId};
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};

const MAX_COLUMNS: usize = 7;
/// Fewer columns than this would not give names much more room.
const MIN_COLUMNS: usize = 4;
const GAP: f32 = 6.0;
/// Room a name leaves on the sides of its tile.
const NAME_PAD: f32 = 8.0;
const RADIUS: f32 = 16.0;
const TILE_ALPHA: u8 = 0x12;
/// A tile whose app is not there.
const MISSING_ALPHA: u8 = 0x07;
const LOGO: f32 = 30.0;
const LABEL_H: f32 = 16.0;
const NOTE_H: f32 = 13.0;
/// Between a logo and its name.
const SPACE: f32 = 10.0;

/// An app's tile until its icon is read.
const GLYPH_APP: char = '\u{E71D}';
/// The tile that opens the tab's page in Settings.
const GLYPH_ADD: char = '\u{E710}';

#[derive(Default)]
pub struct LaunchPanel {
    tiles: Vec<Tile>,
    /// Made-up icons by target, for pictures.
    #[cfg(test)]
    made_up: Vec<(String, windows::Win32::Graphics::Direct2D::ID2D1Bitmap1)>,
}

impl LaunchPanel {
    /// Whether the + tile shows: while another app fits.
    fn adds(&self) -> bool {
        self.tiles.len() < super::MAX_TILES
    }

    fn icon_of(&self, state: &State) -> Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1> {
        let State::Opens(target) = state else { return None };
        #[cfg(test)]
        if let Some((_, b)) = self.made_up.iter().find(|(t, _)| t == target) {
            return Some(b.clone());
        }
        crate::ui::app_icons::get(target)
    }
}

/// As many columns as there are tiles, up to seven, but fewer when the
/// widest name would not fit; past four, a name is cut short instead.
fn columns(n: usize, widest: f32, width: f32) -> usize {
    let most = n.clamp(1, MAX_COLUMNS);
    let fits = |c: usize| (width - GAP * (c - 1) as f32) / c as f32 >= widest + NAME_PAD;
    (MIN_COLUMNS.min(most)..=most).rev().find(|c| fits(*c)).unwrap_or(MIN_COLUMNS.min(most))
}

/// Tile number `i` in `cols` columns; the rows share the height.
fn tile(i: usize, n: usize, cols: usize, area: RectF) -> RectF {
    let rows = n.div_ceil(cols).max(1);
    let w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
    let h = (area.h - GAP * (rows - 1) as f32) / rows as f32;
    RectF { x: area.x + (i % cols) as f32 * (w + GAP), y: area.y + (i / cols) as f32 * (h + GAP), w, h }
}

impl Panel for LaunchPanel {
    fn id(&self) -> PanelId {
        PanelId::Launch
    }

    fn on_open(&mut self, ctx: &mut Ctx) {
        self.tiles = looking(&ctx.cfg.launch.apps);
        if !self.tiles.is_empty() {
            crate::ui::app_icons::start(ctx.tx.clone());
            super::look(ctx.cfg.launch.apps.clone(), ctx.tx.clone());
        }
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {}

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let name = TextStyle { size: 11.0, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() };
        let dim = TextStyle { color: theme.subtext, ..name.clone() };
        let note = TextStyle { size: 10.0, weight: 400, ..dim.clone() };
        let n = self.tiles.len() + usize::from(self.adds());
        let widest = self.tiles.iter().map(|t| p.text_width(&t.name, &name)).fold(p.text_width(tr("Add"), &name), f32::max);
        let cols = columns(n, widest, area.w);
        for (i, t) in self.tiles.iter().enumerate() {
            let r = tile(i, n, cols, area);
            let missing = t.state == State::Missing;
            let alpha = if missing { MISSING_ALPHA } else { TILE_ALPHA };
            p.round_rect(r, RADIUS, Rgba(theme.text.0, theme.text.1, theme.text.2, alpha));
            if missing {
                // Its name and why it does nothing, where the icon would be.
                let y = r.y + (r.h - LABEL_H - NOTE_H) / 2.0;
                p.text(&t.name, RectF { y, h: LABEL_H, ..r }, &dim);
                p.text(tr("Not on this PC"), RectF { y: y + LABEL_H, h: NOTE_H, ..r }, &note);
                continue;
            }
            let y = r.y + (r.h - LOGO - SPACE - LABEL_H) / 2.0;
            let logo = RectF { x: r.x + (r.w - LOGO) / 2.0, y, w: LOGO, h: LOGO };
            match self.icon_of(&t.state) {
                Some(bmp) => p.scaled_image(&bmp, logo),
                None => p.icon(GLYPH_APP, logo, 22.0, theme.subtext),
            }
            p.text(&t.name, RectF { y: y + LOGO + SPACE, h: LABEL_H, ..r }, &name);
            if matches!(t.state, State::Opens(_)) {
                hits.push(HitRegion { rect: r, action: Action::Launch(i), drag: false });
            }
        }
        if self.adds() {
            let r = tile(n - 1, n, cols, area);
            p.round_rect(r, RADIUS, Rgba(theme.text.0, theme.text.1, theme.text.2, MISSING_ALPHA));
            let y = r.y + (r.h - LOGO - SPACE - LABEL_H) / 2.0;
            p.icon(GLYPH_ADD, RectF { x: r.x + (r.w - LOGO) / 2.0, y, w: LOGO, h: LOGO }, 18.0, theme.subtext);
            p.text(tr("Add"), RectF { y: y + LOGO + SPACE, h: LABEL_H, ..r }, &dim);
            hits.push(HitRegion { rect: r, action: Action::LaunchAdd, drag: false });
        }
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        if let Action::LaunchAdd = a {
            ctx.tx.send(AppEvent::OpenSettingsAt(k!("Quick launch")));
            ctx.tx.send(AppEvent::CloseIsland);
            return false;
        }
        if let Action::Launch(i) = a
            && let Some(Tile { state: State::Opens(target), .. }) = self.tiles.get(*i)
        {
            if !crate::taskbar::pins::invoke_item(target) {
                crate::log::debug("launch: the app did not start");
            }
            ctx.tx.send(AppEvent::CloseIsland);
        }
        false
    }

    fn on_event(&mut self, e: &AppEvent, _ctx: &mut Ctx) -> bool {
        self.take(e)
    }
}

impl LaunchPanel {
    /// Takes the found apps; whether to draw again.
    fn take(&mut self, e: &AppEvent) -> bool {
        if let AppEvent::Launch(tiles) = e {
            self.tiles = tiles.clone();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::LaunchItem;

    /// The usual list, as on a PC that has all but two of them.
    fn panel() -> LaunchPanel {
        let items: Vec<LaunchItem> = super::super::DEFAULT_APPS.iter().map(|n| LaunchItem::Name(n.to_string())).collect();
        let apps: Vec<(String, String)> =
            super::super::DEFAULT_APPS.iter().filter(|n| !matches!(**n, "TairaDPI" | "Arduino IDE")).map(|n| (n.to_string(), format!("Made.Up.{}", n.replace(' ', "")))).collect();
        LaunchPanel { tiles: super::super::resolve(&items, &apps, |_| false), made_up: Vec::new() }
    }

    fn with_icons(mut panel: LaunchPanel, p: &mut Painter) -> LaunchPanel {
        let looks = [
            ('\u{E99A}', Rgba(0xD9, 0x77, 0x57, 0xFF)),
            ('\u{E8BD}', Rgba(0x10, 0xA3, 0x7F, 0xFF)),
            ('\u{E717}', Rgba(0x25, 0xD3, 0x66, 0xFF)),
            ('\u{E774}', Rgba(0x4A, 0x6C, 0xF7, 0xFF)),
            ('\u{E8D6}', Rgba(0xF0, 0x2E, 0x2E, 0xFF)),
            ('\u{E943}', Rgba(0x00, 0x7A, 0xCC, 0xFF)),
            ('\u{E756}', Rgba(0x2B, 0x2B, 0x40, 0xFF)),
            ('\u{E950}', Rgba(0x00, 0x97, 0x9D, 0xFF)),
            ('\u{E8F2}', Rgba(0x58, 0x65, 0xF2, 0xFF)),
        ];
        for (t, (glyph, c)) in panel.tiles.clone().iter().zip(looks) {
            if let State::Opens(target) = &t.state {
                panel.made_up.push((target.clone(), crate::ui::painter::shot::app_icon(p, 64, glyph, c)));
            }
        }
        panel
    }

    #[test]
    fn only_apps_that_are_there_can_be_clicked_and_every_name_fits_at_the_narrowest() {
        // The narrowest island, less its shoulders.
        let area = RectF { x: 0.0, y: 0.0, w: 496.0, h: 202.0 };
        let mut hits = Vec::new();
        crate::ui::painter::shot::take("launch", 496, 202, |p| {
            let mut panel = panel();
            panel.draw(p, area, &mut hits);
        });
        assert_eq!(hits.len(), super::super::DEFAULT_APPS.len() - 2 + 1, "and the + tile");
        let (add, apps) = hits.split_last().unwrap();
        assert!(apps.iter().all(|h| matches!(h.action, Action::Launch(_))));
        assert_eq!(add.action, Action::LaunchAdd);
        let st = TextStyle { size: 11.0, weight: 600, ..TextStyle::default() };
        crate::ui::painter::shot::take("launch-names", 496, 202, |p| {
            for h in &hits {
                let Action::Launch(i) = h.action else { continue };
                let name = &panel().tiles[i].name;
                assert!(p.text_width(name, &st) + NAME_PAD <= h.rect.w, "{name}");
            }
        });
        let last = hits.last().unwrap().rect;
        assert!(last.x + last.w <= area.w + 0.01 && last.y + last.h <= area.h + 0.01);
    }

    #[test]
    fn the_plus_tile_shows_while_another_app_fits_and_alone_when_there_are_none() {
        let full = LaunchPanel { tiles: vec![Tile { name: "A".into(), state: State::Missing }; super::super::MAX_TILES], made_up: Vec::new() };
        assert!(!full.adds());
        let mut empty = LaunchPanel::default();
        assert!(empty.adds());
        let mut hits = Vec::new();
        crate::ui::painter::shot::take("launch-empty", 496, 202, |p| empty.draw(p, RectF { x: 0.0, y: 0.0, w: 496.0, h: 202.0 }, &mut hits));
        assert_eq!(hits.iter().map(|h| h.action.clone()).collect::<Vec<_>>(), [Action::LaunchAdd]);
    }

    #[test]
    fn columns_give_way_to_long_names_down_to_four() {
        assert_eq!(columns(9, 40.0, 600.0), 7);
        assert_eq!(columns(3, 40.0, 600.0), 3);
        assert_eq!(columns(9, 100.0, 600.0), 5);
        assert_eq!(columns(9, 400.0, 600.0), 4);
        assert_eq!(columns(2, 400.0, 600.0), 2);
        assert_eq!(columns(0, 0.0, 600.0), 1);
    }

    #[test]
    fn the_answer_from_the_thread_takes_the_place_of_the_waiting_tiles() {
        let mut panel = LaunchPanel { tiles: looking(&[LaunchItem::Name("Claude".into())]), made_up: Vec::new() };
        assert_eq!(panel.tiles[0].state, State::Looking);
        let found = vec![Tile { name: "Claude".into(), state: State::Opens(r"shell:AppsFolder\Claude_x!Claude".into()) }];
        assert!(panel.take(&AppEvent::Launch(found.clone())));
        assert_eq!(panel.tiles, found);
    }

    #[test]
    #[ignore = "a picture for the README"]
    fn picture_launch() {
        crate::ui::painter::shot::tab(PanelId::Launch, |p, area, hits| with_icons(panel(), p).draw(p, area, hits));
    }
}
