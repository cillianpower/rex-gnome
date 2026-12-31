//! The rows of the sidebar and the tabs of the toolbar, which stay from one
//! refresh to the next.
//!
//! A program can change its title many times a second, and each change
//! refreshes the window. A row that was made again each time would lose a
//! click between its press and its release, and take the menu that is open
//! on it away. So a row stays as long as the thing it stands for, and only
//! what it shows changes.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, pango};

use crate::app::{TabStatus, program_color, status_indicator};
use crate::host::Host;

/// Brings widgets in step with what should be there, in order. The ones that
/// still stand for something stay.
pub(crate) fn sync<Kept, Wanted>(
    mut kept: Vec<Kept>,
    wanted: &[Wanted],
    same: impl Fn(&Kept, &Wanted) -> bool,
    make: impl Fn(&Wanted) -> Kept,
    place: impl Fn(&Kept, usize),
    remove: impl Fn(&Kept),
) -> Vec<Kept> {
    kept.retain(|old| {
        let stays = wanted.iter().any(|new| same(old, new));
        if !stays {
            remove(old);
        }
        stays
    });
    for (index, new) in wanted.iter().enumerate() {
        let found = kept.iter().skip(index).position(|old| same(old, new));
        let item = match found {
            Some(0) => continue,
            Some(ahead) => {
                let item = kept.remove(index + ahead);
                remove(&item);
                item
            }
            None => make(new),
        };
        place(&item, index);
        kept.insert(index, item);
    }
    for old in kept.split_off(wanted.len()) {
        remove(&old);
    }
    kept
}

/// Calls `act` for each middle click on a widget.
pub(crate) fn on_middle_click(widget: &impl IsA<gtk::Widget>, act: impl Fn() + 'static) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_MIDDLE);
    // The window handle of a header bar takes a middle press that nothing
    // has claimed. The release then never comes here.
    click.connect_pressed(|gesture, _, _, _| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    click.connect_released(move |gesture, _, x, y| {
        if gesture.widget().is_some_and(|widget| widget.contains(x, y)) {
            act();
        }
    });
    widget.add_controller(click);
}

/// What a row of the sidebar stands for.
#[derive(Clone)]
pub(crate) enum SidebarItem {
    Heading(String),
    Note(String),
    Host(Rc<Host>),
    /// The row that makes the first session of a host.
    NewSession(Rc<Host>),
    Session {
        host: Rc<Host>,
        session_id: String,
    },
    Tab {
        host: Rc<Host>,
        session_id: String,
        window_id: String,
    },
    /// A program that reports a status.
    Activity {
        host: Rc<Host>,
        session_id: String,
        block_id: String,
    },
}

impl SidebarItem {
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Heading(a), Self::Heading(b)) | (Self::Note(a), Self::Note(b)) => a == b,
            (Self::Host(a), Self::Host(b)) | (Self::NewSession(a), Self::NewSession(b)) => Rc::ptr_eq(a, b),
            (
                Self::Session { host: a, session_id },
                Self::Session {
                    host: b,
                    session_id: other,
                },
            ) => Rc::ptr_eq(a, b) && session_id == other,
            (
                Self::Tab {
                    host: a,
                    session_id: a_session,
                    window_id: a_window,
                },
                Self::Tab {
                    host: b,
                    session_id: b_session,
                    window_id: b_window,
                },
            )
            | (
                Self::Activity {
                    host: a,
                    session_id: a_session,
                    block_id: a_window,
                },
                Self::Activity {
                    host: b,
                    session_id: b_session,
                    block_id: b_window,
                },
            ) => Rc::ptr_eq(a, b) && a_session == b_session && a_window == b_window,
            _ => false,
        }
    }
}

/// What a row of the sidebar shows.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct SidebarLook {
    pub text: String,
    /// A host's state, or where a program runs.
    pub detail: String,
    pub icon: &'static str,
    pub active: bool,
    /// Whether the session's tabs are hidden.
    pub collapsed: bool,
    /// Whether the row's button shows when the pointer is on the row.
    pub button: bool,
    pub status: Option<TabStatus>,
}

