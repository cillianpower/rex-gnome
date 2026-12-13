//! The app as `ssh`'s askpass program: when `ssh` needs a passphrase, a
//! password, or an answer about a host key, it runs this program with the
//! question, and reads the answer from its output.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

/// The environment variable that tells the program to ask, not to start
/// the app.
pub const ASKPASS_ENV: &str = "REX_GNOME_ASKPASS";

/// Whether the question wants a yes or a no rather than a secret.
fn is_confirmation(prompt: &str) -> bool {
    let lower = prompt.to_lowercase();
    lower.contains("(yes/no") || lower.contains("yes/no/")
}

/// Shows the question, prints the answer, and exits 0, or exits 1 when the
/// person cancels.
pub fn run(prompt: &str) -> glib::ExitCode {
    let application = adw::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let answer: Rc<RefCell<Option<String>>> = Rc::default();
    let prompt = prompt.trim().to_owned();
    {
        let answer = answer.clone();
        application.connect_activate(move |application| {
            let confirm = is_confirmation(&prompt);
            let dialog = adw::AlertDialog::new(Some(if confirm { "Trust This Host?" } else { "SSH" }), Some(&prompt));
            let entry = gtk::PasswordEntry::new();
            entry.set_show_peek_icon(true);
            entry.set_activates_default(true);
            if !confirm {
                dialog.set_extra_child(Some(&entry));
            }
            dialog.add_response("cancel", "Cancel");
            if confirm {
                dialog.add_response("no", "No");
                dialog.add_response("yes", "Yes");
                dialog.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
            } else {
                dialog.add_response("ok", "OK");
                dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
                dialog.set_default_response(Some("ok"));
            }
            let window = adw::ApplicationWindow::new(application);
            window.set_title(Some("SSH"));
            window.set_default_size(1, 1);
            let answer = answer.clone();
            let application = application.clone();
            let field = entry.clone();
            dialog.connect_response(None, move |_, response| {
                *answer.borrow_mut() = match response {
                    "ok" => Some(field.text().to_string()),
                    "yes" | "no" => Some(response.to_owned()),
                    _ => None,
                };
                application.quit();
            });
            window.present();
            dialog.present(Some(&window));
            if !confirm {
                dialog.set_focus(Some(&entry));
            }
        });
    }
    application.run_with_args::<&str>(&[]);
    match answer.take() {
        Some(text) => {
            let mut stdout = std::io::stdout();
            let _ = writeln!(stdout, "{text}");
            let _ = stdout.flush();
            glib::ExitCode::SUCCESS
        }
        None => glib::ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_questions_from_secrets() {
        assert!(is_confirmation(
            "The authenticity of host 'x' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?"
        ));
        assert!(!is_confirmation("Enter passphrase for key '/home/me/.ssh/id_ed25519':"));
    }
}
