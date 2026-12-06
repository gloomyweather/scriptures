use serde::Deserialize;
use std::{
    ffi::{CStr, c_char, c_void},
    io::Write,
    process::{Command, Stdio},
    ptr::{NonNull, null_mut},
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

pub fn position(screen: Rect, anchor: Rect, width: i32, height: i32) -> (i32, i32) {
    let left = (anchor.x - screen.x).clamp(8, (screen.width - width - 8).max(8));
    let below = anchor.y + anchor.height - screen.y + 8;
    let above = anchor.y - screen.y - height - 8;
    let top = if below + height <= screen.height - 8 {
        below
    } else {
        above
    };
    (left, top.clamp(8, (screen.height - height - 8).max(8)))
}

#[derive(Deserialize, Default)]
struct Window {
    address: String,
    pid: u32,
    at: [i32; 2],
    size: [i32; 2],
}

impl Window {
    fn active() -> Option<Self> {
        serde_json::from_slice(&output("hyprctl", &["-j", "activewindow"])?).ok()
    }

    fn rect(&self) -> Rect {
        Rect {
            x: self.at[0],
            y: self.at[1],
            width: self.size[0],
            height: self.size[1],
        }
    }

    fn is_active(&self) -> bool {
        Self::active()
            .is_some_and(|window| window.address == self.address && window.pid == self.pid)
    }
}

fn output(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let result = Command::new(program).args(args).output().ok()?;
    result.status.success().then_some(result.stdout)
}

pub fn pointer() -> Option<Rect> {
    let raw = output("hyprctl", &["-j", "cursorpos"])?;
    let point: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    Some(Rect {
        x: i32::try_from(point["x"].as_i64()?).ok()?,
        y: i32::try_from(point["y"].as_i64()?).ok()?,
        width: 1,
        height: 7,
    })
}

pub fn copy(text: &str) -> bool {
    let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

pub enum SelectionError {
    Empty,
    Password,
}

pub struct Capture {
    pub context: TranslationContext,
    pub text: String,
    pub anchor: Option<Rect>,
    pub editing: bool,
    #[cfg(debug_assertions)]
    pub anchored_to_text: bool,
}

impl Capture {
    pub fn read(with_context: bool) -> Result<Self, SelectionError> {
        let window = Window::active()
            .filter(|window| window.pid != 0 && valid_address(&window.address))
            .ok_or(SelectionError::Empty)?;
        let cursor = pointer();
        let (hit, password) = accessible_selection(&window, cursor);
        if password {
            return Err(SelectionError::Password);
        }
        let Hit {
            text,
            bounds,
            editing,
            text_range,
        } = hit.ok_or(SelectionError::Empty)?;
        let text = text.ok_or(SelectionError::Empty)?;
        if !window.is_active() {
            return Err(SelectionError::Empty);
        }
        let context = text_range
            .filter(|_| with_context)
            .map(|(interface, range)| read_context(&interface, range, &text))
            .unwrap_or_default();
        if with_context && !window.is_active() {
            return Err(SelectionError::Empty);
        }
        Ok(Self {
            text,
            context,
            editing,
            anchor: bounds.or(cursor),
            #[cfg(debug_assertions)]
            anchored_to_text: bounds.is_some(),
        })
    }
}

#[derive(Default)]
pub struct TranslationContext {
    pub before: String,
    pub after: String,
}

impl TranslationContext {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }
}

fn paragraph_context(paragraph: &str, start: usize, selection: &str) -> TranslationContext {
    let paragraph = paragraph.trim_end_matches(['\r', '\n', '\u{2029}']);
    if paragraph.contains(['\n', '\r', '\u{2028}', '\u{2029}', '\u{fffc}']) {
        return TranslationContext::default();
    }
    let Some((start, _)) = paragraph.char_indices().nth(start) else {
        return TranslationContext::default();
    };
    let end = start + selection.len();
    if paragraph.get(start..end) != Some(selection) {
        return TranslationContext::default();
    }

    let mut before = None;
    let mut after = None;
    for (offset, sentence) in paragraph.split_sentence_bound_indices() {
        let trimmed = sentence.trim();
        let left = offset + sentence.len() - sentence.trim_start().len();
        let right = left + trimmed.len();
        if right <= start {
            before = Some(trimmed);
        } else if left >= end {
            after = Some(trimmed);
            break;
        }
    }

    let mut remaining = 400;
    let mut fit = |sentence: Option<&str>| {
        let Some(sentence) = sentence.filter(|sentence| {
            sentence
                .trim_end_matches(['"', '\'', '»', '”', '’', ')', ']'])
                .ends_with(['.', '!', '?', '…', '。', '！', '？'])
        }) else {
            return String::new();
        };
        let size = sentence.chars().count();
        if size > remaining {
            return String::new();
        }
        remaining -= size;
        sentence.to_owned()
    };
    TranslationContext {
        before: fit(before),
        after: fit(after),
    }
}

#[repr(C)]
struct TextRange {
    range: Range,
    content: *mut c_char,
}

fn read_context(interface: &Object, selection: Range, source: &str) -> TranslationContext {
    const PARAGRAPH: i32 = 4;
    unsafe {
        let raw = atspi_text_get_string_at_offset(
            interface.raw(),
            selection.start,
            PARAGRAPH,
            null_mut(),
        );
        let Some(paragraph) = raw.as_ref() else {
            return TranslationContext::default();
        };
        let range = paragraph.range;
        let content = take_string(paragraph.content);
        g_free(raw.cast());
        if range.start < 0 || range.start > selection.start || range.end < selection.end {
            return TranslationContext::default();
        }
        content
            .filter(|content| content.chars().count() == (range.end - range.start) as usize)
            .map(|content| {
                paragraph_context(&content, (selection.start - range.start) as usize, source)
            })
            .unwrap_or_default()
    }
}

fn valid_address(address: &str) -> bool {
    address
        .strip_prefix("0x")
        .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|c| c.is_ascii_hexdigit()))
}

