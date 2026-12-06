use crate::desktop::{Rect, copy, position};
use crate::settings::Mode;
use gtk::{gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    env, fs,
    path::PathBuf,
    process::Command,
    rc::Rc,
};

#[derive(Clone, Copy)]
pub struct Words(pub bool);

impl Words {
    pub fn load() -> Self {
        Self(
            fs::read_to_string(glib::user_config_dir().join("scriptures/language"))
                .is_ok_and(|value| value.trim().eq_ignore_ascii_case("ru")),
        )
    }

    pub fn get(self, english: &'static str, russian: &'static str) -> &'static str {
        if self.0 { russian } else { english }
    }

    pub fn error(self, error: crate::model::Error) -> &'static str {
        use crate::model::Error::*;
        match error {
            Empty => self.get("Select some text first.", "Сначала выдели текст."),
            TooLong => self.get("Select up to 5,000 characters.", "Выдели до 5000 символов."),
            Unavailable => self.get(
                "The local model did not start.",
                "Локальная модель не запустилась.",
            ),
            Failed => self.get(
                "The local model could not process the text.",
                "Модель не смогла обработать текст.",
            ),
            Truncated => self.get(
                "The model ran out of space. Try a shorter selection.",
                "Модель не закончила ответ. Попробуй выделить меньше текста.",
            ),
            ChangedDetails => self.get(
                "The result changed a name, number, link, or piece of code.",
                "В результате изменилось название, число, ссылка или фрагмент кода.",
            ),
        }
    }
}

fn setting(contents: &str, section: &str, key: &str) -> Option<String> {
    let mut current = "";
    for line in contents.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
            current = header.0;
        }
        if current == section
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            let value = value.trim();
            return Some(if let Some(quoted) = value.strip_prefix('"') {
                quoted.split('"').next()?.into()
            } else {
                value.split_whitespace().next()?.into()
            });
        }
    }
    None
}

