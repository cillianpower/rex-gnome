//! How the cursor goes from one cell to the next, and the trail that it leaves.

use ghostty_vt::Rgb;
use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

/// How long the cursor takes to the next cell, in seconds. The echo of a key
/// has to look as if it came at once, so this is short.
const GLIDE_TIME: f64 = 0.09;

/// How long a trail shows, in seconds.
const TRAIL_TIME: f64 = 0.28;

/// The time given to the first frame of a move, in microseconds. The clock
/// says nothing about it, because no frame came before.
const FIRST_FRAME: i64 = 16_667;

/// How wide the end of a tapered trail is, as a share of the cursor.
const TAPER: f32 = 0.15;

/// A rectangle as x, y, width, and height, in pixels.
pub type Area = [f32; 4];

/// The trail that the cursor leaves when it moves. The names are those of the
/// settings of Rex for Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trail {
    /// The cursor itself stretches, and its end catches up.
    Warp,
    /// A band over the whole way fades.
    Sweep,
    /// A tail that gets thin.
    Comet,
    /// A tail of fire, a tapered one, or only its glow.
    Blaze,
    BlazeTapered,
    BlazeGlow,
    /// A band in the colors of the rainbow, or in two of the theme's.
    Rainbow,
    Gradient,
    /// A tail of ice.
    Frozen,
}

impl Trail {
    pub const CHOICES: &[(&str, &str)] = &[
        ("warp", "Warp"),
        ("sweep", "Sweep"),
        ("comet", "Comet"),
        ("blaze", "Blaze"),
        ("blaze_tapered", "Blaze Tapered"),
        ("blaze_no_trail", "Blaze No Trail"),
        ("rainbow", "Rainbow"),
        ("gradient", "Gradient"),
        ("frozen", "Frozen"),
    ];

    pub fn from_name(name: &str) -> Self {
        match name {
            "sweep" => Self::Sweep,
            "comet" => Self::Comet,
            "blaze" => Self::Blaze,
            "blaze_tapered" => Self::BlazeTapered,
            "blaze_no_trail" => Self::BlazeGlow,
            "rainbow" => Self::Rainbow,
            "gradient" => Self::Gradient,
            "frozen" => Self::Frozen,
            _ => Self::Warp,
        }
    }

    /// The colors from the trail's end to the cursor, and how strong each is.
    fn paint(self, cursor: Rgb, palette: &[Rgb]) -> Vec<(Rgb, f32)> {
        let (magenta, blue, cyan) = (palette[5], palette[4], palette[6]);
        match self {
            Self::Warp => vec![(cursor, 1.0), (cursor, 1.0)],
            Self::Sweep => vec![(cursor, 0.15), (cursor, 0.5)],
            Self::Comet => vec![(cursor, 0.0), (cursor, 0.7)],
            Self::Blaze | Self::BlazeTapered => vec![(EMBER, 0.0), (FLAME, 0.55), (SPARK, 0.8)],
            Self::BlazeGlow => Vec::new(),
            Self::Rainbow => [
                Rgb::new(235, 80, 80),
                Rgb::new(240, 160, 60),
                Rgb::new(230, 215, 80),
                Rgb::new(90, 200, 110),
                Rgb::new(80, 150, 240),
                Rgb::new(170, 110, 230),
            ]
            .map(|color| (color, 0.6))
            .to_vec(),
            Self::Gradient => vec![(magenta, 0.15), (blue, 0.65)],
            Self::Frozen => vec![
                (cyan, 0.0),
                (crate::theme::mix(cyan, Rgb::new(255, 255, 255), 0.6), 0.75),
            ],
        }
    }

    fn is_tapered(self) -> bool {
        matches!(self, Self::Comet | Self::BlazeTapered | Self::Frozen)
    }

    /// Whether the trail's end stays where the cursor was, and the trail only
    /// fades.
    fn stays(self) -> bool {
        matches!(self, Self::Sweep | Self::Rainbow | Self::Gradient)
    }

    /// The light around the cursor while the trail shows.
    fn glow(self, palette: &[Rgb]) -> Option<Rgb> {
        match self {
            Self::Blaze | Self::BlazeTapered | Self::BlazeGlow => Some(FLAME),
            Self::Frozen => Some(palette[6]),
            _ => None,
        }
    }
}

const EMBER: Rgb = Rgb::new(190, 45, 15);
const FLAME: Rgb = Rgb::new(255, 125, 30);
const SPARK: Rgb = Rgb::new(255, 215, 110);

