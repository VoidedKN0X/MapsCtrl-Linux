// SPDX-License-Identifier: GPL-3.0-only
//! Spoken directions with the phone's own text-to-speech: speech-dispatcher (spd-say) when it's there,
//! else espeak-ng, else flite (English only). All offline. Sentences are spoken one after the other.

use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{channel, Sender};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Engine {
    SpeechDispatcher,
    Espeak,
    Flite,
}

fn on_path(cmd: &str) -> bool {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file())).unwrap_or(false)
}

/// The engine that will speak, if any.
pub fn engine() -> Option<Engine> {
    static E: OnceLock<Option<Engine>> = OnceLock::new();
    *E.get_or_init(|| {
        if on_path("spd-say") {
            Some(Engine::SpeechDispatcher)
        } else if on_path("espeak-ng") {
            Some(Engine::Espeak)
        } else if on_path("flite") {
            Some(Engine::Flite)
        } else {
            None
        }
    })
}

fn queue() -> &'static Sender<String> {
    static Q: OnceLock<Sender<String>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<String>();
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || {
                while let Ok(text) = rx.recv() {
                    say_now(&text);
                }
            })
            .expect("voice thread");
        tx
    })
}

fn say_now(text: &str) {
    let lang = crate::i18n::language();
    let mut cmd = match engine() {
        Some(Engine::SpeechDispatcher) => {
            let mut c = Command::new("spd-say");
            c.args(["-w", "-l", lang, "-m", "none", "--"]).arg(text);
            c
        }
        Some(Engine::Espeak) => {
            let mut c = Command::new("espeak-ng");
            c.args(["-v", lang, "-s", "165", "--"]).arg(text);
            c
        }
        Some(Engine::Flite) => {
            let mut c = Command::new("flite");
            c.args(["-voice", "slt", "-t"]).arg(text);
            c
        }
        None => return,
    };
    let _ = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// Speaks `text` after whatever is being said now.
pub fn speak(text: &str) {
    let _ = queue().send(text.to_string());
}

/// A short warning sound (the over-speed alert) through feedbackd, the phone's haptics and sound service.
pub fn beep() {
    use gio::prelude::*;
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    let hints = gtk::glib::VariantDict::new(None);
    let args = (crate::app_id(), "bell-terminal", hints.end(), -1i32).to_variant();
    bus.call(Some("org.sigxcpu.Feedback"), "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", "TriggerFeedback", Some(&args), None, gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
}
