//! Notes behind a password. One random key seals the notes; the password and
//! each reset code only seal that key (a "wrap"), so changing either never
//! touches the notes. Everything is AES-256-GCM and PBKDF2-HMAC-SHA256 from
//! Windows' own BCrypt, so a changed byte in the file opens nothing.

use super::Note;
use serde::{Deserialize, Serialize};
use windows::Win32::Security::Cryptography::{
    BCRYPT_AES_GCM_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_FLAGS, BCRYPT_HMAC_SHA256_ALG_HANDLE, BCRYPT_KEY_HANDLE,
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDecrypt, BCryptDeriveKeyPBKDF2, BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey,
};

/// How many reset codes are made.
pub const CODES: usize = 8;
/// No 0, 1, I, L or O: they are read wrongly from paper.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 16;
const NONCE: usize = 12;
const TAG: usize = 16;
const SALT: usize = 16;

/// How many rounds the slow step takes. A code is random, so it needs fewer
/// than a password somebody chose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    pub password: u32,
    pub code: u32,
}

pub const REAL: Cost = Cost { password: 600_000, code: 100_000 };

#[cfg(test)]
pub const CHEAP: Cost = Cost { password: 1_000, code: 1_000 };

/// The least anything is wrapped or tried with; tests go cheaper.
#[cfg(not(test))]
const FLOOR: Cost = REAL;
#[cfg(test)]
const FLOOR: Cost = CHEAP;

/// A cost as read from the file, kept between `floor` and ten times the
/// real one: a changed file can't get a new password wrapped cheaply, nor
/// make a try run for ever.
fn bounded(c: Cost, floor: Cost) -> Cost {
    Cost { password: c.password.clamp(floor.password, REAL.password * 10), code: c.code.clamp(floor.code, REAL.code * 10) }
}

/// 32 secret bytes, wiped when dropped.
pub struct Key([u8; 32]);

impl Drop for Key {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

/// Volatile, or the compiler may drop a write nobody reads again.
fn wipe(bytes: &mut [u8]) {
    for b in bytes {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}

fn random(buf: &mut [u8]) -> Option<()> {
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok().then_some(())
}

/// Lower-case hex, in one allocation: the notes are sealed about once a
/// second while typing, on the UI thread.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = vec![0u8; 2 * bytes.len()];
    for (pair, b) in s.chunks_exact_mut(2).zip(bytes) {
        pair[0] = DIGITS[(b >> 4) as usize];
        pair[1] = DIGITS[(b & 0xF) as usize];
    }
    // Only ASCII digits and letters were written.
    String::from_utf8(s).unwrap_or_default()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.as_bytes();
    (s.len() % 2 == 0).then_some(())?;
    s.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
}

/// Ciphertext followed by its tag, and the nonce it was made with.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Sealed {
    nonce: String,
    data: String,
}

/// A key sealed under something derived from a password or a code.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Wrap {
    salt: String,
    key: Sealed,
}

/// What is written to `notes.json` when the notes have a password.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Locked {
    pub version: u32,
    pub cost_password: u32,
    pub cost_code: u32,
    password: Wrap,
    codes: Vec<Wrap>,
    notes: Sealed,
}

impl Locked {
    /// What the file says, within bounds.
    fn cost(&self) -> Cost {
        bounded(Cost { password: self.cost_password, code: self.cost_code }, FLOOR)
    }
}

/// The file as it may be found: locked, or the old plain list.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum Stored {
    Locked(Locked),
    Plain(Vec<Note>),
}

/// Runs `f` with a GCM key made from `key`, and always destroys it again.
fn with_gcm<T>(key: &[u8], f: impl FnOnce(BCRYPT_KEY_HANDLE) -> Option<T>) -> Option<T> {
    unsafe {
        let mut h = BCRYPT_KEY_HANDLE::default();
        BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut h, None, key, 0).is_ok().then_some(())?;
        let out = f(h);
        let _ = BCryptDestroyKey(h);
        out
    }
}