/// A row of the sidebar.
pub(crate) struct SidebarRow {
    pub item: SidebarItem,
    pub row: gtk::ListBoxRow,
    /// Makes a session on a host, or a tab in a session.
    pub button: gtk::Button,
    /// Closes the tab of a tab's row.
    pub close: gtk::Button,
    /// Hides and shows the sessions of a host, or the tabs of a session.
    pub fold: gtk::Button,
    look: Option<SidebarLook>,
    content: gtk::Box,
    icon: gtk::Image,
    name: gtk::Label,
    detail: gtk::Label,
    collapsed: gtk::Image,
    status: gtk::Box,
}

impl SidebarRow {
    pub fn new(item: SidebarItem) -> Self {
        let name = gtk::Label::new(None);
        name.set_xalign(0.0);
        name.set_hexpand(true);
        let detail = gtk::Label::new(None);
        detail.add_css_class("dim-label");
        let icon = gtk::Image::new();
        let collapsed = gtk::Image::from_icon_name("view-more-horizontal-symbolic");
        collapsed.set_tooltip_text(Some("Collapsed"));
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let button = gtk::Button::from_icon_name("list-add-symbolic");
        button.add_css_class("flat");
        button.add_css_class("sidebar-row-button");
        button.set_valign(gtk::Align::Center);
        button.set_focus_on_click(false);
        button.set_can_focus(false);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("sidebar-row-button");
        close.set_tooltip_text(Some("Close Tab"));
        close.set_valign(gtk::Align::Center);
        close.set_focus_on_click(false);
        close.set_can_focus(false);
        let fold = gtk::Button::new();
        fold.add_css_class("flat");
        fold.add_css_class("sidebar-row-button");
        fold.set_valign(gtk::Align::Center);
        fold.set_focus_on_click(false);
        fold.set_can_focus(false);

        let row = gtk::ListBoxRow::new();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        match &item {
            SidebarItem::Heading(_) | SidebarItem::Note(_) => {
                content.add_css_class("sidebar-session");
                if matches!(item, SidebarItem::Heading(_)) {
                    content.add_css_class("sidebar-host");
                }
                name.set_wrap(true);
                row.set_activatable(false);
                content.append(&name);
            }
            SidebarItem::Host(_) => {
                row.add_css_class("sidebar-host-row");
                content.add_css_class("sidebar-host");
                button.set_tooltip_text(Some("New Session"));
                name.set_ellipsize(pango::EllipsizeMode::End);
                content.append(&icon);
                content.append(&name);
                content.append(&detail);
                content.append(&collapsed);
                content.append(&button);
                content.append(&fold);
            }
            SidebarItem::Session { .. } => {
                content.add_css_class("sidebar-session");
                content.set_spacing(4);
                button.set_tooltip_text(Some("New Tab"));
                name.set_ellipsize(pango::EllipsizeMode::End);
                content.append(&name);
                content.append(&collapsed);
                content.append(&button);
                content.append(&fold);
            }
            SidebarItem::Tab { .. } => {
                content.add_css_class("sidebar-tab");
                icon.add_css_class("tab-icon");
                name.set_ellipsize(pango::EllipsizeMode::End);
                content.append(&icon);
                content.append(&name);
                content.append(&status);
                content.append(&close);
            }
            SidebarItem::NewSession(_) => {
                content.add_css_class("sidebar-tab");
                content.add_css_class("sidebar-action");
                content.append(&icon);
                content.append(&name);
            }
            SidebarItem::Activity { .. } => {
                content.set_orientation(gtk::Orientation::Vertical);
                content.set_spacing(0);
                content.add_css_class("sidebar-tab");
                content.add_css_class("sidebar-activity");
                name.set_ellipsize(pango::EllipsizeMode::End);
                detail.set_xalign(0.0);
                detail.set_ellipsize(pango::EllipsizeMode::End);
                detail.add_css_class("caption");
                content.append(&name);
                content.append(&detail);
            }
        }
        row.set_child(Some(&content));
        Self {
            item,
            row,
            button,
            close,
            fold,
            look: None,
            content,
            icon,
            name,
            detail,
            collapsed,
            status,
        }
    }

