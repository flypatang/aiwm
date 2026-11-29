//! The river-window-management-v1 client: translates protocol events into
//! [`Model`] calls and the model's commands into protocol requests.

use crate::ipc;
use crate::protocol::wm::river_node_v1::RiverNodeV1;
use crate::protocol::wm::river_output_v1::{self, RiverOutputV1};
use crate::protocol::wm::river_seat_v1::{self, RiverSeatV1};
use crate::protocol::wm::river_window_manager_v1::{self, RiverWindowManagerV1};
use crate::protocol::wm::river_window_v1::{self, DecorationHint, Edges, RiverWindowV1};
use crate::protocol::xkb::river_xkb_binding_v1::{self, RiverXkbBindingV1};
use crate::protocol::xkb::river_xkb_bindings_v1::RiverXkbBindingsV1;
use crate::wm::{ManageCmd, Model, OutId, RenderCmd, WinId};
use aiwm_config::keys::KeyCombo;
use aiwm_config::{Action, History};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use std::collections::HashMap;
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{
    event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};

const ALL_EDGES: u32 = 1 | 2 | 4 | 8;

struct WindowObj {
    proxy: RiverWindowV1,
    node: RiverNodeV1,
}

pub struct State {
    history: History,
    store: Option<PathBuf>,
    model: Model,
    manager: RiverWindowManagerV1,
    xkb: Option<RiverXkbBindingsV1>,
    windows: HashMap<WinId, WindowObj>,
    outputs: HashMap<OutId, RiverOutputV1>,
    seats: Vec<RiverSeatV1>,
    bindings: Vec<RiverXkbBindingV1>,
    seats_changed: bool,
    children: Vec<Child>,
    exit: Option<Result<(), String>>,
    /// `AIWM_DEBUG` set: log every command sent to river.
    debug: bool,
}

/// Connects to river and binds the window manager globals. Fails if aiwm is
/// not running under river 0.4 or newer.
pub fn connect(
    history: History,
    store: Option<PathBuf>,
) -> Result<(EventQueue<State>, State), String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland compositor: {e}"))?;
    let (globals, queue) =
        registry_queue_init::<State>(&conn).map_err(|e| format!("Wayland registry: {e}"))?;
    let qh = queue.handle();
    let manager: RiverWindowManagerV1 = globals.bind(&qh, 1..=6, ()).map_err(|_| {
        "compositor does not offer river_window_manager_v1 (needs river 0.4 or newer)".to_string()
    })?;
    let xkb: Option<RiverXkbBindingsV1> = globals.bind(&qh, 1..=3, ()).ok();
    if xkb.is_none() {
        eprintln!("aiwm: river_xkb_bindings_v1 not offered; key bindings disabled");
    }
    let state = State {
        history,
        store,
        model: Model::default(),
        manager,
        xkb,
        windows: HashMap::new(),
        outputs: HashMap::new(),
        seats: Vec::new(),
        bindings: Vec::new(),
        seats_changed: false,
        children: Vec::new(),
        exit: None,
        debug: std::env::var_os("AIWM_DEBUG").is_some(),
    };
    Ok((queue, state))
}

/// Runs until river finishes with us. Serves IPC on `listener` meanwhile.
pub fn run(
    mut queue: EventQueue<State>,
    mut state: State,
    listener: &UnixListener,
) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Wayland connection: {e}");
    loop {
        queue.dispatch_pending(&mut state).map_err(|e| err(&e))?;
        if let Some(result) = state.exit.take() {
            return result;
        }
        queue.flush().map_err(|e| err(&e))?;
        let Some(guard) = queue.prepare_read() else { continue };
        let (wayland_ready, ipc_ready) = {
            let wayland_fd = guard.connection_fd();
            let mut fds =
                [PollFd::new(&wayland_fd, PollFlags::IN), PollFd::new(listener, PollFlags::IN)];
            // Wake up now and then to reap spawned children.
            let timeout = Timespec { tv_sec: 1, tv_nsec: 0 };
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(format!("poll: {e}")),
            }
            let ready = |fd: &PollFd| !fd.revents().is_empty();
            (ready(&fds[0]), ready(&fds[1]))
        };
        if wayland_ready {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(err(&e)),
            }
        } else {
            drop(guard);
        }
        let (model, manager) = (&mut state.model, &state.manager);
        let mut run = |action| {
            model.key_pressed(action);
            manager.manage_dirty();
            Ok(())
        };
        if ipc_ready && ipc::serve(listener, &mut state.history, state.store.as_deref(), &mut run) {
            // The config changed; river does not know, so ask for a manage
            // sequence to apply it.
            state.manager.manage_dirty();
        }
        state.children.retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
    }
}

