//! A container that places panes where the server's layout says.
//!
//! A window's layout arrives as rectangles in fractions of the window's
//! size. This widget turns them into pixels, with a gap between panes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use rex_protocol::types::Rect;

/// How close to a border the pointer must be to drag it, in pixels on each
/// side.
const HANDLE_REACH: f64 = 8.0;

/// The smallest share of a split that either side keeps while dragging.
const MIN_RATIO: f64 = 0.05;

/// The border between the two sides of a split, which the pointer can drag.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitHandle {
    /// The space the split divides, in fractions of the layout's size.
    pub rect: Rect,
    /// Whether the border runs across, between a top and a bottom side.
    pub vertical: bool,
    /// The share of the space that the left or top side has.
    pub ratio: f64,
    /// A block on the left of the border, or above it.
    pub before_block_id: String,
    /// A block on the right of the border, or below it.
    pub after_block_id: String,
}

impl SplitHandle {
    /// Whether a point, in pixels, is close enough to the border to drag it.
    fn is_near(&self, x: f64, y: f64, width: f64, height: f64) -> bool {
        let [left, top, w, h] = self.rect;
        let (left, top, w, h) = (left * width, top * height, w * width, h * height);
        if self.vertical {
            let border = top + h * self.ratio;
            (y - border).abs() <= HANDLE_REACH && x >= left && x <= left + w
        } else {
            let border = left + w * self.ratio;
            (x - border).abs() <= HANDLE_REACH && y >= top && y <= top + h
        }
    }

    /// The ratio that puts the border under a point, in pixels.
    fn ratio_at(&self, x: f64, y: f64, width: f64, height: f64) -> f64 {
        let [left, top, w, h] = self.rect;
        let ratio = if self.vertical {
            (y / height - top) / h
        } else {
            (x / width - left) / w
        };
        ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO)
    }
}

type ResizeHandler = Rc<dyn Fn(&SplitHandle, f64)>;
type BoundsHandler = Rc<dyn Fn(&str, Rect)>;
type PressHandler = Rc<dyn Fn(&str)>;

/// How tall a pane's header is, the part of a floating pane that moves it.
const HEADER_HEIGHT: f64 = 36.0;

/// How far the pointer must move before a press on a header becomes a move,
/// so that its buttons still take clicks.
const MOVE_THRESHOLD: f64 = 4.0;

/// The smallest a floating layer gets, in fractions of the layout's size.
const MIN_FLOAT: f64 = 0.1;

/// A floating layer, which the pointer can move by its header and resize by
/// its right and bottom edges.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatFrame {
    pub layer_id: String,
    pub rect: Rect,
}

/// What a drag on a floating layer does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FloatGrip {
    Move,
    /// Resize by the right edge, the bottom edge, or both.
    Resize {
        right: bool,
        bottom: bool,
    },
}

/// Where a floating layer goes when a drag that started on it has moved by
/// `dx` and `dy`, in fractions of the layout's size. It stays in the layout.
fn dragged_rect(start: Rect, grip: FloatGrip, dx: f64, dy: f64) -> Rect {
    let [x, y, w, h] = start;
    match grip {
        FloatGrip::Move => [(x + dx).clamp(0.0, 1.0 - w), (y + dy).clamp(0.0, 1.0 - h), w, h],
        FloatGrip::Resize { right, bottom } => {
            // Another client can leave a layer narrower than this app's
            // smallest, near the edge, so the bounds can't cross.
            let w = if right {
                (w + dx).clamp(MIN_FLOAT.min(w), (1.0 - x).max(MIN_FLOAT.min(w)))
            } else {
                w
            };
            let h = if bottom {
                (h + dy).clamp(MIN_FLOAT.min(h), (1.0 - y).max(MIN_FLOAT.min(h)))
            } else {
                h
            };
            [x, y, w, h]
        }
    }
}

/// Moves a rectangle inside a layer whose bounds change from `from` to `to`.
fn carry(rect: Rect, from: Rect, to: Rect) -> Rect {
    let scale_x = if from[2] > 0.0 { to[2] / from[2] } else { 1.0 };
    let scale_y = if from[3] > 0.0 { to[3] / from[3] } else { 1.0 };
    [
        to[0] + (rect[0] - from[0]) * scale_x,
        to[1] + (rect[1] - from[1]) * scale_y,
        rect[2] * scale_x,
        rect[3] * scale_y,
    ]
}

