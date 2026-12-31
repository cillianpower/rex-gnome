//! The command palette: a search field over a list of choices.
//!
//! One widget serves the Command Palette, the session picker, and prompts
//! for a line of text such as a new name.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

/// The most height that the list takes.
const LIST_HEIGHT: i32 = 420;

/// The height that is left for the rest of the palette and its margins, in a
/// window that is too low for the whole list.
const AROUND_LIST: i32 = 170;

/// One row of the palette.
#[derive(Clone)]
pub struct Item {
    pub title: String,
    /// Dimmed text after the title, such as the host a session is on.
    pub detail: String,
    /// The keys that do the same thing, shown at the end of the row.
    pub shortcut: String,
    /// A heading shown above the first row of each group.
    pub group: String,
    /// The name of a picture to show before the title. Empty for none.
    pub icon: String,
    pub activate: Rc<dyn Fn()>,
    /// What Ctrl+Return does with the row, such as changing its shortcut.
    pub alternate: Option<Rc<dyn Fn()>>,
    /// Whether the row shows only while nothing is typed, so that typed
    /// text can never choose it.
    pub only_when_empty: bool,
}

impl Item {
    pub fn new(title: impl Into<String>, activate: impl Fn() + 'static) -> Self {
        Self {
            title: title.into(),
            detail: String::new(),
            shortcut: String::new(),
            group: String::new(),
            icon: String::new(),
            activate: Rc::new(activate),
            alternate: None,
            only_when_empty: false,
        }
    }

    /// Sets what Ctrl+Return does with the row.
    pub fn alternate(mut self, alternate: impl Fn() + 'static) -> Self {
        self.alternate = Some(Rc::new(alternate));
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = shortcut.into();
        self
    }

    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    /// Shows the row only while nothing is typed.
    pub fn only_when_empty(mut self) -> Self {
        self.only_when_empty = true;
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = icon.into();
        self
    }
}

type Submit = Rc<dyn Fn(String)>;

/// A list where any number of rows can be ticked before the answer goes.
struct Multiple {
    /// Whether each item is ticked, in the order of the items.
    checked: Vec<bool>,
    /// The name of what Ctrl+Return does, such as `Stage`.
    label: String,
    /// Takes the indexes of the ticked items, in order.
    confirm: Rc<dyn Fn(Vec<usize>)>,
}

#[derive(Default)]
struct State {
    open: bool,
    /// The keys that came while the dialog could not take them yet.
    early_keys: Option<Vec<(gdk::Key, gdk::ModifierType)>>,
    items: Vec<Item>,
    /// The items that match the query, as indexes into `items`.
    shown: Vec<usize>,
    /// What Return does with the typed text when no row is chosen: creates
    /// something by that name, or answers a prompt.
    submit: Option<Submit>,
    /// The label of the row that offers `submit`, such as `New Session`.
    submit_label: String,
    /// Whether that row shows the label alone, without the typed text.
    submit_fixed: bool,
    /// Whether that row shows only once something is typed.
    submit_needs_text: bool,
    multiple: Option<Multiple>,
    on_close: Option<Rc<dyn Fn()>>,
    /// What to do when the palette closes without an answer, for a question
    /// that someone is waiting on.
    on_dismiss: Option<Rc<dyn Fn()>>,
    /// Whether Ctrl+J and Ctrl+K move through the list. Otherwise Ctrl+K
    /// deletes to the end of the line.
    no_vim_keys: bool,
}

#[derive(Clone)]
pub struct Palette {
    /// A dialog of libadwaita, so that it looks and behaves like the others,
    /// under a person's own `gtk.css` too.
    dialog: adw::Dialog,
    window: glib::WeakRef<adw::ApplicationWindow>,
    card: gtk::Box,
    heading: gtk::Label,
    entry: gtk::Entry,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    footer: gtk::Label,
    state: Rc<RefCell<State>>,
}

/// Whether every character of `query` appears in `text` in order, ignoring
/// case. An empty query matches everything.
fn matches(text: &str, query: &str) -> bool {
    let mut characters = text.chars().flat_map(char::to_lowercase);
    query
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|character| !character.is_whitespace())
        .all(|wanted| characters.any(|character| character == wanted))
}

