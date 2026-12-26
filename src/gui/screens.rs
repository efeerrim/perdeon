//! The connected screens as people see them: a name, a size, and what each one is used for.

use std::collections::BTreeMap;

use crate::config::{Config, PosterOutputsSpec};
use crate::core::layout::resolve_roles_keeping_primary;
use crate::core::types::ScreenTopology;
use crate::gui::i18n::Lang;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The screen the user works on.
    Mine,
    Poster,
    /// Perdeon leaves it alone.
    Free,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The name the configuration uses.
    pub id: String,
    pub label: String,
    pub width: u16,
    pub height: u16,
    pub builtin: bool,
    pub role: Role,
}

/// Connected screens from left to right. `known_primary` keeps its role while the screens show the
/// same picture, see [`resolve_roles_keeping_primary`].
pub fn screens(
    topology: Option<&ScreenTopology>,
    config: &Config,
    known_primary: Option<&str>,
    labels: &BTreeMap<String, String>,
    lang: Lang,
) -> Vec<Screen> {
    let Some(topology) = topology else {
        return Vec::new();
    };
    let roles = resolve_roles_keeping_primary(topology, config, known_primary).ok();
    let mut outputs: Vec<_> = topology.outputs.iter().filter(|o| o.connected).collect();
    if topology.has_overlapping_outputs() {
        outputs.sort_by_key(|o| !o.is_primary);
    } else {
        outputs.sort_by_key(|o| o.geometry.map_or((i16::MAX, 0), |g| (g.x, g.y)));
    }
    let mut list: Vec<Screen> = outputs
        .into_iter()
        .map(|output| {
            let builtin = is_builtin(&output.name);
            let (width, height) = output
                .geometry
                .map_or((1920, 1080), |g| (g.width, g.height));
            let role = match &roles {
                Some(roles) if roles.primary.name == output.name => Role::Mine,
                Some(roles) if roles.poster_outputs.iter().any(|o| o.name == output.name) => {
                    Role::Poster
                }
                _ => Role::Free,
            };
            Screen {
                id: output.name.clone(),
                label: match labels.get(&output.name) {
                    Some(label) => label.clone(),
                    None if builtin => lang.t("Dizüstü ekranı", "Laptop screen").to_owned(),
                    None => String::new(),
                },
                width,
                height,
                builtin,
                role,
            }
        })
        .collect();
    number_unclear_names(&mut list, lang);
    list
}

/// Screens without a name, and screens of the same model, get a number.
fn number_unclear_names(list: &mut [Screen], lang: Lang) {
    let taken: Vec<String> = list.iter().map(|s| s.label.clone()).collect();
    for (at, screen) in list.iter_mut().enumerate() {
        if screen.label.is_empty() {
            screen.label = format!("{} {}", lang.t("Ekran", "Screen"), at + 1);
        } else if taken.iter().filter(|label| **label == screen.label).count() > 1 {
            let nth = taken[..=at].iter().filter(|l| **l == screen.label).count();
            screen.label = format!("{} ({nth})", screen.label);
        }
    }
}

fn is_builtin(name: &str) -> bool {
    crate::core::layout::is_laptop_panel(name) || name.starts_with("Built-in-")
}

