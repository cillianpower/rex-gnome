//! A container that places panes where the server's layout says.
//!
//! A window's layout arrives as rectangles in fractions of the window's
//! size. This widget turns them into pixels, with a gap between panes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use rex_protocol::types::Rect;

use crate::motion::{self, Change, Placed, Track};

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
type DropHandler = Rc<dyn Fn(&str, &str, Placement)>;

/// A dragged pane, as GTK hands it to what is under the pointer. Only this app
/// has the type, so nothing else takes a pane. The layout knows which it is.
#[derive(Clone, Debug, glib::Boxed)]
#[boxed_type(name = "RexDraggedPane")]
struct DraggedPane;

/// Makes what takes a dragged pane, for a widget to add.
pub fn pane_target() -> gtk::DropTarget {
    gtk::DropTarget::new(DraggedPane::static_type(), DRAG_ACTIONS)
}

/// The answer to a pane that is over a target, which takes it here or not.
pub fn answer(target: &gtk::DropTarget, takes: bool) -> gdk::DragAction {
    let offered = target.current_drop().map_or(DRAG_ACTIONS, |drop| drop.actions());
    if !takes {
        gdk::DragAction::empty()
    } else if offered.contains(gdk::DragAction::MOVE) {
        gdk::DragAction::MOVE
    } else {
        offered
    }
}

/// A drag of a pane moves it. With Ctrl held, a desktop can ask for a copy,
/// and that moves the pane too.
const DRAG_ACTIONS: gdk::DragAction = gdk::DragAction::MOVE.union(gdk::DragAction::COPY);

/// The most room that the picture of a dragged pane takes, in pixels.
const PREVIEW_SIZE: f64 = 280.0;

/// The room around that picture for its shadow, in pixels.
const PREVIEW_MARGIN: i32 = 32;

/// What the keys that are held make of a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// Only a header drags.
    Nothing,
    /// Ctrl+Alt picks up a pane from anywhere on it.
    Pane,
    /// Ctrl+Alt+Shift moves a floating pane from anywhere on it.
    Float,
}

impl Hold {
    /// Super is left to the desktop, which often moves windows with it.
    fn of(state: gdk::ModifierType) -> Self {
        let keys = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK;
        let all = keys | gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::SUPER_MASK;
        match state & all {
            held if held == keys => Self::Pane,
            held if held == keys | gdk::ModifierType::SHIFT_MASK => Self::Float,
            _ => Self::Nothing,
        }
    }
}

/// How tall a pane's header is, the part of a floating pane that moves it.
const HEADER_HEIGHT: f64 = 36.0;

/// How far the pointer must move before a press on a header becomes a move,
/// so that its buttons still take clicks.
const MOVE_THRESHOLD: f64 = 4.0;

/// The share of a pane along each edge where a dropped pane goes beside it.
/// In the middle, the two swap.
const EDGE_SHARE: f64 = 0.25;

/// A pane that the pointer can drag to another place.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub block_id: String,
    pub rect: Rect,
    /// The floating layer that it is in, if it is in one.
    pub layer_id: Option<String>,
}

/// Where a dragged pane goes, next to the pane that it is dropped on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// The two panes take each other's place.
    Swap,
    /// The dragged pane takes half of the other's space.
    Beside { vertical: bool, before: bool },
}

impl Placement {
    /// What a drop at a point does to a pane with this rectangle. A pane from
    /// elsewhere can't swap, so it goes beside at the nearest edge.
    fn at(rect: Rect, x: f64, y: f64, can_swap: bool) -> Self {
        let across = (x - rect[0]) / rect[2];
        let down = (y - rect[1]) / rect[3];
        let beside = |vertical, before| Self::Beside { vertical, before };
        let edges = [
            (across, beside(false, true)),
            (1.0 - across, beside(false, false)),
            (down, beside(true, true)),
            (1.0 - down, beside(true, false)),
        ];
        edges
            .into_iter()
            .filter(|(distance, _)| !can_swap || *distance < EDGE_SHARE)
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map_or(Self::Swap, |(_, placement)| placement)
    }

    /// The part of a pane with this rectangle that the dragged one takes.
    fn part_of(self, [x, y, w, h]: Rect) -> Rect {
        match self {
            Self::Swap => [x, y, w, h],
            Self::Beside { vertical: true, before } => [x, if before { y } else { y + h / 2.0 }, w, h / 2.0],
            Self::Beside { before, .. } => [if before { x } else { x + w / 2.0 }, y, w / 2.0, h],
        }
    }
}

