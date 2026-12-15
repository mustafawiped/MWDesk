//! The notes at the left, the open one at the right, ready to write in;
//! behind a password (`lock`), asked for at every opening.

use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

use super::lock::{Job, Lock, Screen, Slot, UNKEPT, UNREADABLE, tries_file};
use super::vault::{self, Stored};
use super::{MOST, Note, tidied, tries};
use crate::clipboard::panel::{clear_confirmed, now_unix_ms, relative_time, tick_ms};
use crate::config::{Rgba, data_dir};
use crate::events::{AppEvent, EventSender};
use crate::i18n::{tr, trf};
use crate::kept;
use crate::layout::RectF;
use crate::log;
use crate::panels::{Ctx, Panel, PanelId};
use crate::ui::field::wipe;
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};
use crate::ui::textbox::TextBox;

pub use super::lock::Answer;

const LIST_W: f32 = 158.0;
const GAP: f32 = 10.0;
const ROW_H: f32 = 30.0;
const ROW_GAP: f32 = 3.0;
const RADIUS: f32 = 14.0;
const PAD: f32 = 12.0;
const FOOT_H: f32 = 22.0;
const TEXT: f32 = 13.5;
const WHEEL_STEP: f32 = 33.0;
/// What was written is kept this long after at the latest.
const SAVE_MS: u64 = 1000;

/// How soon a save happens, and whether it waits for the disk.
#[derive(Clone, Copy, PartialEq)]
enum Save {
    /// While drawing, at most once per `SAVE_MS`: on the UI thread while
    /// typing, so it never waits for the disk.
    Timed,
    /// At once, as when a note is deleted.
    Now,
    /// At once and on the disk: closing, a new password or new codes.
    ForGood,
}
const DANGER: Rgba = Rgba(0xFF, 0x6B, 0x62, 0xFF);

const GLYPH_NEW: char = '\u{E710}';
const GLYPH_DELETE: char = '\u{E74D}';
const GLYPH_KEY: char = '\u{E8D7}';

#[derive(Clone, Debug, PartialEq)]
pub enum NoteAction {
    New,
    Open(usize),
    /// The open one; only the second click does it.
    Delete,
    /// Try what was typed on a lock screen.
    Submit,
    Forgot,
    Back,
    CopyCodes,
    CodesKept,
    /// The key in the open tab: to change the password or the codes.
    ChangePassword,
    NewCodes,
    /// Starting again when the password and the codes are lost, or the file
    /// can't be read; only the second click does it.
    WipeAll,
    /// Type in this field.
    Focus(Slot),
}

pub struct NotesPanel {
    pub(super) notes: Vec<Note>,
    open: usize,
    pub(super) text: TextBox,
    /// Where they are kept, once read.
    file: Option<PathBuf>,
    /// Written in since it was saved.
    pub(super) dirty: bool,
    /// Sealed but not yet written, and where to: only ciphertext, so it
    /// may outlive the key and is tried again until it is kept.
    pending: Option<(PathBuf, Vec<u8>)>,
    saved_at: u64,
    delete_armed: Option<u64>,
    scroll: f32,
    /// The list as drawn last, to know what the wheel is over.
    list: RectF,
    over_list: bool,
    pub(super) lock: Lock,
}

fn faint(c: Rgba, a: u8) -> Rgba {
    Rgba(c.0, c.1, c.2, a)
}

/// A free name beside `file` for setting it aside: "notes.bad", then
/// "notes-1.bad" and so on, so an older one is never written over.
fn set_aside(file: &std::path::Path) -> PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (0..)
        .map(|i| file.with_file_name(if i == 0 { format!("{stem}.bad") } else { format!("{stem}-{i}.bad") }))
        .find(|p| !p.exists())
        .unwrap_or_else(|| file.with_extension("bad"))
}

/// Runs the slow part of a try on its own thread.
fn spawn(job: Job, tx: &EventSender) {
    let tx = tx.clone();
    crate::net::spawn("notes", move || tx.send(AppEvent::Notes(Box::new(job.run()))));
}

impl NotesPanel {
    pub fn new() -> Self {
        NotesPanel {
            notes: Vec::new(),
            open: 0,
            text: TextBox::default(),
            file: None,
            dirty: false,
            pending: None,
            saved_at: 0,
            delete_armed: None,
            scroll: 0.0,
            list: RectF::default(),
            over_list: false,
            lock: Lock::new(),
        }
    }

    /// Reads `file` as it is now: locked, plain (no password yet), missing,
    /// or damaged. A damaged one is left exactly as it is. What still waits
    /// to be written is newer than the file, so it is read instead.
    pub(super) fn open_file(&mut self, file: PathBuf) {
        self.flush(false);
        self.lock.tries = tries::load(&tries_file(&file));
        self.lock.locked = None;
        self.lock.unreadable = false;
        self.lock.said = None;
        self.notes.clear();
        let stored = match &self.pending {
            Some((to, bytes)) if *to == file => Ok(bytes.clone()),
            _ => kept::read(&file),
        };
        self.lock.screen = match stored {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Screen::New,
            Ok(bytes) => match serde_json::from_slice::<Stored>(&bytes) {
                Ok(Stored::Plain(notes)) => {
                    self.notes = tidied(&notes);
                    Screen::New
                }
                Ok(Stored::Locked(l)) => {
                    self.lock.locked = Some(l);
                    Screen::Locked
                }
                Err(e) => {
                    log::debug(&format!("the notes can't be understood: {e}"));
                    self.lock.unreadable = true;
                    self.lock.said = Some(UNREADABLE);
                    Screen::Locked
                }
            },
            Err(e) => {
                log::debug(&format!("reading the notes failed: {e}"));
                self.lock.unreadable = true;
                self.lock.said = Some(UNREADABLE);
                Screen::Locked
            }
        };
        self.file = Some(file);
    }

