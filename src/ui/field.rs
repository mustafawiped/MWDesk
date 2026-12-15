//! A one-line text field in the island: what is typed, and the keyboard,
//! which it takes when clicked and hands back when done.

use std::borrow::Cow;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

use crate::layout::RectF;
use crate::ui::painter::{Painter, TextStyle};

pub const MAX_TEXT: usize = 64;
/// What Windows types for Ctrl+A.
const CTRL_A: char = '\u{1}';
const CARET_H: f32 = 14.0;

/// The keyboard while something in the island is typed into.
#[derive(Default)]
pub struct Keyboard {
    active: bool,
    /// The window that had the keyboard before, and the island's own.
    prev: Option<isize>,
    own: isize,
}

impl Keyboard {
    pub fn active(&self) -> bool {
        self.active
    }

    /// Takes the keyboard for the island's window.
    pub fn focus(&mut self, hwnd: HWND) {
        if self.has_keyboard() {
            return;
        }
        self.active = true;
        self.own = hwnd.0 as isize;
        let prev = unsafe { GetForegroundWindow() };
        if prev != hwnd {
            self.prev = Some(prev.0 as isize);
        }
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }

    /// Whether what is typed comes here: the user may have clicked into
    /// another window since.
    pub fn has_keyboard(&self) -> bool {
        self.active && unsafe { GetForegroundWindow() }.0 as isize == self.own
    }

    /// Done, with the keyboard about to go elsewhere by itself.
    pub fn let_go(&mut self) {
        self.active = false;
        self.prev = None;
    }

    /// Gives the keyboard back to the window that had it, unless the user
    /// has already moved on to another.
    pub fn release(&mut self) {
        let ours = self.has_keyboard();
        self.active = false;
        if let Some(h) = self.prev.take().filter(|_| ours) {
            unsafe {
                let _ = SetForegroundWindow(HWND(h as *mut _));
            }
        }
    }

}

#[derive(Default)]
pub struct Field {
    pub text: String,
    keys: Keyboard,
    /// Ctrl+A chose all of it: the next key replaces it (#39).
    selected: bool,
    /// Shows a dot for each character, for passwords.
    pub masked: bool,
}

impl Field {
    /// Being typed into, for a picture: without a window.
    #[cfg(test)]
    pub fn typed(text: &str) -> Field {
        Field { text: text.into(), keys: Keyboard { active: true, ..Keyboard::default() }, selected: false, masked: false }
    }

    /// Overwrites the text with zeros before dropping it, so a secret that
    /// was typed doesn't linger in memory.
    pub fn clear(&mut self) {
        wipe(&mut self.text);
        self.selected = false;
    }

    /// Takes the keyboard over from `other`, which keeps knowing nothing of
    /// it: the window to give it back to afterwards stays the same.
    pub fn take_keys_from(&mut self, other: &mut Field) {
        self.keys = std::mem::take(&mut other.keys);
        other.selected = false;
    }

    pub fn active(&self) -> bool {
        self.keys.active()
    }

    pub fn focus(&mut self, hwnd: HWND) {
        self.keys.focus(hwnd);
    }

    pub fn has_keyboard(&self) -> bool {
        self.keys.has_keyboard()
    }

    pub fn let_go(&mut self) {
        self.keys.let_go();
    }

    pub fn release(&mut self) {
        self.keys.release();
    }

    /// Edits the text where it is: a password typed here must not leave
    /// copies of itself behind in memory that was given up.
    pub fn type_char(&mut self, c: char) {
        if c == CTRL_A {
            self.selected = !self.text.is_empty();
            return;
        }
        roomy(&mut self.text);
        // Backspace or a typed key takes the chosen text away.
        if std::mem::take(&mut self.selected) && (c == '\u{8}' || !c.is_control()) {
            wipe(&mut self.text);
            if c == '\u{8}' {
                return;
            }
        }
        edit(&mut self.text, c);
    }

    /// Whether Ctrl+A chose all of the text.
    pub fn all_selected(&self) -> bool {
        self.selected && !self.text.is_empty()
    }

    /// The text (or `hint` while empty and unused) in `r`, with a caret.
    pub fn draw(&self, p: &mut Painter, r: RectF, hint: &str, size: f32) {
        let hinting = self.text.is_empty() && !self.active();
        let masked = shown(&self.text, self.masked);
        let (text, color) = if hinting { (hint, p.theme.subtext) } else { (masked.as_ref(), p.theme.text) };
        let st = TextStyle { size, color, ..TextStyle::default() };
        let tw = p.text_width(text, &st).ceil();
        // Too long while typing: its end shows, where the typing is.
        let over = if self.active() { (tw + 3.0 - r.w).max(0.0) } else { 0.0 };
        if self.active() && self.all_selected() {
            // Chosen with Ctrl+A: marked behind, as Windows' fields do.
            let a = p.theme.accent;
            let mark = RectF { x: r.x - 2.0, y: r.y + (r.h - CARET_H - 4.0) / 2.0, w: (tw + 4.0).min(r.w + 2.0), h: CARET_H + 4.0 };
            p.round_rect(mark, 3.0, crate::config::Rgba(a.0, a.1, a.2, 0x70));
        }
        if over > 0.0 {
            p.push_clip(r);
            p.text(text, RectF { x: r.x - over, w: tw + 2.0, ..r }, &st);
            p.pop_clip();
        } else {
            p.text(text, r, &st);
        }
        if self.active() {
            // A drawn caret, centred in the box (a typed "|" sits low).
            let x = caret_x(r.x, r.w, tw);
            let caret = RectF { x, y: r.y + (r.h - CARET_H) / 2.0, w: 1.5, h: CARET_H };
            let c = p.theme.text;
            p.round_rect(caret, 0.75, c);
        }
    }
}