impl State {
    fn window(&self, id: WinId) -> Option<&WindowObj> {
        self.windows.get(&id)
    }

    fn spawn(&mut self, command: &str) {
        let child = Command::new("sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            // Own process group, so signals aimed at aiwm do not hit it.
            .process_group(0)
            .spawn();
        match child {
            Ok(child) => self.children.push(child),
            Err(e) => eprintln!("aiwm: cannot run {command:?}: {e}"),
        }
    }

    fn rebind(&mut self, qh: &QueueHandle<State>) {
        for b in self.bindings.drain(..) {
            b.destroy();
        }
        let Some(xkb) = &self.xkb else { return };
        for kb in &self.history.current().bindings {
            let combo = match KeyCombo::parse(&kb.keys) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("aiwm: skipping binding: {e}");
                    continue;
                }
            };
            let mods = river_seat_v1::Modifiers::from_bits_truncate(combo.modifiers);
            for seat in &self.seats {
                let b = xkb.get_xkb_binding(seat, combo.keysym, mods, qh, kb.action.clone());
                b.enable();
                self.bindings.push(b);
            }
        }
        if self.debug {
            eprintln!("aiwm: {} key bindings on {} seats", self.bindings.len(), self.seats.len());
        }
    }

    fn manage(&mut self, qh: &QueueHandle<State>) {
        let config = self.history.current().clone();
        let mut rebind = std::mem::take(&mut self.seats_changed);
        for cmd in self.model.manage(&config) {
            if self.debug {
                eprintln!("aiwm: manage {cmd:?}");
            }
            match cmd {
                ManageCmd::ProposeDimensions(id, w, h) => {
                    if let Some(win) = self.window(id) {
                        win.proxy.propose_dimensions(w as i32, h as i32);
                    }
                }
                ManageCmd::SetTiled(id, on) => {
                    if let Some(win) = self.window(id) {
                        win.proxy.set_tiled(Edges::from_bits_truncate(if on {
                            ALL_EDGES
                        } else {
                            0
                        }));
                    }
                }
                ManageCmd::UseSsd(id) => {
                    if let Some(win) = self.window(id) {
                        win.proxy.use_ssd();
                    }
                }
                ManageCmd::Focus(id) => {
                    if let Some(win) = self.window(id) {
                        for seat in &self.seats {
                            seat.focus_window(&win.proxy);
                        }
                    }
                }
                ManageCmd::ClearFocus => {
                    for seat in &self.seats {
                        seat.clear_focus();
                    }
                }
                ManageCmd::Close(id) => {
                    if let Some(win) = self.window(id) {
                        win.proxy.close();
                    }
                }
                ManageCmd::Fullscreen(id, output) => {
                    if let (Some(win), Some(out)) = (self.window(id), self.outputs.get(&output)) {
                        win.proxy.fullscreen(out);
                        win.proxy.inform_fullscreen();
                    }
                }
                ManageCmd::ExitFullscreen(id) => {
                    if let Some(win) = self.window(id) {
                        win.proxy.exit_fullscreen();
                        win.proxy.inform_not_fullscreen();
                    }
                }
                ManageCmd::Spawn(command) => self.spawn(&command),
                ManageCmd::RebindKeys => rebind = true,
                ManageCmd::ExitSession => {
                    if self.manager.version() >= 4 {
                        self.manager.exit_session();
                    } else {
                        eprintln!("aiwm: this river is too old to exit the session");
                    }
                }
                ManageCmd::Notice(msg) => eprintln!("aiwm: {msg}"),
            }
        }
        if rebind {
            self.rebind(qh);
        }
        self.manager.manage_finish();
    }

    fn render(&mut self) {
        let config = self.history.current().clone();
        for cmd in self.model.render(&config) {
            if self.debug {
                eprintln!("aiwm: render {cmd:?}");
            }
            match cmd {
                RenderCmd::Show(id) => self.window(id).inspect(|w| w.proxy.show()),
                RenderCmd::Hide(id) => self.window(id).inspect(|w| w.proxy.hide()),
                RenderCmd::SetPosition(id, x, y) => {
                    self.window(id).inspect(|w| w.node.set_position(x, y))
                }
                RenderCmd::SetBorders(id, width, [r, g, b, a]) => self.window(id).inspect(|w| {
                    let edges = Edges::from_bits_truncate(if width > 0 { ALL_EDGES } else { 0 });
                    w.proxy.set_borders(edges, width as i32, r, g, b, a)
                }),
                RenderCmd::PlaceTop(id) => self.window(id).inspect(|w| w.node.place_top()),
            };
        }
        self.manager.render_finish();
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<RiverWindowManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &RiverWindowManagerV1,
        event: river_window_manager_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use river_window_manager_v1::Event;
        match event {
            Event::Unavailable => {
                state.exit = Some(Err(
                    "window management unavailable; is another window manager running?".into(),
                ))
            }
            Event::Finished => state.exit = Some(Ok(())),
            Event::ManageStart => state.manage(qh),
            Event::RenderStart => state.render(),
            Event::Window { id } => {
                let wid = id.id().protocol_id();
                let node = id.get_node(qh, ());
                state.model.add_window(wid);
                state.windows.insert(wid, WindowObj { proxy: id, node });
            }
            Event::Output { id } => {
                let oid = id.id().protocol_id();
                state.model.add_output(oid);
                state.outputs.insert(oid, id);
            }
            Event::Seat { id } => {
                state.seats.push(id);
                state.seats_changed = true;
            }
            _ => {}
        }
    }

    event_created_child!(State, RiverWindowManagerV1, [
        river_window_manager_v1::EVT_WINDOW_OPCODE => (RiverWindowV1, ()),
        river_window_manager_v1::EVT_OUTPUT_OPCODE => (RiverOutputV1, ()),
        river_window_manager_v1::EVT_SEAT_OPCODE => (RiverSeatV1, ()),
    ]);
}

