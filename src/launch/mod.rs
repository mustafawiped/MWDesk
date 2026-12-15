//! The Quick launch tab: the user's own apps a click away, each started as
//! the app installed on this PC, never as a website. They are found by the
//! name Start shows (`launch.apps`), or by the place given for them. Those
//! that can't be found are shown greyed, so a wrong name is seen at once.

pub mod panel;

use crate::config::LaunchItem;

/// What the tab offers until `launch.apps` says otherwise, by Start's names.
pub const DEFAULT_APPS: [&str; 9] =
    ["Claude", "ChatGPT", "WhatsApp", "TairaDPI", "YouTube Music", "Visual Studio Code", "PowerShell", "Arduino IDE", "Discord"];

/// The most tiles the tab has room for: three rows of seven.
pub const MAX_TILES: usize = 21;

/// The longest name a tile keeps.
const MAX_NAME: usize = 24;

const APPS_FOLDER: &str = r"shell:AppsFolder\";

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// The apps on this PC are still being read.
    Looking,
    /// Opens this: `shell:AppsFolder\<id>` or a program's path.
    Opens(String),
    /// Nothing by that name, or the given place is not there.
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub name: String,
    pub state: State,
}

/// The tiles before the apps have been read.
pub fn looking(items: &[LaunchItem]) -> Vec<Tile> {
    items.iter().filter(|i| !i.name().trim().is_empty()).take(MAX_TILES).map(|i| Tile { name: short(i.name()), state: State::Looking }).collect()
}

/// The tiles for `items`, given the apps Windows lists as (name,
/// AppUserModelID) and whether a program file is there.
pub fn resolve(items: &[LaunchItem], apps: &[(String, String)], is_file: impl Fn(&str) -> bool) -> Vec<Tile> {
    items
        .iter()
        .filter(|i| !i.name().trim().is_empty())
        .take(MAX_TILES)
        .map(|i| {
            let target = i.target().trim();
            let state = if target.is_empty() {
                by_name(i.name(), apps)
            } else if let Some(id) = target.strip_prefix(APPS_FOLDER) {
                if crate::taskbar::pins::valid_app_id(id) { State::Opens(target.to_string()) } else { State::Missing }
            } else if is_program_path(target) && is_file(target) {
                State::Opens(target.to_string())
            } else {
                State::Missing
            };
            Tile { name: short(i.name()), state }
        })
        .collect()
}

/// The app Start lists under exactly this name, case aside.
fn by_name(name: &str, apps: &[(String, String)]) -> State {
    let name = name.trim();
    apps.iter()
        .find(|(n, id)| n.trim().eq_ignore_ascii_case(name) && crate::taskbar::pins::valid_app_id(id))
        .map_or(State::Missing, |(_, id)| State::Opens(format!("{APPS_FOLDER}{id}")))
}

fn short(name: &str) -> String {
    name.trim().chars().take(MAX_NAME).collect()
}

/// A full path (`C:\…`) to a program or a shortcut; nothing else is started.
fn is_program_path(t: &str) -> bool {
    let b = t.as_bytes();
    let lower = t.to_ascii_lowercase();
    b.len() > 3 && b[0].is_ascii_alphabetic() && &t[1..3] == ":\\" && (lower.ends_with(".exe") || lower.ends_with(".lnk")) && !t.contains('"')
}

/// Reads the apps on this PC on a thread of its own and answers with
/// `AppEvent::Launch`. Done each time the tab opens, never in between.
pub fn look(items: Vec<LaunchItem>, tx: crate::events::EventSender) {
    let spawned = std::thread::Builder::new().name("launch-apps".into()).spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let apps = crate::search::shell::app_list();
        let tiles = resolve(&items, &apps, |p| std::path::Path::new(p).is_file());
        tx.send(crate::events::AppEvent::Launch(tiles));
    });
    if let Err(e) = spawned {
        crate::log::debug(&format!("launch apps thread failed: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(n: &str) -> LaunchItem {
        LaunchItem::Name(n.into())
    }

    fn placed(n: &str, t: &str) -> LaunchItem {
        LaunchItem::Full { name: n.into(), target: t.into() }
    }

    fn apps() -> Vec<(String, String)> {
        [
            ("Claude", "Claude_pzs8sxrjxfjjc!Claude"),
            ("PowerShell", "Microsoft.PowerShell_8wekyb3d8bbwe!App"),
            ("Windows PowerShell", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe"),
            ("YouTube Music", "Helium._crx_cinhimbnkkghhklpknlkffjgod"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .to_vec()
    }

    #[test]
    fn apps_are_found_by_the_whole_name_start_shows() {
        let t = resolve(&[named("claude"), named("PowerShell"), named("YouTube Music")], &apps(), |_| false);
        assert_eq!(t[0].state, State::Opens(r"shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude".into()));
        assert_eq!(t[0].name, "claude");
        assert_eq!(t[1].state, State::Opens(r"shell:AppsFolder\Microsoft.PowerShell_8wekyb3d8bbwe!App".into()));
        assert_eq!(t[2].state, State::Opens(r"shell:AppsFolder\Helium._crx_cinhimbnkkghhklpknlkffjgod".into()));
    }

    #[test]
    fn an_app_that_is_not_there_stays_as_a_greyed_tile() {
        let t = resolve(&[named("Discord"), named("Power")], &apps(), |_| true);
        assert_eq!(t.len(), 2);
        assert!(t.iter().all(|t| t.state == State::Missing));
    }

    #[test]
    fn a_given_place_is_used_only_when_the_program_is_there() {
        let items = [placed("Taira", r"C:\Apps\TairaDPI.exe"), placed("Gone", r"C:\nowhere\x.exe"), placed("Odd", "https://example.com/"), placed("Bat", r"C:\x.bat")];
        let t = resolve(&items, &[], |p| p == r"C:\Apps\TairaDPI.exe");
        assert_eq!(t[0].state, State::Opens(r"C:\Apps\TairaDPI.exe".into()));
        assert!(t[1..].iter().all(|t| t.state == State::Missing), "{t:?}");
        let store = resolve(&[placed("WA", r"shell:AppsFolder\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App")], &[], |_| false);
        assert!(matches!(store[0].state, State::Opens(_)));
    }

    #[test]
    fn a_place_wins_over_the_name_and_empty_names_are_left_out() {
        let t = resolve(&[placed("Claude", r"D:\Claude\claude.exe"), named("  ")], &apps(), |_| true);
        assert_eq!(t, vec![Tile { name: "Claude".into(), state: State::Opens(r"D:\Claude\claude.exe".into()) }]);
    }

    /// Live check (run with --ignored): how many of the usual apps this PC
    /// has. Counts only, no names.
    #[test]
    #[ignore]
    fn the_usual_apps_are_found_on_this_pc() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let items = crate::config::LaunchCfg::default().apps;
        let t = resolve(&items, &crate::search::shell::app_list(), |p| std::path::Path::new(p).is_file());
        let found = t.iter().filter(|t| matches!(t.state, State::Opens(_))).count();
        println!("{found} of {} found", t.len());
    }

    #[test]
    fn the_tab_never_has_more_tiles_than_it_has_room_for() {
        let many: Vec<LaunchItem> = (0..30).map(|i| named(&format!("App {i}"))).collect();
        assert_eq!(resolve(&many, &[], |_| false).len(), MAX_TILES);
        assert_eq!(looking(&many).len(), MAX_TILES);
        assert!(looking(&many).iter().all(|t| t.state == State::Looking));
    }
}