    /// Saved, then everything of them out of memory: locked again. A write
    /// that failed stays sealed in `pending`.
    pub(super) fn close(&mut self) {
        self.text.keys.release();
        if self.lock.key.is_some() {
            self.written();
            self.save(Save::ForGood);
        }
        self.lock.forget();
        self.notes.iter_mut().for_each(|n| wipe(&mut n.text));
        self.notes.clear();
        self.text.set("");
        self.open = 0;
        self.scroll = 0.0;
        self.dirty = false;
        self.delete_armed = None;
    }

    /// What a try found; false when nobody waits for it any more.
    pub(super) fn answered(&mut self, a: Answer, now: i64) -> bool {
        if a.ticket() != self.lock.ticket {
            return false;
        }
        match a {
            Answer::Created { locked, key, codes, notes, .. } => {
                self.unlocked(locked, key, notes);
                // The plain file is replaced at once.
                self.keep_now();
                self.lock.screen = Screen::Codes(codes);
            }
            Answer::Opened { key, notes, .. } => match self.lock.locked.take() {
                Some(l) => {
                    self.unlocked(l, key, notes);
                    self.lock.screen = Screen::Open;
                }
                None => self.lock.back(),
            },
            Answer::Reset { locked, key, notes, .. } => {
                self.unlocked(locked, key, notes);
                // The code is spent for good.
                self.keep_now();
                self.lock.screen = Screen::Open;
            }
            Answer::Changed { locked, codes, .. } => {
                self.passed();
                self.lock.release_fields();
                self.lock.clear_fields();
                self.lock.locked = Some(locked);
                self.keep_now();
                self.lock.screen = codes.map_or(Screen::Open, Screen::Codes);
            }
            Answer::Wrong { .. } => {
                self.lock.tries.failed(now);
                self.save_tries();
                self.lock.back();
                self.lock.said = Some(if self.lock.screen == Screen::Reset { k!("That code doesn't work.") } else { k!("Wrong password.") });
            }
            Answer::Unreadable { .. } => {
                // No password or code opens them now: only setting the file
                // aside is left (on the reset screen).
                self.lock.unreadable = true;
                self.lock.release_fields();
                self.lock.back();
                self.lock.said = Some(UNREADABLE);
            }
            Answer::Failed { .. } => {
                self.lock.back();
                self.lock.said = Some(k!("That didn't work. Try again."));
            }
        }
        true
    }

    fn unlocked(&mut self, locked: vault::Locked, key: vault::Key, notes: Vec<Note>) {
        self.passed();
        // Nothing typed stays behind the open notes.
        self.lock.release_fields();
        self.lock.clear_fields();
        self.lock.locked = Some(locked);
        self.lock.key = Some(key);
        self.notes = tidied(&notes);
        self.scroll = 0.0;
        self.open_note(0);
    }

    /// A right password or code: the wrong ones before it are forgotten.
    fn passed(&mut self) {
        if self.lock.tries != tries::Tries::default() {
            self.lock.tries.passed();
            self.save_tries();
        }
    }

    fn save_tries(&self) {
        if let Some(f) = &self.file {
            tries::save(&tries_file(f), &self.lock.tries);
        }
    }

    /// What a click does on any of the screens; a try to run, if any.
    pub(super) fn act(&mut self, a: &NoteAction, hwnd: HWND, now: i64) -> Option<Job> {
        if self.lock.screen == Screen::Unread {
            return None;
        }
        let open = self.lock.screen == Screen::Open;
        if open {
            self.written();
        }
        match a {
            NoteAction::New if open => {
                self.new_note();
                self.text.keys.focus(hwnd);
            }
            NoteAction::Open(i) if open => self.open_note(*i),
            NoteAction::Delete if open => self.delete(),
            NoteAction::Submit => return self.lock.request(now, &self.notes, false),
            NoteAction::NewCodes if self.lock.screen == Screen::Change => return self.lock.request(now, &self.notes, true),
            NoteAction::Forgot if self.lock.screen == Screen::Locked && (self.lock.locked.is_some() || self.lock.unreadable) => self.show(Screen::Reset, hwnd),
            NoteAction::Back if self.lock.screen == Screen::Reset => self.show(Screen::Locked, hwnd),
            NoteAction::Back if self.lock.screen == Screen::Change => self.show(Screen::Open, hwnd),
            NoteAction::ChangePassword if open => {
                self.text.keys.release();
                self.show(Screen::Change, hwnd);
            }
            NoteAction::CopyCodes => {
                if let Screen::Codes(codes) = &self.lock.screen {
                    match crate::clipboard::watch::write_private_text(hwnd, &codes.join("\r\n")) {
                        Ok(()) => self.lock.copied(),
                        Err(e) => log::debug(&format!("copying the codes failed: {e}")),
                    }
                }
            }
            NoteAction::CodesKept if matches!(self.lock.screen, Screen::Codes(_)) => self.lock.show(Screen::Open),
            NoteAction::WipeAll if self.lock.can_wipe() => self.wipe_all(),
            NoteAction::Focus(s) => self.lock.focus(*s, hwnd),
            _ => {}
        }
        None
    }

    /// Another screen, typing in its first field.
    fn show(&mut self, s: Screen, hwnd: HWND) {
        self.lock.show(s);
        if let Some(f) = self.lock.first_slot() {
            self.lock.focus(f, hwnd);
        }
    }

