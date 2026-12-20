mod borders;
mod input;
mod mouse;

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use calloop::{EventLoop, channel};
use calloop_wayland_source::WaylandSource;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};

use crate::{
    config::Config,
    desktop::{Desktop, View},
    layout::{Id, Rect},
    protocol::{
        layer::{
            river_layer_shell_output_v1::RiverLayerShellOutputV1 as LayerOutput,
            river_layer_shell_v1::RiverLayerShellV1 as LayerShell,
        },
        wm::{
            river_node_v1::RiverNodeV1 as Node,
            river_output_v1::{self as output, RiverOutputV1 as Output},
            river_seat_v1::RiverSeatV1 as Seat,
            river_window_manager_v1::{self as wm, RiverWindowManagerV1 as Manager},
            river_window_v1::{self as window, Edges, RiverWindowV1 as Window},
        },
        xkb::river_xkb_bindings_v1::RiverXkbBindingsV1 as Keyboard,
    },
};
use borders::{Decorations, Frame};
use input::{Input, SeatState};

pub fn run(mut config: Config, updates: channel::Channel<Config>) -> Result<()> {
    let conn = Connection::connect_to_env().context("connect to River")?;
    let (globals, queue) = registry_queue_init::<River>(&conn)?;
    let handle = queue.handle();
    let manager = globals
        .bind(&handle, 4..=6, ())
        .context("River window management v4+ required")?;
    let keyboard = globals
        .bind(&handle, 1..=3, ())
        .context("River XKB bindings required")?;
    let mut state = River {
        manager,
        keyboard,
        decorations: Decorations::bind(&globals, &handle),
        layers: globals.bind(&handle, 1..=1, ()).ok(),
        mice: mouse::Mice::new(globals),
        desktop: Desktop::new(&config),
        startup: std::mem::take(&mut config.startup),
        config,
        reload: None,
        clients: BTreeMap::new(),
        incoming: Vec::new(),
        outputs: Vec::new(),
        seats: BTreeMap::new(),
        inputs: Vec::new(),
        locked: false,
        finished: false,
        unavailable: false,
    };
    state.mice.configure(&state.config.settings, &handle);

    let mut event_loop = EventLoop::try_new()?;
    WaylandSource::new(conn, queue)
        .insert(event_loop.handle())
        .map_err(|e| e.error)?;
    event_loop
        .handle()
        .insert_source(updates, |event, _, state| {
            if let channel::Event::Msg(config) = event {
                state.reload = Some(config);
                state.manager.manage_dirty();
            }
        })
        .map_err(|e| e.error)?;
    while !state.finished {
        event_loop.dispatch(None, &mut state)?;
    }
    if state.unavailable {
        bail!("River window management unavailable (another window manager may be active)");
    }
    Ok(())
}

struct River {
    manager: Manager,
    keyboard: Keyboard,
    decorations: Option<Decorations>,
    layers: Option<LayerShell>,
    mice: mouse::Mice,
    desktop: Desktop,
    startup: Vec<String>,
    config: Config,
    reload: Option<Config>,
    clients: BTreeMap<Id, Client>,
    incoming: Vec<Id>,
    outputs: Vec<OutputState>,
    seats: BTreeMap<Id, SeatState>,
    inputs: Vec<Input>,
    locked: bool,
    finished: bool,
    unavailable: bool,
}

struct OutputState {
    proxy: Output,
    area: Rect,
    layer: Option<LayerOutput>,
}

struct Client {
    window: Window,
    node: Node,
    app_id: Option<String>,
    title: Option<String>,
    parent: Option<Id>,
    visible: bool,
    requested_size: Option<(i32, i32)>,
    actual_size: Option<(i32, i32)>,
    fullscreen_on: Option<Output>,
}

fn id(proxy: &impl Proxy) -> Id {
    proxy.id().protocol_id()
}

impl River {
    fn view(&self) -> Option<View> {
        let area = self.outputs.first()?.area;
        let settings = &self.config.settings;
        Some(View {
            area: area.inset(settings.outer_gap.into()),
            gap: settings.inner_gap.into(),
        })
    }

