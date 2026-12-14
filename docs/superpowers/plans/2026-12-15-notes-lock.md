# Notes behind a password: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Notes tab asks for a password every time, keeps notes encrypted on disk, offers 8 one-time reset codes, and slows guessing with growing waits.

**Architecture:** A random data key encrypts the notes (AES-256-GCM). That key is stored wrapped once by a PBKDF2 key from the password and once per reset code. `notes/vault.rs` does the crypto and the file format, `notes/tries.rs` the waits, and `notes/panel.rs` gains lock screens. Key derivation runs on a `net::spawn` thread and answers with an `AppEvent`.

**Tech Stack:** Rust 2024, `windows` 0.101 BCrypt (`Win32_Security_Cryptography`, already enabled), serde_json, the existing `kept.rs`, `Field` and `Painter`.

**Spec:** `docs/superpowers/specs/2026-12-15-notes-lock-design.md`

## Global Constraints

- No new crates. Crypto only through BCrypt: `BCryptDeriveKeyPBKDF2` (SHA-256), AES in `BCRYPT_CHAIN_MODE_GCM`, `BCryptGenRandom`.
- Password: 600 000 iterations. Codes: 100 000. Salt 16 bytes, nonce 12, tag 16, key 32.
- 8 codes, 16 characters each from `ABCDEFGHJKMNPQRSTUVWXYZ23456789`, shown `XXXX-XXXX-XXXX-XXXX`; typed codes ignore case, spaces and dashes.
- 5 free wrong tries, then 30 s, doubling per wrong try, at most 1 hour. One counter for the password and the codes.
- The password, codes and keys never go to disk, logs (`log::debug`) or our clipboard history. Keys are zeroed on drop.
- Never block the UI thread: every derivation runs in `net::spawn`.
- Comments short, plain English, saying why. Test names are sentences. Keep each file's line endings (most `src` files: check with `file`).
- New user-facing text goes through `tr`/`trf` and `keys.txt` is rewritten with `NP_WRITE_KEYS=1 cargo test keys`. Add Turkish lines to `src/i18n/lang/tr.txt`.
- Cargo by hand on this PC: `RUSTUP_HOME=E:\Rust\rustup`, `CARGO_HOME=E:\Rust\cargo`, `TEMP`/`TMP` = `<repo>\.tmp`, `E:\Rust\cargo\bin` on `PATH`.
- Run `cargo test --quiet` and `cargo test --quiet --features store` before each commit that touches Rust.

## Review Focus

- A notes file of the old kind (a plain JSON list) must open into "set a new password", keep every note, and never be left beside the encrypted one. (Task 4 test `an_old_plain_file_is_locked_without_losing_notes`.)
- The clock moved backwards must not make a wait longer than 1 hour, and moved forwards ends it (accepted). (Task 2 test `a_clock_set_back_never_waits_more_than_an_hour`.)
- A damaged or half-written locked file must not be replaced by an empty one: `kept::load` would put it aside as `.bad` and return the default, which would look like "no password yet". (Task 4 test `a_damaged_locked_file_is_never_overwritten`.)
- Closing the tab while a derivation is running must not leave the notes open afterwards: an answer that arrives after `on_close` is dropped. (Task 4 test `an_answer_after_closing_is_ignored`.)
- A code typed with lowercase, spaces or no dashes still works; a code used once never works again, even after restart. (Task 1 tests.)

---

### Task 1: The vault (crypto and file format)

**Files:**
- Create: `src/notes/vault.rs`
- Modify: `src/notes/mod.rs` (add `pub mod vault;`, update the `//!` line: notes are kept encrypted)