    pub fn show(&mut self, look: &SidebarLook) {
        if self.look.as_ref() == Some(look) {
            return;
        }
        // The row's name is its text, for tests.
        self.row.set_widget_name(&look.text);
        self.name.set_text(&look.text);
        self.detail.set_text(&look.detail);
        self.detail.set_visible(!look.detail.is_empty());
        self.icon.set_icon_name(Some(look.icon));
        self.collapsed.set_visible(look.collapsed);
        self.button.set_visible(look.button);
        let folds = match &self.item {
            SidebarItem::Host(_) => Some("Host"),
            SidebarItem::Session { .. } => Some("Session"),
            _ => None,
        };
        if let Some(what) = folds {
            let (icon, does) = if look.collapsed {
                ("pan-end-symbolic", "Expand")
            } else {
                ("pan-down-symbolic", "Collapse")
            };
            self.fold.set_icon_name(icon);
            self.fold.set_tooltip_text(Some(&format!("{does} {what}")));
        }
        set_class(&self.content, "active", look.active);
        if self
            .look
            .as_ref()
            .is_none_or(|old| (&old.status, old.active) != (&look.status, look.active))
        {
            show_status(&self.status, look.status.as_ref(), look.active);
        }
        self.look = Some(look.clone());
    }
}

/// What a tab in the toolbar shows.
#[derive(Clone, PartialEq)]
pub(crate) struct TabInfo {
    pub title: String,
    pub active: bool,
    pub status: Option<TabStatus>,
    pub muted: bool,
    /// An icon for each pane the tab shows one for.
    pub icons: Vec<&'static str>,
    /// Which of the icons have a color, as the setting names them.
    pub icon_color: String,
    /// Whether the tabs share the toolbar's width.
    pub fill: bool,
    /// The block whose text the tab's preview shows.
    pub preview_block: Option<String>,
}

/// Which tab of which session a tab in the toolbar is.
#[derive(Clone)]
pub(crate) struct TabKey {
    pub host: Rc<Host>,
    pub session_id: String,
    pub window_id: String,
}

impl TabKey {
    pub fn is_same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.host, &other.host) && self.session_id == other.session_id && self.window_id == other.window_id
    }
}

/// A tab in the toolbar.
pub(crate) struct TabButton {
    pub key: TabKey,
    /// The whole tab. Its menu, its preview, and its drag are on this.
    pub item: gtk::Overlay,
    /// Shows the tab's title, and selects the tab.
    pub button: gtk::Button,
    /// Lies over the end of `button`. A button inside `button` would never
    /// get a click, because a button takes its clicks before its children.
    pub close: gtk::Button,
    /// What the tab shows. Its preview reads this when it opens.
    pub info: Rc<RefCell<Option<TabInfo>>>,
    /// The tab's icons, title, and status.
    pub content: gtk::Box,
    icons: gtk::Box,
    label: gtk::Label,
    muted: gtk::Image,
    status: gtk::Box,
}

impl TabButton {
    pub fn new(key: TabKey) -> Self {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        icons.add_css_class("tab-icons");
        let label = gtk::Label::new(None);
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_xalign(0.0);
        let muted = gtk::Image::from_icon_name("notifications-disabled-symbolic");
        muted.add_css_class("tab-muted");
        muted.set_tooltip_text(Some("Muted"));
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("tab-close");
        close.set_tooltip_text(Some("Close Tab"));
        close.set_focus_on_click(false);
        close.set_can_focus(false);
        close.set_valign(gtk::Align::Center);
        close.set_halign(gtk::Align::End);
        content.append(&icons);
        content.append(&label);
        content.append(&muted);
        content.append(&status);

        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("tab");
        button.add_css_class("circular");
        // Room for `close`, as wide as it is. Padding of `button` would not
        // do: a user's gtk.css can replace it, and can make `close` wider.
        let room = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let close_width = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        close_width.add_widget(&room);
        close_width.add_widget(&close);
        content.set_hexpand(true);
        let content_and_room = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content_and_room.append(&content);
        content_and_room.append(&room);
        button.set_child(Some(&content_and_room));
        button.set_focus_on_click(false);
        button.set_can_focus(false);
        let item = gtk::Overlay::new();
        item.add_css_class("tab-item");
        item.set_child(Some(&button));
        item.add_overlay(&close);
        Self {
            key,
            item,
            button,
            close,
            info: Rc::default(),
            content,
            icons,
            label,
            muted,
            status,
        }
    }

