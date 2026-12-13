//! Draws box-drawing and block characters as shapes.
//!
//! A font's glyphs for these characters rarely fill the cell exactly, which
//! leaves gaps in the borders and bars that programs build from them. Drawing
//! them as rectangles sized to the cell makes them join.

use gtk::prelude::*;
use gtk::{gdk, graphene};

/// No line on this arm.
const N: u8 = 0;
/// A light line.
const L: u8 = 1;
/// A heavy line.
const H: u8 = 2;
/// Not drawn here. The font draws it.
const SKIP: [u8; 4] = [9, 9, 9, 9];

/// The arms of each character from U+2500 to U+257F, as the weight of the
/// line going left, right, up, and down from the cell's center.
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = [
    // U+2500
    [L, L, N, N], [H, H, N, N], [N, N, L, L], [N, N, H, H],
    [L, L, N, N], [H, H, N, N], [N, N, L, L], [N, N, H, H],
    [L, L, N, N], [H, H, N, N], [N, N, L, L], [N, N, H, H],
    [N, L, N, L], [N, H, N, L], [N, L, N, H], [N, H, N, H],
    // U+2510
    [L, N, N, L], [H, N, N, L], [L, N, N, H], [H, N, N, H],
    [N, L, L, N], [N, H, L, N], [N, L, H, N], [N, H, H, N],
    [L, N, L, N], [H, N, L, N], [L, N, H, N], [H, N, H, N],
    [N, L, L, L], [N, H, L, L], [N, L, H, L], [N, L, L, H],
    // U+2520
    [N, L, H, H], [N, H, H, L], [N, H, L, H], [N, H, H, H],
    [L, N, L, L], [H, N, L, L], [L, N, H, L], [L, N, L, H],
    [L, N, H, H], [H, N, H, L], [H, N, L, H], [H, N, H, H],
    [L, L, N, L], [H, L, N, L], [L, H, N, L], [H, H, N, L],
    // U+2530
    [L, L, N, H], [H, L, N, H], [L, H, N, H], [H, H, N, H],
    [L, L, L, N], [H, L, L, N], [L, H, L, N], [H, H, L, N],
    [L, L, H, N], [H, L, H, N], [L, H, H, N], [H, H, H, N],
    [L, L, L, L], [H, L, L, L], [L, H, L, L], [H, H, L, L],
    // U+2540
    [L, L, H, L], [L, L, L, H], [L, L, H, H], [H, L, H, L],
    [L, H, H, L], [H, L, L, H], [L, H, L, H], [H, H, H, L],
    [H, H, L, H], [H, L, H, H], [L, H, H, H], [H, H, H, H],
    [L, L, N, N], [H, H, N, N], [N, N, L, L], [N, N, H, H],
    // U+2550: double lines, left to the font.
    SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP,
    SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP,
    // U+2560
    SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP, SKIP,
    SKIP, SKIP, SKIP, SKIP, SKIP,
    // U+256D: rounded corners, drawn square.
    [N, L, N, L], [L, N, N, L], [L, N, L, N],
    // U+2570
    [N, L, L, N],
    // U+2571: diagonals, left to the font.
    SKIP, SKIP, SKIP,
    [L, N, N, N], [N, N, L, N], [N, L, N, N], [N, N, N, L],
    [H, N, N, N], [N, N, H, N], [N, H, N, N], [N, N, N, H],
    [L, H, N, N], [N, N, L, H], [H, L, N, N], [N, N, H, L],
];

/// Whether [`draw`] draws `character` itself.
#[cfg(test)]
fn handles(character: char) -> bool {
    match character as u32 {
        code @ 0x2500..=0x257f => ARMS[(code - 0x2500) as usize] != SKIP,
        0x2580..=0x259f => true,
        _ => false,
    }
}