fn contains(rect: Rect, x: f64, y: f64) -> bool {
    x >= rect[0] && x <= rect[0] + rect[2] && y >= rect[1] && y <= rect[1] + rect[3]
}

/// A drag of a floating layer in progress.
#[derive(Clone, Debug)]
pub struct FloatDrag {
    layer_id: String,
    grip: FloatGrip,
    start: Rect,
    /// Where the layer is now.
    rect: Rect,
    /// Whether the pointer has moved far enough to count as a drag.
    moving: bool,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PaneLayout {
        /// The panes and where each sits, from back to front.
        pub children: RefCell<Vec<(gtk::Widget, Rect)>>,
        pub gap: Cell<f64>,
        pub handles: RefCell<Vec<SplitHandle>>,
        /// The border being dragged, and the ratio last asked for.
        pub dragging: RefCell<Option<(SplitHandle, f64)>>,
        pub on_resize: RefCell<Option<ResizeHandler>>,
        pub floats: RefCell<Vec<FloatFrame>>,
        pub float_drag: RefCell<Option<FloatDrag>>,
        pub on_bounds: RefCell<Option<BoundsHandler>>,
        pub on_layer_press: RefCell<Option<PressHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PaneLayout {
        const NAME: &'static str = "RexPaneLayout";
        type Type = super::PaneLayout;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("rex-pane-layout");
        }
    }

    impl ObjectImpl for PaneLayout {
        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_hexpand(true);
            widget.set_vexpand(true);