    pub fn show(&self, info: &TabInfo) {
        if self.info.borrow().as_ref() == Some(info) {
            return;
        }
        let old = self.info.replace(Some(info.clone()));
        let same_icons =
            |old: &TabInfo| (&old.icons, &old.icon_color, old.active) == (&info.icons, &info.icon_color, info.active);
        if !old.as_ref().is_some_and(same_icons) {
            self.show_icons(info);
        }
        self.label.set_text(&info.title);
        // Tabs get narrower before the tray scrolls. A short title stays
        // whole, so that "tab 10" and "tab 12" do not look the same.
        let length = i32::try_from(info.title.chars().count()).unwrap_or(i32::MAX);
        self.label.set_width_chars(length.clamp(5, 12));
        // Tabs that share the toolbar's width give the title what room
        // there is.
        self.item.set_hexpand(info.fill);
        self.label.set_hexpand(info.fill);
        self.label.set_max_width_chars(if info.fill { -1 } else { 26 });
        self.muted.set_visible(info.muted);
        if old.is_none_or(|old| (&old.status, old.active) != (&info.status, info.active)) {
            show_status(&self.status, info.status.as_ref(), info.active);
        }
        set_class(&self.item, "active", info.active);
        set_class(&self.button, "active", info.active);
        // libadwaita's name for a header bar button with a background. GTK
        // styles that clear the others keep this one.
        set_class(&self.button, "raised", info.active);
    }

    /// Whether the tab is too narrow for its title.
    pub fn is_cut(&self) -> bool {
        self.label.layout().is_ellipsized()
    }

    fn show_icons(&self, info: &TabInfo) {
        while let Some(icon) = self.icons.first_child() {
            self.icons.remove(&icon);
        }
        for (index, name) in info.icons.iter().enumerate() {
            let icon = gtk::Image::from_icon_name(name);
            icon.add_css_class("tab-icon");
            let colored = match info.icon_color.as_str() {
                "always" => true,
                "active_tabs" => info.active,
                "active_panes" => info.active && index == 0,
                _ => false,
            };
            if colored {
                icon.add_css_class("colored");
                icon.add_css_class(program_color(name));
            }
            self.icons.append(&icon);
        }
        self.icons.set_visible(!info.icons.is_empty());
    }
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// Puts the mark for a status in its place.
fn show_status(place: &gtk::Box, status: Option<&TabStatus>, active: bool) {
    while let Some(child) = place.first_child() {
        place.remove(&child);
    }
    if let Some(status) = status {
        place.append(&status_indicator(status, active));
    }
    place.set_visible(status.is_some());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_stays_and_moves_what_moved() {
        let made = RefCell::new(Vec::new());
        let shown = RefCell::new(vec!["a", "b", "c", "d"]);
        let result = sync(
            vec!["a", "b", "c", "d"],
            &["b", "new", "d", "a"],
            |old, new| old == new,
            |new| {
                made.borrow_mut().push(*new);
                *new
            },
            |item, index| shown.borrow_mut().insert(index, item),
            |item| shown.borrow_mut().retain(|other| other != item),
        );
        assert_eq!(result, ["b", "new", "d", "a"]);
        assert_eq!(*shown.borrow(), result);
        assert_eq!(*made.borrow(), ["new"]);
    }

    #[test]
    fn takes_away_a_second_row_of_the_same_kind() {
        let removed = RefCell::new(0);
        let result = sync(
            vec![1, 1, 2],
            &[1, 2],
            |old, new| old == new,
            |new| *new,
            |_, _| (),
            |_| *removed.borrow_mut() += 1,
        );
        assert_eq!(result, [1, 2]);
        // One to move the 2 forward, and one for the 1 that was left over.
        assert_eq!(*removed.borrow(), 2);
    }
}
