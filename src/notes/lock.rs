//! The Notes tab's doors: a new password and its reset codes, the lock, a
//! reset with a code, and changing either while open. Deriving a key is slow,
//! so every try runs on a thread as a `Job` and comes back as an `Answer`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS;

use super::Note;
use super::panel::NoteAction;
use super::tries::Tries;
use super::vault::{self, Cost, Key, Locked};
use crate::clipboard::panel::{clear_confirmed, tick_ms};
use crate::config::Rgba;
use crate::i18n::{tr, trf};
use crate::layout::RectF;
use crate::ui::field::{Field, wipe};
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};

const LEFT_W: f32 = 158.0;
const GAP: f32 = 10.0;
const RADIUS: f32 = 14.0;
const PAD: f32 = 12.0;
const FIELD_H: f32 = 30.0;
const FIELD_GAP: f32 = 8.0;
const BUTTON_H: f32 = 30.0;
const LINK_H: f32 = 22.0;
const DANGER: Rgba = Rgba(0xFF, 0x6B, 0x62, 0xFF);
const GLYPH_LOCK: char = '\u{E72E}';

/// Said when the file is there but can't be understood or opened.
pub const UNREADABLE: &str = k!("The notes file can't be read.");
/// Said while sealed notes wait to be written: they are tried again.
pub const UNKEPT: &str = k!("Not saved yet. Trying again.");

/// What the tab shows.
#[derive(PartialEq)]
pub enum Screen {
    /// Not read since the tab was last closed (or made): nothing is shown
    /// and nothing can be done until it is.
    Unread,
    /// No password yet: one is chosen.
    New,
    /// The reset codes, once, right after they were made.
    Codes(Vec<String>),
    Locked,
    /// The password is forgotten: a code and a new one.
    Reset,
    /// Open, changing the password or the codes.
    Change,
    Open,
    /// A thread is deriving a key.
    Working,
}

impl Drop for Screen {
    fn drop(&mut self) {
        if let Screen::Codes(codes) = self {
            codes.iter_mut().for_each(wipe);
        }
    }
}

/// One of the fields of the lock screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    /// The current password, to change it.
    Old,
    Code,
    Pw,
    /// The new password again.
    Pw2,
}

/// The fields `screen` asks to fill, in order. Notes that don't open ask
/// for nothing: no password or code can help them.
fn slots(screen: &Screen, locked: Option<&Locked>, unreadable: bool) -> &'static [Slot] {
    let codes_left = locked.map_or(0, vault::codes_left);
    match screen {
        Screen::New => &[Slot::Pw, Slot::Pw2],
        Screen::Locked if locked.is_some() && !unreadable => &[Slot::Pw],
        Screen::Reset if codes_left > 0 && !unreadable => &[Slot::Code, Slot::Pw, Slot::Pw2],
        Screen::Change => &[Slot::Old, Slot::Pw, Slot::Pw2],
        _ => &[],
    }
}

/// Typed text taken out of a field, zeroed when dropped.
pub struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

enum Request {
    Create { password: Secret, notes: Vec<Note>, cost: Cost },
    Open { locked: Locked, password: Secret },
    Reset { locked: Locked, code: Secret, password: Secret },
    /// With no new password: new codes.
    Change { locked: Locked, old: Secret, new: Option<Secret> },
}

/// A try, to run on a thread.
pub struct Job {
    ticket: u64,
    request: Request,
}

/// What a `Job` found. `ticket` names the try; one the tab no longer waits
/// for is dropped, and its key wiped with it.
pub enum Answer {
    Created { locked: Locked, key: Key, codes: Vec<String>, notes: Vec<Note>, ticket: u64 },
    Opened { key: Key, notes: Vec<Note>, ticket: u64 },
    /// A code set a new password; that code is gone from `locked`.
    Reset { locked: Locked, key: Key, notes: Vec<Note>, ticket: u64 },
    Changed { locked: Locked, codes: Option<Vec<String>>, ticket: u64 },
    Wrong { ticket: u64 },
    /// The password or code was right, but the notes don't open.
    Unreadable { ticket: u64 },
    /// Windows' cryptography failed.
    Failed { ticket: u64 },
}