            // The borders sit in the gaps between panes and a little over
            // their edges, so the layout looks at a press before a pane does.
            let drag = gtk::GestureDrag::new();
            drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, x, y| {
                    // A floating layer is in front of the borders beneath it.
                    if this.float_at(x, y).is_some() {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    }
                    match this.handle_at(x, y) {
                        Some(handle) => {
                            gesture.set_state(gtk::EventSequenceState::Claimed);
                            let ratio = handle.ratio;
                            this.dragging.replace(Some((handle, ratio)));
                        }
                        None => {
                            gesture.set_state(gtk::EventSequenceState::Denied);
                        }
                    }
                }
            ));
            drag.connect_drag_update(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, dx, dy| {
                    let Some((start_x, start_y)) = gesture.start_point() else {
                        return;
                    };
                    let widget = this.obj();
                    let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
                    let moved = {
                        let mut dragging = this.dragging.borrow_mut();
                        let Some((handle, last)) = dragging.as_mut() else {
                            return;
                        };
                        let ratio = handle.ratio_at(start_x + dx, start_y + dy, width, height);
                        // Skip moves too small to change the layout.
                        if (ratio - *last).abs() < 0.002 {
                            return;
                        }
                        *last = ratio;
                        (handle.clone(), ratio)
                    };
                    let on_resize = this.on_resize.borrow().clone();
                    if let Some(on_resize) = on_resize {
                        on_resize(&moved.0, moved.1);
                    }
                }
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _, _| {
                    this.dragging.replace(None);
                }
            ));
            widget.add_controller(drag);

            // Floating layers move by their header and resize by their
            // right and bottom edges.
            let float_drag = gtk::GestureDrag::new();
            float_drag.set_propagation_phase(gtk::PropagationPhase::Capture);
            float_drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, x, y| {
                    let Some((frame, grip)) = this.float_at(x, y) else {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    };
                    let on_press = this.on_layer_press.borrow().clone();
                    if let Some(on_press) = on_press {
                        on_press(&frame.layer_id);
                    }
                    let Some(grip) = grip else {
                        // A press inside the layer belongs to the pane.
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    };
                    let resizing = matches!(grip, FloatGrip::Resize { .. });
                    if resizing {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                    }
                    this.float_drag.replace(Some(FloatDrag {
                        layer_id: frame.layer_id,
                        grip,
                        start: frame.rect,
                        rect: frame.rect,
                        moving: resizing,
                    }));
                }
            ));
            float_drag.connect_drag_update(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, dx, dy| {
                    let widget = this.obj();
                    let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
                    if width <= 0.0 || height <= 0.0 {
                        return;
                    }
                    let update = {
                        let mut drag = this.float_drag.borrow_mut();
                        let Some(drag) = drag.as_mut() else {
                            return;
                        };
                        if !drag.moving {
                            if dx.hypot(dy) < MOVE_THRESHOLD {
                                return;
                            }
                            drag.moving = true;
                            gesture.set_state(gtk::EventSequenceState::Claimed);
                        }
                        let rect = dragged_rect(drag.start, drag.grip, dx / width, dy / height);
                        if rect.iter().zip(drag.rect).all(|(a, b)| (a - b).abs() < 0.001) {
                            return;
                        }
                        let previous = std::mem::replace(&mut drag.rect, rect);
                        (drag.layer_id.clone(), previous, rect)
                    };
                    this.move_float(&update.0, update.1, update.2);
                    let on_bounds = this.on_bounds.borrow().clone();
                    if let Some(on_bounds) = on_bounds {
                        on_bounds(&update.0, update.2);
                    }
                }
            ));
            float_drag.connect_drag_end(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _, _| {
                    this.float_drag.replace(None);
                }
            ));
            widget.add_controller(float_drag);

            let motion = gtk::EventControllerMotion::new();
            motion.set_propagation_phase(gtk::PropagationPhase::Capture);
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, x, y| {
                    let cursor = match this.float_at(x, y) {
                        Some((
                            _,
                            Some(FloatGrip::Resize {
                                right: true,
                                bottom: true,
                            }),
                        )) => Some("se-resize"),
                        Some((_, Some(FloatGrip::Resize { right: true, .. }))) => Some("e-resize"),
                        Some((_, Some(FloatGrip::Resize { .. }))) => Some("s-resize"),
                        Some((_, Some(FloatGrip::Move))) => Some("grab"),
                        Some(_) => None,
                        None => this
                            .handle_at(x, y)
                            .map(|handle| if handle.vertical { "row-resize" } else { "col-resize" }),
                    };
                    this.obj()
                        .set_cursor(cursor.and_then(|name| gdk::Cursor::from_name(name, None)).as_ref());
                }
            ));
            widget.add_controller(motion);
        }

        fn dispose(&self) {
            for (child, _) in self.children.take() {
                child.unparent();
            }
        }
    }

    impl PaneLayout {
        /// The front floating layer under a point, in pixels, and what a
        /// drag from there does to it: nothing, for the inside of a pane.
        fn float_at(&self, x: f64, y: f64) -> Option<(FloatFrame, Option<FloatGrip>)> {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            if width <= 0.0 || height <= 0.0 {
                return None;
            }
            let gap = self.gap.get();
            let floats = self.floats.borrow();
            let frame = floats.iter().rev().find(|frame| {
                let [fx, fy, fw, fh] = frame.rect;
                contains(
                    [
                        fx * width - HANDLE_REACH,
                        fy * height - HANDLE_REACH,
                        fw * width + 2.0 * HANDLE_REACH,
                        fh * height + 2.0 * HANDLE_REACH,
                    ],
                    x,
                    y,
                )
            })?;
            let [fx, fy, fw, fh] = frame.rect;
            let (left, top) = (fx * width + gap / 2.0, fy * height + gap / 2.0);
            let (right, bottom) = ((fx + fw) * width - gap / 2.0, (fy + fh) * height - gap / 2.0);
            let near_right = (x - right).abs() <= HANDLE_REACH && y >= top && y <= bottom + HANDLE_REACH;
            let near_bottom = (y - bottom).abs() <= HANDLE_REACH && x >= left && x <= right + HANDLE_REACH;
            let grip = if near_right || near_bottom {
                Some(FloatGrip::Resize {
                    right: near_right,
                    bottom: near_bottom,
                })
            } else if !contains([left, top, right - left, bottom - top], x, y) {
                return None;
            } else if y - top <= HEADER_HEIGHT {
                Some(FloatGrip::Move)
            } else {
                None
            };
            Some((frame.clone(), grip))
        }

        /// Moves a floating layer's panes at once, before the server agrees.
        fn move_float(&self, layer_id: &str, from: Rect, to: Rect) {
            for frame in self.floats.borrow_mut().iter_mut() {
                if frame.layer_id == layer_id {
                    frame.rect = to;
                }
            }
            for (_, rect) in self.children.borrow_mut().iter_mut() {
                let [x, y, w, h] = *rect;
                // The layer's panes are those inside its old bounds.
                if x >= from[0] - 1e-6
                    && y >= from[1] - 1e-6
                    && x + w <= from[0] + from[2] + 1e-6
                    && y + h <= from[1] + from[3] + 1e-6
                {
                    *rect = carry(*rect, from, to);
                }
            }
            self.obj().queue_allocate();
        }

        fn handle_at(&self, x: f64, y: f64) -> Option<SplitHandle> {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            self.handles
                .borrow()
                .iter()
                .find(|handle| handle.is_near(x, y, width, height))
                .cloned()
        }
    }

    impl WidgetImpl for PaneLayout {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            // The layout takes whatever space the window gives it. Children
            // are still measured, because GTK requires it before allocating.
            for (child, _) in self.children.borrow().iter() {
                let _ = child.measure(orientation, -1);
            }
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let gap = self.gap.get();
            let (width, height) = (f64::from(width), f64::from(height));
            for (child, [x, y, w, h]) in self.children.borrow().iter() {
                // Panes share the gap: half on each side of a border between
                // two panes, and half again from the layout's own margin.
                let left = (x * width + gap / 2.0).round();
                let top = (y * height + gap / 2.0).round();
                let right = ((x + w) * width - gap / 2.0).round();
                let bottom = ((y + h) * height - gap / 2.0).round();
                let allocation = gtk::Allocation::new(
                    left as i32,
                    top as i32,
                    (right - left).max(1.0) as i32,
                    (bottom - top).max(1.0) as i32,
                );
                child.size_allocate(&allocation, -1);
            }
        }
    }
}