impl Dispatch<RiverWindowV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &RiverWindowV1,
        event: river_window_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use river_window_v1::Event;
        let id = proxy.id().protocol_id();
        let m = &mut state.model;
        match event {
            Event::Closed => {
                m.remove_window(id);
                if let Some(w) = state.windows.remove(&id) {
                    w.node.destroy();
                    w.proxy.destroy();
                }
            }
            Event::Dimensions { width, height } => {
                if state.debug {
                    eprintln!("aiwm: window {id} is {width}x{height}");
                }
                m.set_dimensions(id, width.max(1) as u32, height.max(1) as u32)
            }
            Event::AppId { app_id } => m.set_app_id(id, app_id),
            Event::Parent { parent } => m.set_has_parent(id, parent.is_some()),
            Event::DecorationHint { hint } => {
                m.set_csd_only(id, matches!(hint, WEnum::Value(DecorationHint::OnlySupportsCsd)))
            }
            Event::FullscreenRequested { .. } => m.request_fullscreen(id, true),
            Event::ExitFullscreenRequested => m.request_fullscreen(id, false),
            _ => {}
        }
    }
}

impl Dispatch<RiverOutputV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &RiverOutputV1,
        event: river_output_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use river_output_v1::Event;
        let id = proxy.id().protocol_id();
        match event {
            Event::Position { x, y } => state.model.set_output_position(id, x, y),
            Event::Dimensions { width, height } => {
                state.model.set_output_dimensions(id, width.max(0) as u32, height.max(0) as u32)
            }
            Event::Removed => {
                state.model.remove_output(id);
                if let Some(o) = state.outputs.remove(&id) {
                    o.destroy();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<RiverSeatV1, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &RiverSeatV1,
        event: river_seat_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use river_seat_v1::Event;
        match event {
            Event::WindowInteraction { window } => {
                state.model.interacted(window.id().protocol_id())
            }
            Event::Removed => {
                state.seats.retain(|s| s != proxy);
                proxy.destroy();
                state.seats_changed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<RiverXkbBindingV1, Action> for State {
    fn event(
        state: &mut Self,
        _: &RiverXkbBindingV1,
        event: river_xkb_binding_v1::Event,
        action: &Action,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let river_xkb_binding_v1::Event::Pressed = event {
            state.model.key_pressed(action.clone());
        }
    }
}

macro_rules! ignore_events {
    ($($iface:ty),*) => {$(
        impl Dispatch<$iface, ()> for State {
            fn event(
                _: &mut Self,
                _: &$iface,
                _: <$iface as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore_events!(RiverNodeV1, RiverXkbBindingsV1);
