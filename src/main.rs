mod desktop;
mod model;
mod panel;
mod settings;

use desktop::{Capture, Rect, SelectionError, pointer};
use gtk::{gio, glib};
use model::{Operation, rewrite, rewrite_with_context, target};
use panel::{Panel, Words};
use settings::Mode;
use std::{
    env, fs,
    io::{self, Read},
    process::ExitCode,
};

const GRAMMAR_KEYS: &str = "Super+Ctrl+Shift+G";
const TRANSLATE_KEYS: &str = "Super+Ctrl+Shift+T";

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let action = args.next().unwrap_or_else(|| "--open".into());
    let words = Words::load();
    glib::set_application_name("Scriptures");
    match action.as_str() {
        "--help" | "-h" => {
            println!(
                "{}",
                words.get(
                    "Scriptures — local grammar and translation",
                    "Scriptures — локальная правка и перевод",
                )
            );
            println!(
                "\n  scriptures [--settings]\n  scriptures --grammar [--stdin]\n  scriptures --translate [--stdin] [--to LANGUAGE]"
            );
        }
        "--serve-model" => {
            eprintln!("{}", model::serve());
            return ExitCode::FAILURE;
        }
        "--open" | "--settings" => {
            if let Err(error) = initialize_gtk() {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
            panel::show_settings(words, GRAMMAR_KEYS, TRANSLATE_KEYS);
        }
        "--grammar" | "--translate" => {
            let op = if action == "--grammar" {
                Operation::Correct
            } else {
                Operation::Translate
            };
            let mut stdin = false;
            let mut language = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--stdin" => stdin = true,
                    "--to" if op == Operation::Translate => {
                        language = args.next().filter(|value| !value.trim().is_empty());
                        if language.is_none() {
                            eprintln!(
                                "{}",
                                words.get("--to requires a language", "после --to нужен язык")
                            );
                            return ExitCode::FAILURE;
                        }
                    }
                    _ => {
                        eprintln!(
                            "{}: {arg}",
                            words.get("Unknown option", "Неизвестный параметр")
                        );
                        return ExitCode::FAILURE;
                    }
                }
            }
            let language = language.or_else(|| env::var("SCRIPTURES_TARGET_LANGUAGE").ok());
            let mode = Mode::load();
            if stdin {
                let mut source = String::new();
                if let Err(error) = io::stdin().take(20_001).read_to_string(&mut source) {
                    eprintln!("{error}");
                    return ExitCode::FAILURE;
                }
                match rewrite(op, &source, &target(&source, language.as_deref()), mode) {
                    Ok(result) => print!("{result}"),
                    Err(error) => {
                        eprintln!("{}", words.error(error));
                        return ExitCode::FAILURE;
                    }
                }
            } else if let Err(error) = selection_action(op, language.as_deref(), words, mode) {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
        #[cfg(debug_assertions)]
        "--probe-selection" => {
            if let Ok(selection) = Capture::read(false) {
                println!(
                    "editable={} anchored={} anchor={:?} text={:?}",
                    selection.editing, selection.anchored_to_text, selection.anchor, selection.text
                );
            } else {
                return ExitCode::FAILURE;
            }
        }
        #[cfg(debug_assertions)]
        "--preview" => {
            if let Err(error) = message(
                pointer(),
                words,
                words.get("Translation · RU", "Перевод · RU"),
                "После первого снегопада даже привычная улица кажется незнакомой.",
                true,
            ) {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
        _ => {
            eprintln!(
                "{}: {action}. scriptures --help",
                words.get("Unknown action", "Неизвестная команда")
            );
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn selection_action(
    op: Operation,
    language: Option<&str>,
    words: Words,
    mode: Mode,
) -> Result<(), String> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(model::runtime_dir().join("scriptures-action.lock"))
        .map_err(|error| error.to_string())?;
    if let Err(error) = lock.try_lock() {
        return match error {
            std::fs::TryLockError::WouldBlock => Ok(()),
            std::fs::TryLockError::Error(error) => Err(error.to_string()),
        };
    }
    let capture = match Capture::read(op == Operation::Translate) {
        Ok(capture) => capture,
        Err(error) => {
            let reason = match error {
                SelectionError::Empty => words.error(model::Error::Empty),
                SelectionError::Password => {
                    words.get("Password fields are skipped.", "Поля паролей пропускаются.")
                }
            };
            return message(pointer(), words, "Scriptures", reason, false);
        }
    };
    let target = target(&capture.text, language);
    let title: String = match op {
        Operation::Correct => words.get("Grammar", "Грамматика").into(),
        Operation::Translate => {
            let badge = match target.as_str() {
                "Russian" => "RU",
                "English" => "EN",
                _ => &target,
            };
            format!("{} · {badge}", words.get("Translation", "Перевод"))
        }
    };
    initialize_gtk()?;
    let event_loop = glib::MainLoop::new(None, false);
    let panel = Panel::new(capture.anchor, &event_loop, words, capture.editing);
    panel.set(
        &title,
        words.get("Working locally…", "Обрабатываю локально…"),
        false,
    );
    panel.show();
    glib::MainContext::default().spawn_local(async move {
        let source = capture.text.clone();
        let context = capture.context;
        let original = capture.editing.then_some(capture.text);
        match gio::spawn_blocking(move || {
            rewrite_with_context(op, &source, &target, mode, &context)
        })
        .await
        {
            Ok(Ok(result)) => panel.preview(&title, original.as_deref(), &result),
            Ok(Err(error)) => panel.set(&title, words.error(error), false),
            Err(_) => panel.set(&title, words.error(model::Error::Failed), false),
        }
    });
    event_loop.run();
    Ok(())
}

fn initialize_gtk() -> Result<(), String> {
    gtk::init().map_err(|error| error.to_string())?;
    glib::set_prgname(Some("scriptures"));
    Ok(())
}

fn message(
    anchor: Option<Rect>,
    words: Words,
    title: &str,
    body: &str,
    copy: bool,
) -> Result<(), String> {
    initialize_gtk()?;
    let event_loop = glib::MainLoop::new(None, false);
    let panel = Panel::new(anchor, &event_loop, words, false);
    panel.set(title, body, copy);
    panel.show();
    event_loop.run();
    Ok(())
}
