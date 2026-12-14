# Quick launch tab: design

**Why.** The owner wants the apps they use most a click away in the island,
started as the apps installed on the PC, not as websites in the browser (the
AI tab opens sites).

**Goals.** A tab of tiles: Claude, ChatGPT, WhatsApp, TairaDPI, YouTube Music,
Visual Studio Code, PowerShell, Arduino IDE, Discord. A click starts the app.
The list can be changed in `config.toml`. Apps that aren't found are shown
grey with "Not on this PC", and the owner can then write where they are.

**Non-goals.** No Settings page for the list yet; no websites; no polling.

**Approaches.**
- *By Start's name, looked up when the tab opens* (chosen): works on any PC,
  survives app updates that change paths, and costs one read of Windows'
  Applications folder (about half a second, on its own thread) per opening.
- *Fixed AUMIDs in the defaults*: no lookup, but only right on one PC.
- *Adding apps to the AI tab*: it already takes `shell:AppsFolder` targets,
  but mixes assistants with tools and has no grey state.

**Design.**
- `[launch] apps`: each item a name (`"Claude"`) or
  `{ name, target }`, target a `.exe`/`.lnk` path or `shell:AppsFolder\<id>`.
  A target wins over the name. Defaults are the nine above.
- `launch::resolve` (pure, tested) matches a name to Start's list exactly,
  case aside; a path counts only when the file is there.
- `LaunchPanel` draws tiles like the AI tab's; the columns drop from seven to
  four when the widest name would not fit. Grey tiles have no hit region.
- Started with `taskbar::pins::invoke_item`, as the dock's pins and the AI
  tab's apps are; icons through `ui::app_icons`.
- New tab bookkeeping: `PanelId::Launch`, `PANELS` after `ai`,
  `LATER_PANELS` with `PANELS_VERSION` 3.

**Left to the builder.** Glyph, colours and spacing (as the AI tab).
