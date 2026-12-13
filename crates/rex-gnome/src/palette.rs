//! The command palette: a search field over a list of choices.
//!
//! One widget serves the Command Palette, the session picker, and prompts
//! for a line of text such as a new name.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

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
    pub activate: Rc<dyn Fn()>,
    /// What Ctrl+Return does with the row, such as changing its shortcut.
    pub alternate: Option<Rc<dyn Fn()>>,
}

impl Item {
    pub fn new(title: impl Into<String>, activate: impl Fn() + 'static) -> Self {
        Self {
            title: title.into(),
            detail: String::new(),
            shortcut: String::new(),
            group: String::new(),
            activate: Rc::new(activate),
            alternate: None,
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
}

type Submit = Rc<dyn Fn(String)>;

#[derive(Default)]
struct State {
    items: Vec<Item>,
    /// The items that match the query, as indexes into `items`.
    shown: Vec<usize>,
    /// What Return does with the typed text when no row is chosen: creates
    /// something by that name, or answers a prompt.
    submit: Option<Submit>,
    /// The label of the row that offers `submit`, such as `New Session`.
    submit_label: String,
    on_close: Option<Rc<dyn Fn()>>,
    /// What to do when the palette closes without an answer, for a question
    /// that someone is waiting on.
    on_dismiss: Option<Rc<dyn Fn()>>,
}

#[derive(Clone)]
pub struct Palette {
    /// The layer to put over the window's content.
    pub root: gtk::Box,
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
    pub fn new() -> Self {
        // The root covers the window, so that a click outside the card
        // closes the palette.
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("palette-scrim");
        root.set_visible(false);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("palette");
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::Start);
        card.set_margin_top(48);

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
        scroller.set_max_content_height(420);
        scroller.set_child(Some(&list));
        card.append(&scroller);
        // Says what the keys do, as on the Mac.
        let footer = gtk::Label::new(None);
        footer.add_css_class("palette-footer");
        footer.set_xalign(1.0);
        footer.set_visible(false);
        card.append(&footer);
        root.append(&card);

        let palette = Self {
            root,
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
        let outside = gtk::GestureClick::new();
        outside.connect_pressed(glib::clone!(
            #[strong(rename_to = palette)]
            self,
            move |gesture, _, x, y| {
                // Only a click on the scrim itself counts, not one that
                // reached it through the card.
                let on_card = palette
                    .root
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .is_some_and(|widget| widget != *palette.root.upcast_ref::<gtk::Widget>());
                if !on_card {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    palette.close();
                }
            }
        ));
        self.root.add_controller(outside);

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
                let control = state.contains(gdk::ModifierType::CONTROL_MASK);
                match key {
                    gdk::Key::Return | gdk::Key::KP_Enter if control => palette.alternate_selected(),
                    gdk::Key::Escape => palette.close(),
                    gdk::Key::Down => palette.move_selection(1),
                    gdk::Key::Up => palette.move_selection(-1),
                    gdk::Key::n | gdk::Key::j if control => palette.move_selection(1),
                    gdk::Key::p | gdk::Key::k if control => palette.move_selection(-1),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        self.entry.add_controller(keys);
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

    pub fn is_open(&self) -> bool {
        self.root.is_visible()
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

    /// Shows what is being asked above the field, until the palette closes.
    pub fn set_heading(&self, heading: &str) {
        self.heading.set_text(heading);
        self.heading.set_visible(!heading.is_empty());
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
        }
        self.entry.set_placeholder_text(Some(placeholder));
        self.entry.set_text(initial);
        self.root.set_visible(true);
        self.refilter();
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    pub fn close(&self) {
        if !self.is_open() {
            return;
        }
        self.root.set_visible(false);
        self.set_heading("");
        let (on_close, on_dismiss) = {
            let mut state = self.state.borrow_mut();
            state.items.clear();
            state.shown.clear();
            state.submit = None;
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
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }

        let mut state = self.state.borrow_mut();
        let shown: Vec<usize> = state
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches(&item.title, &query) || matches(&item.detail, &query))
            .map(|(index, _)| index)
            .collect();

        let mut group = String::new();
        for &index in &shown {
            let item = &state.items[index];
            let row = item_row(item, item.group != group && !item.group.is_empty());
            group.clone_from(&item.group);
            self.list.append(&row);
        }
        // A row that makes something new from the typed text.
        if state.submit.is_some() && !state.submit_label.is_empty() {
            let title = if query.trim().is_empty() {
                state.submit_label.clone()
            } else {
                format!("{} “{}”", state.submit_label, query.trim())
            };
            self.list.append(&item_row(&Item::new(title, || {}), false));
        }
        let alternates = shown.iter().any(|&index| state.items[index].alternate.is_some());
        state.shown = shown;
        drop(state);
        self.footer.set_visible(alternates);
        self.footer.set_text(if alternates {
            "Change Shortcut  Ctrl+Return      Run  Return"
        } else {
            ""
        });

        self.scroller.set_visible(self.list.row_at_index(0).is_some());
        if let Some(first) = self.list.row_at_index(0) {
            self.list.select_row(Some(&first));
        }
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

fn item_row(item: &Item, with_heading: bool) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if with_heading {
        let heading = gtk::Label::new(Some(&item.group));
        heading.add_css_class("palette-heading");
        heading.set_xalign(0.0);
        content.append(&heading);
    }

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.add_css_class("palette-row");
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
