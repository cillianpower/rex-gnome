//! The movement of a view that scrolls smoothly.

/// The time in which a glide covers all but a third of its way, in seconds.
/// A turn of the wheel is over in about a sixth of a second.
const GLIDE_TIME: f64 = 0.05;

/// The same for the movement after a flick of the touchpad. It matches the
/// friction of GTK's own scrolled views.
const COAST_TIME: f64 = 0.25;

/// The time given to a glide's first frame, in seconds. The clock says
/// nothing about it, because no frame came before.
const FIRST_FRAME: f64 = 1.0 / 60.0;

/// A glide this close to its end has arrived, in rows.
const CLOSE: f64 = 0.02;

/// A movement of the view that goes on by itself. It is fast at first and
/// slows down on the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    /// The rows still to go. Negative is toward older output.
    left: f64,
    time: f64,
    /// When the last frame was, in microseconds.
    last: Option<i64>,
}

impl Glide {
    /// Moves the view by some rows.
    pub fn by(rows: f64) -> Self {
        Self {
            left: rows,
            time: GLIDE_TIME,
            last: None,
        }
    }

    /// Moves the view from between two rows to the nearest one. `part` is
    /// how much of the first row is out of view.
    pub fn settle(part: f64) -> Self {
        Self::by(part.round() - part)
    }

    /// Lets the view run on at `speed`, in rows a second, and stop on a
    /// whole row.
    pub fn coast(part: f64, speed: f64) -> Self {
        let way = speed * COAST_TIME;
        if way.abs() < 0.5 {
            return Self::settle(part);
        }
        Self {
            left: (part + way).round() - part,
            time: COAST_TIME,
            last: None,
        }
    }

    /// Runs on at `speed`, in rows a second, and stops anywhere. A program
    /// that is scrolled has no place between two rows.
    pub fn run_on(speed: f64) -> Self {
        Self {
            left: speed * COAST_TIME,
            time: COAST_TIME,
            last: None,
        }
    }

    pub fn is_coasting(&self) -> bool {
        self.time == COAST_TIME
    }

    /// Adds rows to the way.
    pub fn add(&mut self, rows: f64) {
        self.left += rows;
    }

    pub fn has_arrived(&self) -> bool {
        self.left == 0.0
    }

    /// The rows to move for the frame at `now`, in microseconds.
    pub fn step(&mut self, now: i64) -> f64 {
        let seconds = self
            .last
            .map_or(FIRST_FRAME, |last| (now - last).max(0) as f64 / 1_000_000.0);
        self.last = Some(now);
        let left = self.left * (-seconds / self.time).exp();
        let left = if left.abs() < CLOSE { 0.0 } else { left };
        let moved = self.left - left;
        self.left = left;
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a glide at 60 frames a second. Returns how far it went and how
    /// many frames it took.
    fn run(mut glide: Glide) -> (f64, i64) {
        let (mut moved, mut frame) = (0.0, 0);
        while !glide.has_arrived() {
            moved += glide.step(frame * 16_667);
            frame += 1;
            assert!(frame < 600, "it does not end");
        }
        (moved, frame)
    }

    #[test]
    fn a_glide_goes_all_the_way() {
        let (moved, frames) = run(Glide::by(-3.0));
        assert!((moved + 3.0).abs() < 1e-9);
        assert!((5..=20).contains(&frames), "{frames} frames");
    }

    #[test]
    fn a_glide_moves_on_its_first_frame() {
        assert!(Glide::by(3.0).step(1_000_000) > 0.5);
    }

    #[test]
    fn rows_add_up_on_the_way() {
        let mut glide = Glide::by(3.0);
        let first = glide.step(0);
        glide.add(3.0);
        assert!((first + run(glide).0 - 6.0).abs() < 1e-9);
    }

    #[test]
    fn a_flick_ends_on_a_whole_row() {
        let glide = Glide::coast(0.3, 50.0);
        assert!(glide.is_coasting());
        // A quarter of 50 rows, and on to the nearest whole one.
        assert!((0.3 + run(glide).0 - 13.0).abs() < 1e-9);
    }

    #[test]
    fn a_program_runs_on_as_far_as_the_history() {
        let (moved, frames) = run(Glide::run_on(-48.0));
        assert!((moved + 12.0).abs() < 1e-9);
        assert_eq!(frames, run(Glide::coast(0.0, -48.0)).1);
    }

    #[test]
    fn a_slow_stop_goes_to_the_nearest_row() {
        for (part, row) in [(0.3, 0.0), (0.7, 1.0)] {
            let glide = Glide::coast(part, 0.5);
            assert!(!glide.is_coasting());
            assert!((part + run(glide).0 - row).abs() < 1e-9);
        }
    }
}