**Interfaces:**
- Produces:
  - `pub struct Key` (32 bytes, private field, zeroed in `Drop`, no `Clone`, `Debug` prints nothing secret)
  - `#[derive(Clone, Copy)] pub struct Cost { pub password: u32, pub code: u32 }`, `pub const REAL: Cost = Cost { password: 600_000, code: 100_000 }`, and a `#[cfg(test)] pub const CHEAP: Cost` of `{ 1_000, 1_000 }`.
  - `#[derive(Serialize, Deserialize, Clone, Debug)] pub struct Locked { pub version: u32, pub cost_password: u32, pub cost_code: u32, password: Wrap, codes: Vec<Wrap>, notes: Sealed }` (bytes stored as lowercase hex strings; `Wrap { salt, key: Sealed }`, `Sealed { nonce, data }` where `data` is ciphertext followed by the tag).
  - `#[derive(Deserialize)] #[serde(untagged)] pub enum Stored { Locked(Locked), Plain(Vec<Note>) }`
  - `pub fn create(password: &str, notes: &[Note], cost: Cost) -> Option<(Locked, Key, Vec<String>)>` — the codes come back formatted with dashes.
  - `pub fn unlock(l: &Locked, password: &str) -> Option<(Key, Vec<Note>)>`
  - `pub fn unlock_with_code(l: &Locked, code: &str) -> Option<(Key, usize)>` — `usize` is the index of the code that matched.
  - `pub fn reset(l: &mut Locked, key: &Key, used: usize, new_password: &str) -> Option<()>` — rewraps under the new password and removes code `used`.
  - `pub fn set_password(l: &mut Locked, key: &Key, new_password: &str) -> Option<()>`
  - `pub fn new_codes(l: &mut Locked, key: &Key) -> Option<Vec<String>>` — replaces all.
  - `pub fn put_notes(l: &mut Locked, key: &Key, notes: &[Note]) -> Option<()>` — new nonce every time.
  - `pub fn codes_left(l: &Locked) -> usize`
  - `pub const CODES: usize = 8;`

- [ ] **Step 1: Write the failing tests** in `vault.rs`'s `mod tests`, all with `CHEAP`:

```rust
#[test]
fn the_right_password_opens_what_was_locked() {
    let notes = vec![note("Milk", 1), note("Call the bank", 2)];
    let (l, _, _) = create("hunter2!", &notes, CHEAP).unwrap();
    let (_, back) = unlock(&l, "hunter2!").unwrap();
    assert_eq!(back, notes);
}

#[test]
fn a_wrong_password_opens_nothing() {
    let (l, _, _) = create("hunter2!", &[note("x", 1)], CHEAP).unwrap();
    assert!(unlock(&l, "hunter2").is_none());
    assert!(unlock(&l, "").is_none());
}

#[test]
fn nothing_readable_is_in_the_file() {
    let (l, _, codes) = create("hunter2!", &[note("Secret plan", 1)], CHEAP).unwrap();
    let json = serde_json::to_string(&l).unwrap();
    assert!(!json.contains("Secret") && !json.contains("hunter2"));
    assert!(codes.iter().all(|c| !json.contains(&c.replace('-', ""))));
}

#[test]
fn eight_codes_look_right_and_differ() {
    let (_, _, codes) = create("pw", &[], CHEAP).unwrap();
    assert_eq!(codes.len(), CODES);
    let set: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(set.len(), CODES);
    for c in &codes {
        assert_eq!(c.len(), 19);
        assert!(c.split('-').all(|g| g.len() == 4 && g.chars().all(|ch| "ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(ch))));
    }
}

#[test]
fn a_code_however_typed_resets_and_keeps_the_notes() {
    let notes = vec![note("Keep me", 1)];
    let (mut l, _, codes) = create("old", &notes, CHEAP).unwrap();
    let typed = format!(" {} ", codes[3].to_lowercase().replace('-', " "));
    let (key, used) = unlock_with_code(&l, &typed).unwrap();
    reset(&mut l, &key, used, "new").unwrap();
    assert!(unlock(&l, "old").is_none());
    assert_eq!(unlock(&l, "new").unwrap().1, notes);
    assert_eq!(codes_left(&l), CODES - 1);
}

#[test]
fn a_used_code_never_works_again_even_after_reading_the_file_back() {
    let (mut l, _, codes) = create("old", &[], CHEAP).unwrap();
    let (key, used) = unlock_with_code(&l, &codes[0]).unwrap();
    reset(&mut l, &key, used, "new").unwrap();
    let again: Locked = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
    assert!(unlock_with_code(&again, &codes[0]).is_none());
    assert!(unlock_with_code(&again, &codes[1]).is_some());
}

#[test]
fn new_codes_replace_all_old_ones() {
    let (mut l, key, old) = create("pw", &[], CHEAP).unwrap();
    let new = new_codes(&mut l, &key).unwrap();
    assert!(unlock_with_code(&l, &old[0]).is_none());
    assert!(unlock_with_code(&l, &new[0]).is_some());
}

#[test]
fn changing_the_password_keeps_the_notes_and_the_codes() {
    let (mut l, key, codes) = create("a", &[note("n", 1)], CHEAP).unwrap();
    set_password(&mut l, &key, "b").unwrap();
    assert!(unlock(&l, "a").is_none());
    assert_eq!(unlock(&l, "b").unwrap().1.len(), 1);
    assert!(unlock_with_code(&l, &codes[0]).is_some());
}

#[test]
fn written_notes_read_back_and_each_write_looks_different() {
    let (mut l, key, _) = create("pw", &[], CHEAP).unwrap();
    put_notes(&mut l, &key, &[note("one", 1)]).unwrap();
    let first = serde_json::to_string(&l).unwrap();
    put_notes(&mut l, &key, &[note("one", 1)]).unwrap();
    assert_ne!(first, serde_json::to_string(&l).unwrap());
    assert_eq!(unlock(&l, "pw").unwrap().1, vec![note("one", 1)]);
}

#[test]
fn a_tampered_file_opens_nothing() {
    let (l, _, _) = create("pw", &[note("n", 1)], CHEAP).unwrap();
    let mut json: serde_json::Value = serde_json::to_value(&l).unwrap();
    let d = json["notes"]["data"].as_str().unwrap().to_string();
    let flipped = if d.starts_with('0') { format!("1{}", &d[1..]) } else { format!("0{}", &d[1..]) };
    json["notes"]["data"] = flipped.into();
    let bad: Locked = serde_json::from_value(json).unwrap();
    assert!(unlock(&bad, "pw").is_none());
}

#[test]
fn an_old_list_reads_as_plain_and_a_locked_file_as_locked() {
    assert!(matches!(serde_json::from_str::<Stored>(r#"[{"text":"a","at_ms":1}]"#).unwrap(), Stored::Plain(n) if n.len() == 1));
    let (l, _, _) = create("pw", &[], CHEAP).unwrap();
    assert!(matches!(serde_json::from_str::<Stored>(&serde_json::to_string(&l).unwrap()).unwrap(), Stored::Locked(_)));
}
```

(`note(text, at_ms)` is a local helper building a `Note`.)

- [ ] **Step 2: Run them and see them fail**

Run: `cargo test --quiet vault`
Expected: compile errors, `create`, `unlock`… not found.

- [ ] **Step 3: Implement `vault.rs`**

BCrypt calls follow `update/offer.rs`: use the pseudo-handles `BCRYPT_SHA256_ALG_HANDLE`-style where they exist (`BCRYPT_HMAC_SHA256_ALG_HANDLE` for PBKDF2, `BCRYPT_AES_GCM_ALG_HANDLE` for AES-GCM) so no provider has to be opened; `BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG)`. GCM through `BCryptGenerateSymmetricKey` + `BCryptEncrypt`/`BCryptDecrypt` with a `BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO` (version via `BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION`, nonce, tag); destroy the key handle every time. Code characters by rejection sampling from random bytes (`b < 31 * 8`, then `b % 31`) so each is equally likely. Derived keys from the password and codes are `Key` too, so they are zeroed. `version: 1`. The verified tag failing returns `None`, never panics. Hex encode/decode are two small private functions.

- [ ] **Step 4: Run the tests**

Run: `cargo test --quiet vault`
Expected: all pass, in well under a second.

- [ ] **Step 5: Add one ignored timing check**

`#[test] #[ignore = "measures the real cost"] fn the_real_cost_takes_a_noticeable_but_short_time()` — `create` with `REAL`, asserts it took between 50 ms and 5 s; prints the time. Run it once with `cargo test --quiet --release vault -- --ignored` and note the time in the commit message.