const ACTIVE: i32 = 1;
const EDITABLE: i32 = 7;
const FOCUSED: i32 = 12;
const SHOWING: i32 = 25;
const SCREEN: i32 = 0;
const WINDOW: i32 = 1;

#[derive(Clone, Copy)]
struct Geometry {
    window: Rect,
    frame: Option<Rect>,
}

impl Geometry {
    fn screen_rect(self, mut rect: Rect, coordinates: i32) -> Option<Rect> {
        if !(1..=self.window.width.saturating_add(80)).contains(&rect.width)
            || !(1..=self.window.height.saturating_add(80)).contains(&rect.height)
            || !(-100_000..=100_000).contains(&rect.x)
            || !(-100_000..=100_000).contains(&rect.y)
        {
            return None;
        }
        if coordinates == SCREEN {
            if let Some(frame) = self.frame {
                // Chromium includes client-side shadows in its accessibility frame.
                rect.x +=
                    self.window.x - frame.x - (frame.width - self.window.width).clamp(0, 80) / 2;
                rect.y +=
                    self.window.y - frame.y - (frame.height - self.window.height).clamp(0, 80) / 2;
            }
        } else {
            rect.x += self.window.x;
            rect.y += self.window.y;
        }
        self.window.contains(rect.x, rect.y).then_some(rect)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Range {
    start: i32,
    end: i32,
}

#[repr(C)]
struct DocumentSelection {
    start_object: *mut c_void,
    start_offset: i32,
    end_object: *mut c_void,
    end_offset: i32,
    start_is_active: i32,
}

#[repr(C)]
struct Array {
    data: *mut DocumentSelection,
    len: u32,
}

type Pointer = *mut c_void;

#[link(name = "atspi")]
unsafe extern "C" {
    fn atspi_init() -> i32;
    fn atspi_set_timeout(timeout: i32, startup: i32);
    fn atspi_get_desktop(index: i32) -> Pointer;
    fn atspi_accessible_get_process_id(object: Pointer, error: Pointer) -> u32;
    fn atspi_accessible_get_child_count(object: Pointer, error: Pointer) -> i32;
    fn atspi_accessible_get_child_at_index(object: Pointer, index: i32, error: Pointer) -> Pointer;
    fn atspi_accessible_get_state_set(object: Pointer) -> Pointer;
    fn atspi_state_set_contains(states: Pointer, state: i32) -> i32;
    fn atspi_accessible_get_role_name(object: Pointer, error: Pointer) -> *mut c_char;
    fn atspi_accessible_get_component_iface(object: Pointer) -> Pointer;
    fn atspi_accessible_get_document_iface(object: Pointer) -> Pointer;
    fn atspi_accessible_get_text_iface(object: Pointer) -> Pointer;
    fn atspi_component_get_extents(object: Pointer, coordinates: i32, error: Pointer) -> *mut Rect;
    fn atspi_component_get_accessible_at_point(
        object: Pointer,
        x: i32,
        y: i32,
        coordinates: i32,
        error: Pointer,
    ) -> Pointer;
    fn atspi_document_get_text_selections(object: Pointer, error: Pointer) -> *mut Array;
    fn atspi_text_get_n_selections(object: Pointer, error: Pointer) -> i32;
    fn atspi_text_get_selection(object: Pointer, index: i32, error: Pointer) -> *mut Range;
    fn atspi_text_get_text(object: Pointer, start: i32, end: i32, error: Pointer) -> *mut c_char;
    fn atspi_text_get_string_at_offset(
        object: Pointer,
        offset: i32,
        granularity: i32,
        error: Pointer,
    ) -> *mut TextRange;
    fn atspi_text_get_range_extents(
        object: Pointer,
        start: i32,
        end: i32,
        coordinates: i32,
        error: Pointer,
    ) -> *mut Rect;
}

#[link(name = "gobject-2.0")]
unsafe extern "C" {
    fn g_object_unref(object: Pointer);
}

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_free(memory: Pointer);
    fn g_array_unref(array: *mut Array);
}

struct Object(NonNull<c_void>);

impl Drop for Object {
    fn drop(&mut self) {
        // All owned handles come from transfer-full AT-SPI calls.
        unsafe { g_object_unref(self.raw()) };
    }
}

impl Object {
    fn owned(pointer: Pointer) -> Option<Self> {
        NonNull::new(pointer).map(Self)
    }