fn seal(key: &Key, plain: &[u8]) -> Option<Sealed> {
    let mut nonce = [0u8; NONCE];
    random(&mut nonce)?;
    let mut tag = [0u8; TAG];
    let mut out = vec![0u8; plain.len()];
    let mut n = nonce;
    with_gcm(&key.0, |h| unsafe {
        let mut info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: n.as_mut_ptr(),
            cbNonce: NONCE as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: TAG as u32,
            ..Default::default()
        };
        let mut done = 0u32;
        BCryptEncrypt(h, Some(plain), Some(&mut info as *mut _ as *const _), None, Some(&mut out), &mut done, BCRYPT_FLAGS(0)).is_ok().then_some(())?;
        (done as usize == plain.len()).then_some(())
    })?;
    out.extend_from_slice(&tag);
    Some(Sealed { nonce: hex(&nonce), data: hex(&out) })
}

/// The plain bytes, or `None` when the key is wrong or anything was changed.
fn open(key: &Key, s: &Sealed) -> Option<Vec<u8>> {
    let mut nonce: [u8; NONCE] = unhex(&s.nonce)?.try_into().ok()?;
    let data = unhex(&s.data)?;
    let (cipher, tag) = data.split_at(data.len().checked_sub(TAG)?);
    let mut tag: [u8; TAG] = tag.try_into().ok()?;
    let mut out = vec![0u8; cipher.len()];
    let ok = with_gcm(&key.0, |h| unsafe {
        let mut info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: NONCE as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: TAG as u32,
            ..Default::default()
        };
        let mut done = 0u32;
        BCryptDecrypt(h, Some(cipher), Some(&mut info as *mut _ as *const _), None, Some(&mut out), &mut done, BCRYPT_FLAGS(0)).is_ok().then_some(())?;
        (done as usize == cipher.len()).then_some(())
    });
    if ok.is_none() {
        wipe(&mut out);
        return None;
    }
    Some(out)
}

/// A key from 32 bytes that are then wiped.
fn key_from(mut bytes: Vec<u8>) -> Option<Key> {
    let key = <[u8; 32]>::try_from(&bytes[..]).ok().map(Key);
    wipe(&mut bytes);
    key
}

fn derive(secret: &[u8], salt: &[u8], rounds: u32) -> Option<Key> {
    let mut k = [0u8; 32];
    let ok = unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(secret), Some(salt), rounds as u64, &mut k, 0) }.is_ok();
    let key = Key(k);
    wipe(&mut k);
    ok.then_some(key)
}

fn wrap(master: &Key, secret: &[u8], rounds: u32) -> Option<Wrap> {
    let mut salt = [0u8; SALT];
    random(&mut salt)?;
    let by = derive(secret, &salt, rounds)?;
    Some(Wrap { salt: hex(&salt), key: seal(&by, &master.0)? })
}

fn unwrap_key(w: &Wrap, secret: &[u8], rounds: u32) -> Option<Key> {
    let by = derive(secret, &unhex(&w.salt)?, rounds)?;
    key_from(open(&by, &w.key)?)
}

/// What a code is, however it was typed: upper case, letters and digits only.
fn plain_code(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    (code.len() == CODE_LEN && code.bytes().all(|b| LETTERS.contains(&b))).then_some(code)
}

/// Every letter equally likely: bytes that would favour the first few are skipped.
fn make_code() -> Option<String> {
    let limit = 256 / LETTERS.len() * LETTERS.len();
    let mut code = String::new();
    while code.len() < CODE_LEN {
        let mut buf = [0u8; 32];
        random(&mut buf)?;
        for b in buf.into_iter().filter(|b| (*b as usize) < limit).take(CODE_LEN - code.len()) {
            code.push(LETTERS[b as usize % LETTERS.len()] as char);
        }
    }
    Some(code)
}

/// "ABCD-EFGH-JKMN-PQRS"
fn dashed(code: &str) -> String {
    code.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect::<Vec<_>>().join("-")
}