impl Palette {
    pub fn new(window: &adw::ApplicationWindow) -> Self {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("palette");

        // Says what is being asked, for a question from a script.
        let heading = gtk::Label::new(None);
        heading.add_css_class("palette-title");
        heading.set_xalign(0.0);
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        heading.set_visible(false);
        card.append(&heading);

        let entry = gtk::Entry::new();
        entry.add_css_class("palette-entry");
        entry.set_icon_from_icon_name(gtk::EntryIconPosition::Primary, Some("system-search-symbolic"));
        card.append(&entry);

        let list = gtk::ListBox::new();
        list.add_css_class("palette-list");
        list.set_selection_mode(gtk::SelectionMode::Browse);
        list.set_activate_on_single_click(true);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(LIST_HEIGHT);
        scroller.set_child(Some(&list));
        card.append(&scroller);
        // Says what the keys do, as on the Mac.
        let footer = gtk::Label::new(None);
        footer.add_css_class("palette-footer");
        footer.set_xalign(1.0);
        footer.set_visible(false);
        card.append(&footer);

        let dialog = adw::Dialog::builder()
            .child(&card)
            .follows_content_size(true)
            .focus_widget(&entry)
            .build();
        dialog.add_css_class("palette-dialog");

        let palette = Self {
            dialog,
            window: window.downgrade(),
            card,
            heading,
            entry,
            list,
            scroller,
            footer,
            state: Rc::new(RefCell::new(State::default())),
        };
        palette.connect();
        palette
    }