/// Gives the screen `id` the role `role` and keeps one own screen and at least one poster screen.
pub fn assign(
    config: &mut Config,
    topology: &ScreenTopology,
    list: &[Screen],
    id: &str,
    role: Role,
) {
    let mut roles: Vec<(String, Role)> = list.iter().map(|s| (s.id.clone(), s.role)).collect();
    let Some(at) = roles.iter().position(|(name, _)| name == id) else {
        return;
    };
    let previous = roles[at].1;
    if previous == role {
        return;
    }
    if role == Role::Mine {
        for (_, other) in &mut roles {
            if *other == Role::Mine {
                *other = Role::Poster;
            }
        }
    } else if previous == Role::Mine {
        // Somebody has to be the own screen: the first other one.
        let Some(next) = roles.iter().position(|(name, _)| name != id) else {
            return;
        };
        roles[next].1 = Role::Mine;
    }
    roles[at].1 = role;
    if !roles.iter().any(|(_, r)| *r == Role::Poster) {
        return;
    }

    let mine = roles
        .iter()
        .find(|(_, r)| *r == Role::Mine)
        .map(|(name, _)| name.clone())
        .unwrap_or_default();
    let posters: Vec<String> = roles
        .iter()
        .filter(|(_, r)| *r == Role::Poster)
        .map(|(name, _)| name.clone())
        .collect();

    // "auto" keeps working after a cable moves to another port, so it stays where it means the same.
    config.general.poster_outputs = if posters.len() + 1 == roles.len() {
        PosterOutputsSpec::Auto
    } else {
        PosterOutputsSpec::Outputs(posters)
    };
    config.general.primary = "auto".to_owned();
    let automatic = resolve_roles_keeping_primary(topology, config, None)
        .is_ok_and(|roles| roles.primary.name == mine);
    if !automatic || topology.has_overlapping_outputs() {
        config.general.primary = mine;
    }
}

/// Model names by output name, where the system knows them.
#[cfg(target_os = "linux")]
pub fn model_names(topology: &ScreenTopology) -> BTreeMap<String, String> {
    let mut labels = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return labels;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        // `card1-HDMI-A-1`
        let Some((_, connector)) = file_name.to_str().and_then(|n| n.split_once('-')) else {
            continue;
        };
        let Some(model) = std::fs::read(entry.path().join("edid"))
            .ok()
            .and_then(|edid| edid_model(&edid))
        else {
            continue;
        };
        for output in topology.outputs.iter().filter(|o| o.connected) {
            let same =
                output.name == connector || output.name == connector.replace("HDMI-A-", "HDMI-");
            if same && !is_builtin(&output.name) {
                labels.insert(output.name.clone(), model.clone());
            }
        }
    }
    labels
}

#[cfg(target_os = "macos")]
pub fn model_names(topology: &ScreenTopology) -> BTreeMap<String, String> {
    let known = perdeon_native::macos::display_labels();
    topology
        .outputs
        .iter()
        .filter_map(|output| {
            let id: u32 = output.name.rsplit('-').next()?.parse().ok()?;
            let (_, label, _) = known.iter().find(|(known, ..)| *known == id)?;
            Some((output.name.clone(), label.clone()))
        })
        .collect()
}

/// Whether Windows made this name up itself: `\\.\DISPLAY2`, `DISPLAY2`, `DISPLAY_TARGET_7`.
#[cfg(any(windows, test))]
fn is_device_name(name: &str) -> bool {
    name.starts_with(r"\\")
        || name.strip_prefix("DISPLAY").is_some_and(|rest| {
            rest.trim_start_matches("_TARGET_")
                .chars()
                .all(|c| c.is_ascii_digit())
        })
}

/// Windows outputs already carry the monitor name, if the monitor tells one.
#[cfg(windows)]
pub fn model_names(topology: &ScreenTopology) -> BTreeMap<String, String> {
    topology
        .outputs
        .iter()
        .filter(|output| !is_device_name(&output.name))
        .map(|output| (output.name.clone(), output.name.clone()))
        .collect()
}