/// Wraps for `CODES` new codes, and the codes to show once.
fn fresh_codes(master: &Key, rounds: u32) -> Option<(Vec<Wrap>, Vec<String>)> {
    let mut wraps = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    while wraps.len() < CODES {
        let code = make_code()?;
        let shown_code = dashed(&code);
        if shown.contains(&shown_code) {
            continue;
        }
        wraps.push(wrap(master, code.as_bytes(), rounds)?);
        shown.push(shown_code);
    }
    Some((wraps, shown))
}

fn notes_json(notes: &[Note]) -> Option<Vec<u8>> {
    serde_json::to_vec(notes).ok()
}

/// Locks `notes` behind `password`. Returns the file, the open key and the
/// codes, which are never kept anywhere readable.
pub fn create(password: &str, notes: &[Note], cost: Cost) -> Option<(Locked, Key, Vec<String>)> {
    if password.is_empty() {
        return None;
    }
    let cost = bounded(cost, FLOOR);
    let mut raw = [0u8; 32];
    random(&mut raw)?;
    let master = Key(raw);
    wipe(&mut raw);
    let (codes, shown) = fresh_codes(&master, cost.code)?;
    let locked = Locked {
        version: 1,
        cost_password: cost.password,
        cost_code: cost.code,
        password: wrap(&master, password.as_bytes(), cost.password)?,
        codes,
        notes: seal(&master, &notes_json(notes)?)?,
    };
    Some((locked, master, shown))
}

/// The notes, or `None` when they were changed or can't be understood: with
/// a key that opened, that means a damaged file, not a wrong password.
pub fn open_notes(l: &Locked, key: &Key) -> Option<Vec<Note>> {
    let mut plain = open(key, &l.notes)?;
    let notes = serde_json::from_slice(&plain).ok();
    wipe(&mut plain);
    notes
}

/// The key, when `password` is the right one; the notes aren't looked at.
pub fn unwrap_password(l: &Locked, password: &str) -> Option<Key> {
    if password.is_empty() {
        return None;
    }
    unwrap_key(&l.password, password.as_bytes(), l.cost().password)
}

pub fn unlock(l: &Locked, password: &str) -> Option<(Key, Vec<Note>)> {
    let key = unwrap_password(l, password)?;
    let notes = open_notes(l, &key)?;
    Some((key, notes))
}

/// The key, and which of the codes it was.
pub fn unlock_with_code(l: &Locked, code: &str) -> Option<(Key, usize)> {
    let code = plain_code(code)?;
    let rounds = l.cost().code;
    l.codes.iter().enumerate().find_map(|(i, w)| unwrap_key(w, code.as_bytes(), rounds).map(|k| (k, i)))
}

/// After a code: a new password, and that code is spent.
pub fn reset(l: &mut Locked, key: &Key, used: usize, new_password: &str) -> Option<()> {
    (used < l.codes.len()).then_some(())?;
    set_password(l, key, new_password)?;
    l.codes.remove(used);
    Some(())
}

pub fn set_password(l: &mut Locked, key: &Key, new_password: &str) -> Option<()> {
    if new_password.is_empty() {
        return None;
    }
    let rounds = l.cost().password;
    l.password = wrap(key, new_password.as_bytes(), rounds)?;
    l.cost_password = rounds;
    Some(())
}

/// Replaces all of them; the new ones are shown once.
pub fn new_codes(l: &mut Locked, key: &Key) -> Option<Vec<String>> {
    let rounds = l.cost().code;
    let (wraps, shown) = fresh_codes(key, rounds)?;
    l.codes = wraps;
    l.cost_code = rounds;
    Some(shown)
}

/// A new nonce every time: the same one twice would break GCM.
pub fn put_notes(l: &mut Locked, key: &Key, notes: &[Note]) -> Option<()> {
    l.notes = seal(key, &notes_json(notes)?)?;
    Some(())
}

