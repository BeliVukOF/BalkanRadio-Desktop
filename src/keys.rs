//! Keyboard map, station filter and selection moves: pure functions, no egui state.
use crate::app::{Action, Overlay, Tab};
use crate::stations::Station;
use eframe::egui::{Key, Modifiers};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
}

/// Where the keyboard is when a key arrives.
#[derive(Clone, Copy, Default)]
pub struct Focus {
    pub typing: bool,
    /// A button, switch or slider has Tab focus: Space, Enter and the arrows belong to it.
    /// Station cards do not count, they follow the list keys.
    pub widget: bool,
    /// Stations, regions or favorites are on top, so the list keys apply.
    pub list: bool,
}

pub fn action(key: Key, mods: Modifiers, repeat: bool, at: Focus) -> Option<Action> {
    // AltGr arrives as Ctrl+Alt and types characters on Balkan layouts.
    if mods.alt {
        return None;
    }
    if mods.command {
        return match key {
            _ if repeat => None,
            Key::ArrowRight if !at.typing => Some(Action::Step(1)),
            Key::ArrowLeft if !at.typing => Some(Action::Step(-1)),
            Key::F => Some(Action::FocusSearch),
            Key::Num1 => Some(Action::Go(Tab::Stations)),
            Key::Num2 => Some(Action::Go(Tab::Regions)),
            Key::Num3 => Some(Action::Go(Tab::Favorites)),
            Key::Comma => Some(Action::Go(Tab::Settings)),
            Key::D => Some(Action::LightDark),
            _ => None,
        };
    }
    match key {
        Key::Escape => return Some(Action::Back),
        Key::F1 if !repeat => return Some(Action::Show(Overlay::Help)),
        Key::F11 if !repeat => return Some(Action::Fullscreen),
        Key::ArrowDown | Key::Enter if at.typing => return Some(Action::ToResults),
        _ if at.typing => return None,
        _ => {}
    }
    let list = at.list && !at.widget;
    match key {
        Key::ArrowUp if list => Some(Action::Move(Dir::Up)),
        Key::ArrowDown if list => Some(Action::Move(Dir::Down)),
        Key::ArrowLeft if list => Some(Action::Move(Dir::Left)),
        Key::ArrowRight if list => Some(Action::Move(Dir::Right)),
        Key::Home if list => Some(Action::Move(Dir::Home)),
        Key::End if list => Some(Action::Move(Dir::End)),
        Key::Plus | Key::Equals => Some(Action::VolumeBy(0.01)),
        Key::Minus => Some(Action::VolumeBy(-0.01)),
        _ if repeat => None,
        Key::Enter if list => Some(Action::PlaySelected),
        Key::Space if !at.widget => Some(Action::PlayPause),
        Key::S => Some(Action::Stop),
        Key::N => Some(Action::Step(1)),
        Key::P => Some(Action::Step(-1)),
        Key::M => Some(Action::Mute),
        Key::F => Some(Action::Favorite(None)),
        Key::T => Some(Action::Show(Overlay::Sleep)),
        Key::D => Some(Action::NextDesign),
        Key::Slash => Some(Action::FocusSearch),
        Key::Questionmark => Some(Action::Show(Overlay::Help)),
        _ => None,
    }
}

/// Help overlay: group title key, then (keys, description key). Keep in step with `action`.
pub const HELP: [(&str, &[(&str, &str)]); 3] = [
    (
        "groupPlayback",
        &[
            ("Space", "keyPlayPause"),
            ("S", "contentDescriptionStop"),
            ("N / P", "keyNextPrevious"),
            ("Ctrl + → / ←", "keyNextPrevious"),
            ("+ / −", "keyVolume"),
            ("M", "actionMute"),
            ("F", "keyFavorite"),
            ("T", "labelSleepTimer"),
        ],
    ),
    (
        "groupNavigation",
        &[
            ("↑ ↓ ← →", "keyMove"),
            ("Home / End", "keyFirstLast"),
            ("Enter", "keyPlaySelected"),
            ("/  ·  Ctrl + F", "labelSearch"),
            ("Ctrl + 1 2 3", "keyTabs"),
            ("Ctrl + ,", "titleSettings"),
            ("Esc", "keyBack"),
        ],
    ),
    (
        "groupView",
        &[
            ("D", "keyDesign"),
            ("Ctrl + D", "keyLightDark"),
            ("F11", "keyFullscreen"),
            ("F1  ·  ?", "titleShortcuts"),
        ],
    ),
];

