use std::collections::BTreeMap;

use anyhow::{Result, ensure};

use crate::{
    config::{Action, Config, Direction, Rule},
    layout::{Id, Rect, Tree},
};

#[derive(Clone, Copy, Debug)]
pub struct View {
    pub area: Rect,
    pub gap: i32,
}

#[derive(Default, Debug)]
pub struct Workspace {
    tiles: Option<Tree>,
    floats: BTreeMap<Id, Rect>,
    history: Vec<Id>,
    pub fullscreen: Option<Id>,
}

impl Workspace {
    pub fn focused(&self) -> Option<Id> {
        self.history.last().copied()
    }

    fn take_focused(&mut self) -> Option<(Id, Option<Rect>)> {
        let id = self.focused()?;
        Some((id, self.remove(id)))
    }

    pub fn floating(&self, id: Id) -> bool {
        self.floats.contains_key(&id)
    }

    pub fn focus(&mut self, id: Id) {
        if self.history.contains(&id) && self.fullscreen.is_none_or(|full| full == id) {
            self.history.retain(|&other| other != id);
            self.history.push(id);
        }
    }

    pub fn set_fullscreen(&mut self, id: Id, enabled: bool) {
        if enabled && self.history.contains(&id) {
            self.fullscreen = Some(id);
            self.focus(id);
        } else if self.fullscreen == Some(id) {
            self.fullscreen = None;
        }
    }

    fn insert(&mut self, id: Id, float: Option<Rect>) {
        if let Some(rect) = float {
            self.floats.insert(id, rect);
        } else if let Some(tree) = &mut self.tiles {
            let target = self
                .history
                .iter()
                .rev()
                .find(|k| !self.floats.contains_key(k))
                .unwrap();
            tree.insert(*target, id);
        } else {
            self.tiles = Some(Tree::Leaf(id));
        }
        self.history.push(id);
        self.fullscreen = None;
    }

    fn remove(&mut self, id: Id) -> Option<Rect> {
        self.history.retain(|&other| other != id);
        self.set_fullscreen(id, false);
        let float = self.floats.remove(&id);
        if float.is_none() && self.tiles.as_mut().is_some_and(|tree| tree.remove(id)) {
            self.tiles = None;
        }
        float
    }

    pub fn positions(&self, view: View) -> Vec<(Id, Rect)> {
        let mut positions = Vec::new();
        if let Some(tree) = &self.tiles {
            tree.arrange(view.area, view.gap, &mut positions);
        }
        for id in &self.history {
            if let Some(rect) = self.floats.get(id) {
                positions.push((*id, rect.fit(view.area)));
            }
        }
        positions
    }

    fn neighbor(&self, id: Id, dir: Direction, tiled_only: bool, view: View) -> Option<Id> {
        let positions = self.positions(view);
        let (_, origin) = positions.iter().find(|(k, _)| *k == id)?;
        positions
            .iter()
            .filter(|(k, _)| !tiled_only || !self.floating(*k))
            .filter_map(|(k, rect)| Some((origin.neighbor_score(*rect, dir)?, *k)))
            .min()
            .map(|(_, k)| k)
    }

    pub fn swap_tiles(&mut self, id: Id, other: Id) {
        if !self.floating(id)
            && !self.floating(other)
            && self.history.contains(&id)
            && self.history.contains(&other)
            && let Some(tree) = &mut self.tiles
        {
            tree.swap(id, other);
        }
    }

    pub fn set_float_rect(&mut self, id: Id, rect: Rect, view: View) {
        if let Some(current) = self.floats.get_mut(&id) {
            *current = rect.fit(view.area);
        }
    }

    pub fn resize_tiles(&mut self, id: Id, view: View, dx: i32, dy: i32) {
        if let Some(tree) = &mut self.tiles {
            for (horizontal, delta) in [(true, dx), (false, dy)] {
                if delta != 0 {
                    tree.resize(id, view.area, view.gap, horizontal, delta);
                }
            }
        }
    }