impl Answer {
    pub fn ticket(&self) -> u64 {
        match self {
            Answer::Created { ticket, .. }
            | Answer::Opened { ticket, .. }
            | Answer::Reset { ticket, .. }
            | Answer::Changed { ticket, .. }
            | Answer::Wrong { ticket }
            | Answer::Unreadable { ticket }
            | Answer::Failed { ticket } => *ticket,
        }
    }
}

/// Only which answer it is: the rest is secret.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Answer::Created { .. } => "Created",
            Answer::Opened { .. } => "Opened",
            Answer::Reset { .. } => "Reset",
            Answer::Changed { .. } => "Changed",
            Answer::Wrong { .. } => "Wrong",
            Answer::Unreadable { .. } => "Unreadable",
            Answer::Failed { .. } => "Failed",
        })
    }
}

impl Job {
    /// The slow part. Never on the UI thread.
    pub fn run(self) -> Answer {
        let ticket = self.ticket;
        match self.request {
            Request::Create { password, notes, cost } => match vault::create(&password.0, &notes, cost) {
                Some((locked, key, codes)) => Answer::Created { locked, key, codes, notes, ticket },
                None => Answer::Failed { ticket },
            },
            Request::Open { locked, password } => {
                let Some(key) = vault::unwrap_password(&locked, &password.0) else { return Answer::Wrong { ticket } };
                match vault::open_notes(&locked, &key) {
                    Some(notes) => Answer::Opened { key, notes, ticket },
                    None => Answer::Unreadable { ticket },
                }
            }
            Request::Reset { mut locked, code, password } => {
                let Some((key, used)) = vault::unlock_with_code(&locked, &code.0) else { return Answer::Wrong { ticket } };
                // The code is spent only once it has really opened the notes.
                let Some(notes) = vault::open_notes(&locked, &key) else { return Answer::Unreadable { ticket } };
                match vault::reset(&mut locked, &key, used, &password.0) {
                    Some(()) => Answer::Reset { locked, key, notes, ticket },
                    None => Answer::Failed { ticket },
                }
            }
            Request::Change { mut locked, old, new } => {
                let Some(key) = vault::unwrap_password(&locked, &old.0) else { return Answer::Wrong { ticket } };
                let codes = match new {
                    Some(new) => vault::set_password(&mut locked, &key, &new.0).map(|()| None),
                    None => vault::new_codes(&mut locked, &key).map(Some),
                };
                match codes {
                    Some(codes) => Answer::Changed { locked, codes, ticket },
                    None => Answer::Failed { ticket },
                }
            }
        }
    }
}

/// Tickets are never given twice in a run, so a tab made anew can't take
/// the answer to an older one's try.
static TICKETS: AtomicU64 = AtomicU64::new(0);

fn next_ticket() -> u64 {
    TICKETS.fetch_add(1, Ordering::Relaxed) + 1
}

/// Where wrong tries are counted, next to the notes.
pub fn tries_file(notes: &Path) -> PathBuf {
    let stem = notes.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    notes.with_file_name(format!("{stem}-tries.json"))
}

/// "30s", "2m": what is left of a wait, rounded up.
pub fn wait_text(ms: i64) -> String {
    let s = (ms + 999) / 1000;
    if s < 60 { trf("{}s", &[&s]) } else { trf("{}m", &[&((s + 59) / 60)]) }
}

/// The lock of the Notes tab and what it holds while open.
pub struct Lock {
    pub screen: Screen,
    /// Where a wrong answer goes back to.
    from: Screen,
    pub locked: Option<Locked>,
    /// The file is there but can't be read or understood. It is never
    /// written; starting again only sets it aside.
    pub unreadable: bool,
    pub key: Option<Key>,
    pub tries: Tries,
    /// Raised by every try and every closing: older answers are dropped.
    pub ticket: u64,
    /// By `Slot`.
    fields: [Field; 4],
    /// A short line to show (a key for `tr`).
    pub said: Option<&'static str>,
    /// Sealed notes wait to be written; set by the panel.
    pub unkept: bool,
    copied: bool,
    wipe_armed: Option<u64>,
    pub cost: Cost,
}

impl Lock {
    pub fn new() -> Self {
        let mut fields: [Field; 4] = Default::default();
        for s in [Slot::Old, Slot::Pw, Slot::Pw2] {
            fields[s as usize].masked = true;
        }
        Lock {
            screen: Screen::Unread,
            from: Screen::Locked,
            locked: None,
            unreadable: false,
            key: None,
            tries: Tries::default(),
            ticket: next_ticket(),
            fields,
            said: None,
            unkept: false,
            copied: false,
            wipe_armed: None,
            cost: vault::REAL,
        }
    }

