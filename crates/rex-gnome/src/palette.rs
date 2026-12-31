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
    /// What the next opening asks, above the field.
    heading: String,
    /// Whether the next opening is a question from a script.
    question: bool,
    /// The button that the next opening hangs from, and the side of it that
    /// the menu lines up with.
    from: Option<(gtk::MenuButton, gtk::Align)>,
}

#[derive(Clone)]
pub struct Palette {
    /// A menu, so that it looks like the menus of a right click, under a
    /// person's own `gtk.css` and on a desktop that blurs what is behind
    /// menus too.
    popover: gtk::Popover,
    /// The button that the palette hangs from, unless an opening has one of
    /// its own.
    pub button: gtk::MenuButton,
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
    /// Makes the palette of a window, for a button of its toolbar.
    pub fn new(button: &gtk::MenuButton) -> Self {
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
        list.set_placeholder(Some(&{
            let none = gtk::Label::new(Some("No Results"));
            none.add_css_class("dim-label");
            none
        }));
        let scroller = gtk::ScrolledWindow::new();
        // GTK closes a popover that has less room than its content needs. So
        // no row may need more than the ones that were there at first.
        scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_width(true);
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

        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        popover.set_has_arrow(false);
        popover.set_child(Some(&card));

        let palette = Self {
            popover,
            button: button.clone(),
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
        // A click beside the menu closes it, and so can the desktop.
        self.popover.connect_closed(glib::clone!(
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
                let control = state.contains(gdk::ModifierType::CONTROL_MASK);
                match key {
                    gdk::Key::Return | gdk::Key::KP_Enter if control && palette.is_multiple() => {
                        palette.confirm_checked();
                    }
                    gdk::Key::Return | gdk::Key::KP_Enter if control => palette.alternate_selected(),
                    gdk::Key::Escape => palette.close(),
                    gdk::Key::Down | gdk::Key::Tab => palette.move_selection(1),
                    gdk::Key::Up | gdk::Key::ISO_Left_Tab => palette.move_selection(-1),
                    gdk::Key::n if control => palette.move_selection(1),
                    gdk::Key::p if control => palette.move_selection(-1),
                    gdk::Key::j if control && palette.vim_keys() => palette.move_selection(1),
                    gdk::Key::k if control && palette.vim_keys() => palette.move_selection(-1),
                    gdk::Key::k if control => {
                        let position = palette.entry.position();
                        palette.entry.delete_text(position, -1);
                    }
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

    /// Whether the keys go to the palette. A question can stay open while a
    /// person works in a terminal.
    pub fn has_focus(&self) -> bool {
        let focus = self.popover.root().and_then(|root| root.focus());
        self.is_open() && focus.is_some_and(|widget| widget.is_ancestor(&self.popover))
    }

    /// The menu, which has keys of its own.
    pub fn menu(&self) -> &gtk::Popover {
        &self.popover
    }

    /// What the menu holds.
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
        self.show(placeholder, "", items, None, "", |_| {});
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
        self.show(placeholder, "", items, Some(Rc::new(create)), create_label, |_| {});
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
        self.show(placeholder, initial, items, None, "", |state| {
            state.multiple = Some(Multiple {
                checked,
                label: label.to_owned(),
                confirm: Rc::new(confirm),
            });
        });
    }

    /// Asks for a new name for something. The field starts empty, with the
    /// current name as its hint. `items` are rows to choose in place of
    /// typing, such as one that restores a default name.
    pub fn rename(&self, current: &str, items: Vec<Item>, label: &str, submit: impl Fn(String) + 'static) {
        self.show(current, "", items, Some(Rc::new(submit)), label, |state| {
            state.submit_needs_text = true;
        });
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
            |state| state.submit_fixed = fixed,
        );
    }

    /// Shows what is being asked above the field, the next time that the
    /// palette opens.
    pub fn with_heading(&self, heading: &str) -> &Self {
        heading.clone_into(&mut self.state.borrow_mut().heading);
        self
    }

    /// Makes the next opening a question from a script. It stays until it has
    /// an answer or Escape, so a click in a terminal does not cancel it.
    pub fn question(&self, heading: &str) -> &Self {
        self.state.borrow_mut().question = true;
        self.with_heading(heading)
    }

    /// Hangs the palette from another button, the next time that it opens.
    /// `side` is the side of the button that the menu lines up with.
    pub fn from(&self, button: &gtk::MenuButton, side: gtk::Align) -> &Self {
        self.state.borrow_mut().from = Some((button.clone(), side));
        self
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
        self.show(placeholder, initial, Vec::new(), Some(Rc::new(submit)), "", |_| {});
    }

    /// Opens the palette. `adjust` sets the rest of the state.
    fn show(
        &self,
        placeholder: &str,
        initial: &str,
        items: Vec<Item>,
        submit: Option<Submit>,
        submit_label: &str,
        adjust: impl FnOnce(&mut State),
    ) {
        let (heading, question, from) = {
            let mut state = self.state.borrow_mut();
            (
                std::mem::take(&mut state.heading),
                std::mem::take(&mut state.question),
                state.from.take(),
            )
        };
        // A palette that is open over another one replaces it.
        self.close();
        // What is there stays there until the palette closes, because GTK
        // closes a popover that needs more room than it has.
        self.heading.set_text(&heading);
        self.heading.set_visible(!heading.is_empty());
        self.scroller.set_visible(!items.is_empty() || !submit_label.is_empty());
        {
            let mut state = self.state.borrow_mut();
            state.items = items;
            state.submit = submit;
            state.submit_label = submit_label.to_owned();
            state.submit_fixed = false;
            state.submit_needs_text = false;
            state.multiple = None;
            adjust(&mut state);
            let hints = state.multiple.is_some() || state.items.iter().any(|item| item.alternate.is_some());
            self.footer.set_visible(hints);
        }
        self.entry.set_placeholder_text(Some(placeholder));
        self.entry.set_text(initial);
        self.refilter();
        self.state.borrow_mut().open = true;
        let (button, side) = from.unwrap_or_else(|| (self.button.clone(), gtk::Align::End));
        // GNOME refuses a menu that closes by itself when no key or click in
        // this window asked for it, as when a script opens it.
        let active = button
            .root()
            .and_downcast::<gtk::Window>()
            .is_some_and(|window| window.is_active());
        self.popover.set_autohide(active && !question);
        // After a click, the button shows the menu once this returns.
        let clicked = button.is_active();
        self.hang_from(&button, side);
        if !clicked && button.is_mapped() && !self.popover.is_mapped() {
            // GTK does not say that a menu closed when it never showed.
            self.close();
            return;
        }
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    /// Opens the menu of a button, with the palette in it.
    fn hang_from(&self, button: &gtk::MenuButton, side: gtk::Align) {
        self.popover.set_halign(side);
        let before = self.popover.parent().and_downcast::<gtk::MenuButton>();
        if before.as_ref() != Some(button) {
            if let Some(before) = before {
                before.set_popover(None::<&gtk::Popover>);
            }
            button.set_popover(Some(&self.popover));
        }
        button.popup();
    }

    pub fn close(&self) {
        if !std::mem::take(&mut self.state.borrow_mut().open) {
            return;
        }
        self.popover.popdown();
        let (on_close, on_dismiss) = {
            let mut state = self.state.borrow_mut();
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
        self.footer.set_text(&footer);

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