- [ ] **Step 6: Commit** — `feat: encrypt notes with a password and reset codes`

---

### Task 2: Waits after wrong tries

**Files:**
- Create: `src/notes/tries.rs`
- Modify: `src/notes/mod.rs` (`pub mod tries;`)

**Interfaces:**
- Produces:
  - `#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)] pub struct Tries { pub wrong: u32, pub until_ms: i64 }`
  - `pub const FREE: u32 = 5; pub const FIRST_WAIT_MS: i64 = 30_000; pub const LONGEST_WAIT_MS: i64 = 3_600_000;`
  - `impl Tries { pub fn left_ms(&self, now_ms: i64) -> i64; pub fn failed(&mut self, now_ms: i64); pub fn passed(&mut self) }`
  - `pub fn load(file: &Path) -> Tries` and `pub fn save(file: &Path, t: &Tries)` through `kept`.
  - File: `data\notes-tries.json`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn five_wrong_tries_cost_nothing_the_sixth_waits_half_a_minute() {
    let mut t = Tries::default();
    for _ in 0..4 { t.failed(0); assert_eq!(t.left_ms(0), 0); }
    t.failed(0);
    assert_eq!(t.left_ms(0), 30_000);
}

#[test]
fn each_further_wrong_try_doubles_the_wait_up_to_an_hour() {
    let mut t = Tries::default();
    let waits: Vec<i64> = (0..14).map(|_| { t.failed(0); t.left_ms(0) }).collect();
    assert_eq!(&waits[4..9], &[30_000, 60_000, 120_000, 240_000, 480_000]);
    assert_eq!(*waits.last().unwrap(), 3_600_000);
}

#[test]
fn the_wait_runs_out() {
    let mut t = Tries::default();
    (0..5).for_each(|_| t.failed(1_000));
    assert_eq!(t.left_ms(21_000), 10_000);
    assert_eq!(t.left_ms(31_000), 0);
}

#[test]
fn a_right_answer_clears_everything() {
    let mut t = Tries::default();
    (0..7).for_each(|_| t.failed(0));
    t.passed();
    assert_eq!(t, Tries::default());
}

#[test]
fn a_clock_set_back_never_waits_more_than_an_hour() {
    let mut t = Tries::default();
    (0..5).for_each(|_| t.failed(10_000_000));
    assert_eq!(t.left_ms(0), LONGEST_WAIT_MS);
}

#[test]
fn the_count_survives_a_restart() {
    let file = crate::kept::test_file("notes-tries");
    let mut t = Tries::default();
    (0..6).for_each(|_| t.failed(5));
    save(&file, &t);
    assert_eq!(load(&file), t);
    std::fs::remove_file(&file).unwrap();
}
```

- [ ] **Step 2: Run and see them fail** — `cargo test --quiet tries`; expected: not found.

- [ ] **Step 3: Implement** — `failed` adds one to `wrong` and, from the fifth on, sets `until_ms = now + min(FIRST_WAIT_MS << (wrong - FREE), LONGEST_WAIT_MS)` (shift guarded against overflow); `left_ms` is `(until_ms - now).clamp(0, LONGEST_WAIT_MS)`.

- [ ] **Step 4: Run the tests** — `cargo test --quiet tries`; all pass.

- [ ] **Step 5: Commit** — `feat: wait longer after each wrong notes password`

---

### Task 3: Masked field and a private copy

**Files:**
- Modify: `src/ui/field.rs`
- Modify: `src/clipboard/watch.rs`

**Interfaces:**
- Produces:
  - `Field { pub masked: bool, .. }` — while set, `draw` shows one `•` per character, and Ctrl+A selection stays possible but nothing copies out (Field has no copy today; keep it so).
  - `impl Field { pub fn clear(&mut self) }` — overwrites the `String`'s bytes with zeros, then empties it (used after a secret is taken).
  - `MAX_TEXT` stays 64; that is the longest password.
  - `pub fn write_private_text(hwnd: HWND, text: &str) -> Result<()>` in `clipboard/watch.rs`: puts `CF_UNICODETEXT` plus the `ExcludeClipboardContentFromMonitorProcessing` format (and `CanIncludeInClipboardHistory` = 0) so our own history and Windows' skip it.

- [ ] **Step 1: Write the failing tests**

```rust
// field.rs
#[test]
fn a_masked_field_shows_dots_not_letters() {
    assert_eq!(shown("abc", true), "•••");
    assert_eq!(shown("abc", false), "abc");
}

