//! Sounds for programs that are waiting, fail, or finish.
//!
//! The sounds are the desktop's own, from its sound theme, and a player
//! that the desktop ships plays them. A desktop with neither stays quiet.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gtk::gio;
use gtk::glib;

/// The least time between two sounds, so that a program that changes its
/// status in a loop can't make a noise of it.
const QUIET_TIME: Duration = Duration::from_millis(700);

thread_local! {
    static LAST_PLAYED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The names of the sounds played, for the state dump.
    static PLAYED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The sound theme's name for the sound of a status.
fn sound_name(state: &str) -> &'static str {
    match state {
        "blocked" => "dialog-warning",
        "error" => "dialog-error",
        "done" => "complete",
        _ => "message",
    }
}

/// The names of the sounds played so far.
pub fn played() -> Vec<String> {
    PLAYED.with_borrow(Clone::clone)
}

fn sound_file(name: &str) -> Option<PathBuf> {
    let mut directories = vec![glib::user_data_dir()];
    directories.extend(glib::system_data_dirs());
    directories
        .into_iter()
        .flat_map(|directory| {
            ["oga", "ogg", "wav"]
                .into_iter()
                .map(move |extension| directory.join(format!("sounds/freedesktop/stereo/{name}.{extension}")))
        })
        .find(|path| path.exists())
}

fn run(arguments: &[&OsStr]) -> bool {
    let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
    match gio::Subprocess::newv(arguments, flags) {
        Ok(process) => {
            // Waiting lets GLib collect the player when it ends.
            process.wait_async(gio::Cancellable::NONE, |_| {});
            true
        }
        Err(_) => false,
    }
}

/// Plays the sound for a status. `volume` goes from 0, which is silent, to
/// 10.
pub fn play(state: &str, volume: f64) {
    let now = Instant::now();
    let recent = LAST_PLAYED
        .get()
        .is_some_and(|last| now.duration_since(last) < QUIET_TIME);
    if recent || volume <= 0.0 {
        return;
    }
    LAST_PLAYED.set(Some(now));
    let name = sound_name(state);
    PLAYED.with_borrow_mut(|played| played.push(name.to_owned()));

    // libcanberra's player knows the sound theme. Its volume is in decibels.
    let decibels = format!("{:.1}", (volume.clamp(0.0, 10.0) - 10.0) * 3.0);
    if glib::find_program_in_path("canberra-gtk-play").is_some()
        && run(&[
            OsStr::new("canberra-gtk-play"),
            OsStr::new("--id"),
            OsStr::new(name),
            OsStr::new("--volume"),
            OsStr::new(&decibels),
        ])
    {
        return;
    }
    let Some(file) = sound_file(name) else {
        return;
    };
    let level = format!("{:.2}", volume.clamp(0.0, 10.0) / 10.0);
    for player in ["pw-play", "paplay"] {
        if glib::find_program_in_path(player).is_none() {
            continue;
        }
        let volume_arguments: [&OsStr; 2] = if player == "pw-play" {
            [OsStr::new("--volume"), OsStr::new(&level)]
        } else {
            // paplay counts its volume up to 65536.
            [OsStr::new("--volume"), OsStr::new("65536")]
        };
        if run(&[
            OsStr::new(player),
            volume_arguments[0],
            volume_arguments[1],
            file.as_os_str(),
        ]) {
            return;
        }
    }
}
