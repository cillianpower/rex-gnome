//! How panes move when the layout of a tab changes.
//!
//! A terminal that changes its size also lays out its text again, so a pane
//! has one size for the whole of a move: the larger of the old one and the
//! new one. What moves in each frame is its place and how much of it shows.

use rex_protocol::types::Rect;

/// How panes move: the Animation Style setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// Quick, and without going past the end.
    #[default]
    Snappy,
    /// A soft spring.
    Natural,
    Off,
}

impl Style {
    pub fn from_name(name: &str) -> Self {
        match name {
            "natural" => Self::Natural,
            "off" => Self::Off,
            _ => Self::Snappy,
        }
    }

    /// The spring that moves the panes.
    pub fn spring(self) -> adw::SpringParams {
        match self {
            Self::Natural => adw::SpringParams::new(0.8, 1.0, 420.0),
            _ => adw::SpringParams::new(1.0, 1.0, 1100.0),
        }
    }
}

/// What the change of a layout is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Another tab, or another session. Nothing moves.
    Cut,
    /// Panes of one tab open, close, or go to other places.
    Panes,
    /// One pane grows over the others, or goes back between them.
    Zoom,
}

/// Where a pane comes from, or goes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub from: Rect,
    pub to: Rect,
    /// The size the pane has during the move, in fractions of the layout.
    pub hold: [f64; 2],
    /// How opaque the pane is at each end.
    pub fade: (f64, f64),
    /// Whether the panes that move go over this one.
    pub behind: bool,
}

impl Track {
    pub fn new(from: Rect, to: Rect) -> Self {
        Self {
            from,
            to,
            hold: [from[2].max(to[2]), from[3].max(to[3])],
            fade: (1.0, 1.0),
            behind: false,
        }
    }

    /// A pane that stays where it is, and appears or goes.
    pub fn fading(rect: Rect, fade: (f64, f64)) -> Self {
        Self {
            fade,
            ..Self::new(rect, rect)
        }
    }

    /// The part of the layout where the pane shows, at a point of the move
    /// between 0 and 1. A spring can go a little past 1.
    pub fn rect_at(&self, progress: f64) -> Rect {
        let mut rect = [0.0; 4];
        for (index, side) in rect.iter_mut().enumerate() {
            *side = self.from[index] + (self.to[index] - self.from[index]) * progress;
        }
        rect[2] = rect[2].max(0.0);
        rect[3] = rect[3].max(0.0);
        rect
    }

    pub fn opacity_at(&self, progress: f64) -> f64 {
        (self.fade.0 + (self.fade.1 - self.fade.0) * progress).clamp(0.0, 1.0)
    }
}

/// A pane before or after a change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed<Id> {
    pub id: Id,
    pub rect: Rect,
    pub floating: bool,
}

/// How far an edge must move, in fractions of the layout, to be worth
/// showing. Another client that drags a border sends many small changes, and
/// each of them has to show at once.
const LEAST_MOVE: f64 = 0.03;