/// A drag of a pane of the layout in progress.
#[derive(Clone, Debug)]
pub struct PaneDrag {
    block_id: String,
    /// The floating layer that the pane is in, if it is in one.
    layer_id: Option<String>,
    pane: gtk::Widget,
    /// Where the press was, in the layout's pixels.
    press: (f64, f64),
    /// The picture of the pane under the pointer, once the pointer has moved
    /// far enough to count as a drag.
    preview: Option<gtk::Widget>,
    /// The pane under the pointer, and what a drop there does.
    target: Option<(Tile, Placement)>,
}

/// The smallest a floating layer gets, in fractions of the layout's size.
const MIN_FLOAT: f64 = 0.1;

/// A pane to show, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub widget: gtk::Widget,
    pub rect: Rect,
    pub floating: bool,
}

/// A pane that shows, and how it moves there.
#[derive(Clone, Debug)]
pub struct Child {
    place: Place,
    track: Option<Track>,
}

impl Child {
    /// The part of the layout where the pane shows now.
    fn rect_at(&self, progress: f64) -> Rect {
        self.track
            .as_ref()
            .map_or(self.place.rect, |track| track.rect_at(progress))
    }

    /// The pane as the plan of a move knows it.
    fn placed(&self, progress: f64) -> Placed<usize> {
        Placed {
            id: id_of(&self.place.widget),
            rect: self.rect_at(progress),
            floating: self.place.floating,
        }
    }
}