    /// A new start. A file that opens is deleted: whoever asked twice has
    /// lost the password and the codes, so nothing can open it. One that
    /// can't be read may only be held by another program or account for now,
    /// so it is set aside like `kept` does.
    fn wipe_all(&mut self) {
        if !self.lock.wipe_confirmed() {
            return;
        }
        let Some(file) = self.file.clone() else { return };
        let gone = if self.lock.unreadable { std::fs::rename(&file, set_aside(&file)) } else { std::fs::remove_file(&file) };
        if let Err(e) = gone.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
            log::debug(&format!("starting the notes again failed: {e}"));
            self.lock.said = Some(if self.lock.unreadable { k!("The notes file couldn't be set aside.") } else { k!("The notes couldn't be deleted.") });
            return;
        }
        // Or an older write would bring them back.
        self.pending = None;
        self.lock.unkept = false;
        self.lock.tries.passed();
        self.save_tries();
        self.lock.unreadable = false;
        self.lock.locked = None;
        self.notes.clear();
        self.lock.show(Screen::New);
    }

    /// There always is an open one: a blank one when there are none.
    fn open_note(&mut self, i: usize) {
        if self.notes.is_empty() {
            self.notes.push(Note { text: String::new(), at_ms: now_unix_ms() });
        }
        self.open = i.min(self.notes.len() - 1);
        self.text.set(&self.notes[self.open].text);
        self.delete_armed = None;
    }

    /// Takes what is in the text box over into the open note.
    fn written(&mut self) {
        if self.lock.screen != Screen::Open {
            return;
        }
        let Some(n) = self.notes.get_mut(self.open) else { return };
        if n.text != self.text.text() {
            *n = Note { text: self.text.text().to_string(), at_ms: now_unix_ms() };
            self.dirty = true;
        }
    }

    fn keep_now(&mut self) {
        self.dirty = true;
        self.save(Save::ForGood);
    }

    /// Sealed with the key, then written; a write that failed is tried again
    /// with the next save.
    fn save(&mut self, how: Save) {
        if !(self.dirty || self.pending.is_some()) || (how == Save::Timed && tick_ms().saturating_sub(self.saved_at) < SAVE_MS) {
            return;
        }
        self.saved_at = tick_ms();
        if self.dirty
            && let Some(sealed) = self.sealed()
        {
            self.pending = Some(sealed);
            self.dirty = false;
        }
        self.flush(how == Save::ForGood);
    }

    /// The file as it is to be written, with the notes sealed anew.
    fn sealed(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        let (Some(file), Some(locked), Some(key)) = (&self.file, &mut self.lock.locked, &self.lock.key) else { return None };
        let bytes = vault::put_notes(locked, key, &tidied(&self.notes)).and_then(|()| serde_json::to_vec(locked).ok());
        if bytes.is_none() {
            log::debug("sealing the notes failed");
        }
        Some((file.clone(), bytes?))
    }

    /// Writes what waits, through `kept`, which writes the file whole or not at all. It
    /// stays for another try when that fails. `durable`: on the disk before
    /// it returns.
    fn flush(&mut self, durable: bool) {
        if let Some((file, bytes)) = &self.pending {
            let kept = if durable { kept::write_durable(file, bytes) } else { kept::write(file, bytes) };
            match kept {
                Ok(()) => self.pending = None,
                Err(e) => log::debug(&format!("keeping the notes failed: {e}")),
            }
        }
        self.lock.unkept = self.pending.is_some();
    }

    fn new_note(&mut self) {
        if self.notes.iter().filter(|n| !n.is_blank()).count() >= MOST {
            return;
        }
        self.notes.retain(|n| !n.is_blank());
        self.notes.insert(0, Note { text: String::new(), at_ms: now_unix_ms() });
        self.scroll = 0.0;
        self.open_note(0);
    }

    fn delete(&mut self) {
        if !clear_confirmed(self.delete_armed, tick_ms()) {
            self.delete_armed = Some(tick_ms());
            return;
        }
        self.notes.remove(self.open);
        self.dirty = true;
        self.open_note(self.open);
        self.save(Save::Now);
    }

    /// Does the slow part here and now, as the thread would.
    #[cfg(test)]
    pub(super) fn answer_now(&mut self) {
        let now = now_unix_ms();
        if let Some(job) = self.lock.request(now, &self.notes, false) {
            self.answered(job.run(), now);
        }
    }

    fn draw_list(&mut self, p: &mut Painter, r: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let new = RectF { h: ROW_H, ..r };
        p.round_rect(new, ROW_H / 2.0, faint(theme.text, 0x1C));
        p.icon(GLYPH_NEW, RectF { x: new.x + 10.0, w: 16.0, ..new }, 11.0, theme.accent);
        let full = self.notes.iter().filter(|n| !n.is_blank()).count() >= MOST;
        p.text(if full { tr("No more fit") } else { tr("New note") }, RectF { x: new.x + 34.0, w: new.w - 40.0, ..new }, &TextStyle { size: 12.5, weight: 600, color: theme.text, ..TextStyle::default() });
        hits.push(HitRegion { rect: new, action: Action::Note(NoteAction::New), drag: false });

        let list = RectF { y: r.y + ROW_H + 6.0, h: r.h - ROW_H - 6.0, ..r };
        self.list = list;
        let all = self.notes.len() as f32 * (ROW_H + ROW_GAP) - ROW_GAP;
        self.scroll = self.scroll.min(all - list.h).max(0.0);
        p.push_clip(list);
        for (i, n) in self.notes.iter().enumerate() {
            let row = RectF { y: list.y + i as f32 * (ROW_H + ROW_GAP) - self.scroll, h: ROW_H, ..list };
            if row.y + row.h <= list.y || row.y >= list.y + list.h {
                continue;
            }
            let on = i == self.open;
            if on {
                p.round_rect(row, 9.0, faint(theme.text, 0x1C));
            }
            let color = if on { theme.text } else { theme.subtext };
            p.text(n.title(), RectF { x: row.x + 12.0, w: row.w - 20.0, ..row }, &TextStyle { size: 12.5, weight: if on { 600 } else { 400 }, color, ..TextStyle::default() });
            let top = row.y.max(list.y);
            let seen = RectF { y: top, h: (row.y + row.h).min(list.y + list.h) - top, ..row };
            hits.push(HitRegion { rect: seen, action: Action::Note(NoteAction::Open(i)), drag: false });
        }
        p.pop_clip();
    }

    fn draw_note(&mut self, p: &mut Painter, r: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        p.round_rect(r, RADIUS, faint(theme.text, if self.text.keys.active() { 0x1C } else { 0x12 }));
        let foot = RectF { x: r.x + PAD, y: r.y + r.h - FOOT_H - 6.0, w: r.w - 2.0 * PAD, h: FOOT_H };
        let area = RectF { x: r.x + PAD, y: r.y + PAD - 2.0, w: r.w - 2.0 * PAD, h: foot.y - r.y - PAD - 2.0 };
        self.text.draw(p, area, tr("Write something down…"), TEXT);
        let asking = clear_confirmed(self.delete_armed, tick_ms());
        if !asking {
            let key = RectF { x: foot.x + foot.w - 48.0, w: 24.0, ..foot };
            p.icon(GLYPH_KEY, key, 12.0, theme.subtext);
            hits.push(HitRegion { rect: key, action: Action::Note(NoteAction::ChangePassword), drag: false });
        }
        let small = TextStyle { size: 11.0, color: theme.subtext, ..TextStyle::default() };
        let said = RectF { w: foot.w - 110.0, ..foot };
        if self.lock.unkept {
            // Up to the key, or to the bin's question while it is asked.
            let r = RectF { w: foot.w - if asking { 110.0 } else { 54.0 }, ..foot };
            p.text(tr(UNKEPT), r, &TextStyle { weight: 600, color: DANGER, ..small });
        }
        let Some(n) = self.notes.get(self.open).filter(|n| !n.is_blank()) else { return };
        let now = now_unix_ms();
        let words = if now - n.at_ms < 60_000 { tr("Saved just now").to_string() } else { trf("Saved {} ago", &[&relative_time(now, n.at_ms)]) };
        if !self.lock.unkept {
            p.text(if self.dirty { "…" } else { &words }, said, &small);
        }
        let bin = if asking {
            let b = RectF { x: foot.x + foot.w - 96.0, w: 100.0, ..foot };
            p.round_rect(b, b.h / 2.0, faint(DANGER, 0x33));
            p.text(tr("Delete it?"), b, &TextStyle { weight: 600, color: DANGER, align: Align::Center, ..small });
            b
        } else {
            let b = RectF { x: foot.x + foot.w - 20.0, w: 24.0, ..foot };
            p.icon(GLYPH_DELETE, b, 12.0, theme.subtext);
            b
        };
        hits.push(HitRegion { rect: bin, action: Action::Note(NoteAction::Delete), drag: false });
    }

    fn typing_here(&self) -> bool {
        self.lock.screen == Screen::Open && self.text.keys.active()
    }
}