    fn raw(&self) -> Pointer {
        self.0.as_ptr()
    }

    fn children(&self, limit: i32, deadline: Instant) -> Vec<Self> {
        unsafe {
            let count = atspi_accessible_get_child_count(self.raw(), null_mut()).min(limit);
            (0..count)
                .take_while(|_| Instant::now() < deadline)
                .filter_map(|index| {
                    Self::owned(atspi_accessible_get_child_at_index(
                        self.raw(),
                        index,
                        null_mut(),
                    ))
                })
                .collect()
        }
    }

    fn states(&self) -> Option<Self> {
        Self::owned(unsafe { atspi_accessible_get_state_set(self.raw()) })
    }

    fn has(&self, state: i32) -> bool {
        unsafe { atspi_state_set_contains(self.raw(), state) != 0 }
    }

    fn role(&self) -> Option<String> {
        unsafe { take_string(atspi_accessible_get_role_name(self.raw(), null_mut())) }
    }

    fn selection(&self) -> Option<(Range, String, Object)> {
        unsafe {
            let text = Self::owned(atspi_accessible_get_text_iface(self.raw()))?;
            if atspi_text_get_n_selections(text.raw(), null_mut()) != 1 {
                return None;
            }
            let raw = atspi_text_get_selection(text.raw(), 0, null_mut());
            let range = *raw.as_ref()?;
            g_free(raw.cast());
            let value = range_text(text.raw(), range)?;
            Some((range, value, text))
        }
    }

