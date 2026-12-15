//! The closed island's "lens": a small round camera at its right end, as on
//! a phone's island (`[island] idle = "lens"`). Only a drawing.

use crate::config::Rgba;
use crate::layout::RectF;
use crate::ui::painter::Painter;

/// The lens and its ring, as parts of the island's height.
const RING: f32 = 0.30;
const GLASS: f32 = 0.22;

/// Where the lens sits in `area`: its centre and the ring's radius. It is
/// concentric with the pill's round right end.
pub fn place(area: RectF) -> (f32, f32, f32) {
    let r = area.h / 2.0;
    (area.x + area.w - r, area.y + r, area.h * RING)
}

/// Draws the lens in `area`; returns the width it takes from the right.
pub fn draw(p: &mut Painter, area: RectF) -> f32 {
    let (cx, cy, ring) = place(area);
    p.circle(cx, cy, ring, Rgba(0x1E, 0x22, 0x2E, 0xFF));
    p.circle(cx, cy, area.h * GLASS, Rgba(0x07, 0x08, 0x0D, 0xFF));
    p.circle(cx, cy, area.h * 0.09, Rgba(0x18, 0x22, 0x46, 0xFF));
    // A small glint up and to the left.
    let g = area.h * 0.07;
    p.circle(cx - g * 1.4, cy - g * 1.4, g * 0.7, Rgba(0x8C, 0xA6, 0xFF, 0x80));
    area.h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lens_sits_in_the_pills_round_right_end() {
        let area = RectF { x: 12.0, y: 0.0, w: 176.0, h: 34.0 };
        let (cx, cy, r) = place(area);
        assert_eq!((cx, cy), (171.0, 17.0));
        assert!(cx + r < area.x + area.w && cy - r > 0.0 && cy + r < area.h, "inside the pill");
    }

    #[test]
    #[ignore = "draws pictures"]
    fn picture_closed_island_with_a_lens() {
        use crate::ui::painter::shot;
        shot::take("island-lens", 200, 34, |p| {
            p.round_rect(RectF { x: 0.0, y: 0.0, w: 200.0, h: 34.0 }, 17.0, Rgba(0, 0, 0, 0xFF));
            draw(p, RectF { x: 0.0, y: 0.0, w: 200.0, h: 34.0 });
        });
    }
}