/// Plans a change: a track for each pane there is after it, in the same
/// order, and one for each pane that goes. `None` when nothing should move.
///
/// The rectangles in `before` are where the panes show now, which can be in
/// the middle of another move.
#[allow(clippy::type_complexity)]
pub fn plan<Id: Copy + PartialEq>(
    before: &[Placed<Id>],
    after: &[Placed<Id>],
    change: Change,
) -> Option<(Vec<Track>, Vec<(Id, Track)>)> {
    let old = |id: Id| before.iter().find(|pane| pane.id == id);
    let new = |id: Id| after.iter().find(|pane| pane.id == id);
    if change == Change::Cut || !after.iter().any(|pane| old(pane.id).is_some()) {
        return None;
    }
    let same_panes = before.len() == after.len() && after.iter().all(|pane| old(pane.id).is_some());
    let far = after.iter().any(|pane| {
        old(pane.id).is_some_and(|old| old.rect.iter().zip(pane.rect).any(|(a, b)| (a - b).abs() >= LEAST_MOVE))
    });
    if same_panes && !far {
        return None;
    }

    let behind = |rect: Rect| Track {
        behind: true,
        ..Track::new(rect, rect)
    };
    let tracks = after
        .iter()
        .map(|pane| match old(pane.id) {
            Some(old) => Track::new(old.rect, pane.rect),
            None if change == Change::Zoom => behind(pane.rect),
            None if pane.floating => Track::fading(pane.rect, (0.0, 1.0)),
            None => before
                .iter()
                // The pane that gave up the space.
                .filter(|other| !other.floating && covers(other.rect, pane.rect))
                .find_map(|other| new(other.id).filter(|other| !covers(other.rect, pane.rect)))
                .map_or_else(
                    || Track::fading(pane.rect, (0.0, 1.0)),
                    |other| Track::new(collapsed(pane.rect, other.rect), pane.rect),
                ),
        })
        .collect();
    let leaving = before
        .iter()
        .filter(|pane| new(pane.id).is_none())
        .map(|pane| {
            let track = if change == Change::Zoom {
                behind(pane.rect)
            } else if pane.floating {
                Track::fading(pane.rect, (1.0, 0.0))
            } else {
                after
                    .iter()
                    // The pane that takes the space.
                    .filter(|other| !other.floating && covers(other.rect, pane.rect))
                    .find_map(|other| old(other.id).filter(|other| !covers(other.rect, pane.rect)))
                    .map_or_else(
                        || Track::fading(pane.rect, (1.0, 0.0)),
                        |other| Track::new(pane.rect, collapsed(pane.rect, other.rect)),
                    )
            };
            (pane.id, track)
        })
        .collect();
    Some((tracks, leaving))
}

/// Whether a rectangle has the middle of another in it.
fn covers([x, y, w, h]: Rect, other: Rect) -> bool {
    let (middle_x, middle_y) = (other[0] + other[2] / 2.0, other[1] + other[3] / 2.0);
    middle_x > x && middle_x < x + w && middle_y > y && middle_y < y + h
}