#[test]
fn clearing_leaves_nothing() {
    let mut f = Field::default();
    "secret".chars().for_each(|c| f.type_char(c));
    f.clear();
    assert!(f.text.is_empty());
}

// watch.rs
#[test]
fn a_private_copy_is_skipped_by_our_history() {
    assert_eq!(capture_decision(false, &PRIVATE_FORMATS.map(String::from), Some(0), false), None);
}
```

(`shown(text, masked) -> Cow<str>` is a new private function `draw` uses. Check that the last test reflects what `capture_decision` does today with those formats; if it already passes, it pins the behaviour `write_private_text` relies on.)

- [ ] **Step 2: Run and see the field tests fail** — `cargo test --quiet field`.

- [ ] **Step 3: Implement** `masked`, `shown`, `clear` and `write_private_text` (reuse `set` and `RegisterClipboardFormatW` as the file already does).

- [ ] **Step 4: Run** — `cargo test --quiet field watch`; all pass.

- [ ] **Step 5: Commit** — `feat: masked text fields and private copies`

---

### Task 4: Lock screens in the Notes tab

**Files:**
- Modify: `src/notes/panel.rs`
- Modify: `src/events.rs` (one variant)
- Modify: `src/notes/mod.rs` (`//!` comment)

**Interfaces:**
- Consumes: everything from Tasks 1–3.
- Produces:
  - `AppEvent::Notes(Box<crate::notes::panel::Answer>)`
  - `pub enum Answer { Created { locked: Locked, key: Key, codes: Vec<String>, notes: Vec<Note>, ticket: u64 }, Opened { key: Key, notes: Vec<Note>, ticket: u64 }, Reset { locked: Locked, key: Key, notes: Vec<Note>, ticket: u64 }, Changed { locked: Locked, codes: Option<Vec<String>>, ticket: u64 }, Wrong { ticket: u64 } }` — `Debug` by hand, printing only the variant.
  - `enum Screen { New, Codes(Vec<String>), Locked, Reset, Change, Open, Working }`
  - `NoteAction` gains `Submit, Forgot, Back, CopyCodes, CodesKept, ChangePassword, NewCodes, WipeAll`.