/// Draws `character` in the cell at `x` of a row, `width` by `height` in
/// size. Returns false for a character it doesn't draw.
pub fn draw(snapshot: &gtk::Snapshot, character: char, x: f32, width: f32, height: f32, color: &gdk::RGBA) -> bool {
    let code = character as u32;
    let fill = |x: f32, y: f32, w: f32, h: f32, color: &gdk::RGBA| {
        if w > 0.0 && h > 0.0 {
            snapshot.append_color(color, &graphene::Rect::new(x, y, w, h));
        }
    };

    match code {
        0x2500..=0x257f => {
            let [left, right, up, down] = ARMS[(code - 0x2500) as usize];
            if left > H {
                return false;
            }
            let light = (width / 8.0).round().max(1.0);
            let thickness = |weight: u8| if weight == H { light * 2.0 } else { light };
            let center_x = x + (width / 2.0).floor();
            let center_y = (height / 2.0).floor();
            // Each arm reaches past the center by half the thickness of the
            // lines it meets, so corners are filled.
            let reach_x = [up, down]
                .into_iter()
                .filter(|&arm| arm != N)
                .map(thickness)
                .fold(0.0, f32::max)
                / 2.0;
            let reach_y = [left, right]
                .into_iter()
                .filter(|&arm| arm != N)
                .map(thickness)
                .fold(0.0, f32::max)
                / 2.0;
            // And a little past the cell's edge, so that neighbors join
            // without a seam where the cell width is a fraction of a pixel.
            const OVERLAP: f32 = 0.3;
            if left != N {
                let t = thickness(left);
                fill(
                    x - OVERLAP,
                    center_y - t / 2.0,
                    center_x - x + OVERLAP + reach_x,
                    t,
                    color,
                );
            }
            if right != N {
                let t = thickness(right);
                fill(
                    center_x - reach_x,
                    center_y - t / 2.0,
                    x + width - center_x + reach_x + OVERLAP,
                    t,
                    color,
                );
            }
            if up != N {
                let t = thickness(up);
                fill(center_x - t / 2.0, 0.0, t, center_y + reach_y, color);
            }
            if down != N {
                let t = thickness(down);
                fill(
                    center_x - t / 2.0,
                    center_y - reach_y,
                    t,
                    height - center_y + reach_y,
                    color,
                );
            }
            true
        }
        // Upper half.
        0x2580 => {
            fill(x, 0.0, width, height / 2.0, color);
            true
        }
        // Lower one eighth through full block.
        0x2581..=0x2588 => {
            let eighths = (code - 0x2580) as f32;
            let h = (height * eighths / 8.0).round();
            fill(x, height - h, width, h, color);
            true
        }
        // Left seven eighths down to one eighth.
        0x2589..=0x258f => {
            let eighths = (0x2590 - code) as f32;
            fill(x, 0.0, width * eighths / 8.0, height, color);
            true
        }
        // Right half.
        0x2590 => {
            fill(x + width / 2.0, 0.0, width / 2.0, height, color);
            true
        }
        // Light, medium, and dark shade.
        0x2591..=0x2593 => {
            let alpha = (code - 0x2590) as f32 * 0.25;
            let shade = gdk::RGBA::new(color.red(), color.green(), color.blue(), color.alpha() * alpha);
            fill(x, 0.0, width, height, &shade);
            true
        }
        // Upper one eighth.
        0x2594 => {
            fill(x, 0.0, width, (height / 8.0).round().max(1.0), color);
            true
        }
        // Right one eighth.
        0x2595 => {
            let w = (width / 8.0).max(1.0);
            fill(x + width - w, 0.0, w, height, color);
            true
        }
        // Quadrants.
        0x2596..=0x259f => {
            const UPPER_LEFT: u8 = 1;
            const UPPER_RIGHT: u8 = 2;
            const LOWER_LEFT: u8 = 4;
            const LOWER_RIGHT: u8 = 8;
            let quadrants = match code {
                0x2596 => LOWER_LEFT,
                0x2597 => LOWER_RIGHT,
                0x2598 => UPPER_LEFT,
                0x2599 => UPPER_LEFT | LOWER_LEFT | LOWER_RIGHT,
                0x259a => UPPER_LEFT | LOWER_RIGHT,
                0x259b => UPPER_LEFT | UPPER_RIGHT | LOWER_LEFT,
                0x259c => UPPER_LEFT | UPPER_RIGHT | LOWER_RIGHT,
                0x259d => UPPER_RIGHT,
                0x259e => UPPER_RIGHT | LOWER_LEFT,
                _ => UPPER_RIGHT | LOWER_LEFT | LOWER_RIGHT,
            };
            let (half_w, half_h) = (width / 2.0, (height / 2.0).round());
            if quadrants & UPPER_LEFT != 0 {
                fill(x, 0.0, half_w, half_h, color);
            }
            if quadrants & UPPER_RIGHT != 0 {
                fill(x + half_w, 0.0, half_w, half_h, color);
            }
            if quadrants & LOWER_LEFT != 0 {
                fill(x, half_h, half_w, height - half_h, color);
            }
            if quadrants & LOWER_RIGHT != 0 {
                fill(x + half_w, half_h, half_w, height - half_h, color);
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_covers_the_block() {
        // U+2500 through U+257F is 128 characters.
        assert_eq!(ARMS.len(), 128);
        assert_eq!(ARMS[0x00], [L, L, N, N]); // ─
        assert_eq!(ARMS[0x02], [N, N, L, L]); // │
        assert_eq!(ARMS[0x0c], [N, L, N, L]); // ┌
        assert_eq!(ARMS[0x18], [L, N, L, N]); // ┘
        assert_eq!(ARMS[0x3c], [L, L, L, L]); // ┼
        assert_eq!(ARMS[0x4b], [H, H, H, H]); // ╋
        assert_eq!(ARMS[0x6d], [N, L, N, L]); // ╭
        assert_eq!(ARMS[0x70], [N, L, L, N]); // ╰
        assert_eq!(ARMS[0x74], [L, N, N, N]); // ╴
        assert_eq!(ARMS[0x7f], [N, N, H, L]); // ╿
    }

    #[test]
    fn leaves_double_lines_to_the_font() {
        assert!(handles('─'));
        assert!(handles('╯'));
        assert!(handles('█'));
        assert!(handles('▟'));
        assert!(!handles('═'));
        assert!(!handles('╱'));
        assert!(!handles('a'));
    }
}