    fn manage(&mut self, qh: &QueueHandle<Self>) {
        if let Some(next) = self.reload.take() {
            match self.desktop.reconfigure(&next) {
                Ok(()) => {
                    self.mice.configure(&next.settings, qh);
                    self.config = next;
                    for seat in self.seats.values_mut() {
                        seat.dirty = true
                    }
                    eprintln!("lift: configuration reloaded");
                }
                Err(e) => eprintln!("lift: reload rejected: {e}"),
            }
        }
        if let Some(layer) = self
            .outputs
            .first()
            .and_then(|output| output.layer.as_ref())
        {
            layer.set_default();
        }
        self.update_seats(qh);
        if let Some(view) = self.view() {
            for id in self.incoming.drain(..) {
                let client = &self.clients[&id];
                let rule = self
                    .config
                    .rules
                    .iter()
                    .find(|r| r.matches(client.app_id.as_deref(), client.title.as_deref()));
                self.desktop.open(id, rule, client.parent, view);
                client.window.use_ssd();
                client
                    .window
                    .set_capabilities(window::Capabilities::Fullscreen);
            }
            self.handle_inputs(view);
        } else {
            self.inputs.clear();
        }
        self.configure_windows();
        self.manager.manage_finish();
        for command in self.startup.drain(..) {
            input::spawn(&command, None);
        }
    }

    fn configure_windows(&mut self) {
        let active = self.desktop.active();
        let mut positions = BTreeMap::new();
        if let Some(view) = self.view() {
            for (id, rect) in active.positions(view) {
                let frame = Frame::new(rect, view.area, active.floating(id), &self.config.settings);
                positions.insert(id, frame.content);
            }
        }
        for (&id, client) in &mut self.clients {
            let window = &client.window;
            let fullscreen = self
                .outputs
                .first()
                .filter(|_| active.fullscreen == Some(id))
                .map(|output| &output.proxy);
            if fullscreen != client.fullscreen_on.as_ref() {
                if let Some(output) = fullscreen {
                    window.inform_fullscreen();
                    window.fullscreen(output);
                } else {
                    window.exit_fullscreen();
                    window.inform_not_fullscreen();
                }
                client.requested_size = None;
                client.fullscreen_on = fullscreen.cloned();
            }
            let Some(content) = positions.get(&id) else {
                if client.visible {
                    window.hide();
                    client.visible = false;
                }
                continue;
            };
            if !client.visible {
                window.show();
                client.visible = true;
            }
            if fullscreen.is_none() {
                window.set_tiled(if active.floating(id) {
                    Edges::empty()
                } else {
                    Edges::all()
                });
                if client.requested_size != Some((content.w, content.h)) {
                    window.propose_dimensions(content.w, content.h);
                    client.requested_size = Some((content.w, content.h));
                }
                client.node.set_position(content.x, content.y);
            }
        }
        let focus = active.focused().filter(|id| positions.contains_key(id));
        for seat in self.seats.values_mut() {
            if self.locked || seat.layer_exclusive {
                seat.focus = None;
            } else if seat.focus != focus {
                if let Some(id) = focus {
                    seat.proxy.focus_window(&self.clients[&id].window);
                } else {
                    seat.proxy.clear_focus();
                }
                seat.focus = focus;
            }
        }
    }

    fn render(&mut self, qh: &QueueHandle<Self>) {
        let Some(view) = self.view() else { return };
        let active = self.desktop.active();
        let settings = &self.config.settings;
        let positions = active.positions(view);
        let multiple = positions.len() > 1;
        let mut stripe = None;
        for (id, rect) in positions {
            let client = &self.clients[&id];
            client.node.place_top();
            if client.fullscreen_on.is_some() {
                continue;
            }
            let floating = active.floating(id);
            let frame = Frame::new(rect, view.area, floating, settings);
            let content = frame.content;
            let (width, height) = client.actual_size.unwrap_or((content.w, content.h));
            let x = content.x + (content.w - width).max(0) / 2;
            let y = content.y + (content.h - height).max(0) / 2;
            client.node.set_position(x, y);
            client
                .window
                .set_content_clip_box(0, 0, content.w, content.h);
            let focused = active.focused() == Some(id);
            if focused
                && (multiple || floating || !settings.smart_borders)
                && self.decorations.is_some()
                && settings.focus_stripe > 0
            {
                stripe = Some((
                    &client.window,
                    frame.stripe(width, height, settings.focus_stripe),
                ));
            }
            let color = if focused && stripe.is_none() {
                settings.border_active
            } else {
                settings.border_inactive
            };
            let [r, g, b] = color.0;
            client
                .window
                .set_borders(frame.edges, frame.width, r, g, b, u32::MAX);
        }
        if let Some(decorations) = &mut self.decorations {
            decorations.update(stripe, settings.border_active, qh);
        }
        self.render_drag(view);
        if let Some(id) = active.fullscreen {
            self.clients[&id].node.place_top();
        }
    }
}

