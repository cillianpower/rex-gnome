//! Pairing a phone or tablet with the server on this machine: a QR code of
//! the pairing link, then the code the device shows, to confirm.

use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib};
use serde_json::{Value, json};

use crate::app::App;
use crate::perform::{ActionError, ActionResult};

/// A QR code of some text, as a texture with a quiet zone around it.
fn qr_texture(text: &str) -> Option<gdk::MemoryTexture> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    const SCALE: usize = 8;
    const QUIET: usize = 4;
    let side = (width + 2 * QUIET) * SCALE;
    let mut pixels = vec![255u8; side * side];
    for (index, color) in colors.iter().enumerate() {
        if *color != qrcode::Color::Dark {
            continue;
        }
        let (x, y) = (index % width + QUIET, index / width + QUIET);
        for row in 0..SCALE {
            let start = (y * SCALE + row) * side + x * SCALE;
            pixels[start..start + SCALE].fill(0);
        }
    }
    let side = i32::try_from(side).ok()?;
    Some(gdk::MemoryTexture::new(
        side,
        side,
        gdk::MemoryFormat::G8,
        &glib::Bytes::from_owned(pixels),
        usize::try_from(side).ok()?,
    ))
}

/// Opens pairing on the server on this machine and shows the link.
pub fn show(app: &Rc<App>) -> ActionResult {
    let host = app
        .local_host()
        .ok_or_else(|| ActionError::new("conflict", "There is no server on this computer."))?;
    let client = host
        .client()
        .ok_or_else(|| ActionError::new("conflict", "The server on this computer is not connected."))?;

    let picture = gtk::Picture::new();
    picture.set_size_request(240, 240);
    picture.set_can_shrink(true);
    let status = gtk::Label::new(Some("Opening pairing…"));
    status.set_wrap(true);
    status.set_justify(gtk::Justification::Center);
    let code = gtk::Label::new(None);
    code.add_css_class("title-1");
    code.set_visible(false);
    let confirm = gtk::Button::with_label("Pair");
    confirm.add_css_class("suggested-action");
    confirm.add_css_class("pill");
    let reject = gtk::Button::with_label("Turn Away");
    reject.add_css_class("pill");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::Center);
    buttons.append(&reject);
    buttons.append(&confirm);
    buttons.set_visible(false);
    let copy = gtk::Button::with_label("Copy Link");
    copy.add_css_class("flat");
    copy.set_halign(gtk::Align::Center);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.set_margin_top(18);
    content.set_margin_bottom(24);
    content.set_margin_start(24);
    content.set_margin_end(24);
    let intro = gtk::Label::new(Some(
        "Scan this code with Rex on your phone or tablet. It works once, for the next five minutes.",
    ));
    intro.set_wrap(true);
    intro.set_justify(gtk::Justification::Center);
    content.append(&intro);
    content.append(&picture);
    content.append(&copy);
    content.append(&status);
    content.append(&code);
    content.append(&buttons);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title("Pair a Device")
        .content_width(380)
        .child(&toolbar)
        .build();
    dialog.present(Some(&app.window));

    let link: Rc<std::cell::RefCell<String>> = Rc::default();
    copy.connect_clicked({
        let link = link.clone();
        let window = app.window.clone();
        move |_| window.clipboard().set_text(&link.borrow())
    });
    let device: Rc<std::cell::RefCell<Option<String>>> = Rc::default();
    for (button, method) in [(&confirm, "server.pairing.confirm"), (&reject, "server.pairing.reject")] {
        let device = device.clone();
        let client = client.clone();
        let dialog = dialog.clone();
        let weak = Rc::downgrade(app);
        button.connect_clicked(move |_| {
            let Some(device_id) = device.borrow().clone() else {
                return;
            };
            let call = client.request(method, json!({"device_id": device_id}));
            let dialog = dialog.clone();
            let weak = weak.clone();
            glib::spawn_future_local(async move {
                let result = call.await;
                if let Some(app) = weak.upgrade() {
                    match result {
                        Ok(_) if method == "server.pairing.confirm" => app.toast("Paired the device"),
                        Ok(_) => app.toast("Turned the device away"),
                        Err(error) => app.toast(&format!("Couldn’t answer the device: {error}")),
                    }
                }
                dialog.close();
            });
        });
    }

    let open = client.request("server.pairing.open", json!({}));
    let closed = Rc::new(std::cell::Cell::new(false));
    dialog.connect_closed({
        let closed = closed.clone();
        move |_| closed.set(true)
    });
    glib::spawn_future_local(async move {
        let response = match open.await {
            Ok(response) => response.payload,
            Err(error) => {
                status.set_text(&format!("This server can’t pair devices: {error}"));
                return;
            }
        };
        let Some(text) = response.get("link").and_then(Value::as_str) else {
            status.set_text("The server didn’t give a pairing link.");
            return;
        };
        link.replace(text.to_owned());
        if let Some(texture) = qr_texture(text) {
            picture.set_paintable(Some(&texture));
        }
        status.set_text("Waiting for a device…");
        // No event reports a device asking, so look once a second.
        while !closed.get() {
            glib::timeout_future(Duration::from_secs(1)).await;
            let Ok(reply) = client.request("server.status", json!({})).await else {
                continue;
            };
            let pairing = reply.payload.get("pairing").cloned().unwrap_or(Value::Null);
            if let Some(error) = pairing.get("error").and_then(Value::as_str) {
                status.set_text(&format!("Pairing can’t come online: {error}"));
            }
            match pairing.get("request") {
                Some(request) => {
                    let name = request.get("name").and_then(Value::as_str).unwrap_or("A device");
                    let digits = request.get("code").and_then(Value::as_str).unwrap_or_default();
                    status.set_text(&format!("{name} wants to pair. Pair it only if it shows this code."));
                    code.set_text(digits);
                    code.set_visible(true);
                    buttons.set_visible(true);
                    device.replace(request.get("device_id").and_then(Value::as_str).map(str::to_owned));
                }
                None if pairing.get("open_until").is_none() && device.borrow().is_none() => {
                    status.set_text("The pairing link has expired.");
                    break;
                }
                None => {}
            }
        }
    });
    Ok(Value::Null)
}