/// A pane with no width or no height, at its edge away from its neighbor.
fn collapsed([x, y, w, h]: Rect, neighbor: Rect) -> Rect {
    // How far apart the middles are, next to how far two panes that touch
    // are. The direction in which they sit side by side has the larger one.
    let across = ((neighbor[0] + neighbor[2] / 2.0) - (x + w / 2.0)) / (neighbor[2] + w).max(f64::EPSILON);
    let down = ((neighbor[1] + neighbor[3] / 2.0) - (y + h / 2.0)) / (neighbor[3] + h).max(f64::EPSILON);
    if across.abs() >= down.abs() {
        [if across < 0.0 { x + w } else { x }, y, 0.0, h]
    } else {
        [x, if down < 0.0 { y + h } else { y }, w, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Rect = [0.0, 0.0, 1.0, 1.0];
    const LEFT: Rect = [0.0, 0.0, 0.5, 1.0];
    const RIGHT: Rect = [0.5, 0.0, 0.5, 1.0];
    const TOP: Rect = [0.0, 0.0, 1.0, 0.5];
    const BOTTOM: Rect = [0.0, 0.5, 1.0, 0.5];

    fn tile(id: char, rect: Rect) -> Placed<char> {
        Placed {
            id,
            rect,
            floating: false,
        }
    }

    #[test]
    fn a_split_pushes_the_other_pane() {
        let (tracks, leaving) = plan(&[tile('a', ALL)], &[tile('a', LEFT), tile('b', RIGHT)], Change::Panes).unwrap();
        assert!(leaving.is_empty());
        // The first pane keeps its size, so its text stays, and shows less.
        assert_eq!(tracks[0].hold, [1.0, 1.0]);
        // The new one comes from the edge, with its size from the start.
        assert_eq!(tracks[1].from, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(tracks[1].hold, [0.5, 1.0]);
        // The two touch all the way.
        for progress in [0.0, 0.3, 1.0] {
            let (a, b) = (tracks[0].rect_at(progress), tracks[1].rect_at(progress));
            assert!((a[0] + a[2] - b[0]).abs() < 1e-9);
        }
        // A split to the left or up comes from the other edge.
        let (tracks, _) = plan(&[tile('a', ALL)], &[tile('b', LEFT), tile('a', RIGHT)], Change::Panes).unwrap();
        assert_eq!(tracks[0].from, [0.0, 0.0, 0.0, 1.0]);
        let (tracks, _) = plan(&[tile('a', ALL)], &[tile('a', TOP), tile('b', BOTTOM)], Change::Panes).unwrap();
        assert_eq!(tracks[1].from, [0.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn a_closed_pane_gives_way() {
        let before = [tile('a', LEFT), tile('b', RIGHT)];
        let (tracks, leaving) = plan(&before, &[tile('a', ALL)], Change::Panes).unwrap();
        // The one that stays has its new size at once.
        assert_eq!((tracks[0].from, tracks[0].hold), (LEFT, [1.0, 1.0]));
        assert_eq!(leaving, [('b', Track::new(RIGHT, [1.0, 0.0, 0.0, 1.0]))]);
        assert_eq!(leaving[0].1.hold, [0.5, 1.0]);
    }

    #[test]
    fn a_zoomed_pane_goes_over_the_others() {
        let before = [tile('a', LEFT), tile('b', RIGHT)];
        let (tracks, leaving) = plan(&before, &[tile('b', ALL)], Change::Zoom).unwrap();
        assert_eq!((tracks[0].from, tracks[0].to, tracks[0].behind), (RIGHT, ALL, false));
        assert_eq!(
            (leaving[0].1.rect_at(0.5), leaving[0].1.behind, leaving[0].1.fade),
            (LEFT, true, (1.0, 1.0))
        );
        let (tracks, leaving) = plan(&[tile('b', ALL)], &before, Change::Zoom).unwrap();
        assert!(tracks[0].behind && !tracks[1].behind && leaving.is_empty());
        // The zoom goes from one pane to another at once.
        assert_eq!(plan(&[tile('a', ALL)], &[tile('b', ALL)], Change::Zoom), None);
    }

    #[test]
    fn floating_panes_fade() {
        let float = Placed {
            floating: true,
            ..tile('f', [0.2, 0.2, 0.5, 0.5])
        };
        let (tracks, _) = plan(&[tile('a', ALL)], &[tile('a', ALL), float], Change::Panes).unwrap();
        assert_eq!((tracks[1].opacity_at(0.0), tracks[1].opacity_at(1.2)), (0.0, 1.0));
        let (tracks, leaving) = plan(&[tile('a', ALL), float], &[tile('a', ALL)], Change::Panes).unwrap();
        assert_eq!(tracks[0].rect_at(0.5), ALL);
        assert_eq!(leaving[0].1.opacity_at(1.0), 0.0);
    }

    #[test]
    fn small_changes_and_other_tabs_show_at_once() {
        let before = [tile('a', LEFT), tile('b', RIGHT)];
        let nudged = [tile('a', [0.0, 0.0, 0.51, 1.0]), tile('b', [0.51, 0.0, 0.49, 1.0])];
        assert_eq!(plan(&before, &nudged, Change::Panes), None);
        assert_eq!(plan(&before, &before, Change::Panes), None);
        assert!(plan(&before, &[tile('b', LEFT), tile('a', RIGHT)], Change::Panes).is_some());
        assert_eq!(plan(&before, &[tile('a', ALL)], Change::Cut), None);
        assert_eq!(plan(&before, &[tile('c', ALL)], Change::Panes), None);
        assert_eq!(plan(&before, &[], Change::Panes), None);
    }
}