impl Panel for NotesPanel {
    fn id(&self) -> PanelId {
        PanelId::Notes
    }

    /// Asks for the password again every time.
    fn on_open(&mut self, _ctx: &mut Ctx) {
        if self.lock.key.is_none() {
            self.open_file(data_dir().join("notes.json"));
        }
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {
        self.close();
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        // Shown without on_open (the tabs were arranged anew while open).
        if self.lock.screen == Screen::Unread {
            self.open_file(self.file.clone().unwrap_or_else(|| data_dir().join("notes.json")));
        }
        // On every screen: a write that failed may wait.
        self.save(Save::Timed);
        if self.lock.screen != Screen::Open {
            self.lock.draw(p, area, now_unix_ms(), hits);
            return;
        }
        self.delete_armed = self.delete_armed.filter(|t| clear_confirmed(Some(*t), tick_ms()));
        self.draw_list(p, RectF { w: LIST_W, ..area }, hits);
        self.draw_note(p, RectF { x: area.x + LIST_W + GAP, w: area.w - LIST_W - GAP, ..area }, hits);
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        let Action::Note(a) = a else { return false };
        if let Some(job) = self.act(a, ctx.hwnd, now_unix_ms()) {
            spawn(job, ctx.tx);
        }
        true
    }

    fn on_event(&mut self, _e: &AppEvent, _ctx: &mut Ctx) -> bool {
        false
    }

    fn on_own_event(&mut self, e: AppEvent, _ctx: &mut Ctx) -> bool {
        let AppEvent::Notes(a) = e else { return false };
        self.answered(*a, now_unix_ms())
    }

    /// Only until what was written is kept, a question is gone, or a wait
    /// has run out.
    fn tick_ms(&self) -> Option<u32> {
        match self.lock.screen {
            Screen::Open => (self.dirty || self.pending.is_some() || self.delete_armed.is_some()).then_some(500),
            _ if self.lock.wipe_armed() => Some(500),
            _ if self.pending.is_some() => Some(1000),
            _ => self.lock.wait_line(now_unix_ms()).map(|_| 1000),
        }
    }

    fn on_char(&mut self, c: char, ctx: &mut Ctx) -> bool {
        if self.lock.screen == Screen::Open {
            if !self.text.keys.active() {
                return false;
            }
            if c == '\u{1b}' {
                self.text.keys.release();
                return true;
            }
            self.text.on_char(c, ctx.hwnd);
            self.written();
            return true;
        }
        let Some(s) = self.lock.active_slot() else { return false };
        match c {
            '\r' => {
                if let Some(job) = self.lock.request(now_unix_ms(), &self.notes, false) {
                    spawn(job, ctx.tx);
                }
            }
            '\u{1b}' => self.lock.field_mut(s).release(),
            '\t' => self.lock.next_field(s, ctx.hwnd),
            c => self.lock.type_char(s, c),
        }
        true
    }

    fn on_key(&mut self, key: VIRTUAL_KEY, _ctx: &mut Ctx) -> bool {
        let meant = self.typing_here() && self.text.on_key(key);
        self.written();
        meant
    }

    fn on_press(&mut self, x: f32, y: f32, ctx: &mut Ctx) -> bool {
        if self.lock.screen != Screen::Open || !self.text.press(x, y) {
            return false;
        }
        self.text.keys.focus(ctx.hwnd);
        true
    }

    fn on_press_move(&mut self, x: f32, y: f32) {
        if self.lock.screen == Screen::Open {
            self.text.drag(x, y);
        }
    }

    fn on_hover(&mut self, x: f32, y: f32) {
        self.over_list = self.list.contains(x, y);
    }

    /// While typing, while a try runs, and while the codes are shown.
    fn holds_open(&self) -> bool {
        match self.lock.screen {
            Screen::Open => self.text.keys.has_keyboard(),
            Screen::Codes(_) | Screen::Working => true,
            _ => self.lock.has_keyboard(),
        }
    }

    fn on_wheel(&mut self, delta: i32) -> bool {
        if self.lock.screen != Screen::Open {
            return false;
        }
        if self.over_list {
            self.scroll -= delta as f32 / 120.0 * WHEEL_STEP;
        } else {
            self.text.on_wheel(delta);
        }
        true
    }
}

/// Saved once more, but only what was open or sealed before: a locked or
/// damaged file is never written.
impl Drop for NotesPanel {
    fn drop(&mut self) {
        self.written();
        self.save(Save::ForGood);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::lock::{Screen, Slot, tries_file};
    use crate::notes::tries::FREE;
    use crate::notes::vault::{self, CHEAP};
    use crate::ui::field::Field;

    fn type_in(n: &mut NotesPanel, s: Slot, text: &str) {
        text.chars().for_each(|c| n.lock.field_mut(s).type_char(c));
    }

    fn fresh(name: &str) -> NotesPanel {
        let mut n = NotesPanel::new();
        n.lock.cost = CHEAP;
        n.open_file(kept::test_file(name));
        n
    }

    /// Opened with "pw", made first when there is no file.
    fn panel(name: &str) -> NotesPanel {
        let mut n = fresh(name);
        type_in(&mut n, Slot::Pw, "pw");
        if n.lock.screen == Screen::New {
            type_in(&mut n, Slot::Pw2, "pw");
        }
        n.answer_now();
        if matches!(n.lock.screen, Screen::Codes(_)) {
            n.lock.screen = Screen::Open;
        }
        assert!(n.lock.screen == Screen::Open);
        n
    }

    /// A file locked with "pw", holding `notes`.
    fn locked_file(name: &str, notes: &[Note]) -> PathBuf {
        let file = kept::test_file(name);
        let (l, _, _) = vault::create("pw", notes, CHEAP).unwrap();
        kept::write(&file, serde_json::to_vec(&l).unwrap()).unwrap();
        file
    }

    fn tidy(file: &std::path::Path) {
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_file(tries_file(file));
    }

    #[test]
    fn the_first_opening_asks_for_a_new_password() {
        let n = fresh("notes-first");
        assert!(n.lock.screen == Screen::New);
    }

    #[test]
    fn an_old_plain_file_is_locked_without_losing_notes() {
        let file = kept::test_file("notes-plain");
        std::fs::write(&file, r#"[{"text":"Milk","at_ms":1}]"#).unwrap();
        let mut n = fresh("notes-plain");
        assert!(n.lock.screen == Screen::New);
        type_in(&mut n, Slot::Pw, "pw");
        type_in(&mut n, Slot::Pw2, "pw");
        n.answer_now();
        assert!(matches!(&n.lock.screen, Screen::Codes(c) if c.len() == vault::CODES));
        n.close();
        assert!(!String::from_utf8_lossy(&kept::read(&file).unwrap()).contains("Milk"));
        n.open_file(file.clone());
        assert!(n.lock.screen == Screen::Locked);
        type_in(&mut n, Slot::Pw, "pw");
        n.answer_now();
        assert_eq!(titles(&n), ["Milk"]);
        tidy(&file);
    }

    #[test]
    fn closing_locks_and_forgets_the_notes() {
        let mut n = panel("notes-close");
        write(&mut n, "Milk");
        n.close();
        // Locked, and read again (as locked) at the next opening.
        assert!(n.lock.screen == Screen::Unread);
        assert!(n.lock.key.is_none() && n.notes.is_empty() && n.text.text().is_empty());
        tidy(&kept::test_file("notes-close"));
    }

    #[test]
    fn a_wrong_password_counts_and_the_sixth_try_waits() {
        let file = locked_file("notes-wrong", &[]);
        let mut n = fresh("notes-wrong");
        let now = now_unix_ms();
        for _ in 0..FREE {
            type_in(&mut n, Slot::Pw, "nope");
            let job = n.lock.request(now, &n.notes, false).expect("no wait before this one");
            n.answered(job.run(), now);
            assert_eq!(n.lock.said, Some("Wrong password."));
        }
        type_in(&mut n, Slot::Pw, "pw");
        assert!(n.lock.request(now, &n.notes, false).is_none());
        assert!(n.lock.wait_line(now).is_some() && n.lock.screen == Screen::Locked);
        // Restarting doesn't help.
        assert!(fresh("notes-wrong").lock.wait_line(now).is_some());
        tidy(&file);
    }

    #[test]
    fn a_damaged_locked_file_is_never_overwritten() {
        let file = kept::test_file("notes-damaged");
        std::fs::write(&file, "{\"version\":1, garbage").unwrap();
        let mut n = fresh("notes-damaged");
        assert!(n.lock.screen == Screen::Locked);
        assert_eq!(n.lock.said, Some("The notes file can't be read."));
        n.close();
        drop(n);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"version\":1, garbage");
        assert!(!file.with_extension("bad").exists());
        tidy(&file);
    }

    #[test]
    fn damaged_notes_behind_the_right_password_are_not_a_wrong_try() {
        let file = kept::test_file("notes-broken");
        let (l, _, codes) = vault::create("pw", &[Note { text: "n".into(), at_ms: 1 }], CHEAP).unwrap();
        let mut json = serde_json::to_value(&l).unwrap();
        let d = json["notes"]["data"].as_str().unwrap().to_string();
        json["notes"]["data"] = format!("{}{}", if d.starts_with('0') { '1' } else { '0' }, &d[1..]).into();
        std::fs::write(&file, json.to_string()).unwrap();
        let mut n = fresh("notes-broken");
        type_in(&mut n, Slot::Pw, "pw");
        n.answer_now();
        assert_eq!((n.lock.said, n.lock.tries.wrong), (Some("The notes file can't be read."), 0));
        assert!(n.lock.screen == Screen::Locked && n.lock.key.is_none());
        // Nor is a code spent on them.
        n.lock.show(Screen::Reset);
        type_in(&mut n, Slot::Code, &codes[0]);
        type_in(&mut n, Slot::Pw, "new");
        type_in(&mut n, Slot::Pw2, "new");
        n.answer_now();
        assert!(n.lock.screen == Screen::Reset);
        let back: vault::Locked = serde_json::from_slice(&kept::read(&file).unwrap()).unwrap();
        assert_eq!(vault::codes_left(&back), vault::CODES);
        tidy(&file);
    }

    #[test]
    fn a_reset_code_sets_a_new_password_and_is_spent() {
        let file = kept::test_file("notes-reset");
        let (l, _, codes) = vault::create("pw", &[Note { text: "Keep".into(), at_ms: 1 }], CHEAP).unwrap();
        kept::write(&file, serde_json::to_vec(&l).unwrap()).unwrap();
        let mut n = fresh("notes-reset");
        n.lock.show(Screen::Reset);
        type_in(&mut n, Slot::Code, &codes[2]);
        type_in(&mut n, Slot::Pw, "new");
        type_in(&mut n, Slot::Pw2, "new");
        n.answer_now();
        assert!(n.lock.screen == Screen::Open);
        assert_eq!(titles(&n), ["Keep"]);
        let back: vault::Locked = serde_json::from_slice(&kept::read(&file).unwrap()).unwrap();
        assert_eq!(vault::codes_left(&back), vault::CODES - 1);
        assert!(vault::unlock(&back, "new").is_some());
        tidy(&file);
    }

    #[test]
    fn the_password_changes_while_open_and_new_codes_are_shown() {
        let mut n = panel("notes-change");
        n.lock.show(Screen::Change);
        type_in(&mut n, Slot::Old, "pw");
        type_in(&mut n, Slot::Pw, "other");
        type_in(&mut n, Slot::Pw2, "other");
        n.answer_now();
        assert!(n.lock.screen == Screen::Open);
        let file = kept::test_file("notes-change");
        let back: vault::Locked = serde_json::from_slice(&kept::read(&file).unwrap()).unwrap();
        assert!(vault::unlock(&back, "other").is_some() && vault::unlock(&back, "pw").is_none());
        n.lock.show(Screen::Change);
        type_in(&mut n, Slot::Old, "other");
        let job = n.lock.request(now_unix_ms(), &n.notes, true).unwrap();
        n.answered(job.run(), now_unix_ms());
        assert!(matches!(&n.lock.screen, Screen::Codes(c) if c.len() == vault::CODES));
        tidy(&file);
    }

    #[test]
    fn an_answer_after_closing_is_ignored() {
        let file = locked_file("notes-late", &[]);
        let mut n = fresh("notes-late");
        type_in(&mut n, Slot::Pw, "pw");
        let job = n.lock.request(now_unix_ms(), &n.notes, false).unwrap();
        n.close();
        assert!(!n.answered(job.run(), now_unix_ms()));
        assert!(n.lock.screen == Screen::Unread && n.lock.key.is_none());
        tidy(&file);
    }

    #[test]
    fn a_tab_made_anew_never_takes_an_older_tabs_answer() {
        let file = locked_file("notes-anew", &[]);
        let mut old = fresh("notes-anew");
        type_in(&mut old, Slot::Pw, "pw");
        let job = old.lock.request(now_unix_ms(), &old.notes, false).unwrap();
        // The new one waits for its own first try.
        let mut new = fresh("notes-anew");
        type_in(&mut new, Slot::Pw, "nope");
        let _mine = new.lock.request(now_unix_ms(), &new.notes, false).unwrap();
        assert!(!new.answered(job.run(), now_unix_ms()));
        assert!(new.lock.screen == Screen::Working && new.lock.key.is_none());
        tidy(&file);
    }

    #[test]
    fn nothing_typed_while_a_try_runs_is_kept() {
        let file = locked_file("notes-busy", &[]);
        let mut n = fresh("notes-busy");
        type_in(&mut n, Slot::Pw, "pw");
        let job = n.lock.request(now_unix_ms(), &n.notes, false).unwrap();
        n.lock.type_char(Slot::Pw, 'x');
        assert!(n.lock.field_mut(Slot::Pw).text.is_empty());
        // Whatever is in a field when the notes open is gone.
        n.lock.field_mut(Slot::Pw2).type_char('y');
        n.answered(job.run(), now_unix_ms());
        assert!(n.lock.screen == Screen::Open);
        assert!([Slot::Old, Slot::Code, Slot::Pw, Slot::Pw2].into_iter().all(|s| n.lock.field_mut(s).text.is_empty()));
        tidy(&file);
    }

    #[test]
    fn different_new_passwords_are_refused_at_once() {
        let mut n = fresh("notes-differ");
        type_in(&mut n, Slot::Pw, "a");
        type_in(&mut n, Slot::Pw2, "b");
        assert!(n.lock.request(now_unix_ms(), &n.notes, false).is_none());
        assert!(n.lock.screen == Screen::New);
        assert_eq!(n.lock.said, Some("The passwords don't match."));
        n.lock.field_mut(Slot::Pw).clear();
        assert!(n.lock.request(now_unix_ms(), &n.notes, false).is_none());
        assert_eq!(n.lock.said, Some("Choose a password."));
        assert!(!kept::test_file("notes-differ").exists());
    }

    /// Locked with "pw", every code used up.
    fn no_codes_left() -> vault::Locked {
        let (mut l, _, codes) = vault::create("pw", &[Note { text: "n".into(), at_ms: 1 }], CHEAP).unwrap();
        for c in &codes {
            let (key, used) = vault::unlock_with_code(&l, c).unwrap();
            vault::reset(&mut l, &key, used, "pw").unwrap();
        }
        assert_eq!(vault::codes_left(&l), 0);
        l
    }

    fn start_again(n: &mut NotesPanel) {
        let now = now_unix_ms();
        n.act(&NoteAction::Forgot, HWND::default(), now);
        assert!(n.lock.screen == Screen::Reset && n.lock.can_wipe());
        n.act(&NoteAction::WipeAll, HWND::default(), now);
        assert!(n.lock.screen == Screen::Reset, "the first click only asks");
        n.act(&NoteAction::WipeAll, HWND::default(), now);
        assert!(n.lock.screen == Screen::New);
    }

    #[test]
    fn a_wiped_unreadable_file_is_set_aside_not_deleted() {
        let file = kept::test_file("notes-aside");
        let older = file.with_extension("bad");
        let aside = file.with_file_name(format!("{}-1.bad", file.file_stem().unwrap().to_string_lossy()));
        std::fs::write(&older, "older").unwrap();
        std::fs::write(&file, "{\"version\":1, garbage").unwrap();
        let mut n = fresh("notes-aside");
        start_again(&mut n);
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(&older).unwrap(), "older", "an older one is kept");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{\"version\":1, garbage");
        for f in [&older, &aside] {
            std::fs::remove_file(f).unwrap();
        }
        tidy(&file);
    }

