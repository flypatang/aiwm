//! Window management policy, independent of Wayland.
//!
//! The river layer feeds protocol events into [`Model`] and, at the start of
//! each manage or render sequence, asks it for the commands to send. Keeping
//! the policy here means it can be unit-tested without a compositor.

use aiwm_config::layout::{arrange, Rect};
use aiwm_config::{Action, Config, KeyBinding, LayoutKind};
use std::collections::HashMap;

/// Window and output ids are the Wayland protocol ids of their objects.
pub type WinId = u32;
pub type OutId = u32;

/// Commands for a manage sequence (window management state).
#[derive(Debug, Clone, PartialEq)]
pub enum ManageCmd {
    ProposeDimensions(WinId, u32, u32),
    SetTiled(WinId, bool),
    UseSsd(WinId),
    Focus(WinId),
    ClearFocus,
    Close(WinId),
    Fullscreen(WinId, OutId),
    ExitFullscreen(WinId),
    Spawn(String),
    /// Key bindings in the config changed; recreate them.
    RebindKeys,
    ExitSession,
    Notice(String),
}

/// Commands for a render sequence (rendering state).
#[derive(Debug, Clone, PartialEq)]
pub enum RenderCmd {
    Show(WinId),
    Hide(WinId),
    SetPosition(WinId, i32, i32),
    /// Border width and premultiplied RGBA.
    SetBorders(WinId, u32, [u32; 4]),
    PlaceTop(WinId),
}

#[derive(Debug)]
struct Window {
    app_id: Option<String>,
    has_parent: bool,
    csd_only: bool,
    /// Rules and initial placement have been applied.
    managed: bool,
    workspace: u32,
    floating: bool,
    fullscreen: bool,
    fullscreen_request: Option<bool>,
    ssd_sent: bool,
    dims: Option<(u32, u32)>,
    proposed: Option<(u32, u32)>,
    tiled_sent: Option<bool>,
    /// Content position computed by the tiling layout.
    tile_pos: Option<(i32, i32)>,
    float_pos: Option<(i32, i32)>,
    /// New windows are shown until explicitly hidden.
    shown: bool,
}

impl Window {
    fn new() -> Self {
        Window {
            app_id: None,
            has_parent: false,
            csd_only: false,
            managed: false,
            workspace: 1,
            floating: false,
            fullscreen: false,
            fullscreen_request: None,
            ssd_sent: false,
            dims: None,
            proposed: None,
            tiled_sent: None,
            tile_pos: None,
            float_pos: None,
            shown: true,
        }
    }
}

#[derive(Debug)]
pub struct Model {
    windows: HashMap<WinId, Window>,
    /// Tiling order; the first tiled windows form the main area.
    order: Vec<WinId>,
    /// Most recently focused first, used to pick focus after a change.
    history: Vec<WinId>,
    focused: Option<WinId>,
    focus_sent: Option<Option<WinId>>,
    outputs: Vec<(OutId, Rect)>,
    workspace: u32,
    pending: Vec<Action>,
    bound: Option<Vec<KeyBinding>>,
}

impl Default for Model {
    fn default() -> Self {
        Model {
            windows: HashMap::new(),
            order: Vec::new(),
            history: Vec::new(),
            focused: None,
            focus_sent: None,
            outputs: Vec::new(),
            workspace: 1,
            pending: Vec::new(),
            bound: None,
        }
    }
}

/// Parses `#rrggbb` or `#rrggbbaa` into premultiplied 32-bit RGBA.
pub fn rgba(color: &str) -> [u32; 4] {
    let hex = color.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255);
    let a = if hex.len() == 8 { byte(6) } else { 255 };
    let premul = |c: u8| (c as u32 * a as u32 / 255) * 0x0101_0101;
    [premul(byte(0)), premul(byte(2)), premul(byte(4)), a as u32 * 0x0101_0101]
}

impl Model {
    // ----- Events from the compositor -----

    pub fn add_window(&mut self, id: WinId) {
        self.windows.insert(id, Window::new());
        self.order.push(id);
    }

    pub fn remove_window(&mut self, id: WinId) {
        self.windows.remove(&id);
        self.order.retain(|w| *w != id);
        self.history.retain(|w| *w != id);
        if self.focused == Some(id) {
            self.focused = None;
        }
    }