/// The way of the cursor from one cell to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    from: Area,
    to: Area,
    /// When it began, in microseconds.
    began: i64,
    /// Whether the cursor shows on the way, or is at the end at once with
    /// only its trail behind it.
    glides: bool,
}

impl Way {
    /// A cursor that is where it should be.
    pub fn at_rest(at: Area) -> Self {
        Self {
            from: at,
            to: at,
            began: 0,
            glides: false,
        }
    }

    /// The way to the next cell, from where the cursor shows now.
    pub fn go(self, to: Area, now: i64, glides: bool) -> Self {
        Self {
            from: self.area(now),
            to,
            began: now - FIRST_FRAME,
            glides,
        }
    }

    pub fn ends_at(self, at: Area) -> bool {
        self.to == at
    }

    fn share(self, now: i64, time: f64) -> f32 {
        let gone = now.saturating_sub(self.began) as f64 / 1_000_000.0;
        (gone / time).clamp(0.0, 1.0) as f32
    }

    /// Where the cursor is.
    pub fn area(self, now: i64) -> Area {
        if !self.glides {
            return self.to;
        }
        mix(self.from, self.to, slow_down(self.share(now, GLIDE_TIME)))
    }

    /// Whether neither the cursor nor a trail moves any more.
    pub fn is_over(self, now: i64) -> bool {
        self.from == self.to || self.share(now, TRAIL_TIME.max(GLIDE_TIME)) >= 1.0
    }

    /// Whether the cursor went further than typing takes it. A trail behind
    /// each letter would only flicker.
    fn is_jump(self) -> bool {
        let [x, y, width, _] = self.from;
        (self.to[1] - y).abs() > 0.5 || (self.to[0] - x).abs() > width.max(self.to[2]) * 1.5
    }

    /// Draws the trail behind a cursor that is at `head`. `shape` makes a
    /// cell's area the cursor's, for a bar or an underline.
    pub fn draw_trail(
        self,
        snapshot: &gtk::Snapshot,
        trail: Trail,
        now: i64,
        head: Area,
        shape: impl Fn(Area) -> Area,
        (cursor, palette): (Rgb, &[Rgb]),
    ) -> bool {
        let share = self.share(now, TRAIL_TIME);
        if self.from == self.to || share >= 1.0 {
            return false;
        }
        let left = 1.0 - share;
        let head = shape(head);
        if let Some(color) = trail.glow(palette) {
            let outline = gsk::RoundedRect::from_rect(rect(head), 1.0);
            let reach = head[3] * 0.6;
            snapshot.append_outset_shadow(&outline, &rgba(color, 0.8 * left), 0.0, 0.0, 1.0, reach);
        }
        let paint = trail.paint(cursor, palette);
        if paint.is_empty() || !self.is_jump() {
            return true;
        }
        let end = if trail.stays() {
            self.from
        } else {
            mix(self.from, self.to, slow_down(share))
        };
        let mut end = shape(end);
        if trail.is_tapered() {
            end = shrink(end, TAPER);
        }
        // A cursor that stretches is one shape, so it does not fade.
        let strength = if trail == Trail::Warp { 1.0 } else { left };
        let Some(path) = outline_of(end, head) else {
            return true;
        };
        let middle = |[x, y, width, height]: Area| graphene::Point::new(x + width / 2.0, y + height / 2.0);
        let last = (paint.len() - 1) as f32;
        let stops: Vec<gsk::ColorStop> = paint
            .iter()
            .enumerate()
            .map(|(index, (color, alpha))| gsk::ColorStop::new(index as f32 / last, rgba(*color, alpha * strength)))
            .collect();
        snapshot.push_fill(&path, gsk::FillRule::Winding);
        snapshot.append_linear_gradient(&rect(union(end, head)), &middle(end), &middle(head), &stops);
        snapshot.pop();
        true
    }
}

/// The light over text that was just copied.
#[derive(Clone, Debug, PartialEq)]
pub struct Flash {
    pub areas: Vec<Area>,
    pub began: i64,
}

impl Flash {
    const TIME: f64 = 0.3;

    fn share(&self, now: i64) -> f32 {
        (now.saturating_sub(self.began) as f64 / 1_000_000.0 / Self::TIME).clamp(0.0, 1.0) as f32
    }

    pub fn is_over(&self, now: i64) -> bool {
        self.share(now) >= 1.0
    }

    pub fn draw(&self, snapshot: &gtk::Snapshot, now: i64, color: Rgb) {
        let share = slow_down(self.share(now));
        let color = rgba(color, 0.5 * (1.0 - share));
        for [x, y, width, height] in &self.areas {
            let grown = [x - 3.0 * share, *y, width + 6.0 * share, *height];
            snapshot.append_color(&color, &rect(grown));
        }
    }
}