    pub fn field_mut(&mut self, s: Slot) -> &mut Field {
        &mut self.fields[s as usize]
    }

    fn empty(&self, s: Slot) -> bool {
        self.fields[s as usize].text.is_empty()
    }

    pub fn codes_left(&self) -> usize {
        self.locked.as_ref().map_or(0, vault::codes_left)
    }

    fn slots(&self) -> &'static [Slot] {
        slots(&self.screen, self.locked.as_ref(), self.unreadable)
    }

    /// Where typing starts on this screen.
    pub fn first_slot(&self) -> Option<Slot> {
        self.slots().first().copied()
    }

    pub fn active_slot(&self) -> Option<Slot> {
        [Slot::Old, Slot::Code, Slot::Pw, Slot::Pw2].into_iter().find(|s| self.fields[*s as usize].active())
    }

    pub fn has_keyboard(&self) -> bool {
        self.fields.iter().any(Field::has_keyboard)
    }

    /// Typing goes to `to`; from another field, the keyboard just moves over.
    pub fn focus(&mut self, to: Slot, hwnd: HWND) {
        match self.active_slot() {
            Some(from) if from != to => {
                if let Ok([a, b]) = self.fields.get_disjoint_mut([to as usize, from as usize]) {
                    a.take_keys_from(b);
                }
            }
            Some(_) => {}
            None => self.fields[to as usize].focus(hwnd),
        }
    }

    /// Tab: the next field of the screen.
    pub fn next_field(&mut self, from: Slot, hwnd: HWND) {
        let slots = self.slots();
        if let Some(i) = slots.iter().position(|s| *s == from) {
            self.focus(slots[(i + 1) % slots.len()], hwnd);
        }
    }

    /// A typed character for the field `s`. While a try runs it goes
    /// nowhere: no field is shown, and nothing should wait in one unseen.
    pub fn type_char(&mut self, s: Slot, c: char) {
        if self.screen == Screen::Working {
            return;
        }
        self.fields[s as usize].type_char(c);
        self.said = None;
    }

    pub fn release_fields(&mut self) {
        self.fields.iter_mut().for_each(Field::release);
    }

    pub fn clear_fields(&mut self) {
        self.fields.iter_mut().for_each(Field::clear);
    }

    /// Shows `s` with empty fields; typing goes on in its first one.
    pub fn show(&mut self, s: Screen) {
        let first = slots(&s, self.locked.as_ref(), self.unreadable).first().copied();
        match (self.active_slot(), first) {
            (Some(_), Some(f)) => self.focus(f, HWND::default()),
            _ => self.release_fields(),
        }
        self.clear_fields();
        self.said = None;
        self.copied = false;
        self.wipe_armed = None;
        self.screen = s;
    }

    /// After an answer: back where the try was made.
    pub fn back(&mut self) {
        self.screen = std::mem::replace(&mut self.from, Screen::Locked);
    }

    /// Everything secret out of memory; locked again.
    pub fn forget(&mut self) {
        self.release_fields();
        self.clear_fields();
        self.key = None;
        self.locked = None;
        self.unreadable = false;
        self.screen = Screen::Unread;
        self.from = Screen::Locked;
        self.said = None;
        self.copied = false;
        self.wipe_armed = None;
        self.ticket = next_ticket();
    }

    pub fn copied(&mut self) {
        self.copied = true;
    }

    /// The second click within a short while; the first one only asks.
    pub fn wipe_confirmed(&mut self) -> bool {
        if clear_confirmed(self.wipe_armed, tick_ms()) {
            self.wipe_armed = None;
            return true;
        }
        self.wipe_armed = Some(tick_ms());
        false
    }

    /// Starting again is always offered on the reset screen, asked twice: the
    /// password and the codes may both be lost. A file that can't be read is
    /// only set aside.
    pub fn can_wipe(&self) -> bool {
        self.screen == Screen::Reset && (self.unreadable || self.locked.is_some())
    }

    pub fn wipe_armed(&self) -> bool {
        self.wipe_armed.is_some()
    }

    /// While a wait after wrong tries runs: how long is left.
    pub fn wait_line(&self, now: i64) -> Option<String> {
        let left = self.tries.left_ms(now);
        (left > 0 && self.guessing()).then(|| trf("Try again in {}", &[&wait_text(left)]))
    }

    /// Screens where a password or code is tried.
    fn guessing(&self) -> bool {
        matches!(self.screen, Screen::Locked | Screen::Reset | Screen::Change)
    }

    /// The two new passwords are the same and not empty; otherwise says why.
    fn new_ok(&mut self) -> bool {
        let said = if self.empty(Slot::Pw) {
            Some(k!("Choose a password."))
        } else if self.fields[Slot::Pw as usize].text != self.fields[Slot::Pw2 as usize].text {
            self.fields[Slot::Pw2 as usize].clear();
            Some(k!("The passwords don't match."))
        } else {
            None
        };
        self.said = said;
        said.is_none()
    }

    fn take(&mut self, s: Slot) -> Secret {
        let f = &mut self.fields[s as usize];
        let t = Secret(std::mem::take(&mut f.text));
        f.clear();
        t
    }

    /// A try with what was typed, or `None` when there is nothing to try,
    /// it can't be right, or a wait runs. `notes` are the plain ones a new
    /// password locks. `codes_only`: new codes instead of a new password.
    pub fn request(&mut self, now: i64, notes: &[Note], codes_only: bool) -> Option<Job> {
        if self.guessing() && self.tries.left_ms(now) > 0 {
            return None;
        }
        let request = if matches!(self.screen, Screen::New) {
            if !self.new_ok() {
                return None;
            }
            Request::Create { password: self.take(Slot::Pw), notes: notes.to_vec(), cost: self.cost }
        } else if matches!(self.screen, Screen::Locked) && !self.empty(Slot::Pw) {
            Request::Open { locked: self.locked.clone()?, password: self.take(Slot::Pw) }
        } else if matches!(self.screen, Screen::Reset) && !self.unreadable && self.codes_left() > 0 && !self.empty(Slot::Code) {
            if !self.new_ok() {
                return None;
            }
            Request::Reset { locked: self.locked.clone()?, code: self.take(Slot::Code), password: self.take(Slot::Pw) }
        } else if matches!(self.screen, Screen::Change) && !self.empty(Slot::Old) {
            if !codes_only && !self.new_ok() {
                return None;
            }
            let new = (!codes_only).then(|| self.take(Slot::Pw));
            Request::Change { locked: self.locked.clone()?, old: self.take(Slot::Old), new }
        } else {
            return None;
        };
        self.clear_fields();
        self.said = None;
        self.ticket = next_ticket();
        self.from = std::mem::replace(&mut self.screen, Screen::Working);
        Some(Job { ticket: self.ticket, request })
    }

    /// Title and the words under it.
    fn words(&self) -> (&'static str, String) {
        let screen = if self.screen == Screen::Working { &self.from } else { &self.screen };
        match screen {
            Screen::New => (tr("Lock your notes"), tr("Choose a password. Notes asks for it every time it opens.").into()),
            Screen::Codes(_) => (tr("Keep these reset codes"), tr("Each one opens your notes once if you forget the password. They are shown only now.").into()),
            Screen::Reset if self.unreadable => (tr("Start again"), tr("The notes file can't be read. It is set aside, and you start again with a new password.").into()),
            Screen::Reset if self.codes_left() > 0 => {
                (tr("Reset the password"), trf("Type a reset code and a new password. {} codes are left after this.", &[&(self.codes_left() - 1)]))
            }
            Screen::Reset => (tr("No reset codes left"), tr("Without the password, the notes can't be opened again.").into()),
            Screen::Change => (tr("Password and codes"), tr("Type your password to change it, or to make new reset codes in place of the old ones.").into()),
            Screen::Locked | Screen::Open | Screen::Working | Screen::Unread => (tr("Notes are locked"), tr("Type your password to open them.").into()),
        }
    }

    /// The lock screen in `area`.
    pub fn draw(&mut self, p: &mut Painter, area: RectF, now: i64, hits: &mut Vec<HitRegion>) {
        if self.screen == Screen::Unread {
            return;
        }
        let theme = p.theme.clone();
        self.wipe_armed = self.wipe_armed.filter(|t| clear_confirmed(Some(*t), tick_ms()));
        let left = RectF { w: LEFT_W, ..area };
        let right = RectF { x: area.x + LEFT_W + GAP, w: area.w - LEFT_W - GAP, ..area };

        // At the left: what this is, and what went wrong.
        p.push_clip(left);
        let (title, about) = self.words();
        p.icon(GLYPH_LOCK, RectF { x: left.x, y: left.y + 2.0, w: 20.0, h: 22.0 }, 15.0, theme.accent);
        let mut y = left.y + 32.0;
        y += paragraph(p, title, left.x, y, left.w, &TextStyle { size: 14.0, weight: 600, color: theme.text, ..TextStyle::default() }) + 4.0;
        y += paragraph(p, &about, left.x, y, left.w, &TextStyle { size: 11.5, color: theme.subtext, ..TextStyle::default() }) + 8.0;
        let broken = (self.screen == Screen::Locked && self.unreadable).then_some(UNREADABLE);
        let unkept = self.unkept.then_some(UNKEPT);
        if let Some(line) = self.wait_line(now).or_else(|| self.said.or(broken).or(unkept).map(|s| tr(s).to_string())) {
            paragraph(p, &line, left.x, y, left.w, &TextStyle { size: 11.5, weight: 600, color: DANGER, ..TextStyle::default() });
        }
        let link = match self.screen {
            Screen::Locked if self.locked.is_some() || self.unreadable => Some((tr("Forgot password?"), NoteAction::Forgot)),
            Screen::Reset | Screen::Change => Some((tr("Back"), NoteAction::Back)),
            _ => None,
        };
        if let Some((label, action)) = link {
            let st = TextStyle { size: 12.0, weight: 600, color: theme.accent, ..TextStyle::default() };
            let r = RectF { x: left.x, y: left.y + left.h - LINK_H, w: (p.text_width(label, &st).ceil() + 4.0).min(left.w), h: LINK_H };
            p.text(label, r, &st);
            hits.push(HitRegion { rect: r, action: Action::Note(action), drag: false });
        }
        p.pop_clip();

        // At the right: what is typed, and the buttons.
        p.round_rect(right, RADIUS, faint(theme.text, 0x12));
        let inner = right.inset(PAD);
        let row = RectF { y: inner.y + inner.h - BUTTON_H, h: BUTTON_H, ..inner };
        let st = TextStyle { size: 12.5, color: theme.subtext, align: Align::Center, ..TextStyle::default() };
        match &self.screen {
            Screen::Working => p.text(tr("Just a moment…"), RectF { y: inner.y + inner.h / 2.0 - 10.0, h: 20.0, ..inner }, &st),
            Screen::Codes(codes) => {
                let grid = RectF { h: row.y - inner.y - FIELD_GAP, ..inner };
                let (col_w, row_h) = (grid.w / 2.0, (grid.h / 4.0).min(26.0));
                let top = grid.y + (grid.h - 4.0 * row_h) / 2.0;
                let mono = TextStyle { size: 12.0, color: theme.text, align: Align::Center, mono: true, ..TextStyle::default() };
                for (i, c) in codes.iter().enumerate() {
                    let r = RectF { x: grid.x + (i / 4) as f32 * col_w, y: top + (i % 4) as f32 * row_h, w: col_w, h: row_h };
                    p.text(c, r, &mono);
                }
                let copy = if self.copied { tr("Copied") } else { tr("Copy") };
                buttons(p, row, &[(copy, NoteAction::CopyCodes, Look::Plain), (tr("I've kept them"), NoteAction::CodesKept, Look::Main)], hits);
            }
            _ => {
                for (i, s) in self.slots().iter().enumerate() {
                    let f = &self.fields[*s as usize];
                    let r = RectF { y: inner.y + i as f32 * (FIELD_H + FIELD_GAP), h: FIELD_H, ..inner };
                    p.round_rect(r, r.h / 2.0, faint(theme.text, if f.active() { 0x2A } else { 0x17 }));
                    f.draw(p, RectF { x: r.x + 12.0, w: r.w - 24.0, ..r }, tr(hint(*s, &self.screen)), 12.5);
                    hits.push(HitRegion { rect: r, action: Action::Note(NoteAction::Focus(*s)), drag: false });
                }
                let wipe = match (self.unreadable, self.wipe_armed.is_some()) {
                    (true, false) => tr("Set the file aside and start again"),
                    (true, true) => tr("Really start again?"),
                    (false, false) => tr("Delete all notes and start again"),
                    (false, true) => tr("Really delete all notes?"),
                };
                let asks = !self.slots().is_empty();
                let those: &[(&str, NoteAction, Look)] = match self.screen {
                    Screen::New => &[(tr("Lock notes"), NoteAction::Submit, Look::Main)],
                    Screen::Locked if asks => &[(tr("Open"), NoteAction::Submit, Look::Main)],
                    Screen::Reset if asks => &[(tr("Set new password"), NoteAction::Submit, Look::Main)],
                    Screen::Reset if self.can_wipe() => &[(wipe, NoteAction::WipeAll, Look::Danger)],
                    Screen::Change => &[(tr("New reset codes"), NoteAction::NewCodes, Look::Plain), (tr("Change password"), NoteAction::Submit, Look::Main)],
                    _ => &[],
                };
                buttons(p, row, those, hits);
                if self.screen == Screen::Reset && asks && self.can_wipe() {
                    // The way out when the codes are lost too: small, under the fields.
                    let st = TextStyle { size: 11.5, weight: 600, color: DANGER, ..TextStyle::default() };
                    let y = inner.y + self.slots().len() as f32 * (FIELD_H + FIELD_GAP);
                    let r = RectF { x: inner.x + 12.0, y, w: (p.text_width(wipe, &st).ceil() + 4.0).min(inner.w - 12.0), h: LINK_H };
                    if r.y + r.h <= row.y {
                        p.text(wipe, r, &st);
                        hits.push(HitRegion { rect: r, action: Action::Note(NoteAction::WipeAll), drag: false });
                    }
                }
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.clear_fields();
    }
}

fn hint(s: Slot, screen: &Screen) -> &'static str {
    match s {
        Slot::Old => k!("Current password"),
        Slot::Code => k!("Reset code"),
        Slot::Pw if *screen == Screen::Locked => k!("Password"),
        Slot::Pw => k!("New password"),
        Slot::Pw2 => k!("New password again"),
    }
}