    fn action(&mut self, action: &Action, view: View) {
        let Some(id) = self.focused() else { return };
        if matches!(action, Action::Fullscreen) {
            self.set_fullscreen(id, self.fullscreen != Some(id));
            return;
        }
        if self.fullscreen.is_some() {
            return;
        }
        match *action {
            Action::ToggleFloating => {
                let was_float = self.remove(id).is_some();
                self.insert(id, (!was_float).then(|| view.area.floating(None)));
            }
            Action::Focus(dir) => {
                if let Some(other) = self.neighbor(id, dir, false, view) {
                    self.focus(other);
                }
            }
            Action::FocusTile(number) => {
                if let Some(&(other, _)) = self.positions(view).get(number - 1)
                    && !self.floating(other)
                {
                    self.focus(other);
                }
            }
            Action::Move(dir) => {
                if let Some(rect) = self.floats.get_mut(&id) {
                    let (dx, dy) = offset(dir, 40);
                    rect.x += dx;
                    rect.y += dy;
                    *rect = rect.fit(view.area);
                } else if let Some(other) = self.neighbor(id, dir, true, view) {
                    self.swap_tiles(id, other);
                }
            }
            Action::Resize(dir, px) => {
                let (dx, dy) = offset(dir, i32::from(px));
                if let Some(rect) = self.floats.get_mut(&id) {
                    rect.w = (rect.w + dx).max(32);
                    rect.h = (rect.h + dy).max(32);
                    *rect = rect.fit(view.area);
                } else {
                    self.resize_tiles(id, view, dx, dy);
                }
            }
            _ => {}
        }
    }
}

fn offset(direction: Direction, pixels: i32) -> (i32, i32) {
    match direction {
        Direction::Left => (-pixels, 0),
        Direction::Right => (pixels, 0),
        Direction::Up => (0, -pixels),
        Direction::Down => (0, pixels),
    }
}

#[derive(Debug)]
struct Context {
    current: u32,
    previous: Option<u32>,
    workspaces: BTreeMap<u32, Workspace>,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            current: 1,
            previous: None,
            workspaces: BTreeMap::from([(1, Workspace::default())]),
        }
    }
}

impl Context {
    fn active_mut(&mut self) -> &mut Workspace {
        self.workspaces.get_mut(&self.current).unwrap()
    }

    fn select(&mut self, number: u32) {
        if self.current == number {
            return;
        }
        self.previous = Some(self.current);
        self.current = number;
        self.workspaces.entry(number).or_default();
        self.prune();
    }

    fn prune(&mut self) {
        self.workspaces
            .retain(|n, w| *n == self.current || !w.history.is_empty());
    }
}

pub struct Desktop {
    contexts: BTreeMap<String, Context>,
    current: String,
    previous: Option<String>,
}

impl Desktop {
    pub fn new(config: &Config) -> Self {
        Self {
            contexts: config
                .contexts
                .iter()
                .map(|name| (name.clone(), Context::default()))
                .collect(),
            current: config.initial().to_owned(),
            previous: None,
        }
    }

    pub fn reconfigure(&mut self, config: &Config) -> Result<()> {
        for (name, context) in &self.contexts {
            ensure!(
                config.contexts.contains(name)
                    || context.workspaces.values().all(|w| w.history.is_empty()),
                "cannot remove occupied context {name:?}"
            );
        }
        self.contexts
            .retain(|name, _| config.contexts.contains(name));
        for name in &config.contexts {
            self.contexts.entry(name.clone()).or_default();
        }
        if !self.contexts.contains_key(&self.current) {
            self.current = config.initial().to_owned();
            self.previous = None;
        } else if let Some(name) = &self.previous
            && !self.contexts.contains_key(name)
        {
            self.previous = None;
        }
        Ok(())
    }

    fn select_context(&mut self, name: &str) {
        if name != self.current && self.contexts.contains_key(name) {
            self.previous = Some(std::mem::replace(&mut self.current, name.to_owned()));
        }
    }

    pub fn active(&self) -> &Workspace {
        let context = &self.contexts[&self.current];
        &context.workspaces[&context.current]
    }

    pub fn active_mut(&mut self) -> &mut Workspace {
        self.contexts.get_mut(&self.current).unwrap().active_mut()
    }