    fn connect(&self) {
        // The dialog covers the window, and dims what is around its card. A
        // click there closes the palette, as it closes a menu.
        let outside = gtk::GestureClick::new();
        outside.set_propagation_phase(gtk::PropagationPhase::Capture);
        outside.connect_pressed(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |gesture, _, x, y| {
                let on_card = palette
                    .dialog
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .is_some_and(|widget| widget == palette.card || widget.is_ancestor(&palette.card));
                if !on_card {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    palette.close();
                }
            }
        ));
        self.dialog.add_controller(outside);
        // Something else can close a dialog too, such as a swipe.
        self.dialog.connect_closed(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |_| palette.close()
        ));

        self.entry.connect_changed(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |_| palette.refilter()
        ));
        self.entry.connect_activate(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |_| palette.activate_selected()
        ));
        self.list.connect_row_activated(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |_, row| palette.activate_row(row.index())
        ));

        // The entry keeps the focus, so it moves the selection itself.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |_, key, _, state| {
                if palette.take_key(key, state) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        self.entry.add_controller(keys);
    }

    /// Does what a key means in the palette. Returns false for a key that is
    /// the field's own.
    fn take_key(&self, key: gdk::Key, state: gdk::ModifierType) -> bool {
        let control = state.contains(gdk::ModifierType::CONTROL_MASK);
        match key {
            gdk::Key::Return | gdk::Key::KP_Enter if control && self.is_multiple() => self.confirm_checked(),
            gdk::Key::Return | gdk::Key::KP_Enter if control => self.alternate_selected(),
            gdk::Key::Escape => self.close(),
            gdk::Key::Down => self.move_selection(1),
            gdk::Key::Up => self.move_selection(-1),
            gdk::Key::n if control => self.move_selection(1),
            gdk::Key::p if control => self.move_selection(-1),
            gdk::Key::j if control && self.vim_keys() => self.move_selection(1),
            gdk::Key::k if control && self.vim_keys() => self.move_selection(-1),
            gdk::Key::k if control => {
                let position = self.entry.position();
                self.entry.delete_text(position, -1);
            }
            _ => return false,
        }
        true
    }

    /// Keeps a key that came before the dialog can take it. Returns false
    /// once the dialog can.
    pub fn hold_key(&self, key: gdk::Key, state: gdk::ModifierType) -> bool {
        match &mut self.state.borrow_mut().early_keys {
            Some(keys) => {
                keys.push((key, state));
                true
            }
            None => false,
        }
    }

    /// Does what the keys mean that came too early.
    fn take_early_keys(&self) {
        let keys = self.state.borrow_mut().early_keys.take();
        for (key, state) in keys.unwrap_or_default() {
            // A key before this one can have closed the palette, or opened it
            // anew.
            if !self.is_open() {
                return;
            }
            if self.hold_key(key, state) || self.take_key(key, state) {
                continue;
            }
            let command = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
            match key {
                gdk::Key::Return | gdk::Key::KP_Enter => self.activate_selected(),
                gdk::Key::BackSpace if self.entry.selection_bounds().is_some() => self.entry.delete_selection(),
                gdk::Key::BackSpace => self
                    .entry
                    .delete_text((self.entry.position() - 1).max(0), self.entry.position()),
                _ if state.intersects(command) => {}
                _ => {
                    if let Some(character) = key.to_unicode().filter(|character| !character.is_control()) {
                        self.entry.delete_selection();
                        let mut position = self.entry.position();
                        self.entry.insert_text(&character.to_string(), &mut position);
                        self.entry.set_position(position);
                    }
                }
            }
        }
    }

    /// The titles of the rows shown, for tests.
    pub fn row_titles(&self) -> Vec<String> {
        let state = self.state.borrow();
        state
            .shown
            .iter()
            .map(|&index| state.items[index].title.clone())
            .collect()
    }

    /// The titles of the ticked rows of a list that takes several, for
    /// tests.
    pub fn checked_titles(&self) -> Vec<String> {
        let state = self.state.borrow();
        let Some(multiple) = &state.multiple else {
            return Vec::new();
        };
        state
            .items
            .iter()
            .zip(&multiple.checked)
            .filter(|(_, checked)| **checked)
            .map(|(item, _)| item.title.clone())
            .collect()
    }

    /// The text under the list, which says what the keys do.
    pub fn footer_text(&self) -> String {
        self.footer.text().to_string()
    }

    pub fn is_open(&self) -> bool {
        self.state.borrow().open
    }

    /// The widget that gets the keys while the palette is open.
    pub fn dialog(&self) -> &gtk::Widget {
        self.dialog.upcast_ref()
    }

    /// Whether a dialog of the window is the palette.
    pub fn is(&self, dialog: &adw::Dialog) -> bool {
        self.dialog == *dialog
    }

    /// What the palette shows, for tests.
    pub fn card(&self) -> &gtk::Widget {
        self.card.upcast_ref()
    }

    fn is_multiple(&self) -> bool {
        self.state.borrow().multiple.is_some()
    }

    /// Sets what happens after the palette closes, such as returning the
    /// focus to the terminal.
    pub fn set_on_close(&self, on_close: impl Fn() + 'static) {
        self.state.borrow_mut().on_close = Some(Rc::new(on_close));
    }

    /// Opens the palette over a list of choices.
    pub fn open(&self, placeholder: &str, items: Vec<Item>) {
        self.show(placeholder, "", items, None, "");
    }

    /// Opens the palette over a list, with a last row that makes something
    /// new from the typed text.
    pub fn open_with_create(
        &self,
        placeholder: &str,
        items: Vec<Item>,
        create_label: &str,
        create: impl Fn(String) + 'static,
    ) {
        self.show(placeholder, "", items, Some(Rc::new(create)), create_label);
    }

    /// Opens the palette over a list where Return ticks a row and
    /// Ctrl+Return sends the ticked rows. `checked` says which rows start
    /// ticked.
    pub fn open_multiple(
        &self,
        placeholder: &str,
        initial: &str,
        items: Vec<Item>,
        checked: Vec<bool>,
        label: &str,
        confirm: impl Fn(Vec<usize>) + 'static,
    ) {
        let mut checked = checked;
        checked.resize(items.len(), false);
        self.show(placeholder, initial, items, None, "");
        self.state.borrow_mut().multiple = Some(Multiple {
            checked,
            label: label.to_owned(),
            confirm: Rc::new(confirm),
        });
        self.refilter();
    }

    /// Asks for a new name for something. The field starts empty, with the
    /// current name as its hint. `items` are rows to choose in place of
    /// typing, such as one that restores a default name.
    pub fn rename(&self, current: &str, items: Vec<Item>, label: &str, submit: impl Fn(String) + 'static) {
        self.show(current, "", items, Some(Rc::new(submit)), label);
        self.state.borrow_mut().submit_needs_text = true;
        self.refilter();
    }

    /// Asks for one line of text, with a row that sends it. The row reads
    /// `label`, or `Use` and the typed text when `label` is empty.
    pub fn prompt_with_row(&self, placeholder: &str, initial: &str, label: &str, submit: impl Fn(String) + 'static) {
        let fixed = !label.is_empty();
        self.show(
            placeholder,
            initial,
            Vec::new(),
            Some(Rc::new(submit)),
            if fixed { label } else { "Use" },
        );
        self.state.borrow_mut().submit_fixed = fixed;
        self.refilter();
    }

    /// Shows what is being asked above the field, until the palette closes.
    pub fn set_heading(&self, heading: &str) {
        self.heading.set_text(heading);
        self.heading.set_visible(!heading.is_empty());
    }

    /// Sets whether Ctrl+J and Ctrl+K move through the list.
    pub fn set_vim_keys(&self, vim_keys: bool) {
        self.state.borrow_mut().no_vim_keys = !vim_keys;
    }

    fn vim_keys(&self) -> bool {
        !self.state.borrow().no_vim_keys
    }

    /// Moves the highlight down a row, or with a negative number up.
    pub fn step(&self, rows: i32) {
        if self.is_open() {
            self.move_selection(rows);
        }
    }

    /// The text in the field.
    pub fn query(&self) -> String {
        self.entry.text().to_string()
    }

    /// Puts text in the field of the open palette, as if it was typed.
    pub fn set_query(&self, text: &str) {
        self.entry.set_text(text);
        self.entry.set_position(-1);
    }

    /// Sets what happens if the open palette closes without an answer.
    pub fn set_on_dismiss(&self, on_dismiss: impl Fn() + 'static) {
        self.state.borrow_mut().on_dismiss = Some(Rc::new(on_dismiss));
    }

    /// Asks for one line of text.
    pub fn prompt(&self, placeholder: &str, initial: &str, submit: impl Fn(String) + 'static) {
        self.show(placeholder, initial, Vec::new(), Some(Rc::new(submit)), "");
    }

    fn show(&self, placeholder: &str, initial: &str, items: Vec<Item>, submit: Option<Submit>, submit_label: &str) {
        // A palette that is open over another one replaces it.
        let dismissed = self.state.borrow_mut().on_dismiss.take();
        if let Some(dismissed) = dismissed {
            dismissed();
        }
        self.set_heading("");
        {
            let mut state = self.state.borrow_mut();
            state.items = items;
            state.submit = submit;
            state.submit_label = submit_label.to_owned();
            state.submit_fixed = false;
            state.submit_needs_text = false;
            state.multiple = None;
        }
        self.entry.set_placeholder_text(Some(placeholder));
        self.entry.set_text(initial);
        self.dialog.set_title(placeholder);
        self.scroller.set_min_content_height(-1);
        let was_open = std::mem::replace(&mut self.state.borrow_mut().open, true);
        let window = self.window.upgrade();
        self.dialog.present(window.as_ref());
        if !was_open {
            // The dialog gives its field the focus in the second frame, and
            // selects the text there. What was typed by then would be lost.
            // GTK calls the newest callback first, so this one waits for the
            // frame after that.
            self.state.borrow_mut().early_keys = Some(Vec::new());
            let frames = Cell::new(0);
            self.dialog.add_tick_callback(glib::clone!(
                #[strong(rename_to = palette)]
                self,
                move |_, _| {
                    frames.set(frames.get() + 1);
                    if frames.get() < 3 {
                        return glib::ControlFlow::Continue;
                    }
                    palette.take_early_keys();
                    glib::ControlFlow::Break
                }
            ));
        }
        self.refilter();
        // The dialog is in the middle of the window. It keeps its height
        // while fewer rows match, so that the field stays in its place.
        let room = window.map_or(LIST_HEIGHT, |window| window.height() - AROUND_LIST);
        let (_, rows, _, _) = self.list.measure(gtk::Orientation::Vertical, -1);
        if self.list.row_at_index(0).is_some() {
            self.scroller
                .set_min_content_height(rows.min(room).clamp(0, LIST_HEIGHT));
        }
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    pub fn close(&self) {
        if !std::mem::take(&mut self.state.borrow_mut().open) {
            return;
        }
        self.dialog.force_close();
        self.set_heading("");
        let (on_close, on_dismiss) = {
            let mut state = self.state.borrow_mut();
            state.early_keys = None;
            state.items.clear();
            state.shown.clear();
            state.submit = None;
            state.multiple = None;
            (state.on_close.clone(), state.on_dismiss.take())
        };
        if let Some(on_dismiss) = on_dismiss {
            on_dismiss();
        }
        if let Some(on_close) = on_close {
            on_close();
        }
    }

    fn refilter(&self) {
        let query = self.entry.text();
        self.rebuild(&query, 0);
    }

    /// Lists the rows that match `query`, and highlights the one at
    /// `selected`.
    fn rebuild(&self, query: &str, selected: i32) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }

        let mut state = self.state.borrow_mut();
        let shown: Vec<usize> = state
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if item.only_when_empty {
                    query.trim().is_empty()
                } else {
                    matches(&item.title, query) || matches(&item.detail, query)
                }
            })
            .map(|(index, _)| index)
            .collect();

        let mut group = String::new();
        for &index in &shown {
            let item = &state.items[index];
            let check = state.multiple.as_ref().map(|multiple| multiple.checked[index]);
            let row = item_row(item, item.group != group && !item.group.is_empty(), check);
            group.clone_from(&item.group);
            self.list.append(&row);
        }
        // A row that makes something new from the typed text.
        let submit_shown = !(state.submit_needs_text && query.trim().is_empty());
        if state.submit.is_some() && !state.submit_label.is_empty() && submit_shown {
            let title = if state.submit_fixed || query.trim().is_empty() {
                state.submit_label.clone()
            } else {
                format!("{} “{}”", state.submit_label, query.trim())
            };
            self.list.append(&item_row(&Item::new(title, || {}), false, None));
        }
        let alternates = shown.iter().any(|&index| state.items[index].alternate.is_some());
        state.shown = shown;
        let footer = match &state.multiple {
            Some(multiple) => {
                let count = multiple.checked.iter().filter(|checked| **checked).count();
                let label = if multiple.label.is_empty() {
                    "Confirm"
                } else {
                    &multiple.label
                };
                format!("{label} ({count})  Ctrl+Return      Tick  Return")
            }
            None if alternates => "Change Shortcut  Ctrl+Return      Run  Return".to_owned(),
            None => String::new(),
        };
        drop(state);
        self.footer.set_visible(!footer.is_empty());
        self.footer.set_text(&footer);

        self.scroller
            .set_visible(self.list.row_at_index(0).is_some() || self.scroller.min_content_height() > 0);
        let row = self.list.row_at_index(selected).or_else(|| self.list.row_at_index(0));
        if let Some(row) = row {
            self.list.select_row(Some(&row));
        }
    }

    /// Sends the ticked rows of a list that takes several.
    fn confirm_checked(&self) {
        let answer = {
            let state = self.state.borrow();
            state.multiple.as_ref().map(|multiple| {
                let ticked: Vec<usize> = multiple
                    .checked
                    .iter()
                    .enumerate()
                    .filter(|(_, checked)| **checked)
                    .map(|(index, _)| index)
                    .collect();
                (multiple.confirm.clone(), ticked)
            })
        };
        let Some((confirm, ticked)) = answer else {
            return;
        };
        self.state.borrow_mut().on_dismiss = None;
        self.close();
        confirm(ticked);
    }

    /// Runs the chosen row's Ctrl+Return action, after closing.
    fn alternate_selected(&self) {
        let Some(row) = self.list.selected_row() else {
            return;
        };
        let alternate = {
            let state = self.state.borrow();
            state
                .shown
                .get(row.index() as usize)
                .and_then(|&index| state.items[index].alternate.clone())
        };
        if let Some(alternate) = alternate {
            self.close();
            alternate();
        }
    }

    fn move_selection(&self, delta: i32) {
        let current = self.list.selected_row().map_or(-1, |row| row.index());
        let mut count = 0;
        while self.list.row_at_index(count).is_some() {
            count += 1;
        }
        if count == 0 {
            return;
        }
        let next = (current + delta).rem_euclid(count);
        if let Some(row) = self.list.row_at_index(next) {
            self.list.select_row(Some(&row));
            // Keep the chosen row in view without moving the focus.
            let adjustment = self.scroller.vadjustment();
            if let Some(bounds) = row.compute_bounds(&self.list) {
                let (top, bottom) = (f64::from(bounds.y()), f64::from(bounds.y() + bounds.height()));
                if top < adjustment.value() {
                    adjustment.set_value(top);
                } else if bottom > adjustment.value() + adjustment.page_size() {
                    adjustment.set_value(bottom - adjustment.page_size());
                }
            }
        }
    }

    fn activate_selected(&self) {
        match self.list.selected_row() {
            Some(row) => self.activate_row(row.index()),
            None => self.activate_row(-1),
        }
    }

    fn activate_row(&self, index: i32) {
        if self.is_multiple() {
            // Return ticks the row. The list stays open for more.
            {
                let mut state = self.state.borrow_mut();
                let item = usize::try_from(index)
                    .ok()
                    .and_then(|index| state.shown.get(index).copied());
                if let (Some(item), Some(multiple)) = (item, state.multiple.as_mut()) {
                    multiple.checked[item] = !multiple.checked[item];
                }
            }
            let query = self.entry.text();
            let offset = self.scroller.vadjustment().value();
            self.rebuild(&query, index);
            self.scroller.vadjustment().set_value(offset);
            self.entry.grab_focus_without_selecting();
            return;
        }
        let query = self.entry.text().trim().to_owned();
        let (item, submit) = {
            let state = self.state.borrow();
            let item = usize::try_from(index)
                .ok()
                .and_then(|index| state.shown.get(index))
                .map(|&index| state.items[index].activate.clone());
            (item, state.submit.clone())
        };
        // A choice or typed text is an answer, so the question isn't
        // dismissed. Return on an empty list with nothing to submit is.
        if item.is_some() || submit.is_some() {
            self.state.borrow_mut().on_dismiss = None;
        }
        self.close();
        match (item, submit) {
            (Some(activate), _) => activate(),
            (None, Some(submit)) => submit(query),
            (None, None) => {}
        }
    }
}