impl Dispatch<Manager, ()> for River {
    event_created_child!(River, Manager, [
        wm::EVT_WINDOW_OPCODE => (Window, ()),
        wm::EVT_OUTPUT_OPCODE => (Output, ()),
        wm::EVT_SEAT_OPCODE => (Seat, ()),
    ]);

    fn event(
        state: &mut Self,
        manager: &Manager,
        event: wm::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wm::Event::ManageStart => state.manage(qh),
            wm::Event::RenderStart => {
                state.render(qh);
                manager.render_finish();
            }
            wm::Event::Unavailable | wm::Event::Finished => {
                state.unavailable = matches!(event, wm::Event::Unavailable);
                state.finished = true;
                manager.destroy();
            }
            wm::Event::SessionLocked | wm::Event::SessionUnlocked => {
                state.locked = matches!(event, wm::Event::SessionLocked);
                for seat in state.seats.values_mut() {
                    seat.dirty = true
                }
            }
            wm::Event::Window { id: window } => {
                let key = id(&window);
                state.incoming.push(key);
                state.clients.insert(
                    key,
                    Client {
                        node: window.get_node(qh, ()),
                        window,
                        app_id: None,
                        title: None,
                        parent: None,
                        visible: true,
                        requested_size: None,
                        actual_size: None,
                        fullscreen_on: None,
                    },
                );
            }
            wm::Event::Output { id: output } => state.outputs.push(OutputState {
                layer: state
                    .layers
                    .as_ref()
                    .map(|layers| layers.get_output(&output, qh, ())),
                proxy: output,
                area: Rect::default(),
            }),
            wm::Event::Seat { id: seat } => {
                let layer = state
                    .layers
                    .as_ref()
                    .map(|layers| layers.get_seat(&seat, qh, id(&seat)));
                state.seats.insert(id(&seat), SeatState::new(seat, layer));
            }
        }
    }
}

impl Dispatch<Output, ()> for River {
    fn event(
        state: &mut Self,
        proxy: &Output,
        event: output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = state
            .outputs
            .iter_mut()
            .find(|output| &output.proxy == proxy)
        else {
            return;
        };
        let area = &mut output.area;
        match event {
            output::Event::Dimensions { width, height } => {
                area.w = width;
                area.h = height;
            }
            output::Event::Position { x, y } => {
                area.x = x;
                area.y = y;
            }
            output::Event::Removed => {
                if let Some(layer) = &output.layer {
                    layer.destroy();
                }
                state.outputs.retain(|output| &output.proxy != proxy);
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<Window, ()> for River {
    fn event(
        state: &mut Self,
        proxy: &Window,
        event: window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let key = id(proxy);
        let Some(client) = state.clients.get_mut(&key) else {
            return;
        };
        match event {
            window::Event::Closed => {
                state.desktop.close(key);
                state.incoming.retain(|&id| id != key);
                client.node.destroy();
                proxy.destroy();
                state.clients.remove(&key);
            }
            window::Event::AppId { app_id } => client.app_id = app_id,
            window::Event::Title { title } => client.title = title,
            window::Event::Parent { parent } => client.parent = parent.as_ref().map(id),
            window::Event::Dimensions { width, height } => {
                client.actual_size = Some((width, height))
            }
            window::Event::FullscreenRequested { .. } => {
                state.inputs.push(Input::Fullscreen(key, true))
            }
            window::Event::ExitFullscreenRequested => {
                state.inputs.push(Input::Fullscreen(key, false))
            }
            window::Event::PointerMoveRequested { seat } => {
                state.inputs.push(Input::StartDrag(id(&seat), key, None))
            }
            window::Event::PointerResizeRequested { seat, edges } => {
                if let Ok(edges) = edges.into_result() {
                    state
                        .inputs
                        .push(Input::StartDrag(id(&seat), key, Some(edges)));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for River {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(River: ignore Node);
delegate_noop!(River: ignore Keyboard);
delegate_noop!(River: ignore LayerShell);
delegate_noop!(River: ignore LayerOutput);