/// The monitor name descriptor (tag 0xFC) of an EDID block.
#[cfg(any(target_os = "linux", test))]
fn edid_model(edid: &[u8]) -> Option<String> {
    let name = [54, 72, 90, 108].iter().find_map(|&at| {
        let block = edid.get(at..at + 18)?;
        (block[..3] == [0, 0, 0] && block[3] == 0xFC).then(|| &block[5..18])
    })?;
    let text: String = name
        .iter()
        .take_while(|&&b| b != b'\n')
        .map(|&b| char::from(b))
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{OutputInfo, Rect};

    fn output(name: &str, x: i16, is_primary: bool) -> OutputInfo {
        OutputInfo {
            id: 0,
            name: name.into(),
            connected: true,
            is_primary,
            crtc: Some(1),
            geometry: Some(Rect::new(x, 0, 1920, 1080)),
            current_mode: None,
            preferred_mode: None,
            available_modes: vec![],
            available_crtcs: vec![],
            rotation: 1,
            mm_width: 0,
            mm_height: 0,
        }
    }

    fn topology(outputs: Vec<OutputInfo>) -> ScreenTopology {
        ScreenTopology {
            screen_width: 5760,
            screen_height: 1080,
            min_width: 0,
            max_width: 8192,
            min_height: 0,
            max_height: 8192,
            outputs,
        }
    }

    fn roles(t: &ScreenTopology, config: &Config) -> Vec<Role> {
        screens(Some(t), config, None, &BTreeMap::new(), Lang::En)
            .iter()
            .map(|s| s.role)
            .collect()
    }

    #[test]
    fn choosing_the_other_screen_swaps_the_two() {
        let t = topology(vec![output("A", 0, true), output("B", 1920, false)]);
        let mut config = Config::default();
        assert_eq!(roles(&t, &config), [Role::Mine, Role::Poster]);

        let list = screens(Some(&t), &config, None, &BTreeMap::new(), Lang::En);
        assign(&mut config, &t, &list, "B", Role::Mine);
        assert_eq!(roles(&t, &config), [Role::Poster, Role::Mine]);
        assert_eq!(config.general.primary, "B");
        assert_eq!(config.general.poster_outputs, PosterOutputsSpec::Auto);

        // Going back to what the system says needs no fixed name.
        let list = screens(Some(&t), &config, None, &BTreeMap::new(), Lang::En);
        assign(&mut config, &t, &list, "B", Role::Poster);
        assert_eq!(roles(&t, &config), [Role::Mine, Role::Poster]);
        assert_eq!(config.general.primary, "auto");
    }

    #[test]
    fn one_poster_screen_always_remains() {
        let t = topology(vec![
            output("A", 0, true),
            output("B", 1920, false),
            output("C", 3840, false),
        ]);
        let mut config = Config::default();
        for (id, expected) in [
            ("B", [Role::Mine, Role::Free, Role::Poster]),
            ("C", [Role::Mine, Role::Free, Role::Poster]),
        ] {
            let list = screens(Some(&t), &config, None, &BTreeMap::new(), Lang::En);
            assign(&mut config, &t, &list, id, Role::Free);
            assert_eq!(roles(&t, &config), expected);
        }
        assert_eq!(
            config.general.poster_outputs,
            PosterOutputsSpec::Outputs(vec!["C".into()])
        );
    }

    #[test]
    fn unnamed_and_equal_screens_are_numbered() {
        let t = topology(vec![
            output("A", 0, true),
            output("B", 1920, false),
            output("C", 3840, false),
        ]);
        let labels = BTreeMap::from([("B".into(), "Dell".into()), ("C".into(), "Dell".into())]);
        let names: Vec<_> = screens(Some(&t), &Config::default(), None, &labels, Lang::En)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(names, ["Screen 1", "Dell (1)", "Dell (2)"]);
    }

    #[test]
    fn names_that_windows_made_up_are_not_shown() {
        for name in [r"\\.\DISPLAY2", "DISPLAY2", "DISPLAY_TARGET_7"] {
            assert!(is_device_name(name), "{name}");
        }
        for name in ["DELL U2720Q", "DISPLAY TV", "HDMI-A-1"] {
            assert!(!is_device_name(name), "{name}");
        }
    }

    #[test]
    fn the_model_comes_from_the_name_descriptor() {
        let mut edid = vec![0_u8; 128];
        edid[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
        edid[77..90].copy_from_slice(b"TV 42\n       ");
        assert_eq!(edid_model(&edid).as_deref(), Some("TV 42"));
        assert_eq!(edid_model(&[0; 128]), None);
        assert_eq!(edid_model(&[]), None);
    }
}