/// Fast at first, and slow at the end.
fn slow_down(share: f32) -> f32 {
    1.0 - (1.0 - share).powi(3)
}

fn mix(from: Area, to: Area, share: f32) -> Area {
    std::array::from_fn(|side| from[side] + (to[side] - from[side]) * share)
}

fn shrink([x, y, width, height]: Area, share: f32) -> Area {
    let (w, h) = (width * share, height * share);
    [x + (width - w) / 2.0, y + (height - h) / 2.0, w, h]
}

fn union(a: Area, b: Area) -> Area {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let (right, bottom) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
    [x, y, right - x, bottom - y]
}

fn rect([x, y, width, height]: Area) -> graphene::Rect {
    graphene::Rect::new(x, y, width, height)
}

fn rgba(color: Rgb, alpha: f32) -> gdk::RGBA {
    super::rgba(color, alpha)
}

/// The corners of the smallest shape without dents around two rectangles, in
/// order.
fn corners_around(a: Area, b: Area) -> Vec<(f32, f32)> {
    let mut points: Vec<(f32, f32)> = [a, b]
        .iter()
        .flat_map(|[x, y, w, h]| [(*x, *y), (x + w, *y), (*x, y + h), (x + w, y + h)])
        .collect();
    points.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.total_cmp(&q.1)));
    points.dedup();
    let turn = |o: (f32, f32), p: (f32, f32), q: (f32, f32)| (p.0 - o.0) * (q.1 - o.1) - (p.1 - o.1) * (q.0 - o.0);
    let half = |points: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut side: Vec<(f32, f32)> = Vec::new();
        for point in points {
            while side.len() >= 2 && turn(side[side.len() - 2], side[side.len() - 1], point) <= 0.0 {
                side.pop();
            }
            side.push(point);
        }
        // The last point starts the other half.
        side.pop();
        side
    };
    let mut corners = half(&mut points.iter().copied());
    corners.extend(half(&mut points.iter().rev().copied()));
    corners
}

fn outline_of(a: Area, b: Area) -> Option<gsk::Path> {
    let corners = corners_around(a, b);
    let (first, rest) = corners.split_first()?;
    if rest.len() < 2 {
        return None;
    }
    let path = gsk::PathBuilder::new();
    path.move_to(first.0, first.1);
    for (x, y) in rest {
        path.line_to(*x, *y);
    }
    path.close();
    Some(path.to_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Area = [0.0, 0.0, 10.0, 20.0];
    const B: Area = [100.0, 40.0, 10.0, 20.0];

    #[test]
    fn glides_to_the_next_cell_and_rests_there() {
        let way = Way::at_rest(A);
        assert!(way.is_over(5_000_000));
        let way = way.go(B, 5_000_000, true);
        // The first frame already shows a move.
        assert!(way.area(5_000_000)[0] > 10.0);
        assert!(!way.is_over(5_050_000));
        assert_eq!(way.area(5_100_000), B);
        assert!(way.is_over(5_400_000));
        // A new way starts from where the cursor shows.
        let back = way.go(A, 5_020_000, true);
        assert_eq!(back.from, way.area(5_020_000));
        // Without a glide, only the trail is on the way.
        let trail = Way::at_rest(A).go(B, 5_000_000, false);
        assert_eq!((trail.from, trail.area(5_000_000)), (A, B));
        assert!(!trail.is_over(5_100_000));
    }

    #[test]
    fn typing_is_no_jump() {
        let typed = Way::at_rest(A).go([10.0, 0.0, 10.0, 20.0], 0, true);
        assert!(!typed.is_jump());
        assert!(Way::at_rest(A).go(B, 0, true).is_jump());
        assert!(Way::at_rest(A).go([0.0, 20.0, 10.0, 20.0], 0, true).is_jump());
    }

    #[test]
    fn a_trail_goes_around_both_places() {
        assert_eq!(corners_around(A, B).len(), 6);
        // In one row, it is a rectangle.
        let row = corners_around(A, [50.0, 0.0, 10.0, 20.0]);
        assert_eq!(row.len(), 4);
        assert_eq!(corners_around(A, A).len(), 4);
    }

    #[test]
    fn each_choice_is_its_own_trail() {
        let trails: Vec<Trail> = Trail::CHOICES.iter().map(|(name, _)| Trail::from_name(name)).collect();
        for (index, trail) in trails.iter().enumerate() {
            assert!(!trails[..index].contains(trail), "{trail:?} has two names");
        }
    }
}