    fn location(&self, id: Id) -> Option<(String, u32)> {
        for (name, context) in &self.contexts {
            for (number, workspace) in &context.workspaces {
                if workspace.history.contains(&id) {
                    return Some((name.clone(), *number));
                }
            }
        }
        None
    }

    pub fn open(&mut self, id: Id, rule: Option<&Rule>, parent: Option<Id>, view: View) {
        let destination = rule.and_then(|rule| rule.context.as_ref());
        if let Some((name, number)) = parent.and_then(|id| self.location(id)) {
            self.contexts.get_mut(&name).unwrap().select(number);
            self.select_context(destination.unwrap_or(&name));
        } else if let Some(name) = destination {
            self.select_context(name);
        }
        if let Some(number) = rule.and_then(|rule| rule.workspace) {
            self.contexts.get_mut(&self.current).unwrap().select(number);
        }
        let float = rule
            .and_then(|rule| rule.floating)
            .unwrap_or(parent.is_some());
        let size = rule.and_then(|rule| rule.floating_size);
        self.active_mut()
            .insert(id, float.then(|| view.area.floating(size)));
    }

    pub fn close(&mut self, id: Id) {
        if let Some((name, number)) = self.location(id) {
            let context = self.contexts.get_mut(&name).unwrap();
            context.workspaces.get_mut(&number).unwrap().remove(id);
            context.prune();
        }
    }

