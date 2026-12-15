# MWDesk: PixelPerch made the owner's own

## Why

The owner's fork has grown its own features (notes behind a password, Quick
launch, longer notifications with their message, Task Manager in the dock,
the audit's hardening). They want it to be theirs: its own name and logo,
updates from their own repository signed with their own key, and nothing that
points people to the original project's page or donations.

## Decisions

- **Name:** shown as **MWDesk**; technical names lower-case **mwdesk**
  (`mwdesk.exe`, `mwdesk-Setup.exe`, `%LOCALAPPDATA%\Programs\mwdesk`,
  window classes, mutex, package identity `mwdesk.Personal` / setup name of the
  same length, Start-menu shortcut, Uninstall and Run entries).
- **Logo:** direction B — a teal tile with a dark island pill (small light at
  its right end) over a light desk line with two legs. Every icon size and the
  package logos are drawn again.
- **Updates:** from `github.com/mustafawiped/PixelPerch` releases
  (`releases/latest/download/`), checked with a new ECDSA P-256 key made by
  `make-keys.ps1`. The private key lives outside the repository in
  `..\PixelPerch-Keys`; the owner keeps a copy, because without it installed
  copies can't be updated. If the owner renames the GitHub repository, the feed
  address follows.
- **Gone:** GitHub Sponsors (`.github/FUNDING.yml`, the "Support PixelPerch"
  button and menu line, `SPONSOR`), and every link to `Rover1218/PixelPerch`
  (Project page button, README, PRIVACY, SECURITY, CONTRIBUTING, issue
  templates, `Cargo.toml`).
- **Microsoft Store build:** dropped (manifest, listing, `store.ps1`,
  `--features store`, `STORE` branches). The owner won't publish there, and it
  halves what must be tested.
- **Licence:** MIT requires the original notice; `LICENSE` keeps
  "Copyright (c) 2026 Rover1218" and adds the owner's line. README says MWDesk
  is based on PixelPerch.
- **Version:** 1.0.0.
- **Base:** first merge the finished branches into the fork's `main` (as
  `local/all` already does, tested), then rename on a branch `feat/mwdesk`.
- **Package identity:** `package\content` changes (name, logos), so a new
  package and certificate are made with `make-package.ps1`; turning on
  notifications asks for administrator approval again, once.

## Non-goals

- No migration code for other people's PixelPerch installs. On the owner's PC
  the installed PixelPerch is moved to MWDesk by hand once (data copied,
  PixelPerch removed), as was done for the Store copy.
- Translations of the original project's words stay; only "PixelPerch" in
  them becomes "MWDesk".

## Anti-goals

- An installed copy that updates to the original project's build.
- A private key in the repository, a log or a commit.
- Breaking the owner's existing settings, notes or history.

## Approaches

1. **Full rename, internal names included (chosen).** Everything the user or
   Windows sees is MWDesk/mwdesk. Two copies can't clash, and nothing still
   looks like PixelPerch.
2. Display-only rename. Cheaper, but window classes, the exe, the install
   folder and the package would still say PixelPerch, and an original
   PixelPerch on the same PC would be taken for ours (single-instance check,
   "quit the running copy" in setup).

## Release flow

`release.ps1` needs the GitHub CLI. Either install `gh` (one download, with
the owner's permission) or build with `release.ps1` without `-Publish` and
upload the two files (`mwdesk-Setup.exe`, `update.json`) on the release page
in the browser. A release must always have both files under those names.

## Left to the builder

- How the icon is drawn without Python (a small node script that writes PNG
  and ICO, or a `picture_`-style Rust test through `painter::shot`).
- Exact list of identifiers to rename (grep `PixelPerch`, `pixelperch`).
- CLAUDE.md, README and PRIVACY rewritten for MWDesk, keeping their content.
- Tests: all green; tests that name PixelPerch updated.