    fn document_hit(&self, geometry: Geometry) -> Option<Hit> {
        unsafe {
            let document = Self::owned(atspi_accessible_get_document_iface(self.raw()))?;
            let array = atspi_document_get_text_selections(document.raw(), null_mut());
            let entries = array.as_ref()?;
            let result = if entries.len == 1 {
                entries
                    .data
                    .as_ref()
                    .and_then(|selection| document_range(selection, geometry))
            } else {
                None
            };
            g_array_unref(array);
            result
        }
    }

    fn at_pointer(&self, cursor: Rect, window: Rect) -> Option<Self> {
        unsafe {
            let component = Self::owned(atspi_accessible_get_component_iface(self.raw()))?;
            Self::owned(atspi_component_get_accessible_at_point(
                component.raw(),
                cursor.x - window.x,
                cursor.y - window.y,
                WINDOW,
                null_mut(),
            ))
        }
    }

    fn frame_rect(&self) -> Option<Rect> {
        let component = Self::owned(unsafe { atspi_accessible_get_component_iface(self.raw()) })?;
        take_rect(unsafe { atspi_component_get_extents(component.raw(), SCREEN, null_mut()) })
            .filter(|rect| rect.width > 0 && rect.height > 0)
    }
}

unsafe fn take_string(raw: *mut c_char) -> Option<String> {
    let raw = NonNull::new(raw)?;
    unsafe {
        let value = CStr::from_ptr(raw.as_ptr()).to_string_lossy().into_owned();
        g_free(raw.as_ptr().cast());
        Some(value)
    }
}

unsafe fn range_text(text: Pointer, range: Range) -> Option<String> {
    if range.start < 0 || range.end <= range.start {
        return None;
    }
    unsafe {
        take_string(atspi_text_get_text(
            text,
            range.start,
            range.end,
            null_mut(),
        ))
    }
    .filter(|value| !value.trim().is_empty() && !value.contains('\u{fffc}'))
}

fn take_rect(raw: *mut Rect) -> Option<Rect> {
    let rectangle = unsafe { raw.as_ref().copied()? };
    unsafe { g_free(raw.cast()) };
    Some(rectangle)
}

fn bounds(text: Pointer, range: Range, geometry: Geometry) -> Option<Rect> {
    [SCREEN, WINDOW].into_iter().find_map(|coordinates| {
        let raw = unsafe {
            atspi_text_get_range_extents(text, range.start, range.end, coordinates, null_mut())
        };
        geometry.screen_rect(take_rect(raw)?, coordinates)
    })
}

unsafe fn document_range(selection: &DocumentSelection, geometry: Geometry) -> Option<Hit> {
    if selection.start_object.is_null() || selection.end_object.is_null() {
        return None;
    }
    unsafe {
        for endpoint in [selection.start_object, selection.end_object] {
            let role = take_string(atspi_accessible_get_role_name(endpoint, null_mut()))?;
            if role == "password text" {
                return None;
            }
        }
        let start = Object::owned(atspi_accessible_get_text_iface(selection.start_object))?;
        let start_at = selection.start_offset;
        let end_at = selection.end_offset;
        if selection.start_object == selection.end_object {
            let range = Range {
                start: start_at,
                end: end_at,
            };
            return Some(Hit {
                text: range_text(start.raw(), range),
                bounds: bounds(start.raw(), range, geometry),
                editing: false,
                text_range: Some((start, range)),
            });
        }
        None
    }
}

#[derive(Default)]
struct Hit {
    text: Option<String>,
    bounds: Option<Rect>,
    editing: bool,
    text_range: Option<(Object, Range)>,
}

fn accessible_selection(window: &Window, cursor: Option<Rect>) -> (Option<Hit>, bool) {
    if window.pid == 0 {
        return (None, false);
    }
    unsafe {
        atspi_set_timeout(180, 300);
        if atspi_init() > 1 {
            return (None, false);
        }
    }
    let Some(desktop) = Object::owned(unsafe { atspi_get_desktop(0) }) else {
        return (None, false);
    };
    let rect = window.rect();
    let mut geometry = Geometry {
        window: rect,
        frame: None,
    };
    let deadline = Instant::now() + Duration::from_millis(450);
    let mut stack = Vec::new();
    for app in desktop.children(128, deadline) {
        if Instant::now() > deadline {
            break;
        }
        if unsafe { atspi_accessible_get_process_id(app.raw(), null_mut()) } != window.pid {
            continue;
        }
        let frames = app.children(32, deadline);
        let mut active = Vec::new();
        let mut fallback = Vec::new();
        for frame in frames {
            if frame.states().is_some_and(|states| states.has(ACTIVE)) {
                active.push(frame);
            } else {
                fallback.push(frame);
            }
        }
        if active.is_empty() && fallback.len() == 1 {
            active = fallback;
        }
        for frame in active {
            geometry.frame = frame.frame_rect();
            let pointed = cursor
                .filter(|point| rect.contains(point.x, point.y))
                .and_then(|point| frame.at_pointer(point, rect));
            stack.push(frame);
            stack.extend(pointed);
        }
        break;
    }

    let mut reading = None;
    for _ in 0..850 {
        let Some(object) = stack.pop() else { break };
        if Instant::now() > deadline {
            break;
        }
        let Some(states) = object.states() else {
            continue;
        };
        let focused = states.has(FOCUSED);
        if (focused || states.has(EDITABLE)) && object.role().as_deref() == Some("password text") {
            if focused {
                return (None, true);
            }
            continue;
        }
        if focused || states.has(SHOWING) {
            if let Some((range, value, interface)) = object.selection() {
                let mut hit = Hit {
                    text: Some(value),
                    bounds: bounds(interface.raw(), range, geometry),
                    editing: false,
                    text_range: Some((interface, range)),
                };
                if focused && states.has(EDITABLE) {
                    hit.editing = true;
                    return (Some(hit), false);
                }
                if reading
                    .as_ref()
                    .is_none_or(|old: &Hit| old.text.is_none() && hit.text.is_some())
                {
                    reading = Some(hit);
                }
            }
            if reading.is_none() {
                reading = object.document_hit(geometry);
            }
        }
        stack.extend(object.children(180, deadline).into_iter().rev());
    }
    (reading, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_below_selection_then_flips_above_at_the_bottom() {
        let monitor = Rect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let middle = Rect {
            x: -600,
            y: 220,
            width: 100,
            height: 25,
        };
        let bottom = Rect {
            x: -30,
            y: 1010,
            width: 15,
            height: 20,
        };
        assert_eq!(position(monitor, middle, 320, 130), (1320, 253));
        assert_eq!(position(monitor, bottom, 320, 130), (1592, 872));
    }

    #[test]
    fn translation_context_uses_complete_adjacent_sentences_and_unicode_offsets() {
        let paragraph = "Рядом был завод. Его закрыли. Затем пошёл снег.";
        let selection = "Его закрыли.";
        let start = paragraph.split(selection).next().unwrap().chars().count();
        let context = paragraph_context(paragraph, start, selection);
        assert_eq!(context.before, "Рядом был завод.");
        assert_eq!(context.after, "Затем пошёл снег.");
        assert!(paragraph_context("Завод.\nЕго закрыли.", 7, selection).is_empty());
        let long = format!("{}! Его закрыли. Затем пошёл снег.", "я".repeat(401));
        let context = paragraph_context(&long, 403, selection);
        assert!(context.before.is_empty());
        assert_eq!(context.after, "Затем пошёл снег.");
    }

    #[test]
    fn maps_chromium_range_inside_the_actual_wayland_window() {
        let geometry = Geometry {
            window: Rect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            frame: Some(Rect {
                x: 0,
                y: 0,
                width: 1300,
                height: 740,
            }),
        };
        let range = Rect {
            x: 190,
            y: 307,
            width: 551,
            height: 23,
        };
        assert_eq!(
            geometry.screen_rect(range, SCREEN),
            Some(Rect {
                x: 180,
                y: 297,
                ..range
            })
        );
    }
}