fn color(contents: &str, section: &str, key: &str, default: &str) -> String {
    setting(contents, section, key)
        .filter(|value| {
            value.len() == 7
                && value.starts_with('#')
                && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        .unwrap_or_else(|| default.into())
}

fn style() -> (String, i32) {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::home_dir().join(".local/state"));
    let current = state.join("omarchy/current/theme");
    let palette = fs::read_to_string(current.join("colors.toml")).unwrap_or_default();
    let theme = fs::read_to_string(current.join("shell.toml")).unwrap_or_default();
    let user =
        fs::read_to_string(glib::user_config_dir().join("omarchy/shell.toml")).unwrap_or_default();
    let dark = setting(&palette, "", "mode").as_deref() != Some("light");
    let bg = color(
        &theme,
        "popups",
        "background",
        &color(&palette, "", "background", "#161616"),
    );
    let fg = color(
        &theme,
        "popups",
        "text",
        &color(&palette, "", "foreground", "#f2f4f8"),
    );
    let border = color(
        &theme,
        "popups",
        "border",
        &color(&palette, "", "hyprland_active_border", "#b6b8bb"),
    );
    let accent = color(&palette, "", "accent", "#dfdfe0");
    let accent_text = if dark && accent == "#dfdfe0" {
        "#161616"
    } else {
        let rgb = u32::from_str_radix(&accent[1..], 16).unwrap_or_default();
        let brightness = ((rgb >> 16) * 299 + ((rgb >> 8) & 255) * 587 + (rgb & 255) * 114) / 1000;
        if brightness >= 145 {
            "#161616"
        } else {
            "#ffffff"
        }
    };
    let size = setting(&user, "font", "base-size")
        .or_else(|| setting(&theme, "font", "base-size"))
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(12)
        .clamp(8, 24);
    let font = Command::new("fc-match")
        .args(["monospace", "-f", "%{family}"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_owned()
        })
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "monospace".into())
        .replace(['"', '\\', '\n', '\r'], "");
    let body = size + 2;
    let css = format!("
        .scriptures {{ background: {bg}; color: {fg}; border: 1px solid {border};
                      border-radius: 0; font-family: \"{font}\"; font-size: {size}px; }}
        .scriptures .title {{ font-weight: 700; }}
        .scriptures .muted {{ opacity: .73; }}
        .scriptures .content {{ font-size: {body}px; }}
        .scriptures separator {{ background: {fg}; opacity: .18; }}
        .scriptures button {{ border-radius: 0; min-height: 23px; padding: 2px 8px; }}
        .scriptures .copy {{ background: {accent}; color: {accent_text}; border: 1px solid {accent}; }}
        .scriptures .copy:hover {{ opacity: .84; }}
        .scriptures .close {{ background: transparent; color: {fg}; border-color: transparent;
                            box-shadow: none; font-size: 15px; }}
    ");
    (css, size)
}

fn apply_style(display: &gdk::Display) -> i32 {
    let (css, size) = style();
    let provider = gtk::CssProvider::new();
    provider.load_from_data(&css);
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    size
}

pub fn show_settings(words: Words, grammar_keys: &str, translate_keys: &str) {
    let display = gdk::Display::default().expect("GTK display");
    let size = apply_style(&display);
    let event_loop = glib::MainLoop::new(None, false);
    let window = settings_window(words, grammar_keys, translate_keys, size);
    window.connect_close_request({
        let event_loop = event_loop.clone();
        move |_| {
            event_loop.quit();
            glib::Propagation::Proceed
        }
    });
    window.present();
    event_loop.run();
}

fn settings_window(
    words: Words,
    grammar_keys: &str,
    translate_keys: &str,
    size: i32,
) -> gtk::Window {
    let title = words.get("Scriptures Settings", "Настройки Scriptures");
    let window = gtk::Window::builder()
        .title(title)
        .default_width((size * 35).clamp(420, 680))
        .build();
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    outer.add_css_class("scriptures");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 14);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    outer.append(&content);
    window.set_child(Some(&outer));

    let label = |text, class| {
        let label = gtk::Label::new(Some(text));
        label.add_css_class(class);
        label.set_xalign(0.0);
        label.set_wrap(true);
        label
    };
    content.append(&label(
        words.get("Grammar and translation mode", "Режим правок и перевода"),
        "title",
    ));
    let initial = Mode::load();
    let selection = Rc::new(Cell::new(initial));
    let mut group = None::<gtk::CheckButton>;
    for mode in Mode::ALL {
        let (name, description) = match mode {
            Mode::Fast => (
                words.get("Fast", "Быстрый"),
                words.get(
                    "Shorter instructions. May miss details.",
                    "Короткий запрос. Может пропускать детали.",
                ),
            ),
            Mode::Balanced => (
                words.get("Most situations", "Для большинства случаев"),
                words.get(
                    "Checks key details and asks the model to fix them if they changed.",
                    "Проверяет важные детали и просит модель исправить их, если они изменились.",
                ),
            ),
            Mode::Advanced => (
                words.get("Advanced", "Продвинутый"),
                words.get(
                    "Compares the draft with the original in a second pass. Takes longer.",
                    "Сверяет черновик с оригиналом вторым проходом. Занимает больше времени.",
                ),
            ),
        };
        let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let button = gtk::CheckButton::with_label(name);
        button.set_group(group.as_ref());
        group.get_or_insert_with(|| button.clone());
        button.set_active(mode == initial);
        button.connect_toggled({
            let selection = selection.clone();
            move |button| {
                if button.is_active() {
                    selection.set(mode);
                }
            }
        });
        let hint = label(description, "muted");
        hint.set_margin_start(24);
        row.append(&button);
        row.append(&hint);
        content.append(&row);
    }

    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let shortcuts = format!(
        "{grammar_keys}  {}\n{translate_keys}  {}",
        words.get("Grammar", "Грамматика"),
        words.get("Translate", "Перевод")
    );
    content.append(&label(&shortcuts, "muted"));
    let status = label("", "muted");
    status.set_visible(false);
    content.append(&status);
    let apply = gtk::Button::with_label(words.get("Save", "Сохранить"));
    apply.add_css_class("copy");
    apply.set_halign(gtk::Align::End);
    apply.connect_clicked({
        let window = window.downgrade();
        move |_| match selection.get().save() {
            Ok(()) => {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            }
            Err(error) => {
                status.set_text(&format!(
                    "{} {error}",
                    words.get(
                        "Could not save settings.",
                        "Не удалось сохранить настройки."
                    )
                ));
                status.set_visible(true);
            }
        }
    });
    content.append(&apply);
    let keyboard = gtk::EventControllerKey::new();
    keyboard.connect_key_pressed({
        let window = window.downgrade();
        move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    });
    window.add_controller(keyboard);
    window
}

pub struct Panel {
    window: gtk::Window,
    title: gtk::Label,
    body: gtk::Label,
    original: gtk::Label,
    result_label: gtk::Label,
    preserve_focus: bool,
    copy: gtk::Button,
    keys: gtk::Label,
    text: Rc<RefCell<Option<String>>>,
    anchor: Option<Rect>,
    screen: Option<Rect>,
    layout: gtk::Box,
    size: i32,
    width: i32,
    words: Words,
}

impl Panel {
    pub fn new(
        anchor: Option<Rect>,
        event_loop: &glib::MainLoop,
        words: Words,
        preserve_focus: bool,
    ) -> Self {
        let display = gdk::Display::default().expect("GTK display");
        let size = apply_style(&display);

        let window = gtk::Window::builder()
            .title("Scriptures")
            .decorated(false)
            .resizable(false)
            .build();
        let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layout.add_css_class("scriptures");
        let monitor = anchor
            .and_then(|anchor| {
                display
                    .monitors()
                    .iter::<gdk::Monitor>()
                    .filter_map(Result::ok)
                    .find(|monitor| monitor_rect(monitor).contains(anchor.x, anchor.y))
            })
            .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>());
        let screen = monitor.as_ref().map(monitor_rect);
        let width = (size * 28)
            .clamp(290, 480)
            .min(screen.map_or(480, |screen| (screen.width - 16).max(100)));
        window.set_default_size(width, -1);
        if gtk4_layer_shell::is_supported() {
            window.init_layer_shell();
            window.set_namespace(Some("scriptures"));
            window.set_layer(Layer::Overlay);
            window.set_exclusive_zone(-1);
            window.set_keyboard_mode(if preserve_focus {
                KeyboardMode::None
            } else {
                KeyboardMode::Exclusive
            });
            window.set_monitor(monitor.as_ref());
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Left, true);
        }

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.set_margin_start(12);
        header.set_margin_end(6);
        header.set_margin_top(3);
        header.set_margin_bottom(3);
        let title = gtk::Label::new(None);
        title.add_css_class("title");
        title.set_halign(gtk::Align::Start);
        title.set_hexpand(true);
        let close = gtk::Button::with_label("×");
        close.set_tooltip_text(Some(words.get("Close", "Закрыть")));
        close.add_css_class("close");
        header.append(&title);
        header.append(&close);
        layout.append(&header);
        layout.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let original = gtk::Label::new(None);
        let result_label = gtk::Label::new(Some(words.get("Result", "Результат")));
        let body = gtk::Label::new(None);
        for label in [&original, &result_label, &body] {
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            label.set_margin_start(12);
            label.set_margin_end(12);
            label.set_margin_top(10);
            label.set_margin_bottom(8);
            content.append(label);
        }
        original.set_visible(false);
        result_label.set_visible(false);
        result_label.add_css_class("title");
        original.add_css_class("content");
        body.add_css_class("content");
        body.set_yalign(0.0);
        body.set_selectable(true);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(screen.map_or(280, |screen| (screen.height / 3).clamp(120, 450)))
            .child(&content)
            .build();
        layout.append(&scroll);

        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        footer.set_margin_start(12);
        footer.set_margin_end(12);
        footer.set_margin_bottom(10);
        let copy_button =
            gtk::Button::with_label(words.get("Copy result", "Скопировать результат"));
        copy_button.add_css_class("copy");
        let keys = gtk::Label::new(Some("Esc"));
        keys.add_css_class("muted");
        keys.set_hexpand(true);
        keys.set_halign(gtk::Align::End);
        footer.append(&copy_button);
        footer.append(&keys);
        layout.append(&footer);
        window.set_child(Some(&layout));

        let text = Rc::new(RefCell::new(None::<String>));
        copy_button.connect_clicked({
            let text = text.clone();
            move |button| {
                if let Some(content) = text.borrow().as_deref() {
                    button.set_label(if copy(content) {
                        words.get("Copied", "Скопировано")
                    } else {
                        words.get("Copy failed", "Ошибка копирования")
                    });
                }
            }
        });
        close.connect_clicked({
            let window = window.downgrade();
            move |_| {
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            }
        });
        window.connect_close_request({
            let event_loop = event_loop.clone();
            move |_| {
                event_loop.quit();
                glib::Propagation::Proceed
            }
        });
        let dismiss = gtk::GestureClick::new();
        dismiss.set_button(gdk::BUTTON_SECONDARY);
        dismiss.set_propagation_phase(gtk::PropagationPhase::Capture);
        dismiss.connect_pressed({
            let window = window.downgrade();
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            }
        });
        window.add_controller(dismiss);

        let keyboard = gtk::EventControllerKey::new();
        keyboard.set_propagation_phase(gtk::PropagationPhase::Capture);
        keyboard.connect_key_pressed({
            let window = window.downgrade();
            let copy_button = copy_button.downgrade();
            move |_, key, _, _| match key {
                gdk::Key::Escape => {
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::Return | gdk::Key::KP_Enter => {
                    if let Some(button) = copy_button.upgrade().filter(|button| button.is_visible())
                    {
                        button.emit_clicked();
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(keyboard);

        Self {
            window,
            title,
            body,
            original,
            result_label,
            preserve_focus,
            copy: copy_button,
            keys,
            text,
            anchor,
            screen,
            layout,
            size,
            width,
            words,
        }
    }

    pub fn set(&self, title: &str, text: &str, copyable: bool) {
        self.title.set_text(title);
        self.body.set_text(text);
        self.text.replace(copyable.then(|| text.to_owned()));
        self.copy.set_visible(copyable);
        self.copy
            .set_label(self.words.get("Copy result", "Скопировать результат"));
        self.keys.set_label(if self.preserve_focus {
            self.words.get("right-click to close", "пкм: закрыть")
        } else if copyable {
            "↵  Esc"
        } else {
            "Esc"
        });
        self.reposition();
    }

    pub fn preview(&self, title: &str, original: Option<&str>, result: &str) {
        if let Some(original) = original {
            self.original.set_text(&format!(
                "{}\n{}",
                self.words.get("Original", "Оригинал"),
                original,
            ));
            self.original.set_visible(true);
            self.result_label.set_visible(true);
        }
        self.set(title, result, true);
    }

    fn reposition(&self) {
        if let Some(screen) = self.screen.filter(|_| self.window.is_layer_window()) {
            let anchor = self.anchor.unwrap_or(Rect {
                x: screen.x + (screen.width - self.width) / 2,
                y: screen.y + screen.height / 4,
                width: 1,
                height: 1,
            });
            let (_, height, _, _) = self.layout.measure(gtk::Orientation::Vertical, self.width);
            let (left, top) = position(screen, anchor, self.width, height.max(self.size * 5));
            self.window.set_margin(Edge::Left, left);
            self.window.set_margin(Edge::Top, top);
        }
    }

    pub fn show(&self) {
        self.window.present();
    }
}

fn monitor_rect(monitor: &gdk::Monitor) -> Rect {
    let rect = monitor.geometry();
    Rect {
        x: rect.x(),
        y: rect.y(),
        width: rect.width(),
        height: rect.height(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_theme_sections_and_accepts_comments() {
        let style = "accent = \"#ededed\"\n[popups]\nbackground = \"#161616\" # panel\n[font]\nbase-size = 13 # text\n";
        assert_eq!(color(style, "", "accent", ""), "#ededed");
        assert_eq!(color(style, "popups", "background", ""), "#161616");
        assert_eq!(setting(style, "font", "base-size").as_deref(), Some("13"));
    }
}