**How the panel changes** (the parts a test can't settle):

- `NotesPanel` keeps `locked: Option<Locked>`, `key: Option<Key>`, `tries: Tries`, `screen`, a `ticket: u64` raised on every `on_close` and every request, and `Field`s `pw`, `pw2`, `code` (all `masked` except `code`).
- `on_open`: read `data\notes.json` with `kept::read` + `serde_json::from_slice::<Stored>` — **not** `kept::load`, which would set a damaged file aside and hand back an empty list. Missing file or `Plain` → `Screen::New` (holding the plain notes in memory to encrypt). `Locked` → `Screen::Locked`. Unreadable → a `Screen::Locked` with an error line "The notes file can't be read." and nothing written.
- Submitting: check `tries.left_ms(now)` first; while waiting, show "Try again in {}" and do nothing. Otherwise take the secret out of the field (`clear` it), set `Screen::Working`, and run the vault call in `net::spawn` with a clone of `ctx.tx`, answering `AppEvent::Notes`. `Wrong` → `tries.failed`, save tries, back to the screen it came from with "Wrong password." / "That code doesn't work."; anything right → `tries.passed`.
- An `Answer` whose `ticket` is not the current one is dropped (the tab was closed meanwhile).
- `on_close`: as today, save first (through `put_notes` + `kept::write`), then drop `key` and the notes from memory, clear every field, `screen = Locked`, `ticket += 1`.
- Saving writes `serde_json::to_vec(&locked)` through `kept::write`, so the Store's DPAPI seal stays on top.
- `Screen::Codes` shows the 8 codes in two columns, "Copy" (`write_private_text`) and "I've kept them"; the codes are dropped from memory after that.
- "Forgot password?" on the lock screen → `Screen::Reset` with code, new password, repeat. When `codes_left` is 0, a line says so, and "Delete all notes and start again" (asks twice like `delete`, `clear_confirmed`) removes the file and goes to `Screen::New`.
- In `Screen::Open` the foot gets a small key glyph opening `Screen::Change`: current password, then "Change password" (new + repeat) or "New reset codes" → `Screen::Codes`.
- Two new passwords that differ: "The passwords don't match." without any thread. An empty password is refused: "Choose a password."
- `holds_open` also while any field has the keyboard. `on_char`/`on_key` route to the active field; Enter is `Submit`, Esc leaves the field.
- The `Drop` impl saves only when unlocked.

- [ ] **Step 1: Write the failing tests** (in `panel.rs`'s `mod tests`; they run the vault synchronously through a test-only `fn answer_now(&mut self)` that does what the thread would, with `CHEAP`)

```rust
#[test]
fn the_first_opening_asks_for_a_new_password() { /* no file → screen New */ }

#[test]
fn an_old_plain_file_is_locked_without_losing_notes() {
    // write [{"text":"Milk","at_ms":1}] plainly, open, set "pw" twice, answer_now,
    // close; the file no longer contains "Milk"; open again → Locked; "pw" → titles == ["Milk"]
}

#[test]
fn closing_locks_and_forgets_the_notes() {
    // unlocked panel, on_close → screen Locked, key None, notes empty
}

#[test]
fn a_wrong_password_counts_and_the_sixth_try_waits() {
    // five wrong answers → no wait; sixth submit within the wait does not spawn and shows a wait
}

#[test]
fn a_damaged_locked_file_is_never_overwritten() {
    // write "{\"version\":1, garbage" ; open → error line; close; bytes on disk unchanged, no .bad file
}

#[test]
fn an_answer_after_closing_is_ignored() {
    // submit, on_close, then deliver Answer::Opened with the old ticket → still Locked
}

#[test]
fn different_new_passwords_are_refused_at_once() {
    // pw "a", pw2 "b", Submit → still New, message set, nothing written
}
```

Fill each body following its comment; assertions are the ones written there.

- [ ] **Step 2: Run and see them fail** — `cargo test --quiet notes`.

- [ ] **Step 3: Implement** the panel changes above and the `AppEvent::Notes` variant.

- [ ] **Step 4: Run** — `cargo test --quiet notes`; all pass, the three older notes tests too (adapt their `panel()` helper to create an unlocked panel with `CHEAP`).

- [ ] **Step 5: Pictures** — extend `picture_notes` and add `picture_notes_locked` and `picture_notes_codes` (codes made up, e.g. `ABCD-EFGH-JKMN-PQRS`). Draw at the usual width and `NP_WIDTH=520`; look at them (`NP_SHOTS`) for clipping, long Turkish words too (`general.language` or the test language hook in `i18n`).

- [ ] **Step 6: Commit** — `feat: ask for a password in the Notes tab`

---

### Task 5: Words, docs and the full check

**Files:**
- Modify: `src/i18n/lang/keys.txt` (regenerated), `src/i18n/lang/tr.txt`
- Modify: `README.md` (Notes row: "kept encrypted behind your password, with reset codes"), `PRIVACY.md` (notes row: encrypted with your password), `CLAUDE.md` (notes line in the folder table if needed, and a pitfall: notes are read with `kept::read`, not `kept::load`)

- [ ] **Step 1:** `NP_WRITE_KEYS=1 cargo test keys`, then add a Turkish line for every new key in `tr.txt`.
- [ ] **Step 2:** `cargo test --quiet` and `cargo test --quiet --features store` — both green.
- [ ] **Step 3:** `cargo build --release` — succeeds; note the exe size against the last release (about 2 MB).
- [ ] **Step 4: Commit** — `docs: notes behind a password`