pub struct Filter<'a> {
    pub region: Option<&'a str>,
    pub favorites_only: bool,
    pub query: &'a str,
}

/// Favorites first, then the rest, each alphabetical. A favorite stays visible in the
/// favorites list when its region is switched off.
pub fn visible<'a>(
    stations: &'a [Station],
    favorites: &BTreeSet<String>,
    disabled: &BTreeSet<String>,
    filter: &Filter,
    region_label: impl Fn(&str) -> String,
) -> Vec<&'a Station> {
    let query = filter.query.trim().to_lowercase();
    let mut list: Vec<_> = stations
        .iter()
        .filter(|s| {
            if filter.favorites_only {
                favorites.contains(&s.stream_url)
            } else {
                !disabled.contains(&s.region) && filter.region.is_none_or(|r| r == s.region)
            }
        })
        .filter(|s| {
            query.is_empty()
                || s.name.to_lowercase().contains(&query)
                || s.region.to_lowercase().contains(&query)
                || region_label(&s.region).to_lowercase().contains(&query)
        })
        .collect();
    list.sort_by_cached_key(|s| (!favorites.contains(&s.stream_url), s.name.to_lowercase()));
    list
}

/// Index after a move in a grid of `cols` columns; None selects the first item.
pub fn move_selection(at: Option<usize>, len: usize, cols: usize, dir: Dir) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let Some(i) = at else {
        return Some(if dir == Dir::End { last } else { 0 });
    };
    let cols = cols.max(1);
    Some(match dir {
        Dir::Home => 0,
        Dir::End => last,
        Dir::Left => i.saturating_sub(1),
        Dir::Right => (i + 1).min(last),
        Dir::Up if i >= cols => i - cols,
        Dir::Up => i,
        // A short last row still takes the selection from the row above it.
        Dir::Down if i / cols < last / cols => (i + cols).min(last),
        Dir::Down => i,
    })
}

