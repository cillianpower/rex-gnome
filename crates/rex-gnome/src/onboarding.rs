//! The walkthrough the app shows on first run: what Rex is, the keys that
//! matter most, and where to go next.

use std::rc::Rc;

use adw::prelude::*;
use serde_json::Value;

use crate::app::App;

pub fn show(app: &Rc<App>) {
    let keymap = app.keymap();
    let key = |action: &str, args: Value| {
        let shortcut = keymap.shortcut_for(action, &args);
        if shortcut.is_empty() {
            "—".to_owned()
        } else {
            shortcut
        }
    };
    let carousel = adw::Carousel::new();
    carousel.set_vexpand(true);
    let page = |icon: &str, title: &str, description: &str| {
        let status = adw::StatusPage::builder()
            .icon_name(icon)
            .title(title)
            .description(description)
            .build();
        status.set_hexpand(true);
        status
    };
    carousel.append(&page(
        "io.github.grikomsn.RexGnome",
        "Welcome to Rex",
        "Your terminals live on the Rex server, not in this window. Close the window and they keep running. Open it again, or open Rex on another computer, and pick up where you were.",
    ));
    carousel.append(&page(
        "rex-session-symbolic",
        "Sessions, Tabs, and Panes",
        &format!(
            "A session holds tabs, and a tab holds panes.\n\nNew tab: {}\nSplit right: {}\nChange session: {}\nCommand palette: {}",
            key("client.tab.new", Value::Null),
            key("pane.split.right", Value::Null),
            key("session.switch", Value::Null),
            key("client.palette.toggle", Value::Null),
        ),
    ));
    carousel.append(&page(
        "network-server-symbolic",
        "Other Machines",
        "Add a remote host from the command palette or Settings, by address or over SSH. Its sessions show up beside this computer’s.",
    ));
    carousel.append(&page(
        "preferences-system-symbolic",
        "Make It Yours",
        "Key bindings come from ~/.config/rex/init.lua, the same file Rex for Mac reads. Themes, fonts, and the rest are in Settings.",
    ));
    let dots = adw::CarouselIndicatorDots::new();
    dots.set_carousel(Some(&carousel));
    let next = gtk::Button::with_label("Next");
    next.add_css_class("suggested-action");
    next.add_css_class("pill");
    next.set_halign(gtk::Align::Center);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_bottom(24);
    content.append(&carousel);
    content.append(&dots);
    content.append(&next);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title("Welcome")
        .content_width(520)
        .content_height(520)
        .child(&toolbar)
        .build();
    next.connect_clicked({
        let carousel = carousel.clone();
        let dialog = dialog.clone();
        move |_| {
            let position = carousel.position().round() as u32;
            if position + 1 >= carousel.n_pages() {
                dialog.close();
            } else {
                carousel.scroll_to(&carousel.nth_page(position + 1), true);
            }
        }
    });
    carousel.connect_page_changed({
        let next = next.clone();
        move |carousel, index| {
            next.set_label(if index + 1 >= carousel.n_pages() {
                "Get Started"
            } else {
                "Next"
            });
        }
    });
    dialog.present(Some(&app.window));
}
