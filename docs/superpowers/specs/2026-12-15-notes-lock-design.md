# Notes behind a password

## Why

The owner wants the Notes tab to ask for a password every time it is opened,
and the notes to be unreadable without it, even to someone holding
`data\notes.json`. Forgetting the password must not lose the notes: one-time
reset codes, as with 2FA, let a new password be set. Guessing the password or
a code must be slowed down.

## Goals

- A password is set the first time Notes is opened; after that it is asked
  for at every opening.
- Notes on disk are encrypted; without the password or a reset code they can't
  be read, by the app or anybody else.
- 8 one-time reset codes, shown once when the password is set.
- Wrong passwords and codes are limited: waits that grow.
- Change the password, and make new codes, while unlocked.

## Non-goals

- Locking other tabs.
- Syncing or exporting notes.
- Protecting notes while the tab is open and unlocked (the screen is visible).

## Anti-goals

- Notes lost because of a forgotten password while a code is still known.
- The password, a code or the key ever written to disk, logs or the clipboard
  history.
- The UI thread blocked noticeably by key derivation.

## Approaches

1. **A random data key, wrapped once per secret (chosen).** Notes are
   encrypted with a random 256-bit key. That key is stored wrapped by a key
   derived from the password, and wrapped again by a key derived from each
   reset code. Any of them opens it; changing the password or resetting only
   rewraps the key.
2. Codes that only wipe the notes and start again. Rejected: it does not keep
   the notes, which is the point.
3. The password itself stored encrypted under each code. Rejected: puts the
   password on disk for no gain over 1.

## Design

**Crypto**, all through Windows' BCrypt (already used in `update/offer.rs`); no
new crates.

- Key derivation: PBKDF2-HMAC-SHA256, 16-byte random salt per wrap, 600 000
  iterations for the password. Codes have about 80 bits of their own, so they
  need fewer (builder's call, e.g. 100 000) to keep a reset fast.
- Encryption: AES-256-GCM, 12-byte random nonce for every write, 16-byte tag.
  A wrong password shows as a tag that does not match.
- Random bytes from `BCryptGenRandom`.
- Keys and typed secrets are zeroed when dropped.

**The file** `data\notes.json` becomes a locked file (JSON, through `kept.rs`
so the Store's DPAPI seal still applies on top):

- version, iteration counts
- `password`: salt + wrapped data key (nonce, ciphertext, tag)
- `codes`: a list of the same, one per unused code
- `notes`: nonce + ciphertext + tag of the notes JSON as today

A file of the old plain kind (a JSON list) means no password yet: the tab asks
for a new one and then encrypts what is there. The plain file is replaced, not
kept beside.

**Reset codes**: 8, each 16 characters from an alphabet without look-alikes
(no 0/O, 1/I/L), shown as `XXXX-XXXX-XXXX-XXXX`. Typing ignores case, spaces
and dashes. A used code's wrap is removed. Making new codes replaces all.

**Limits**: one counter for the password and the codes together, so switching
between them does not help. After 5 wrong tries in a row, a wait of 30 s, then
each further wrong try doubles it, up to 1 hour. The counter and the end of the
wait are kept in a small file in `data\` (wall clock), so restarting does not
reset them. A right answer clears it. The tab shows how long is left.

Honest limit: the counter protects the app's own door. Someone who copies the
file can guess offline; then only PBKDF2's cost and the password's strength
protect it. Codes are safe either way.

**Screens** in the Notes tab:

- *New password*: two masked fields, then the codes with "Copy" and "I've kept
  them". Copying marks the clipboard so our own clipboard history skips it.
- *Locked*: one masked field, Enter opens. "Forgot password?" goes to *Reset*.
- *Reset*: code, new password twice. Says how many codes are left afterwards.
  When both are lost: "Delete all notes and start again", asked twice.
- *Open*: as today, plus a small menu or buttons for "Change password" and
  "New reset codes" (each asks for the current password).
- Leaving the tab locks it and drops the key.

**Masked input**: `Field` (`ui/field.rs`) gets a mode that draws dots and does
not allow copying out.

**Not blocking**: deriving a key takes a fraction of a second or more; run it
through `net::spawn` and answer with an `AppEvent`, showing a waiting state.

## Left to the builder

- Exact iteration count for codes, file names, layout and wording.
- Translations: new texts get keys in `i18n`; other languages may fall back to
  English until translated.
- README: mention the password in the Notes row; `PRIVACY.md` if its wording
  about notes changes; CLAUDE.md's notes line.
- Tests: wrap/unwrap round trips, wrong password fails, code works once,
  counter waits, old plain file migrates; a `picture_` test for the locked
  screen.