    pub fn action(&mut self, action: &Action, view: View) {
        let context = self.contexts.get_mut(&self.current).unwrap();
        match action {
            Action::Context(name) => self.select_context(name),
            Action::ToggleContext(name) if *name != self.current => self.select_context(name),
            Action::ToggleContext(_) | Action::PreviousContext => {
                if let Some(previous) = &mut self.previous {
                    std::mem::swap(&mut self.current, previous);
                }
            }
            Action::Workspace(n) => context.select(*n),
            Action::ToggleWorkspace(n) if *n != context.current => context.select(*n),
            Action::ToggleWorkspace(_) | Action::PreviousWorkspace => {
                if let Some(previous) = context.previous {
                    context.select(previous);
                }
            }
            Action::MoveToContext(name) => {
                if *name != self.current
                    && self.contexts.contains_key(name)
                    && let Some((id, float)) = self.active_mut().take_focused()
                {
                    self.select_context(name);
                    self.active_mut().insert(id, float);
                }
            }
            Action::MoveToWorkspace(n) => {
                if *n != context.current
                    && let Some((id, float)) = context.active_mut().take_focused()
                {
                    context.select(*n);
                    context.active_mut().insert(id, float);
                }
            }
            _ => self.active_mut().action(action, view),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT;

    const VIEW: View = View {
        area: Rect {
            x: 0,
            y: 0,
            w: 1200,
            h: 800,
        },
        gap: 6,
    };

    fn desktop() -> Desktop {
        Desktop::new(&Config::parse(DEFAULT).unwrap())
    }

    #[test]
    fn contexts_restore_layout_focus_and_empty_workspace() {
        let mut d = desktop();
        d.action(&Action::Workspace(2), VIEW);
        d.open(1, None, None, VIEW);
        d.open(2, None, None, VIEW);
        d.action(&Action::Focus(Direction::Left), VIEW);
        d.action(&Action::Resize(Direction::Right, 30), VIEW);
        let before = d.active().positions(VIEW);
        d.action(&Action::Context("gaming".into()), VIEW);
        d.action(&Action::Workspace(5), VIEW);
        d.action(&Action::Context("work".into()), VIEW);
        assert_eq!(d.active().focused(), Some(1));
        assert_eq!(d.active().positions(VIEW), before);
        d.action(&Action::Context("gaming".into()), VIEW);
        assert_eq!(d.contexts["gaming"].current, 5);
        assert_eq!(d.active().focused(), None);
    }

    #[test]
    fn context_shortcuts_toggle_between_the_last_two_distinct_contexts() {
        let mut d = desktop();
        let work = Action::ToggleContext("work".into());
        d.action(&work, VIEW);
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");

        d.action(&Action::Context("personal".into()), VIEW);
        d.action(&Action::ToggleContext("gaming".into()), VIEW);
        d.action(&Action::Workspace(5), VIEW);
        d.action(&work, VIEW);
        d.action(&Action::Context("work".into()), VIEW);
        assert_eq!(d.current, "work");
        d.action(&work, VIEW);
        assert_eq!(d.current, "gaming");
        assert_eq!(d.contexts["gaming"].current, 5);
        d.action(&work, VIEW);
        assert_eq!(d.current, "work");
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "gaming");
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");
    }

    #[test]
    fn opening_a_window_remembers_only_the_context_it_switched_from() {
        let mut d = desktop();
        let config = Config::parse(DEFAULT).unwrap();
        d.open(1, None, None, VIEW);
        d.action(&Action::Context("personal".into()), VIEW);
        d.open(2, Some(&config.rules[0]), Some(1), VIEW);
        assert_eq!(d.current, "gaming");
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "personal");
        d.open(3, None, Some(1), VIEW);
        assert_eq!(d.current, "work");
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "personal");
    }

    #[test]
    fn reload_keeps_context_history_only_while_both_contexts_exist() {
        let mut d = desktop();
        d.action(&Action::Context("gaming".into()), VIEW);
        d.reconfigure(&Config::parse(DEFAULT).unwrap()).unwrap();
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");

        let work = Config::parse("require('lift').context('work')").unwrap();
        d.reconfigure(&work).unwrap();
        d.reconfigure(&Config::parse(DEFAULT).unwrap()).unwrap();
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");

        d.action(&Action::Context("gaming".into()), VIEW);
        d.reconfigure(&work).unwrap();
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");
        assert!(d.previous.is_none());
    }

    #[test]
    fn previous_workspace_is_local_to_each_context_and_survives_pruning() {
        let mut d = desktop();
        d.action(&Action::PreviousWorkspace, VIEW);
        assert_eq!(d.contexts["work"].current, 1);
        d.action(&Action::ToggleWorkspace(2), VIEW);
        d.action(&Action::Workspace(2), VIEW);
        d.action(&Action::Context("gaming".into()), VIEW);
        d.action(&Action::Workspace(5), VIEW);
        d.action(&Action::Workspace(3), VIEW);
        d.action(&Action::Context("work".into()), VIEW);
        d.action(&Action::ToggleWorkspace(2), VIEW);
        assert_eq!(d.contexts["work"].current, 1);
        d.action(&Action::PreviousWorkspace, VIEW);
        assert_eq!(d.contexts["work"].current, 2);
        d.action(&Action::Context("gaming".into()), VIEW);
        d.action(&Action::PreviousWorkspace, VIEW);
        assert_eq!(d.contexts["gaming"].current, 5);
        assert!(d.active().focused().is_none());
    }

    #[test]
    fn tile_numbers_follow_the_layout_and_skip_floating_windows() {
        let mut d = desktop();
        d.open(1, None, None, VIEW);
        d.open(2, None, None, VIEW);
        d.active_mut().swap_tiles(1, 2);
        d.open(3, None, Some(1), VIEW);
        for (number, expected) in [(1, 2), (2, 1), (3, 1), (9, 1)] {
            d.action(&Action::FocusTile(number), VIEW);
            assert_eq!(d.active().focused(), Some(expected));
        }
    }

    #[test]
    fn floating_rule_sizes_and_centers_the_new_window() {
        let config = Config::parse(
            "local wm = require('lift')
             wm.context('main')
             wm.rule({app_id='dropdown', floating=true, floating_size={0.75, 0.5}})",
        )
        .unwrap();
        let mut d = Desktop::new(&config);
        d.open(1, Some(&config.rules[0]), None, VIEW);
        assert_eq!(
            d.active().positions(VIEW),
            [(
                1,
                Rect {
                    x: 150,
                    y: 200,
                    w: 900,
                    h: 400
                }
            )]
        );
    }

    #[test]
    fn workspace_moves_follow_the_window_within_its_context() {
        let mut d = desktop();
        let config = Config::parse(DEFAULT).unwrap();
        d.action(&Action::Workspace(3), VIEW);
        d.open(1, None, None, VIEW);
        d.open(2, Some(&config.rules[0]), None, VIEW);
        assert_eq!(d.current, "gaming");
        d.action(&Action::ToggleFloating, VIEW);
        d.action(&Action::MoveToWorkspace(3), VIEW);
        assert_eq!(d.current, "gaming");
        assert_eq!(d.contexts["gaming"].current, 3);
        assert_eq!(d.active().focused(), Some(2));
        assert!(d.active().floating(2));
        d.action(&Action::PreviousWorkspace, VIEW);
        assert_eq!(d.contexts["gaming"].current, 1);
        assert_eq!(d.active().focused(), None);
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.active().focused(), Some(1));
        d.close(2);
        assert_eq!(d.location(2), None);
    }

    #[test]
    fn context_moves_follow_the_window_to_the_remembered_workspace() {
        let mut d = desktop();
        d.action(&Action::Context("gaming".into()), VIEW);
        d.action(&Action::Workspace(5), VIEW);
        d.open(1, None, None, VIEW);
        d.action(&Action::Context("work".into()), VIEW);
        d.action(&Action::Workspace(3), VIEW);
        d.open(2, None, None, VIEW);
        d.open(3, None, None, VIEW);
        d.action(&Action::ToggleFloating, VIEW);
        let rect = d.active().floats[&3];
        d.action(&Action::MoveToContext("gaming".into()), VIEW);
        assert_eq!(d.current, "gaming");
        assert_eq!(d.contexts["gaming"].current, 5);
        assert_eq!(d.active().focused(), Some(3));
        assert_eq!(d.active().floats[&3], rect);
        d.action(&Action::PreviousContext, VIEW);
        assert_eq!(d.current, "work");
        assert_eq!(d.contexts["work"].current, 3);
        assert_eq!(d.active().focused(), Some(2));
        d.action(&Action::PreviousContext, VIEW);
        d.action(&Action::PreviousWorkspace, VIEW);
        assert_eq!(d.contexts["gaming"].current, 1);
        d.action(&Action::PreviousWorkspace, VIEW);
        d.close(3);
        assert_eq!(d.active().focused(), Some(1));
    }

    #[test]
    fn moves_ignore_empty_sources_and_current_or_unknown_destinations() {
        let mut d = desktop();
        d.action(&Action::MoveToContext("gaming".into()), VIEW);
        d.action(&Action::MoveToWorkspace(2), VIEW);
        assert_eq!(d.current, "work");
        assert_eq!(d.contexts["work"].current, 1);
        d.open(1, None, None, VIEW);
        d.action(&Action::Fullscreen, VIEW);
        for action in [
            Action::MoveToWorkspace(1),
            Action::MoveToContext("work".into()),
            Action::MoveToContext("missing".into()),
        ] {
            d.action(&action, VIEW);
            assert_eq!(d.active().fullscreen, Some(1));
            assert_eq!(d.active().focused(), Some(1));
        }
    }

    #[test]
    fn reloading_cannot_orphan_windows() {
        let mut d = desktop();
        d.open(1, None, None, VIEW);
        let changed = Config::parse("require('lift').context('renamed')").unwrap();
        assert!(d.reconfigure(&changed).is_err());
        assert_eq!(d.active().focused(), Some(1));
        d.close(1);
        d.reconfigure(&changed).unwrap();
        assert_eq!(d.current, "renamed");
    }

    #[test]
    fn fullscreen_and_floating_preserve_tiles_and_focus() {
        let mut d = desktop();
        d.open(1, None, None, VIEW);
        d.open(2, None, None, VIEW);
        d.action(&Action::Move(Direction::Left), VIEW);
        assert_eq!(d.active().positions(VIEW)[0].0, 2);
        d.action(&Action::Fullscreen, VIEW);
        d.active_mut().focus(1);
        assert_eq!(d.active().focused(), Some(2));
        d.action(&Action::Fullscreen, VIEW);
        d.action(&Action::ToggleFloating, VIEW);
        assert_eq!(d.active().positions(VIEW)[0], (1, VIEW.area));
        d.close(2);
        assert_eq!(d.active().focused(), Some(1));
    }
}