/// One row. `check` is whether the row is ticked, in a list that takes
/// several.
fn item_row(item: &Item, with_heading: bool, check: Option<bool>) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if with_heading {
        let heading = gtk::Label::new(Some(&item.group));
        heading.add_css_class("palette-heading");
        heading.set_xalign(0.0);
        content.append(&heading);
    }

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.add_css_class("palette-row");
    if let Some(checked) = check {
        let mark = gtk::Image::from_icon_name("object-select-symbolic");
        mark.add_css_class("palette-check");
        // An empty mark keeps its place, so that the titles line up.
        mark.set_opacity(if checked { 1.0 } else { 0.0 });
        line.append(&mark);
    }
    if !item.icon.is_empty() {
        let icon = gtk::Image::from_icon_name(&item.icon);
        icon.add_css_class("palette-icon");
        line.append(&icon);
    }
    let title = gtk::Label::new(Some(&item.title));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    line.append(&title);
    if !item.detail.is_empty() {
        let detail = gtk::Label::new(Some(&item.detail));
        detail.add_css_class("dim-label");
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        line.append(&detail);
    }
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    line.append(&spacer);
    if !item.shortcut.is_empty() {
        let shortcut = gtk::Label::new(Some(&item.shortcut));
        shortcut.add_css_class("palette-shortcut");
        line.append(&shortcut);
    }
    content.append(&line);

    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&content));
    row
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_characters_in_order() {
        assert!(matches("New Session", ""));
        assert!(matches("New Session", "ns"));
        assert!(matches("New Session", "new ses"));
        assert!(matches("Split Right", "SPLIT"));
        assert!(!matches("New Tab", "tn"));
        assert!(!matches("New Tab", "x"));
    }
}
