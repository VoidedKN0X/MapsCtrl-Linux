// SPDX-License-Identifier: GPL-3.0-only
//! Spoken directions with the phone's own text-to-speech: speech-dispatcher (spd-say) when it's there,
//! else espeak-ng, else flite (English only). All offline. Sentences are spoken one after the other.

use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

/// How long one sentence may take. (`spd-say -w` waits as long as the phone's sound service does.)
const LONGEST: Duration = Duration::from_secs(20);
/// A direction that has waited longer than this isn't spoken any more: you are past the place it's about.
const TOO_LATE: Duration = Duration::from_secs(8);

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

fn queue() -> &'static Sender<(String, Instant)> {
    static Q: OnceLock<Sender<(String, Instant)>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = channel::<(String, Instant)>();
        std::thread::Builder::new()
            .name("voice".into())
            .spawn(move || {
                while let Ok((text, asked)) = rx.recv() {
                    if asked.elapsed() < TOO_LATE {
                        say_now(&text);
                    }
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
    run(cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()), LONGEST);
}

/// Runs [cmd] to its end, or ends it after [longest].
fn run(cmd: &mut Command, longest: Duration) {
    let Ok(mut child) = cmd.spawn() else { return };
    let since = Instant::now();
    while let Ok(None) = child.try_wait() {
        if since.elapsed() >= longest {
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Speaks `text` after whatever is being said now.
pub fn speak(text: &str) {
    let _ = queue().send((text.to_string(), Instant::now()));
}

/// A short warning sound (the over-speed alert) through feedbackd, the phone's haptics and sound service.
pub fn beep() {
    thread_local! {
        /// (A signal ends when it's dropped.)
        static LAST: std::cell::RefCell<Option<super::feedback::Signal>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with(|l| l.replace(Some(super::feedback::Signal::start(crate::app_id(), "bell-terminal", &[], super::feedback::ONCE))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_hangs_is_ended() {
        let t = Instant::now();
        run(Command::new("sleep").arg("30"), Duration::from_millis(300));
        assert!(t.elapsed() >= Duration::from_millis(300) && t.elapsed() < Duration::from_secs(5));
        let t = Instant::now();
        run(&mut Command::new("true"), Duration::from_secs(20));
        run(&mut Command::new("not-a-program-here"), Duration::from_secs(20));
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