fn id_of(widget: &gtk::Widget) -> usize {
    widget.as_ptr() as usize
}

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
    /// The pane that the layer's pane goes beside if it is dropped now.
    target: Option<(Tile, Placement)>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PaneLayout {
        /// The panes and where each sits, from back to front.
        pub children: RefCell<Vec<Child>>,
        /// Panes that are gone, and still move out.
        pub leaving: RefCell<Vec<Child>>,
        pub motion_style: Cell<motion::Style>,
        /// The move in progress, and how far it is: 0 at the start, and 1 at
        /// the end.
        pub motion: RefCell<Option<adw::SpringAnimation>>,
        pub progress: Cell<f64>,
        pub gap: Cell<f64>,
        pub handles: RefCell<Vec<SplitHandle>>,
        /// The border being dragged, and the ratio last asked for.
        pub dragging: RefCell<Option<(SplitHandle, f64)>>,
        pub on_resize: RefCell<Option<ResizeHandler>>,
        pub floats: RefCell<Vec<FloatFrame>>,
        pub float_drag: RefCell<Option<FloatDrag>>,
        pub on_bounds: RefCell<Option<BoundsHandler>>,
        pub on_layer_press: RefCell<Option<PressHandler>>,
        pub tiles: RefCell<Vec<Tile>>,
        pub pane_drag: RefCell<Option<PaneDrag>>,
        pub pane_source: gtk::DragSource,
        pub on_drop: RefCell<Option<DropHandler>>,
        /// Shows where the dragged pane goes, over the panes.
        pub drop_mark: gtk::Box,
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
                    if this.float_at(x, y, None).is_some() {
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
                    let hold = Hold::of(gesture.current_event_state());
                    let Some((frame, grip)) = this.float_at(x, y, None).filter(|_| hold != Hold::Pane) else {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    };
                    let on_press = this.on_layer_press.borrow().clone();
                    if let Some(on_press) = on_press {
                        on_press(&frame.layer_id);
                    }
                    let anywhere = hold == Hold::Float;
                    let Some(grip) = grip.or(anywhere.then_some(FloatGrip::Move)) else {
                        // A press inside the layer belongs to the pane.
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    };
                    let resizing = matches!(grip, FloatGrip::Resize { .. });
                    // The program in the pane must not see a press that moves
                    // the pane.
                    if resizing || anywhere {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                    }
                    this.float_drag.replace(Some(FloatDrag {
                        layer_id: frame.layer_id,
                        grip,
                        start: frame.rect,
                        rect: frame.rect,
                        moving: resizing,
                        target: None,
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
                    if let Some((x, y)) = gesture.start_point() {
                        let docks = Hold::of(gesture.current_event_state()) == Hold::Pane;
                        this.aim_float(docks.then_some((x + dx, y + dy)));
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
                    let block_id = this.dragged_float_pane();
                    let target = this.float_drag.take().and_then(|drag| drag.target);
                    this.drop_mark.set_visible(false);
                    let on_drop = this.on_drop.borrow().clone();
                    if let (Some(block_id), Some((tile, placement)), Some(on_drop)) = (block_id, target, on_drop) {
                        on_drop(&block_id, &tile.block_id, placement);
                    }
                }
            ));
            // A canceled gesture also ends, and must not dock the pane.
            float_drag.connect_cancel(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| this.aim_float(None)
            ));
            widget.add_controller(float_drag);

            // Panes of the layout move by their header too, onto another
            // pane.
            self.drop_mark.add_css_class("pane-drop");
            self.drop_mark.set_can_target(false);
            self.drop_mark.set_visible(false);
            self.drop_mark.set_parent(&*widget);
            let source = &self.pane_source;
            source.set_actions(DRAG_ACTIONS);
            source.set_propagation_phase(gtk::PropagationPhase::Capture);
            source.connect_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, sequence| {
                    let hold = Hold::of(gesture.current_event_state());
                    let press = gesture.point(sequence).unwrap_or_default();
                    let Some((tile, pane)) = this.pane_to_drag(press.0, press.1, hold) else {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    };
                    // The program in the pane must not see the press.
                    if hold == Hold::Pane {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                    }
                    this.pane_drag.replace(Some(PaneDrag {
                        block_id: tile.block_id,
                        layer_id: tile.layer_id,
                        pane,
                        press,
                        preview: None,
                        target: None,
                    }));
                }
            ));
            source.connect_prepare(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                None,
                move |_, _, _| {
                    let picked_up = this.pane_drag.borrow().is_some();
                    picked_up.then(|| gdk::ContentProvider::for_value(&DraggedPane.to_value()))
                }
            ));
            source.connect_drag_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, drag| this.show_preview(drag)
            ));
            source.connect_drag_end(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _, _| {
                    this.end_pane_drag();
                }
            ));
            widget.add_controller(source.clone());

            let target = pane_target();
            target.connect_motion(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                gdk::DragAction::empty(),
                move |target, x, y| answer(target, this.aim_pane(Some((x, y))))
            ));
            target.connect_leave(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    this.aim_pane(None);
                }
            ));
            target.connect_drop(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                false,
                move |_, _, x, y| {
                    // GTK says that the pane left before it says that it was
                    // dropped, so the mark is gone by now.
                    this.aim_pane(Some((x, y)));
                    let drag = this.end_pane_drag();
                    let on_drop = this.on_drop.borrow().clone();
                    let Some((drag, on_drop)) = drag.zip(on_drop) else {
                        return false;
                    };
                    let Some((tile, placement)) = drag.target else {
                        return false;
                    };
                    on_drop(&drag.block_id, &tile.block_id, placement);
                    true
                }
            ));
            widget.add_controller(target);

            let motion = gtk::EventControllerMotion::new();
            motion.set_propagation_phase(gtk::PropagationPhase::Capture);
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |controller, x, y| {
                    let hold = Hold::of(controller.current_event_state());
                    let float = this.float_at(x, y, None);
                    let cursor = match float {
                        Some((_, None)) if hold != Hold::Nothing => Some("grab"),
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
                            .map(|handle| if handle.vertical { "row-resize" } else { "col-resize" })
                            .or_else(|| this.pane_to_drag(x, y, hold).map(|_| "grab")),
                    };
                    this.obj()
                        .set_cursor(cursor.and_then(|name| gdk::Cursor::from_name(name, None)).as_ref());
                }
            ));
            widget.add_controller(motion);
        }

        fn dispose(&self) {
            for child in self.children.take().into_iter().chain(self.leaving.take()) {
                child.place.widget.unparent();
            }
            self.drop_mark.unparent();
        }
    }

    impl PaneLayout {
        /// The pane that a drag from a point, in pixels, picks up.
        fn pane_to_drag(&self, x: f64, y: f64, hold: Hold) -> Option<(Tile, gtk::Widget)> {
            let tile = match self.float_at(x, y, None) {
                Some((_, Some(FloatGrip::Resize { .. }))) => return None,
                // Its header moves it, unless the keys say to pick it up.
                Some((frame, _)) if hold == Hold::Pane => self.tile_in(Some(&frame.layer_id), x, y)?,
                Some(_) => return None,
                None if self.handle_at(x, y).is_some() => return None,
                None => self.tile_in(None, x, y)?,
            };
            let layout = self.obj();
            let mut widget = layout.pick(x, y, gtk::PickFlags::DEFAULT)?;
            let mut in_header = false;
            loop {
                in_header |= widget.has_css_class("pane-header");
                let parent = widget.parent()?;
                if parent == *layout.upcast_ref::<gtk::Widget>() {
                    break;
                }
                widget = parent;
            }
            (in_header || hold == Hold::Pane).then_some((tile, widget))
        }

        /// The pane under a point, in pixels, of a floating layer, or of the
        /// layout behind them.
        fn tile_in(&self, layer_id: Option<&str>, x: f64, y: f64) -> Option<Tile> {
            let layout = self.obj();
            let (x, y) = (x / f64::from(layout.width()), y / f64::from(layout.height()));
            let tiles = self.tiles.borrow();
            tiles
                .iter()
                .find(|tile| tile.layer_id.as_deref() == layer_id && contains(tile.rect, x, y))
                .cloned()
        }

        /// Where a dragged pane goes if it is dropped at a point, in pixels.
        /// `from` is the floating layer that it comes from.
        fn target_at(&self, block_id: &str, from: Option<&str>, x: f64, y: f64) -> Option<(Tile, Placement)> {
            // A floating layer hides what is behind it. The pane's own layer
            // moves away.
            if self.float_at(x, y, from).is_some() {
                return None;
            }
            let layout = self.obj();
            let (width, height) = (f64::from(layout.width()), f64::from(layout.height()));
            let tile = self.tile_in(None, x, y).filter(|tile| tile.block_id != block_id)?;
            let is_here = |other: &Tile| other.layer_id.is_none() && other.block_id == block_id;
            let can_swap = self.tiles.borrow().iter().any(is_here);
            let placement = Placement::at(tile.rect, x / width, y / height, can_swap);
            Some((tile, placement))
        }

        /// The pane of the floating layer that is being dragged, if the layer
        /// has only one.
        fn dragged_float_pane(&self) -> Option<String> {
            let layer_id = self.float_drag.borrow().as_ref()?.layer_id.clone();
            let tiles = self.tiles.borrow();
            let mut panes = tiles.iter().filter(|tile| tile.layer_id.as_ref() == Some(&layer_id));
            let first = panes.next()?;
            panes.next().is_none().then(|| first.block_id.clone())
        }

        /// Shows where the dragged floating pane docks if it is dropped at a
        /// point, in pixels, or that it docks nowhere.
        fn aim_float(&self, point: Option<(f64, f64)>) {
            let block_id = self.dragged_float_pane();
            let mut drag = self.float_drag.borrow_mut();
            let Some(drag) = drag.as_mut() else {
                return;
            };
            let target = point
                .filter(|_| drag.moving && drag.grip == FloatGrip::Move)
                .zip(block_id)
                .and_then(|((x, y), block_id)| self.target_at(&block_id, Some(&drag.layer_id), x, y));
            if target != drag.target {
                self.drop_mark.set_visible(target.is_some());
                drag.target = target;
                self.obj().queue_allocate();
            }
        }

        /// Puts a small picture of the dragged pane under the pointer, held
        /// where the press was.
        fn show_preview(&self, drag: &gdk::Drag) {
            let mut pane_drag = self.pane_drag.borrow_mut();
            let Some(this) = pane_drag.as_mut() else {
                return;
            };
            let (width, height) = (f64::from(this.pane.width()), f64::from(this.pane.height()));
            let scale = (PREVIEW_SIZE / width.max(height)).min(1.0);
            // As it is now, before it dims.
            let snapshot = gtk::Snapshot::new();
            gtk::WidgetPaintable::new(Some(&this.pane)).snapshot(&snapshot, width * scale, height * scale);
            let size = graphene::Size::new((width * scale) as f32, (height * scale) as f32);
            let picture = gtk::Picture::new();
            picture.set_paintable(snapshot.to_paintable(Some(&size)).as_ref());
            let preview = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            preview.add_css_class("pane-preview");
            preview.set_overflow(gtk::Overflow::Hidden);
            preview.set_margin_top(PREVIEW_MARGIN);
            preview.set_margin_bottom(PREVIEW_MARGIN);
            preview.set_margin_start(PREVIEW_MARGIN);
            preview.set_margin_end(PREVIEW_MARGIN);
            preview.append(&picture);
            gtk::DragIcon::for_drag(drag).set_child(Some(&preview));
            let press = graphene::Point::new(this.press.0 as f32, this.press.1 as f32);
            if let Some(press) = self.obj().compute_point(&this.pane, &press) {
                let hotspot = |at: f32| PREVIEW_MARGIN + (f64::from(at) * scale) as i32;
                drag.set_hotspot(hotspot(press.x()), hotspot(press.y()));
            }
            this.pane.add_css_class("dragging");
            this.preview = Some(preview.upcast());
        }

        /// Marks where the dragged pane goes if it is dropped at a point, in
        /// pixels. Returns whether it goes anywhere.
        fn aim_pane(&self, point: Option<(f64, f64)>) -> bool {
            let mut drag = self.pane_drag.borrow_mut();
            // The pane can come from another window. A press that never became
            // a drag can be left here then.
            let Some(this) = drag.as_mut().filter(|drag| drag.preview.is_some()) else {
                return false;
            };
            let target = point.and_then(|(x, y)| self.target_at(&this.block_id, this.layer_id.as_deref(), x, y));
            let takes = target.is_some();
            if target != this.target {
                self.drop_mark.set_visible(takes);
                this.target = target;
                self.obj().queue_allocate();
            }
            takes
        }

        /// Forgets the drag of a pane, and says what it was if it had begun.
        pub fn end_pane_drag(&self) -> Option<PaneDrag> {
            let drag = self.pane_drag.take()?;
            drag.pane.remove_css_class("dragging");
            self.drop_mark.set_visible(false);
            drag.preview.is_some().then_some(drag)
        }

        /// Where the dragged pane goes if it is dropped now.
        pub fn drop_rect(&self) -> Option<Rect> {
            let (pane, float) = (self.pane_drag.borrow(), self.float_drag.borrow());
            let target = pane.as_ref().and_then(|drag| drag.target.as_ref());
            let (tile, placement) = target.or(float.as_ref().and_then(|drag| drag.target.as_ref()))?;
            Some(placement.part_of(tile.rect))
        }

        /// The front floating layer under a point, in pixels, and what a
        /// drag from there does to it: nothing, for the inside of a pane.
        /// `except` is a layer to look through.
        fn float_at(&self, x: f64, y: f64, except: Option<&str>) -> Option<(FloatFrame, Option<FloatGrip>)> {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            if width <= 0.0 || height <= 0.0 {
                return None;
            }
            let gap = self.gap.get();
            let floats = self.floats.borrow();
            let frame = floats.iter().rev().find(|frame| {
                if Some(frame.layer_id.as_str()) == except {
                    return false;
                }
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
            for child in self.children.borrow_mut().iter_mut() {
                let rect = &mut child.place.rect;
                let [x, y, w, h] = *rect;
                // The layer's panes are those inside its old bounds.
                if x >= from[0] - 1e-6
                    && y >= from[1] - 1e-6
                    && x + w <= from[0] + from[2] + 1e-6
                    && y + h <= from[1] + from[3] + 1e-6
                {
                    *rect = carry(*rect, from, to);
                    child.track = None;
                }
            }
            self.obj().queue_allocate();
        }

        /// Turns a rectangle in fractions of the layout into pixels: left,
        /// top, right, and bottom.
        fn edges(&self, [x, y, w, h]: Rect) -> [f64; 4] {
            let widget = self.obj();
            let (width, height, gap) = (f64::from(widget.width()), f64::from(widget.height()), self.gap.get());
            // Panes share the gap: half on each side of a border between two
            // panes, and half again from the layout's own margin.
            [
                (x * width + gap / 2.0).round(),
                (y * height + gap / 2.0).round(),
                ((x + w) * width - gap / 2.0).round(),
                ((y + h) * height - gap / 2.0).round(),
            ]
        }

        /// Gives a pane its size, and its place in this frame.
        fn place(&self, child: &Child) {
            let size = |rect: Rect| {
                let [left, top, right, bottom] = self.edges(rect);
                [right - left, bottom - top]
            };
            let [left, top, ..] = self.edges(child.rect_at(self.progress.get()));
            let [mut width, mut height] = size(child.place.rect);
            if let Some(track) = &child.track {
                for rect in [track.from, track.to, [0.0, 0.0, track.hold[0], track.hold[1]]] {
                    let [w, h] = size(rect);
                    (width, height) = (width.max(w), height.max(h));
                }
            }
            let transform = gsk::Transform::new().translate(&graphene::Point::new(left as f32, top as f32));
            child
                .place
                .widget
                .allocate(width.max(1.0) as i32, height.max(1.0) as i32, -1, Some(transform));
        }

        /// Draws a pane in the middle of a move: only what is in its place.
        fn draw_moving(&self, snapshot: &gtk::Snapshot, child: &Child) {
            let progress = self.progress.get();
            let layout = self.obj();
            let Some(track) = &child.track else {
                layout.snapshot_child(&child.place.widget, snapshot);
                return;
            };
            let [left, top, right, bottom] = self.edges(track.rect_at(progress)).map(|edge| edge as f32);
            if right <= left || bottom <= top {
                return;
            }
            let opacity = track.opacity_at(progress);
            if opacity < 1.0 {
                snapshot.push_opacity(opacity);
            }
            snapshot.push_clip(&graphene::Rect::new(left, top, right - left, bottom - top));
            layout.snapshot_child(&child.place.widget, snapshot);
            snapshot.pop();
            if opacity < 1.0 {
                snapshot.pop();
            }
        }

        /// Whether a change of the layout can move the panes there.
        fn can_move(&self) -> bool {
            let widget = self.obj();
            self.motion_style.get() != motion::Style::Off
                && widget.is_mapped()
                && widget.width() > 0
                && widget.height() > 0
                && widget.settings().is_gtk_enable_animations()
                // The panes follow the pointer that drags them.
                && self.dragging.borrow().is_none()
                && self.float_drag.borrow().is_none()
        }

        /// Starts the move that the tracks of the panes describe.
        fn start_motion(&self) {
            self.stop_motion();
            self.progress.set(0.0);
            let target = adw::CallbackAnimationTarget::new(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |progress| {
                    this.progress.set(progress);
                    this.obj().queue_allocate();
                    this.obj().queue_draw();
                }
            ));
            let animation = adw::SpringAnimation::builder()
                .widget(&*self.obj())
                .value_from(0.0)
                .value_to(1.0)
                .spring_params(&self.motion_style.get().spring())
                .epsilon(0.002)
                .target(&target)
                .build();
            animation.connect_done(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.finish_motion()
            ));
            self.motion.replace(Some(animation.clone()));
            animation.play();
        }

        fn stop_motion(&self) {
            // The borrow must end first, because a paused animation can call
            // back.
            let animation = self.motion.take();
            if let Some(animation) = animation {
                animation.pause();
            }
        }

        /// Puts the panes where they go, and lets go of the ones that left.
        pub fn finish_motion(&self) {
            self.stop_motion();
            self.progress.set(1.0);
            for child in self.leaving.take() {
                self.release(&child.place.widget);
            }
            for child in self.children.borrow_mut().iter_mut() {
                child.track = None;
            }
            self.obj().queue_allocate();
            self.obj().queue_draw();
        }

        /// Takes a pane out of the layout.
        fn release(&self, pane: &gtk::Widget) {
            pane.set_can_target(true);
            if pane.parent().as_ref() == Some(self.obj().upcast_ref()) {
                pane.unparent();
            }
        }

        /// Shows these panes in place of the ones before.
        pub fn show(&self, places: Vec<Place>, change: Change) {
            let current = self.children.borrow();
            if current.len() == places.len() && current.iter().zip(&places).all(|(child, place)| child.place == *place)
            {
                // A move to there goes on.
                return;
            }
            drop(current);

            let progress = self.progress.get();
            let previous = self.children.take();
            let leaving = self.leaving.take();
            let kept = |child: &Child| places.iter().any(|place| place.widget == child.place.widget);
            // A pane that was on its way out can come back.
            let before: Vec<Placed<usize>> = previous
                .iter()
                .chain(leaving.iter().filter(|child| kept(child)))
                .map(|child| child.placed(progress))
                .collect();
            let after: Vec<Placed<usize>> = places
                .iter()
                .map(|place| Placed {
                    id: id_of(&place.widget),
                    rect: place.rect,
                    floating: place.floating,
                })
                .collect();
            let plan = if self.can_move() {
                motion::plan(&before, &after, change)
            } else {
                None
            };

            // A pane that already moves keeps its size, so that its text is
            // laid out once.
            let hold = |id: usize| {
                previous
                    .iter()
                    .chain(&leaving)
                    .find(|child| id_of(&child.place.widget) == id)
                    .and_then(|child| child.track)
                    .map_or([0.0, 0.0], |track| track.hold)
            };
            let holding = |mut track: Track, id: usize| {
                let before = hold(id);
                track.hold = [track.hold[0].max(before[0]), track.hold[1].max(before[1])];
                track
            };
            let moving = plan.is_some();
            let (tracks, gone) = plan.unwrap_or_default();
            let mut tracks = tracks.into_iter();
            let children: Vec<Child> = places
                .iter()
                .map(|place| Child {
                    place: place.clone(),
                    track: tracks.next().map(|track| holding(track, id_of(&place.widget))),
                })
                .collect();
            let mut still_leaving = Vec::new();
            for mut child in leaving.iter().cloned() {
                if kept(&child) {
                    child.place.widget.set_can_target(true);
                } else if let Some(track) = child.track.as_mut().filter(|_| moving) {
                    track.fade.0 = track.opacity_at(progress);
                    track.from = track.rect_at(progress);
                    still_leaving.push(child);
                } else {
                    self.release(&child.place.widget);
                }
            }
            for child in previous.iter().filter(|child| !kept(child)) {
                let id = id_of(&child.place.widget);
                match gone.iter().find(|(gone, _)| *gone == id) {
                    Some((_, track)) => {
                        child.place.widget.set_can_target(false);
                        still_leaving.push(Child {
                            place: child.place.clone(),
                            track: Some(holding(*track, id)),
                        });
                    }
                    None => self.release(&child.place.widget),
                }
            }

            // Insert in order, so that later panes draw over earlier ones.
            let layout = self.obj();
            let mut after: Option<gtk::Widget> = None;
            for pane in children.iter().map(|child| &child.place.widget) {
                if pane.parent().as_ref() != Some(layout.upcast_ref()) {
                    if pane.parent().is_some() {
                        pane.unparent();
                    }
                    pane.set_parent(&*layout);
                }
                pane.insert_after(&*layout, after.as_ref());
                after = Some(pane.clone());
            }
            self.drop_mark.insert_after(&*layout, after.as_ref());
            self.children.replace(children);
            self.leaving.replace(still_leaving);
            if moving {
                self.start_motion();
            } else {
                self.stop_motion();
                self.progress.set(1.0);
            }
            layout.queue_allocate();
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
            for child in self.children.borrow().iter().chain(self.leaving.borrow().iter()) {
                let _ = child.place.widget.measure(orientation, -1);
            }
            let _ = self.drop_mark.measure(orientation, -1);
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _width: i32, _height: i32, _baseline: i32) {
            for child in self.children.borrow().iter().chain(self.leaving.borrow().iter()) {
                self.place(child);
            }
            if let Some(rect) = self.drop_rect() {
                self.place(&Child {
                    place: Place {
                        widget: self.drop_mark.clone().upcast(),
                        rect,
                        floating: false,
                    },
                    track: None,
                });
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if self.motion.borrow().is_none() {
                self.parent_snapshot(snapshot);
                return;
            }
            let (children, leaving) = (self.children.borrow(), self.leaving.borrow());
            let behind = |child: &&Child| child.track.is_some_and(|track| track.behind);
            // The panes that a zoomed one covers, then those that go, then
            // the others.
            for child in leaving.iter().chain(children.iter()).filter(behind) {
                self.draw_moving(snapshot, child);
            }
            for child in leaving
                .iter()
                .chain(children.iter())
                .filter(|child| !behind(child) && !child.place.floating)
            {
                self.draw_moving(snapshot, child);
            }
            for child in leaving
                .iter()
                .chain(children.iter())
                .filter(|child| !behind(child) && child.place.floating)
            {
                self.draw_moving(snapshot, child);
            }
            self.obj().snapshot_child(&self.drop_mark, snapshot);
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

    /// Sets the panes that the pointer can drag to another place. `alive` are
    /// the panes of all tabs: a drag goes on when the tab changes, and ends
    /// when its pane is gone.
    pub fn set_tiles(&self, tiles: Vec<Tile>, alive: &[&str]) {
        let imp = self.imp();
        let (gone, moved) = imp.pane_drag.borrow().as_ref().map_or((false, false), |drag| {
            (
                !alive.contains(&drag.block_id.as_str()),
                drag.target.as_ref().is_some_and(|(tile, _)| !tiles.contains(tile)),
            )
        });
        imp.tiles.replace(tiles);
        if gone {
            self.cancel_pane_drag();
        } else if moved {
            // A drop must not go where nothing shows it. The next move of the
            // pointer finds the place again.
            if let Some(drag) = imp.pane_drag.borrow_mut().as_mut() {
                drag.target = None;
            }
            imp.drop_mark.set_visible(false);
        }
    }

    /// Sets what happens when a pane is dropped on another: the dragged
    /// pane, the other, and where it goes.
    pub fn connect_pane_drop(&self, on_drop: impl Fn(&str, &str, Placement) + 'static) {
        self.imp().on_drop.replace(Some(Rc::new(on_drop)));
    }

    /// What the pointer picks up panes with.
    pub fn pane_source(&self) -> &gtk::DragSource {
        &self.imp().pane_source
    }

    /// Puts a dragged pane back. Returns whether there was one.
    pub fn cancel_pane_drag(&self) -> bool {
        let dragging = self.take_dragged_pane().is_some();
        if dragging {
            self.imp().pane_source.drag_cancel();
        }
        dragging
    }

    /// The pane that is being dragged.
    pub fn dragged_pane(&self) -> Option<String> {
        let drag = self.imp().pane_drag.borrow();
        let drag = drag.as_ref().filter(|drag| drag.preview.is_some())?;
        Some(drag.block_id.clone())
    }

    /// Ends the drag of a pane that something else takes, and says which pane
    /// it was.
    pub fn take_dragged_pane(&self) -> Option<String> {
        self.imp().end_pane_drag().map(|drag| drag.block_id)
    }

    /// The size of the picture under the pointer, while it shows.
    pub fn preview_size(&self) -> Option<[i32; 2]> {
        let drag = self.imp().pane_drag.borrow();
        let preview = drag.as_ref()?.preview.as_ref().filter(|preview| preview.is_mapped())?;
        Some([preview.width(), preview.height()])
    }

    /// Where a dragged pane goes if it is dropped now, in fractions of the
    /// layout's size.
    pub fn drop_rect(&self) -> Option<Rect> {
        self.imp().drop_rect()
    }

    /// Whether a floating layer is being dragged.
    pub fn is_dragging_float(&self) -> bool {
        self.imp().float_drag.borrow().as_ref().is_some_and(|drag| drag.moving)
    }

    /// Shows these panes, from back to front, each in its rectangle. Panes
    /// that were shown before and are not in the list are removed. The change
    /// says how they go from one to the other.
    pub fn set_panes(&self, panes: Vec<Place>, change: Change) {
        self.imp().show(panes, change);
    }

    pub fn set_motion_style(&self, style: motion::Style) {
        self.imp().motion_style.set(style);
        if style == motion::Style::Off && self.is_moving() {
            self.imp().finish_motion();
        }
    }

    /// Whether panes are on their way to another place.
    pub fn is_moving(&self) -> bool {
        self.imp().motion.borrow().is_some()
    }

    /// The part of the layout where a pane shows now, in fractions of its
    /// size. `None` for a pane that is not one of the tab's, though it can
    /// still be on its way out.
    pub fn shown_rect(&self, pane: &gtk::Widget) -> Option<Rect> {
        let imp = self.imp();
        let children = imp.children.borrow();
        let child = children.iter().find(|child| child.place.widget == *pane)?;
        Some(child.rect_at(imp.progress.get()))
    }

    /// How many panes are on their way out.
    pub fn leaving(&self) -> usize {
        self.imp().leaving.borrow().len()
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
    fn drops_a_pane_beside_another_or_swaps_them() {
        let rect = [0.5, 0.0, 0.5, 1.0];
        let beside = |vertical, before| Placement::Beside { vertical, before };
        assert_eq!(Placement::at(rect, 0.75, 0.5, true), Placement::Swap);
        assert_eq!(Placement::at(rect, 0.55, 0.5, true), beside(false, true));
        assert_eq!(Placement::at(rect, 0.95, 0.5, true), beside(false, false));
        assert_eq!(Placement::at(rect, 0.75, 0.1, true), beside(true, true));
        assert_eq!(Placement::at(rect, 0.75, 0.9, true), beside(true, false));
        // In a corner, the nearer edge wins.
        assert_eq!(Placement::at(rect, 0.52, 0.1, true), beside(false, true));
        assert_eq!(Placement::Swap.part_of(rect), rect);
        assert_eq!(beside(false, false).part_of(rect), [0.75, 0.0, 0.25, 1.0]);
        assert_eq!(beside(true, true).part_of(rect), [0.5, 0.0, 0.5, 0.5]);
        assert_eq!(beside(true, false).part_of(rect), [0.5, 0.5, 0.5, 0.5]);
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
