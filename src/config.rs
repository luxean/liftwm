use std::{collections::HashSet, env, fs, path::PathBuf, thread, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use calloop::channel;
use mlua::{Lua, LuaSerdeExt};
use serde::Deserialize;
use xkbcommon::xkb;

use crate::protocol::wm::river_seat_v1::Modifiers;

pub const DEFAULT: &str = include_str!("../examples/init.lua");

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Context(String),
    ToggleContext(String),
    PreviousContext,
    MoveToContext(String),
    Workspace(u32),
    ToggleWorkspace(u32),
    PreviousWorkspace,
    MoveToWorkspace(u32),
    Exec(String),
    Close,
    Fullscreen,
    ToggleFloating,
    Focus(Direction),
    FocusTile(usize),
    Move(Direction),
    Resize(Direction, u16),
    DragMove,
    DragResize,
    ExitSession,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Trigger {
    Key(u32),
    Button(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Chord {
    pub modifiers: Modifiers,
    pub trigger: Trigger,
}

impl Chord {
    fn parse(keys: &str) -> Result<Self> {
        let mut parts = keys.split('+').map(str::trim);
        let key = parts.next_back().unwrap();
        ensure!(!key.is_empty() && !key.contains('\0'), "invalid key name");
        let mut modifiers = Modifiers::empty();
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "super" | "mod4" => Modifiers::Mod4,
                "ctrl" | "control" => Modifiers::Ctrl,
                "alt" | "mod1" => Modifiers::Mod1,
                "shift" => Modifiers::Shift,
                "mod3" => Modifiers::Mod3,
                "mod5" => Modifiers::Mod5,
                _ => bail!("unknown modifier {part:?}"),
            };
            ensure!(!modifiers.contains(flag), "repeated modifier {part}");
            modifiers |= flag;
        }
        let trigger = match key.to_ascii_lowercase().as_str() {
            "mouseleft" => Trigger::Button(0x110),
            "mouseright" => Trigger::Button(0x111),
            "mousemiddle" => Trigger::Button(0x112),
            _ => {
                let sym = xkb::keysym_from_name(key, xkb::KEYSYM_CASE_INSENSITIVE).raw();
                ensure!(sym != 0, "unknown XKB keysym {key:?}");
                Trigger::Key(sym)
            }
        };
        Ok(Self { modifiers, trigger })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub app_id: Option<String>,
    pub title: Option<String>,
    pub context: Option<String>,
    pub workspace: Option<u32>,
    pub floating: Option<bool>,
    pub floating_size: Option<(f64, f64)>,
}

impl Rule {
    pub fn matches(&self, app_id: Option<&str>, title: Option<&str>) -> bool {
        (self.app_id.is_none() || self.app_id.as_deref() == app_id)
            && (self.title.is_none() || self.title.as_deref() == title)
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub struct Color(pub [u32; 3]);

impl Color {
    fn rgb(rgb: u32) -> Self {
        Self([16, 8, 0].map(|shift| ((rgb >> shift) & 255u32) * 0x01010101u32))
    }
}

impl TryFrom<String> for Color {
    type Error = anyhow::Error;
    fn try_from(value: String) -> Result<Self> {
        let hex = value.strip_prefix('#').unwrap_or("");
        ensure!(
            hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "expected #RRGGBB, got {value:?}"
        );
        Ok(Self::rgb(u32::from_str_radix(hex, 16)?))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MouseAccelProfile {
    Flat,
    Adaptive,
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    default_context: Option<String>,
    pub binding_layout: Option<u32>,
    pub mouse_accel_profile: Option<MouseAccelProfile>,
    pub mouse_sensitivity: Option<f64>,
    pub inner_gap: u16,
    pub outer_gap: u16,
    pub border_width: u16,
    pub smart_borders: bool,
    pub focus_stripe: u16,
    pub border_active: Color,
    pub border_inactive: Color,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_context: None,
            binding_layout: None,
            mouse_accel_profile: None,
            mouse_sensitivity: None,
            inner_gap: 5,
            outer_gap: 10,
            border_width: 2,
            smart_borders: false,
            focus_stripe: 0,
            border_active: Color::rgb(0x89b4fa),
            border_inactive: Color::rgb(0x45475a),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Draft {
    settings: Settings,
    startup: Vec<String>,
    contexts: Vec<String>,
    bindings: Vec<(String, Action)>,
    rules: Vec<Rule>,
}

#[derive(Debug)]
pub struct Config {
    pub settings: Settings,
    pub startup: Vec<String>,
    pub contexts: Vec<String>,
    pub bindings: Vec<(Chord, Action)>,
    pub rules: Vec<Rule>,
}

impl Config {
    pub fn parse(source: &str) -> Result<Self> {
        let lua = Lua::new();
        let data = lua.load(include_str!("api.lua")).set_name("lift").eval()?;
        lua.load(source).set_name("init.lua").exec()?;
        let Draft {
            settings,
            startup,
            contexts,
            bindings,
            rules,
        } = lua.from_value(data)?;
        ensure!(!contexts.is_empty(), "declare at least one context");
        let check_command = |cmd: &str| -> Result<()> {
            ensure!(
                !cmd.trim().is_empty() && !cmd.contains('\0'),
                "invalid command"
            );
            Ok(())
        };
        for cmd in &startup {
            check_command(cmd)?;
        }
        let mut names = HashSet::new();
        for name in &contexts {
            ensure!(
                !name.trim().is_empty() && names.insert(name),
                "empty or duplicate context {name:?}"
            );
        }
        let check_context = |name: &String| -> Result<()> {
            ensure!(names.contains(name), "unknown context {name:?}");
            Ok(())
        };
        if let Some(name) = &settings.default_context {
            check_context(name)?;
        }
        if let Some(speed) = settings.mouse_sensitivity {
            ensure!(
                (-1.0..=1.0).contains(&speed),
                "mouse_sensitivity must be between -1 and 1"
            );
        }
        for rule in &rules {
            ensure!(
                rule.app_id.is_some() || rule.title.is_some(),
                "a rule needs app_id or title"
            );
            ensure!(rule.workspace != Some(0), "workspace numbers start at 1");
            if let Some((width, height)) = rule.floating_size {
                ensure!(
                    rule.floating == Some(true),
                    "floating_size requires floating = true"
                );
                ensure!(
                    [width, height].iter().all(|&n| n > 0.0 && n <= 1.0),
                    "floating_size must contain two fractions greater than 0 and at most 1"
                );
            }
            if let Some(name) = &rule.context {
                check_context(name)?;
            }
        }
        let mut seen = HashSet::new();
        let mut checked = Vec::new();
        for (keys, action) in bindings {
            let chord = Chord::parse(&keys).with_context(|| format!("invalid binding {keys:?}"))?;
            ensure!(seen.insert(chord), "duplicate binding {keys:?}");
            match &action {
                Action::Context(name)
                | Action::ToggleContext(name)
                | Action::MoveToContext(name) => check_context(name)?,
                Action::Workspace(0) | Action::ToggleWorkspace(0) | Action::MoveToWorkspace(0) => {
                    bail!("workspace numbers start at 1")
                }
                Action::FocusTile(0) => bail!("tile numbers start at 1"),
                Action::DragMove | Action::DragResize => ensure!(
                    matches!(chord.trigger, Trigger::Button(_)),
                    "dragging requires a mouse button"
                ),
                Action::Resize(_, 0) => bail!("resize step must be positive"),
                Action::Exec(cmd) => check_command(cmd)?,
                _ => {}
            }
            checked.push((chord, action));
        }
        Ok(Self {
            contexts,
            settings,
            startup,
            bindings: checked,
            rules,
        })
    }

    pub fn initial(&self) -> &str {
        self.settings
            .default_context
            .as_deref()
            .unwrap_or(&self.contexts[0])
    }
}

pub fn path() -> Result<PathBuf> {
    let dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("set HOME or XDG_CONFIG_HOME")?;
    Ok(dir.join("lift/init.lua"))
}

pub fn load_and_watch(path: PathBuf) -> Result<(Config, channel::Channel<Config>)> {
    let mut previous = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DEFAULT.to_owned(),
        Err(e) => return Err(e.into()),
    };
    let config = Config::parse(&previous).with_context(|| path.display().to_string())?;
    let (tx, rx) = channel::channel();
    // Read by path so atomic renames and symlink replacements work too. Lua never
    // runs on the Wayland event thread while a session is active.
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(300));
            let Ok(next) = fs::read_to_string(&path) else {
                continue;
            };
            if next == previous {
                continue;
            }
            previous = next;
            match Config::parse(&previous) {
                Ok(config) => {
                    if tx.send(config).is_err() {
                        break;
                    }
                }
                Err(e) => eprintln!("{}: reload rejected: {e:#}", path.display()),
            }
        }
    });
    Ok((config, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_expands_bindings_and_rules() {
        let config = Config::parse(DEFAULT).unwrap();
        assert_eq!(config.initial(), "work");
        assert_eq!(config.settings.mouse_accel_profile, None);
        assert_eq!(config.settings.mouse_sensitivity, None);
        assert_eq!(config.settings.border_active.0[0], 0x89898989);
        assert!(!config.settings.smart_borders);
        assert_eq!(config.settings.focus_stripe, 0);
        assert!(config.bindings.contains(&(
            Chord::parse("shift+super+9").unwrap(),
            Action::MoveToWorkspace(9)
        )));
        assert!(config.bindings.contains(&(
            Chord::parse("Super+Ctrl+h").unwrap(),
            Action::Resize(Direction::Left, 20)
        )));
        assert!(config.rules[0].matches(Some("steam"), None));
        assert!(!config.rules[0].matches(Some("other"), None));
    }

    #[test]
    fn gapless_tiles_can_have_a_lavender_stripe_without_borders() {
        let config = Config::parse(
            r##"local wm = require("lift")
                wm.context("work")
                wm.config({ inner_gap=0, outer_gap=0, border_width=0, smart_borders=true,
                            focus_stripe=2, border_active="#b4befe" })"##,
        )
        .unwrap();
        assert!(config.settings.smart_borders);
        assert_eq!(config.settings.focus_stripe, 2);
        assert_eq!(config.settings.border_active.0, Color::rgb(0xb4befe).0);
    }

    #[test]
    fn mouse_accel_profile_works_without_a_speed_override() {
        for (name, profile) in [
            ("flat", MouseAccelProfile::Flat),
            ("adaptive", MouseAccelProfile::Adaptive),
        ] {
            let config = Config::parse(&format!(
                "local wm=require('lift'); wm.context('a'); wm.config({{mouse_accel_profile='{name}'}})"
            ))
            .unwrap();
            assert_eq!(config.settings.mouse_accel_profile, Some(profile));
            assert_eq!(config.settings.mouse_sensitivity, None);
        }
    }

    #[test]
    fn mouse_sensitivity_accepts_fractional_speeds_and_endpoints() {
        for speed in [-1.0, -0.5, 0.0, 0.25, 1.0] {
            let config = Config::parse(&format!(
                "local wm=require('lift'); wm.context('a'); wm.config({{mouse_sensitivity={speed}}})"
            ))
            .unwrap();
            assert_eq!(config.settings.mouse_sensitivity, Some(speed));
        }
    }

    #[test]
    fn invalid_configurations_fail_before_installation() {
        for line in [
            "wm.context('a')",
            "wm.spawn_once('  ')",
            "wm.config({border_width=-1})",
            "wm.config({smart_borders='yes'})",
            "wm.config({focus_stripe=-1})",
            "wm.config({focus_stripe=1.5})",
            "wm.config({focus_stripe=65536})",
            "wm.config({border_active='123'})",
            "wm.config({mouse_accel_profile='fast'})",
            "wm.config({mouse_accel_profile=true})",
            "wm.config({mouse_sensitivity=-1.01})",
            "wm.config({mouse_sensitivity=1.01})",
            "wm.config({mouse_sensitivity=0/0})",
            "wm.config({mouse_sensitivity=math.huge})",
            "wm.config({mouse_sensitivity='fast'})",
            "wm.config({typo=true})",
            "wm.bind('mod4+q', wm.action.close())",
            "wm.bind('Super+NoSuchKey', wm.action.close())",
            "wm.bind('Super+x', wm.action.context('missing'))",
            "wm.bind('Super+x', wm.action.toggle_context('missing'))",
            "wm.bind('Super+x', wm.action.move_to_context('missing'))",
            "wm.bind('Super+x', wm.action.workspace(0))",
            "wm.bind('Super+x', wm.action.toggle_workspace(0))",
            "wm.bind('Super+x', wm.action.focus_tile(0))",
            "wm.rule({app_id='a', context='missing'})",
            "wm.rule({app_id='a', floating_size={0.5, 0.5}})",
            "wm.rule({app_id='a', floating=true, floating_size={0, 0.5}})",
            "wm.rule({app_id='a', floating=true, floating_size={0.5, 1.5}})",
            "error('oops')",
        ] {
            let base =
                "local wm=require('lift'); wm.context('a'); wm.bind('Super+Q',wm.action.close())";
            assert!(Config::parse(base).is_ok());
            assert!(Config::parse(&format!("{base}; {line}")).is_err(), "{line}");
        }
    }
}