/// Overwrites `text` with zeros, then empties it: for secrets.
pub fn wipe(text: &mut String) {
    // Zero bytes are valid UTF-8, so the string stays valid throughout.
    for b in unsafe { text.as_bytes_mut() } {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    text.clear();
}

/// What is drawn for `text`: itself, or one dot per character when masked.
fn shown(text: &str, masked: bool) -> Cow<'_, str> {
    if masked { Cow::Owned("\u{2022}".repeat(text.chars().count())) } else { Cow::Borrowed(text) }
}

/// Room for the longest text up front, so typing never moves it (and leaves
/// the old copy behind). What was there is wiped when it does move.
fn roomy(text: &mut String) {
    if text.capacity() < MAX_TEXT * 4 {
        let mut room = String::with_capacity(MAX_TEXT * 4);
        room.push_str(text);
        wipe(text);
        *text = room;
    }
}

/// Types `c` into `text` (Backspace deletes, Esc clears; other control
/// characters are ignored). At most `MAX_TEXT` characters. What is taken
/// away is zeroed.
fn edit(text: &mut String, c: char) {
    match c {
        '\u{8}' => {
            let Some(last) = text.chars().next_back() else { return };
            let at = text.len() - last.len_utf8();
            // Zero bytes are valid UTF-8, so the string stays valid.
            for b in unsafe { &mut text.as_bytes_mut()[at..] } {
                unsafe { std::ptr::write_volatile(b, 0) };
            }
            text.truncate(at);
        }
        '\u{1b}' => wipe(text),
        c if c.is_control() || text.chars().count() >= MAX_TEXT => {}
        c => text.push(c),
    }
}

/// Where the caret goes: just after the typed text, never past the field's end.
fn caret_x(field_x: f32, field_w: f32, text_w: f32) -> f32 {
    field_x + text_w.min(field_w - 2.0) + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_masked_field_shows_dots_not_letters() {
        assert_eq!(shown("abc", true), "•••");
        assert_eq!(shown("abc", false), "abc");
    }

    #[test]
    fn the_keyboard_moves_to_the_next_field_without_going_elsewhere() {
        let mut a = Field::typed("x");
        let mut b = Field::default();
        b.take_keys_from(&mut a);
        assert!(b.active() && !a.active());
    }

    #[test]
    fn wiping_zeroes_the_text_and_empties_it() {
        let mut s = String::from("hunter2");
        wipe(&mut s);
        assert!(s.is_empty());
    }

    #[test]
    fn clearing_leaves_nothing() {
        let mut f = Field::default();
        "secret".chars().for_each(|c| f.type_char(c));
        let at = f.text.as_ptr();
        f.clear();
        assert!(f.text.is_empty());
        // Nothing of it is left in the buffer either.
        assert!((0..6).all(|i| unsafe { *at.add(i) } == 0));
    }

    #[test]
    fn caret_sits_after_the_text_and_never_past_the_field() {
        assert_eq!(caret_x(100.0, 80.0, 0.0), 101.0);
        assert_eq!(caret_x(100.0, 80.0, 30.0), 131.0);
        assert_eq!(caret_x(100.0, 80.0, 500.0), 179.0);
    }

    fn edited(text: &str, c: char) -> String {
        let mut s = text.to_string();
        edit(&mut s, c);
        s
    }

    #[test]
    fn typing_edits_the_text() {
        assert_eq!(edited("ab", 'c'), "abc");
        assert_eq!(edited("abc", '\u{8}'), "ab");
        assert_eq!(edited("abé", '\u{8}'), "ab");
        assert_eq!(edited("", '\u{8}'), "");
        assert_eq!(edited("abc", '\u{1b}'), "");
        assert_eq!(edited("ab", '\r'), "ab");
        assert_eq!(edited("ab", 'é'), "abé");
        let long = "x".repeat(MAX_TEXT);
        assert_eq!(edited(&long, 'y'), long);
    }

    #[test]
    fn typing_never_moves_the_text_so_no_copy_is_left_behind() {
        let mut f = Field::default();
        f.type_char('a');
        let at = f.text.as_ptr();
        // The widest characters, as many as fit, then taken away again.
        (0..MAX_TEXT + 5).for_each(|_| f.type_char('😀'));
        assert_eq!(f.text.chars().count(), MAX_TEXT);
        (0..10).for_each(|_| f.type_char('\u{8}'));
        f.type_char(CTRL_A);
        f.type_char('b');
        assert_eq!(f.text, "b");
        assert_eq!(f.text.as_ptr(), at);
    }

    #[test]
    fn backspace_zeroes_what_it_takes_away() {
        let mut s = String::with_capacity(8);
        s.push_str("pw");
        edit(&mut s, '\u{8}');
        assert_eq!(s, "p");
        // The byte after the end, still in the buffer.
        assert_eq!(unsafe { *s.as_ptr().add(1) }, 0);
    }

    #[test]
    fn ctrl_a_selects_everything_and_the_next_key_replaces_it() {
        let mut f = Field::typed("chrome");
        f.type_char(CTRL_A);
        assert!(f.all_selected() && f.text == "chrome");
        f.type_char('x');
        assert!(!f.all_selected());
        assert_eq!(f.text, "x");
        f.type_char(CTRL_A);
        f.type_char('\u{8}');
        assert_eq!(f.text, "", "Backspace clears what is selected");
        // Nothing to select in an empty field.
        f.type_char(CTRL_A);
        assert!(!f.all_selected());
    }
}