glib::wrapper! {
    pub struct PaneLayout(ObjectSubclass<imp::PaneLayout>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PaneLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl PaneLayout {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Sets the space between neighboring panes, in pixels.
    pub fn set_gap(&self, gap: f64) {
        self.imp().gap.set(gap);
        self.queue_allocate();
    }

    pub fn gap(&self) -> f64 {
        self.imp().gap.get()
    }

    /// Sets the borders the pointer can drag to resize panes.
    pub fn set_handles(&self, handles: Vec<SplitHandle>) {
        self.imp().handles.replace(handles);
    }

    /// Sets what happens when a border is dragged to a new ratio.
    pub fn connect_resize(&self, on_resize: impl Fn(&SplitHandle, f64) + 'static) {
        self.imp().on_resize.replace(Some(Rc::new(on_resize)));
    }

    /// Sets the floating layers, from back to front, that the pointer can
    /// move and resize.
    pub fn set_floats(&self, floats: Vec<FloatFrame>) {
        // A drag in progress keeps its layer where the pointer has it.
        if self.imp().float_drag.borrow().as_ref().is_some_and(|drag| drag.moving) {
            return;
        }
        self.imp().floats.replace(floats);
    }

    /// Sets what happens as a floating layer is dragged to new bounds.
    pub fn connect_layer_bounds(&self, on_bounds: impl Fn(&str, Rect) + 'static) {
        self.imp().on_bounds.replace(Some(Rc::new(on_bounds)));
    }

    /// Sets what happens when the pointer presses on a floating layer.
    pub fn connect_layer_press(&self, on_press: impl Fn(&str) + 'static) {
        self.imp().on_layer_press.replace(Some(Rc::new(on_press)));
    }

    /// Whether a floating layer is being dragged.
    pub fn is_dragging_float(&self) -> bool {
        self.imp().float_drag.borrow().as_ref().is_some_and(|drag| drag.moving)
    }

    /// Shows these panes, from back to front, each in its rectangle. Panes
    /// that were shown before and are not in the list are removed.
    pub fn set_panes(&self, panes: Vec<(gtk::Widget, Rect)>) {
        let imp = self.imp();
        let previous = imp.children.take();
        for (child, _) in &previous {
            if !panes.iter().any(|(pane, _)| pane == child) {
                child.unparent();
            }
        }
        // Insert in order, so that later panes draw over earlier ones.
        let mut after: Option<gtk::Widget> = None;
        for (pane, _) in &panes {
            if pane.parent().as_ref() != Some(self.upcast_ref()) {
                if pane.parent().is_some() {
                    pane.unparent();
                }
                pane.set_parent(self);
            }
            pane.insert_after(self, after.as_ref());
            after = Some(pane.clone());
        }
        imp.children.replace(panes);
        self.queue_allocate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_a_floating_layer_inside_the_layout() {
        let start = [0.2, 0.2, 0.5, 0.5];
        assert_eq!(
            dragged_rect(start, FloatGrip::Move, 0.1, -0.1),
            [0.30000000000000004, 0.1, 0.5, 0.5]
        );
        // It stops at the layout's edges.
        assert_eq!(dragged_rect(start, FloatGrip::Move, 0.9, 0.9), [0.5, 0.5, 0.5, 0.5]);
        let both = FloatGrip::Resize {
            right: true,
            bottom: true,
        };
        assert_eq!(dragged_rect(start, both, 0.2, 0.9), [0.2, 0.2, 0.7, 0.8]);
        assert_eq!(dragged_rect(start, both, -0.6, 0.0), [0.2, 0.2, MIN_FLOAT, 0.5]);
        let right = FloatGrip::Resize {
            right: true,
            bottom: false,
        };
        // A layer at the edge, narrower than the app's smallest, doesn't
        // panic when dragged.
        let edge = dragged_rect([0.95, 0.95, 0.05, 0.05], both, 0.1, 0.1);
        assert!(
            edge.iter()
                .zip([0.95, 0.95, 0.05, 0.05])
                .all(|(a, b)| (a - b).abs() < 1e-9),
            "{edge:?}"
        );
        assert_eq!(dragged_rect(start, right, 0.1, 0.3), [0.2, 0.2, 0.6, 0.5]);
    }

    #[test]
    fn carries_panes_with_their_layer() {
        let pane = [0.2, 0.2, 0.25, 0.5];
        assert_eq!(
            carry(pane, [0.2, 0.2, 0.5, 0.5], [0.4, 0.3, 0.5, 0.5]),
            [0.4, 0.3, 0.25, 0.5]
        );
        assert_eq!(
            carry(pane, [0.2, 0.2, 0.5, 0.5], [0.2, 0.2, 1.0, 0.5]),
            [0.2, 0.2, 0.5, 0.5]
        );
    }

    fn handle(vertical: bool) -> SplitHandle {
        SplitHandle {
            rect: [0.5, 0.0, 0.5, 1.0],
            vertical,
            ratio: 0.5,
            before_block_id: "block:a".to_owned(),
            after_block_id: "block:b".to_owned(),
        }
    }

    #[test]
    fn finds_a_border_between_left_and_right() {
        // The split covers the right half of a 1000 by 600 layout, so its
        // border is at x = 750.
        let handle = handle(false);
        assert!(handle.is_near(750.0, 300.0, 1000.0, 600.0));
        assert!(handle.is_near(757.0, 10.0, 1000.0, 600.0));
        assert!(!handle.is_near(770.0, 300.0, 1000.0, 600.0));
        assert!(!handle.is_near(250.0, 300.0, 1000.0, 600.0));
        assert_eq!(handle.ratio_at(875.0, 0.0, 1000.0, 600.0), 0.75);
        assert_eq!(handle.ratio_at(0.0, 0.0, 1000.0, 600.0), MIN_RATIO);
    }

    #[test]
    fn finds_a_border_between_top_and_bottom() {
        // Its border is at y = 300, and only spans the right half.
        let handle = handle(true);
        assert!(handle.is_near(800.0, 304.0, 1000.0, 600.0));
        assert!(!handle.is_near(200.0, 300.0, 1000.0, 600.0));
        assert_eq!(handle.ratio_at(0.0, 150.0, 1000.0, 600.0), 0.25);
        assert_eq!(handle.ratio_at(0.0, 600.0, 1000.0, 600.0), 1.0 - MIN_RATIO);
    }
}