pub fn codes_left(l: &Locked) -> usize {
    l.codes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(text: &str, at_ms: i64) -> Note {
        Note { text: text.into(), at_ms }
    }

    #[test]
    fn hex_reads_back_as_it_was_written() {
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(hex(&[0x00, 0x0f, 0xab, 0xff]), "000fabff");
        assert_eq!(unhex(&hex(&all)).unwrap(), all);
        assert_eq!(hex(&[]), "");
    }

    #[test]
    #[ignore = "measures the time"]
    fn hex_of_a_megabyte_is_quick() {
        let big = vec![0x5Au8; 1 << 20];
        let t = std::time::Instant::now();
        let s = hex(&big);
        println!("hex of 1 MB took {:?}", t.elapsed());
        assert_eq!(s.len(), 2 << 20);
    }

    #[test]
    fn costs_from_the_file_are_kept_within_bounds() {
        assert_eq!(bounded(Cost { password: 1, code: 0 }, REAL), REAL);
        assert_eq!(bounded(Cost { password: u32::MAX, code: u32::MAX }, REAL), Cost { password: 6_000_000, code: 1_000_000 });
        assert_eq!(bounded(REAL, REAL), REAL);
    }

    #[test]
    fn a_cheap_cost_in_the_file_is_never_used_to_wrap_again() {
        let (mut l, key, _) = create("pw", &[], CHEAP).unwrap();
        (l.cost_password, l.cost_code) = (1, 1);
        set_password(&mut l, &key, "new").unwrap();
        new_codes(&mut l, &key).unwrap();
        assert_eq!(Cost { password: l.cost_password, code: l.cost_code }, FLOOR);
        assert!(unlock(&l, "new").is_some());
    }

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

    /// `l` with one character of its sealed notes changed.
    fn damaged(l: &Locked) -> Locked {
        let mut json: serde_json::Value = serde_json::to_value(l).unwrap();
        let d = json["notes"]["data"].as_str().unwrap().to_string();
        let flipped = if d.starts_with('0') { format!("1{}", &d[1..]) } else { format!("0{}", &d[1..]) };
        json["notes"]["data"] = flipped.into();
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_tampered_file_opens_nothing() {
        let (l, _, _) = create("pw", &[note("n", 1)], CHEAP).unwrap();
        assert!(unlock(&damaged(&l), "pw").is_none());
    }

    #[test]
    fn damaged_notes_still_tell_a_right_password_from_a_wrong_one() {
        let (l, _, codes) = create("pw", &[note("n", 1)], CHEAP).unwrap();
        let bad = damaged(&l);
        let key = unwrap_password(&bad, "pw").unwrap();
        assert!(open_notes(&bad, &key).is_none());
        assert!(unwrap_password(&bad, "nope").is_none());
        assert!(unwrap_password(&bad, "").is_none());
        let (key, _) = unlock_with_code(&bad, &codes[0]).unwrap();
        assert!(open_notes(&bad, &key).is_none());
    }

    #[test]
    fn the_key_from_a_code_opens_the_notes() {
        let notes = vec![note("n", 1)];
        let (l, _, codes) = create("pw", &notes, CHEAP).unwrap();
        let (key, _) = unlock_with_code(&l, &codes[5]).unwrap();
        assert_eq!(open_notes(&l, &key).unwrap(), notes);
    }

    #[test]
    fn an_old_list_reads_as_plain_and_a_locked_file_as_locked() {
        assert!(matches!(serde_json::from_str::<Stored>(r#"[{"text":"a","at_ms":1}]"#).unwrap(), Stored::Plain(n) if n.len() == 1));
        let (l, _, _) = create("pw", &[], CHEAP).unwrap();
        assert!(matches!(serde_json::from_str::<Stored>(&serde_json::to_string(&l).unwrap()).unwrap(), Stored::Locked(_)));
    }

    #[test]
    #[ignore = "measures the real cost"]
    fn the_real_cost_takes_a_noticeable_but_short_time() {
        let t = std::time::Instant::now();
        create("a password", &[], REAL).unwrap();
        let took = t.elapsed();
        println!("create with the real cost took {took:?}");
        assert!(took > std::time::Duration::from_millis(50) && took < std::time::Duration::from_secs(5));
    }
}
