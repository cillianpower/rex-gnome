//! Rex for GNOME: an unofficial client for the Rex terminal multiplexer.

mod actions;
mod app;
mod app_actions;
mod askpass;
mod cli;
mod commands;
mod desktop_keys;
mod edit_host;
mod floating;
mod host;
mod keymap;
mod keys;
mod layout;
mod links;
mod menus;
mod motion;
mod notify;
mod onboarding;
mod own_hosts;
mod pairing;
mod palette;
mod pane;
mod pane_drop;
mod perform;
mod pickers;
mod preferences;
mod rows;
mod runtime;
mod server_settings;
mod settings;
mod shortcuts;
mod sound;
mod ssh;
mod ssh_helper;
mod style;
mod terminal;
mod theme;

use adw::prelude::*;
use gtk::{gio, glib};

const APP_ID: &str = "io.github.grikomsn.RexGnome";

/// Where the bundled resources live, whatever the application ID is.
const RESOURCE_PATH: &str = "/io/github/grikomsn/RexGnome";

fn main() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,rex_gnome=info")),
        )
        .with_writer(std::io::stderr)
        .init();

    // Answered before GTK starts, so it works without a display.
    if matches!(std::env::args().nth(1).as_deref(), Some("--version" | "-V")) {
        println!("rex-gnome {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }

    // Run by ssh to ask the person something, as its askpass program.
    if std::env::var_os(askpass::ASKPASS_ENV).is_some() {
        let prompt = std::env::args().nth(1).unwrap_or_default();
        return askpass::run(&prompt);
    }

    gio::resources_register_include!("rex-gnome.gresource").expect("the bundled resources are valid");

    // A second copy for tests can run beside the real one under another ID.
    let app_id = std::env::var("REX_GNOME_APP_ID").unwrap_or_else(|_| APP_ID.to_owned());
    let application = adw::Application::builder()
        .application_id(app_id)
        .resource_base_path(RESOURCE_PATH)
        // The desktop starts the app with a `rex://` link to open one.
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    // GTK is ready once the application has started.
    application.connect_startup(|_| gtk::Window::set_default_icon_name(APP_ID));
    application.connect_activate(|application| {
        show_window(application);
    });
    application.connect_open(|application, files, _| {
        let app = show_window(application);
        for file in files {
            app.open_rex_link(&file.uri());
        }
    });
    application.run()
}

/// Brings the window forward, and makes it first on the app's first run.
fn show_window(application: &adw::Application) -> std::rc::Rc<app::App> {
    if let Some(app) = app::current() {
        app.present();
        return app;
    }
    // The first run, before any settings are saved, shows the walkthrough.
    let first_run = !settings::Settings::path().exists();
    let app = app::open_window(application);
    app.present();
    if first_run {
        app.settings.borrow().save();
        onboarding::show(&app);
    }
    app
}