fn faint(c: Rgba, a: u8) -> Rgba {
    Rgba(c.0, c.1, c.2, a)
}

#[derive(Clone, Copy)]
enum Look {
    Main,
    Plain,
    Danger,
}

/// Buttons at the right end of `row`, the last one rightmost; narrower
/// when they don't fit.
fn buttons(p: &mut Painter, row: RectF, those: &[(&str, NoteAction, Look)], hits: &mut Vec<HitRegion>) {
    let theme = p.theme.clone();
    let st = TextStyle { size: 12.0, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() };
    let widths: Vec<f32> = those.iter().map(|(label, ..)| p.text_width(label, &st).ceil() + 28.0).collect();
    let gaps = FIELD_GAP * those.len().saturating_sub(1) as f32;
    let fit = ((row.w - gaps) / widths.iter().sum::<f32>()).min(1.0);
    let mut x = row.x + row.w;
    for ((label, action, look), w) in those.iter().zip(widths).rev() {
        let w = (w * fit).floor();
        x -= w;
        let r = RectF { x, w, ..row };
        let (back, color) = match look {
            Look::Main => (faint(theme.accent, 0x55), theme.text),
            Look::Plain => (faint(theme.text, 0x1C), theme.text),
            Look::Danger => (faint(DANGER, 0x33), DANGER),
        };
        p.round_rect(r, r.h / 2.0, back);
        p.text(label, RectF { x: r.x + 8.0, w: r.w - 16.0, ..r }, &TextStyle { color, ..st });
        hits.push(HitRegion { rect: r, action: Action::Note(action.clone()), drag: false });
        x -= FIELD_GAP;
    }
}

/// Wrapped text from `y` down; how tall it was.
fn paragraph(p: &mut Painter, s: &str, x: f32, y: f32, w: f32, st: &TextStyle) -> f32 {
    let Some(lines) = p.lines(s, w, st) else { return 0.0 };
    let mut m = DWRITE_TEXT_METRICS::default();
    let h = unsafe { lines.GetMetrics(&mut m) }.map_or(0.0, |()| m.height);
    p.draw_lines(&lines, x, y.round(), st.color);
    h.ceil()
}