    #[test]
    fn a_file_that_cant_be_set_aside_says_so() {
        use std::os::windows::fs::OpenOptionsExt;
        let file = kept::test_file("notes-held");
        std::fs::write(&file, "garbage").unwrap();
        // Held by "another program" that shares it with nobody.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        let mut n = fresh("notes-held");
        let now = now_unix_ms();
        n.act(&NoteAction::Forgot, HWND::default(), now);
        n.act(&NoteAction::WipeAll, HWND::default(), now);
        n.act(&NoteAction::WipeAll, HWND::default(), now);
        assert_eq!(n.lock.said, Some("The notes file couldn't be set aside."));
        drop(held);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "garbage");
        tidy(&file);
    }

    #[test]
    fn with_no_code_left_starting_again_deletes_the_notes() {
        let file = kept::test_file("notes-none-left");
        kept::write(&file, serde_json::to_vec(&no_codes_left()).unwrap()).unwrap();
        let mut n = fresh("notes-none-left");
        start_again(&mut n);
        assert!(!file.exists() && !file.with_extension("bad").exists());
        tidy(&file);
    }

    #[test]
    fn with_codes_left_but_lost_starting_again_still_deletes_the_notes() {
        let file = locked_file("notes-lost", &[Note { text: "n".into(), at_ms: 1 }]);
        let mut n = fresh("notes-lost");
        assert_eq!(n.lock.codes_left(), vault::CODES);
        start_again(&mut n);
        assert!(!file.exists() && !file.with_extension("bad").exists());
        tidy(&file);
    }

