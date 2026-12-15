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

// --- Choosing the apps, in Settings ---------------------------------------

/// Whether the app Start lists as (`name`, `id`) is in `items` already, by
/// its name or by its place.
pub fn has(items: &[LaunchItem], name: &str, id: &str) -> bool {
    let place = format!("{APPS_FOLDER}{id}");
    items.iter().any(|i| i.target().trim().eq_ignore_ascii_case(&place) || (i.target().trim().is_empty() && i.name().trim().eq_ignore_ascii_case(name.trim())))
}

/// Whether another app fits in the tab.
pub fn has_room(items: &[LaunchItem]) -> bool {
    items.iter().filter(|i| !i.name().trim().is_empty()).count() < MAX_TILES
}

/// `items` with the app (`name`, `id`) at the end, kept by its place so a
/// renamed or same-named app can't take its tile. None when it is there
/// already, the tab is full, or the id can't be started.
pub fn adding(items: &[LaunchItem], name: &str, id: &str) -> Option<Vec<LaunchItem>> {
    let fits = has_room(items) && !has(items, name, id) && crate::taskbar::pins::valid_app_id(id) && !name.trim().is_empty();
    fits.then(|| items.iter().cloned().chain([LaunchItem::Full { name: name.trim().to_string(), target: format!("{APPS_FOLDER}{id}") }]).collect())
}

/// `items` without number `i`.
pub fn removing(items: &[LaunchItem], i: usize) -> Vec<LaunchItem> {
    items.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, it)| it.clone()).collect()
}

/// `items` as the TOML value of `launch.apps`.
pub fn apps_toml(items: &[LaunchItem]) -> String {
    use crate::settings::edit::toml_string;
    let each: Vec<String> = items
        .iter()
        .map(|i| match i {
            LaunchItem::Name(n) => toml_string(n),
            LaunchItem::Full { name, target } => format!("{{ name = {}, target = {} }}", toml_string(name), toml_string(target)),
        })
        .collect();
    format!("[{}]", each.join(", "))
}

/// The letter an app is filed under: its first letter, or `#`.
pub fn letter_of(name: &str) -> char {
    match name.trim().chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

/// The apps Start lists that can be added: not in `items`, startable, each
/// name once, by name.
pub fn addable<'a>(apps: &'a [(String, String)], items: &[LaunchItem]) -> Vec<&'a (String, String)> {
    let mut list: Vec<&(String, String)> =
        apps.iter().filter(|(n, id)| !n.trim().is_empty() && crate::taskbar::pins::valid_app_id(id) && !has(items, n, id)).collect();
    list.sort_by_key(|(n, _)| n.trim().to_lowercase());
    list.dedup_by(|a, b| a.0.trim().eq_ignore_ascii_case(b.0.trim()));
    list
}

/// The letters that have apps to add, in order (`#` first).
pub fn letters(apps: &[&(String, String)]) -> Vec<char> {
    let mut l: Vec<char> = apps.iter().map(|(n, _)| letter_of(n)).collect();
    l.sort_by_key(|c| (*c != '#', c.to_lowercase().collect::<String>()));
    l.dedup();
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_added_once_by_its_place_and_only_while_there_is_room() {
        let items = vec![named("Claude")];
        assert_eq!(adding(&items, "Claude", "Claude_pzs8sxrjxfjjc!Claude"), None, "there by its name");
        let added = adding(&items, "PowerShell", "Microsoft.PowerShell_8wekyb3d8bbwe!App").expect("added");
        assert_eq!(added[1], placed("PowerShell", r"shell:AppsFolder\Microsoft.PowerShell_8wekyb3d8bbwe!App"));
        assert_eq!(adding(&added, "Another name", "Microsoft.PowerShell_8wekyb3d8bbwe!App"), None, "there by its place");
        let full: Vec<LaunchItem> = (0..MAX_TILES).map(|i| named(&format!("App {i}"))).collect();
        assert_eq!(adding(&full, "PowerShell", "Microsoft.PowerShell_8wekyb3d8bbwe!App"), None, "full");
        assert_eq!(adding(&items, "Odd", "x\"y"), None, "can't be started");
    }

    #[test]
    fn removing_takes_away_only_that_one() {
        let items = vec![named("A"), named("B"), named("C")];
        assert_eq!(removing(&items, 1), vec![named("A"), named("C")]);
        assert_eq!(removing(&items, 9), items);
    }

    #[test]
    fn the_list_is_written_as_toml_the_config_reads_back() {
        let items = vec![named("Claude"), placed("Shell \"x\"", r"shell:AppsFolder\Microsoft.PowerShell_8wekyb3d8bbwe!App")];
        let text = format!("[launch]\napps = {}\n", apps_toml(&items));
        assert_eq!(crate::config::parse(&text).expect("parses").launch.apps, items);
        assert_eq!(apps_toml(&[]), "[]");
    }

    #[test]
    fn apps_to_add_are_those_not_there_by_name_and_filed_by_letter() {
        let list = apps();
        let items = vec![named("claude")];
        let can = addable(&list, &items);
        let names: Vec<&str> = can.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["PowerShell", "Windows PowerShell", "YouTube Music"]);
        assert_eq!(letters(&can), ['P', 'W', 'Y']);
        assert_eq!(letter_of("  çay"), 'Ç');
        assert_eq!(letter_of("7-Zip"), '#');
        let odd = [("7-Zip".to_string(), "7zip.7zip!App".to_string()), ("ant".to_string(), "Ant.Ant!App".to_string())];
        assert_eq!(letters(&odd.iter().collect::<Vec<_>>()), ['#', 'A'], "# first, case aside");
    }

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