    pub fn set_app_id(&mut self, id: WinId, app_id: Option<String>) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.app_id = app_id;
        }
    }

    pub fn set_has_parent(&mut self, id: WinId, has_parent: bool) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.has_parent = has_parent;
        }
    }

    pub fn set_csd_only(&mut self, id: WinId, csd_only: bool) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.csd_only = csd_only;
        }
    }

    pub fn set_dimensions(&mut self, id: WinId, width: u32, height: u32) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.dims = Some((width, height));
        }
    }

    pub fn request_fullscreen(&mut self, id: WinId, on: bool) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.fullscreen_request = Some(on);
        }
    }

    /// The user clicked or otherwise interacted with a window.
    pub fn interacted(&mut self, id: WinId) {
        if self.windows.get(&id).is_some_and(|w| w.workspace == self.workspace) {
            self.focus(id);
        }
    }

    pub fn add_output(&mut self, id: OutId) {
        self.outputs.push((id, Rect { x: 0, y: 0, width: 0, height: 0 }));
    }

    pub fn remove_output(&mut self, id: OutId) {
        self.outputs.retain(|(o, _)| *o != id);
    }

    pub fn set_output_position(&mut self, id: OutId, x: i32, y: i32) {
        if let Some((_, r)) = self.outputs.iter_mut().find(|(o, _)| *o == id) {
            (r.x, r.y) = (x, y);
        }
    }

    pub fn set_output_dimensions(&mut self, id: OutId, width: u32, height: u32) {
        if let Some((_, r)) = self.outputs.iter_mut().find(|(o, _)| *o == id) {
            (r.width, r.height) = (width, height);
        }
    }

    pub fn key_pressed(&mut self, action: Action) {
        self.pending.push(action);
    }

    // ----- Queries -----

    #[cfg(test)]
    pub fn focused(&self) -> Option<WinId> {
        self.focused
    }

    /// Windows aiwm currently manages are tiled on the first output; other
    /// outputs are left empty for now.
    fn primary_output(&self) -> Option<(OutId, Rect)> {
        self.outputs.iter().copied().find(|(_, r)| r.width > 0 && r.height > 0)
    }

    fn on_current(&self, id: &WinId) -> bool {
        self.windows.get(id).is_some_and(|w| w.managed && w.workspace == self.workspace)
    }

    fn is_floating(w: &Window, config: &Config) -> bool {
        w.floating || config.layout.kind == LayoutKind::Floating
    }

    fn tiled_on_current(&self, config: &Config) -> Vec<WinId> {
        self.order
            .iter()
            .copied()
            .filter(|id| self.on_current(id))
            .filter(|id| {
                let w = &self.windows[id];
                !Self::is_floating(w, config) && !w.fullscreen
            })
            .collect()
    }

    // ----- Focus helpers -----

    fn focus(&mut self, id: WinId) {
        self.focused = Some(id);
        self.history.retain(|w| *w != id);
        self.history.insert(0, id);
    }

    /// Focuses the most recently focused window on the current workspace.
    fn refocus(&mut self) {
        match self.history.iter().copied().find(|id| self.on_current(id)) {
            Some(id) => self.focus(id),
            None => self.focused = None,
        }
    }

    fn cycle_focus(&mut self, forward: bool) {
        let visible: Vec<WinId> =
            self.order.iter().copied().filter(|id| self.on_current(id)).collect();
        if visible.is_empty() {
            return;
        }
        let next = match self.focused.and_then(|f| visible.iter().position(|w| *w == f)) {
            Some(i) if forward => (i + 1) % visible.len(),
            Some(i) => (i + visible.len() - 1) % visible.len(),
            None => 0,
        };
        self.focus(visible[next]);
    }

    fn swap_order(&mut self, a: WinId, b: WinId) {
        let ia = self.order.iter().position(|w| *w == a);
        let ib = self.order.iter().position(|w| *w == b);
        if let (Some(ia), Some(ib)) = (ia, ib) {
            self.order.swap(ia, ib);
        }
    }

    // ----- Sequences -----

    fn run_action(&mut self, action: Action, config: &Config, out: &mut Vec<ManageCmd>) {
        match action {
            Action::Spawn { command } => out.push(ManageCmd::Spawn(command)),
            Action::CloseWindow => out.extend(self.focused.map(ManageCmd::Close)),
            Action::FocusNext => self.cycle_focus(true),
            Action::FocusPrevious => self.cycle_focus(false),
            Action::SwapMain => {
                let tiled = self.tiled_on_current(config);
                let Some(f) = self.focused else { return };
                match tiled.iter().position(|w| *w == f) {
                    Some(0) if tiled.len() > 1 => {
                        self.swap_order(tiled[0], tiled[1]);
                        self.focus(tiled[1]);
                    }
                    Some(i) if i > 0 => self.swap_order(tiled[0], f),
                    _ => {}
                }
            }
            Action::ToggleFloating => {
                if let Some(w) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
                    w.floating = !w.floating;
                    w.float_pos = None;
                }
            }
            Action::Workspace { index } => {
                if index != self.workspace {
                    self.workspace = index;
                    self.refocus();
                }
            }
            Action::MoveToWorkspace { index } => {
                let current = self.workspace;
                if let Some(w) = self.focused.and_then(|f| self.windows.get_mut(&f)) {
                    if index != current {
                        w.workspace = index;
                        self.refocus();
                    }
                }
            }
            Action::AskAi => out.push(ManageCmd::Notice(
                "the Super+A prompt is not implemented yet; use `aiwmctl ask`".into(),
            )),
            Action::ExitSession => out.push(ManageCmd::ExitSession),
        }
    }

    /// Called on `manage_start`. Returns the window management requests to
    /// make before `manage_finish`.
    pub fn manage(&mut self, config: &Config) -> Vec<ManageCmd> {
        let mut out = Vec::new();
        if self.bound.as_ref() != Some(&config.bindings) {
            self.bound = Some(config.bindings.clone());
            out.push(ManageCmd::RebindKeys);
        }

        // Place new windows, applying window rules.
        for id in self.order.clone() {
            let current = self.workspace;
            let w = self.windows.get_mut(&id).unwrap();
            if !w.managed {
                w.managed = true;
                w.workspace = current;
                w.floating = w.has_parent;
                let rule = config.rules.iter().find(|r| {
                    w.app_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&r.app_id))
                });
                if let Some(rule) = rule {
                    w.workspace = rule.workspace.unwrap_or(current);
                    w.floating = rule.floating.unwrap_or(w.floating);
                }
                if w.workspace == current {
                    self.focus(id);
                }
            }
            let w = self.windows.get_mut(&id).unwrap();
            if !w.csd_only && !w.ssd_sent {
                w.ssd_sent = true;
                out.push(ManageCmd::UseSsd(id));
            }
        }

        for action in std::mem::take(&mut self.pending) {
            self.run_action(action, config, &mut out);
        }

        let primary = self.primary_output();
        for id in self.order.clone() {
            let w = self.windows.get_mut(&id).unwrap();
            match (w.fullscreen_request.take(), primary) {
                (Some(true), Some((output, _))) if !w.fullscreen => {
                    w.fullscreen = true;
                    out.push(ManageCmd::Fullscreen(id, output));
                }
                (Some(false), _) if w.fullscreen => {
                    w.fullscreen = false;
                    w.proposed = None;
                    out.push(ManageCmd::ExitFullscreen(id));
                }
                _ => {}
            }
        }

        if !self.focused.is_some_and(|f| self.on_current(&f)) {
            self.refocus();
        }

        self.layout(config, &mut out);

        if self.focus_sent != Some(self.focused) {
            self.focus_sent = Some(self.focused);
            out.push(self.focused.map_or(ManageCmd::ClearFocus, ManageCmd::Focus));
        }
        out
    }

    fn layout(&mut self, config: &Config, out: &mut Vec<ManageCmd>) {
        let Some((_, area)) = self.primary_output() else { return };
        let bw = config.appearance.border_width;
        let tiled = self.tiled_on_current(config);
        let rects = arrange(area, tiled.len(), &config.layout).unwrap_or_default();
        for (id, slot) in tiled.iter().zip(rects) {
            let w = self.windows.get_mut(id).unwrap();
            // Borders are drawn outside the content, so shrink the slot.
            let size = (
                slot.width.saturating_sub(2 * bw).max(1),
                slot.height.saturating_sub(2 * bw).max(1),
            );
            if w.proposed != Some(size) {
                w.proposed = Some(size);
                out.push(ManageCmd::ProposeDimensions(*id, size.0, size.1));
            }
            w.tile_pos = Some((slot.x + bw as i32, slot.y + bw as i32));
            if w.tiled_sent != Some(true) {
                w.tiled_sent = Some(true);
                out.push(ManageCmd::SetTiled(*id, true));
            }
        }
        for id in self.order.clone() {
            if !self.on_current(&id) || tiled.contains(&id) {
                continue;
            }
            let w = self.windows.get_mut(&id).unwrap();
            if w.fullscreen {
                continue;
            }
            // A window is only displayed once dimensions were proposed; zero
            // lets a floating window choose its own size.
            if w.proposed.is_none() {
                w.proposed = Some((0, 0));
                out.push(ManageCmd::ProposeDimensions(id, 0, 0));
            }
            if w.tiled_sent != Some(false) {
                w.tiled_sent = Some(false);
                out.push(ManageCmd::SetTiled(id, false));
            }
        }
    }

    /// Called on `render_start` (window dimensions are known by then).
    pub fn render(&mut self, config: &Config) -> Vec<RenderCmd> {
        let mut out = Vec::new();
        let area = self.primary_output().map(|(_, r)| r);
        let bw = config.appearance.border_width;
        let (mut tiled, mut floating, mut fullscreen) = (Vec::new(), Vec::new(), Vec::new());
        for id in self.order.clone() {
            let visible = self.on_current(&id);
            let focused = self.focused == Some(id);
            let w = self.windows.get_mut(&id).unwrap();
            if visible != w.shown {
                w.shown = visible;
                out.push(if visible { RenderCmd::Show(id) } else { RenderCmd::Hide(id) });
            }
            if !visible {
                continue;
            }
            if w.fullscreen {
                fullscreen.push(id);
                continue;
            }
            let floats = Self::is_floating(w, config);
            if floats {
                if let (None, Some((ww, wh)), Some(a)) = (w.float_pos, w.dims, area) {
                    w.float_pos = Some((
                        a.x + (a.width as i32 - ww as i32) / 2,
                        a.y + (a.height as i32 - wh as i32) / 2,
                    ));
                }
                out.extend(w.float_pos.map(|(x, y)| RenderCmd::SetPosition(id, x, y)));
                floating.push(id);
            } else {
                out.extend(w.tile_pos.map(|(x, y)| RenderCmd::SetPosition(id, x, y)));
                tiled.push(id);
            }
            let color = if focused {
                &config.appearance.border_focused
            } else {
                &config.appearance.border_unfocused
            };
            out.push(RenderCmd::SetBorders(id, bw, rgba(color)));
        }
        // Stacking: tiled, then the focused tiled window (matters in monocle),
        // then floating with the focused one on top, then fullscreen.
        let focus_last = |v: &mut Vec<WinId>| {
            if let Some(i) = self.focused.and_then(|f| v.iter().position(|w| *w == f)) {
                let f = v.remove(i);
                v.push(f);
            }
        };
        focus_last(&mut tiled);
        focus_last(&mut floating);
        out.extend(tiled.into_iter().chain(floating).chain(fullscreen).map(RenderCmd::PlaceTop));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aiwm_config::WindowRule;

    fn setup() -> (Model, Config) {
        let mut m = Model::default();
        m.add_output(100);
        m.set_output_dimensions(100, 1000, 600);
        let mut c = Config::default();
        c.layout.gaps = 0;
        c.appearance.border_width = 0;
        (m, c)
    }

    fn proposals(cmds: &[ManageCmd]) -> Vec<(WinId, u32, u32)> {
        cmds.iter()
            .filter_map(|c| match c {
                ManageCmd::ProposeDimensions(id, w, h) => Some((*id, *w, *h)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn first_manage_binds_keys_once() {
        let (mut m, c) = setup();
        assert!(m.manage(&c).contains(&ManageCmd::RebindKeys));
        assert!(!m.manage(&c).contains(&ManageCmd::RebindKeys));
    }

    #[test]
    fn tiles_new_windows_and_focuses_newest() {
        let (mut m, c) = setup();
        m.add_window(1);
        let cmds = m.manage(&c);
        assert_eq!(proposals(&cmds), vec![(1, 1000, 600)]);
        assert!(cmds.contains(&ManageCmd::Focus(1)));
        m.add_window(2);
        let cmds = m.manage(&c);
        assert_eq!(proposals(&cmds), vec![(1, 550, 600), (2, 450, 600)]);
        assert!(cmds.contains(&ManageCmd::Focus(2)));
        let r = m.render(&c);
        assert!(r.contains(&RenderCmd::SetPosition(2, 550, 0)));
    }

    #[test]
    fn borders_shrink_content() {
        let (mut m, mut c) = setup();
        c.appearance.border_width = 2;
        m.add_window(1);
        assert_eq!(proposals(&m.manage(&c)), vec![(1, 996, 596)]);
        assert!(m.render(&c).contains(&RenderCmd::SetPosition(1, 2, 2)));
    }

    #[test]
    fn closing_refocuses_previous() {
        let (mut m, c) = setup();
        m.add_window(1);
        m.manage(&c);
        m.add_window(2);
        m.manage(&c);
        m.remove_window(2);
        let cmds = m.manage(&c);
        assert!(cmds.contains(&ManageCmd::Focus(1)));
        assert_eq!(proposals(&cmds), vec![(1, 1000, 600)]);
    }

    #[test]
    fn workspaces_hide_and_show() {
        let (mut m, c) = setup();
        m.add_window(1);
        m.manage(&c);
        m.render(&c);
        m.key_pressed(Action::Workspace { index: 2 });
        assert!(m.manage(&c).contains(&ManageCmd::ClearFocus));
        assert!(m.render(&c).contains(&RenderCmd::Hide(1)));
        m.key_pressed(Action::Workspace { index: 1 });
        assert!(m.manage(&c).contains(&ManageCmd::Focus(1)));
        assert!(m.render(&c).contains(&RenderCmd::Show(1)));
    }

    #[test]
    fn move_to_workspace_and_rules() {
        let (mut m, mut c) = setup();
        c.rules.push(WindowRule { app_id: "Firefox".into(), workspace: Some(3), floating: None });
        m.add_window(1);
        m.set_app_id(1, Some("firefox".into()));
        m.add_window(2);
        m.manage(&c);
        assert_eq!(m.focused(), Some(2), "window sent to workspace 3 must not take focus");
        m.render(&c);
        m.key_pressed(Action::MoveToWorkspace { index: 3 });
        m.manage(&c);
        assert!(m.render(&c).contains(&RenderCmd::Hide(2)));
        m.key_pressed(Action::Workspace { index: 3 });
        let cmds = m.manage(&c);
        assert_eq!(proposals(&cmds).len(), 2, "both windows now tile on workspace 3");
    }

    #[test]
    fn dialogs_float_centered() {
        let (mut m, c) = setup();
        m.add_window(1);
        m.set_has_parent(1, true);
        let cmds = m.manage(&c);
        assert_eq!(proposals(&cmds), vec![(1, 0, 0)]);
        assert!(cmds.contains(&ManageCmd::SetTiled(1, false)));
        m.set_dimensions(1, 200, 100);
        assert!(m.render(&c).contains(&RenderCmd::SetPosition(1, 400, 250)));
    }

    #[test]
    fn swap_main_and_focus_cycle() {
        let (mut m, c) = setup();
        for id in 1..=3 {
            m.add_window(id);
        }
        m.manage(&c);
        assert_eq!(m.focused(), Some(3));
        m.key_pressed(Action::SwapMain);
        let cmds = m.manage(&c);
        assert_eq!(proposals(&cmds)[0], (3, 550, 600), "3 is now main");
        m.key_pressed(Action::FocusNext);
        m.manage(&c);
        assert_eq!(m.focused(), Some(2));
        m.key_pressed(Action::FocusPrevious);
        m.key_pressed(Action::FocusPrevious);
        m.manage(&c);
        assert_eq!(m.focused(), Some(1));
    }

    #[test]
    fn fullscreen_roundtrip() {
        let (mut m, c) = setup();
        m.add_window(1);
        m.add_window(2);
        m.manage(&c);
        m.request_fullscreen(1, true);
        let cmds = m.manage(&c);
        assert!(cmds.contains(&ManageCmd::Fullscreen(1, 100)));
        assert_eq!(proposals(&cmds), vec![(2, 1000, 600)]);
        m.request_fullscreen(1, false);
        let cmds = m.manage(&c);
        assert!(cmds.contains(&ManageCmd::ExitFullscreen(1)));
        assert_eq!(proposals(&cmds), vec![(1, 550, 600), (2, 450, 600)]);
    }

    #[test]
    fn rgba_premultiplies() {
        assert_eq!(rgba("#ff0000"), [0xffff_ffff, 0, 0, 0xffff_ffff]);
        assert_eq!(rgba("#ffffff00"), [0, 0, 0, 0]);
    }
}