    #[test]
    fn notes_that_dont_open_behind_a_right_password_can_be_set_aside() {
        let file = kept::test_file("notes-blob");
        let (l, _, _) = vault::create("pw", &[Note { text: "n".into(), at_ms: 1 }], CHEAP).unwrap();
        let mut json = serde_json::to_value(&l).unwrap();
        let d = json["notes"]["data"].as_str().unwrap().to_string();
        json["notes"]["data"] = format!("{}{}", if d.starts_with('0') { '1' } else { '0' }, &d[1..]).into();
        let damaged = json.to_string();
        std::fs::write(&file, &damaged).unwrap();
        let mut n = fresh("notes-blob");
        type_in(&mut n, Slot::Pw, "pw");
        n.answer_now();
        assert!(n.lock.unreadable && n.lock.codes_left() > 0);
        assert_eq!(n.lock.first_slot(), None, "a password or code can't help any more");
        start_again(&mut n);
        let aside = file.with_extension("bad");
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), damaged, "set aside, not deleted");
        std::fs::remove_file(&aside).unwrap();
        tidy(&file);
    }

    #[test]
    fn a_tab_never_read_offers_nothing() {
        let mut n = NotesPanel::new();
        assert!(n.lock.screen == Screen::Unread && !n.lock.can_wipe());
        assert!(n.act(&NoteAction::Forgot, HWND::default(), now_unix_ms()).is_none());
        assert!(n.lock.screen == Screen::Unread);
        assert_eq!(n.lock.said, None);
    }

    #[test]
    fn a_wait_is_said_in_seconds_then_minutes() {
        use crate::notes::lock::wait_text;
        assert_eq!(wait_text(30_000), "30s");
        assert_eq!(wait_text(1), "1s");
        assert_eq!(wait_text(61_000), "2m");
    }

    fn write(n: &mut NotesPanel, s: &str) {
        s.chars().for_each(|c| n.text.on_char(c, HWND::default()));
        n.written();
    }

    fn titles(n: &NotesPanel) -> Vec<&str> {
        n.notes.iter().map(Note::title).collect()
    }

    #[test]
    fn what_is_written_is_there_again_next_time() {
        let mut n = panel("notes-again");
        write(&mut n, "Milk");
        n.new_note();
        write(&mut n, "Call\nthe bank");
        drop(n);
        let n = panel("notes-again");
        assert_eq!(titles(&n).len(), 2);
        assert!(titles(&n).contains(&"Call") && titles(&n).contains(&"Milk"));
        std::fs::remove_file(kept::test_file("notes-again")).unwrap();
    }

    #[test]
    fn what_is_written_is_there_after_closing_and_opening_again() {
        let file = kept::test_file("notes-reopen");
        let mut n = panel("notes-reopen");
        write(&mut n, "Milk");
        n.new_note();
        write(&mut n, "Bread");
        n.close();
        n.open_file(file.clone());
        type_in(&mut n, Slot::Pw, "pw");
        n.answer_now();
        assert_eq!(titles(&n), ["Bread", "Milk"]);
        tidy(&file);
    }

    #[test]
    fn a_write_that_failed_is_tried_again_and_nothing_is_lost() {
        let file = kept::test_file("notes-retry");
        let mut n = panel("notes-retry");
        // Nothing can be written while a folder stands where the file goes.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        write(&mut n, "Milk");
        n.close();
        assert!(n.lock.unkept && n.lock.key.is_none(), "locked, with the sealed notes kept back");
        // Opening again reads what waits, not the folder.
        n.open_file(file.clone());
        assert!(n.lock.screen == Screen::Locked && !n.lock.unreadable && n.lock.unkept);
        type_in(&mut n, Slot::Pw, "pw");
        n.answer_now();
        assert_eq!(titles(&n), ["Milk"]);
        // Once it can be written, it is.
        std::fs::remove_dir(&file).unwrap();
        drop(n);
        assert_eq!(titles(&panel("notes-retry")), ["Milk"]);
        let mut tmp = file.as_os_str().to_owned();
        tmp.push(".tmp");
        let _ = std::fs::remove_file(tmp);
        tidy(&file);
    }

    #[test]
    fn new_ones_dont_pile_up_while_blank() {
        let mut n = panel("notes-blank");
        n.new_note();
        n.new_note();
        assert_eq!(n.notes.len(), 1);
        write(&mut n, "a");
        n.new_note();
        assert_eq!((n.notes.len(), n.open), (2, 0));
        n.dirty = false;
        tidy(&kept::test_file("notes-blank"));
    }

    #[test]
    fn deleting_asks_first_and_opens_the_next() {
        let mut n = panel("notes-delete");
        write(&mut n, "a");
        n.new_note();
        write(&mut n, "b");
        n.delete();
        assert_eq!(n.notes.len(), 2);
        n.delete();
        assert_eq!((titles(&n), n.text.text()), (vec!["a"], "a"));
        n.delete();
        n.delete();
        assert_eq!((n.notes.len(), n.text.text()), (1, ""));
        std::fs::remove_file(kept::test_file("notes-delete")).unwrap();
    }

    fn shot(name: &str, n: &mut NotesPanel) {
        crate::ui::painter::shot::tab_as(name, PanelId::Notes, |p, area, hits| n.draw(p, area, hits));
    }

    fn typed(slot: Slot, text: &str) -> Field {
        let mut f = Field::typed(text);
        f.masked = slot != Slot::Code;
        f
    }

    #[test]
    #[ignore = "a picture for the README"]
    fn picture_notes() {
        let ago = |text: &str, m: i64| Note { text: text.into(), at_ms: now_unix_ms() - m * 60_000 };
        let mut n = NotesPanel::new();
        n.lock.screen = Screen::Open;
        n.notes = vec![
            ago("Trip to the hills\n\nTickets: coach B, seats 14 and 15\nTake: torch, rain jacket, charger\n\nAsk Mira about the guest house", 2),
            ago("Shopping", 90),
            ago("Books to read", 60 * 26),
            ago("Wi-Fi at the café is slow before noon", 60 * 50),
        ];
        n.open_note(0);
        crate::ui::painter::shot::tab(PanelId::Notes, |p, area, hits| n.draw(p, area, hits));
        // A write that failed waits to be tried again.
        n.lock.unkept = true;
        shot("tab-notes-unkept", &mut n);
        n.lock.unkept = false;
        // Opening the door to the password and codes.
        n.lock.show(Screen::Change);
        *n.lock.field_mut(Slot::Old) = typed(Slot::Old, "my old one");
        n.lock.said = Some("Wrong password.");
        shot("tab-notes-change", &mut n);
    }

    #[test]
    #[ignore = "a picture of the lock screens"]
    fn picture_notes_locked() {
        let mut n = NotesPanel::new();
        n.lock.locked = Some(vault::create("pw", &[], CHEAP).unwrap().0);
        n.lock.screen = Screen::Locked;
        shot("tab-notes-locked", &mut n);
        *n.lock.field_mut(Slot::Pw) = typed(Slot::Pw, "hunter2");
        n.lock.said = Some("Wrong password.");
        n.lock.tries = crate::notes::tries::Tries { wrong: 6, until_ms: now_unix_ms() + 59_000 };
        shot("tab-notes-wait", &mut n);
        n.lock.tries = Default::default();
        n.lock.show(Screen::Reset);
        *n.lock.field_mut(Slot::Code) = typed(Slot::Code, "abcd efgh jkmn pqrs");
        n.lock.said = Some("That code doesn't work.");
        shot("tab-notes-reset", &mut n);
        // The codes are lost too: the way out, asked twice.
        n.lock.said = None;
        n.lock.wipe_confirmed();
        shot("tab-notes-reset-wipe", &mut n);
        n.lock.locked = Some(no_codes_left());
        n.lock.show(Screen::Reset);
        shot("tab-notes-none-left", &mut n);
        n.lock.locked = None;
        n.lock.unreadable = true;
        n.lock.show(Screen::Locked);
        shot("tab-notes-unreadable", &mut n);
        n.lock.show(Screen::Reset);
        shot("tab-notes-start-again", &mut n);
        n.lock.unreadable = false;
        n.lock.show(Screen::New);
        *n.lock.field_mut(Slot::Pw) = typed(Slot::Pw, "a long password of many words");
        n.lock.said = Some("The passwords don't match.");
        shot("tab-notes-new", &mut n);
        n.lock.said = None;
        n.lock.screen = Screen::Working;
        shot("tab-notes-working", &mut n);
    }

    #[test]
    #[ignore = "a picture of the reset codes, made up"]
    fn picture_notes_codes() {
        let mut n = NotesPanel::new();
        let codes = ["ABCD-EFGH-JKMN-PQRS", "TUVW-XYZ2-3456-789A", "WWWW-MMMM-WWWW-MMMM", "BCDE-FGHJ-KMNP-QRST", "UVWX-YZ23-4567-89AB", "CDEF-GHJK-MNPQ-RSTU", "VWXY-Z234-5678-9ABC", "DEFG-HJKM-NPQR-STUV"];
        n.lock.screen = Screen::Codes(codes.map(String::from).to_vec());
        shot("tab-notes-codes", &mut n);
    }
}