/// Next or previous with wrap-around; an unknown position starts at the first item.
pub fn step(at: Option<usize>, by: isize, len: usize) -> Option<usize> {
    (len > 0).then(|| match at {
        Some(i) => (i as isize + by).rem_euclid(len as isize) as usize,
        None => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: Focus = Focus {
        typing: false,
        widget: false,
        list: true,
    };
    const TYPING: Focus = Focus {
        typing: true,
        widget: false,
        list: true,
    };
    const BUTTON: Focus = Focus {
        typing: false,
        widget: true,
        list: true,
    };

    fn press(key: Key, at: Focus) -> Option<Action> {
        action(key, Modifiers::NONE, false, at)
    }

    #[test]
    fn every_documented_key_has_an_action() {
        let ctrl = Modifiers::COMMAND;
        for (key, want) in [
            (Key::Space, Action::PlayPause),
            (Key::S, Action::Stop),
            (Key::N, Action::Step(1)),
            (Key::P, Action::Step(-1)),
            (Key::ArrowUp, Action::Move(Dir::Up)),
            (Key::ArrowDown, Action::Move(Dir::Down)),
            (Key::ArrowLeft, Action::Move(Dir::Left)),
            (Key::ArrowRight, Action::Move(Dir::Right)),
            (Key::Home, Action::Move(Dir::Home)),
            (Key::End, Action::Move(Dir::End)),
            (Key::Enter, Action::PlaySelected),
            (Key::Plus, Action::VolumeBy(0.01)),
            (Key::Equals, Action::VolumeBy(0.01)),
            (Key::Minus, Action::VolumeBy(-0.01)),
            (Key::M, Action::Mute),
            (Key::F, Action::Favorite(None)),
            (Key::Slash, Action::FocusSearch),
            (Key::T, Action::Show(Overlay::Sleep)),
            (Key::D, Action::NextDesign),
            (Key::F11, Action::Fullscreen),
            (Key::F1, Action::Show(Overlay::Help)),
            (Key::Questionmark, Action::Show(Overlay::Help)),
            (Key::Escape, Action::Back),
        ] {
            assert_eq!(press(key, LIST), Some(want), "{key:?}");
        }
        for (key, want) in [
            (Key::ArrowRight, Action::Step(1)),
            (Key::ArrowLeft, Action::Step(-1)),
            (Key::F, Action::FocusSearch),
            (Key::Num1, Action::Go(Tab::Stations)),
            (Key::Num2, Action::Go(Tab::Regions)),
            (Key::Num3, Action::Go(Tab::Favorites)),
            (Key::Comma, Action::Go(Tab::Settings)),
            (Key::D, Action::LightDark),
        ] {
            assert_eq!(action(key, ctrl, false, LIST), Some(want), "Ctrl+{key:?}");
        }
    }

    #[test]
    fn typing_keeps_letters_and_moves_on_enter_or_down() {
        for key in [
            Key::Space,
            Key::S,
            Key::N,
            Key::M,
            Key::Slash,
            Key::Minus,
            Key::Home,
        ] {
            assert_eq!(press(key, TYPING), None, "{key:?}");
        }
        assert_eq!(
            action(Key::ArrowLeft, Modifiers::COMMAND, false, TYPING),
            None
        );
        assert_eq!(press(Key::Enter, TYPING), Some(Action::ToResults));
        assert_eq!(press(Key::ArrowDown, TYPING), Some(Action::ToResults));
        assert_eq!(press(Key::Escape, TYPING), Some(Action::Back));
    }

    #[test]
    fn a_focused_button_owns_space_enter_and_arrows() {
        for key in [Key::Space, Key::Enter, Key::ArrowDown, Key::ArrowLeft] {
            assert_eq!(press(key, BUTTON), None, "{key:?}");
        }
        assert_eq!(press(Key::M, BUTTON), Some(Action::Mute));
    }

    #[test]
    fn altgr_and_key_repeat_do_not_trigger_toggles() {
        let altgr = Modifiers {
            alt: true,
            ..Modifiers::COMMAND
        };
        assert_eq!(action(Key::F, altgr, false, LIST), None);
        assert_eq!(action(Key::Space, Modifiers::NONE, true, LIST), None);
        assert!(action(Key::ArrowDown, Modifiers::NONE, true, LIST).is_some());
    }

    fn station(name: &str, region: &str) -> Station {
        Station {
            name: name.into(),
            stream_url: name.into(),
            region: region.into(),
        }
    }

    #[test]
    fn filter_and_sort() {
        let all = [
            station("zeta", "Greece"),
            station("Beta", "Serbia"),
            station("alfa", "Serbia"),
            station("Gama", "Croatia"),
        ];
        let favorites = BTreeSet::from(["zeta".to_owned(), "Gama".to_owned()]);
        let disabled = BTreeSet::from(["Croatia".to_owned()]);
        let names = |region, favorites_only, query| {
            visible(
                &all,
                &favorites,
                &disabled,
                &Filter {
                    region,
                    favorites_only,
                    query,
                },
                |r| {
                    if r == "Greece" {
                        "Grčka".into()
                    } else {
                        r.into()
                    }
                },
            )
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
        };
        assert_eq!(names(None, false, ""), ["zeta", "alfa", "Beta"]);
        assert_eq!(names(Some("Serbia"), false, ""), ["alfa", "Beta"]);
        assert_eq!(names(None, true, ""), ["Gama", "zeta"]);
        assert_eq!(names(None, false, "GRČ"), ["zeta"]);
        assert_eq!(names(None, false, "greece "), ["zeta"]);
        assert!(names(None, false, "nothing").is_empty());
    }

    #[test]
    fn selection_moves_stay_inside() {
        let m = |at, dir| move_selection(at, 8, 3, dir);
        assert_eq!(m(None, Dir::Down), Some(0));
        assert_eq!(m(None, Dir::End), Some(7));
        assert_eq!(m(Some(0), Dir::Up), Some(0));
        assert_eq!(m(Some(5), Dir::Down), Some(7));
        assert_eq!(m(Some(6), Dir::Down), Some(6));
        assert_eq!(m(Some(7), Dir::Right), Some(7));
        assert_eq!(m(Some(4), Dir::Up), Some(1));
        assert_eq!(move_selection(Some(3), 0, 3, Dir::Down), None);
        assert_eq!(step(Some(0), -1, 3), Some(2));
        assert_eq!(step(Some(2), 1, 3), Some(0));
        assert_eq!(step(None, 1, 3), Some(0));
        assert_eq!(step(None, 1, 0), None);
    }
}
