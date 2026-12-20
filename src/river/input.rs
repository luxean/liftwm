use std::{process::Command, thread};

use wayland_client::{Connection, Dispatch, QueueHandle};

use super::{Edges, Frame, Id, Rect, River, Seat, View, id};
use crate::{
    config::{Action, Trigger},
    protocol::{
        layer::river_layer_shell_seat_v1::{self as layer, RiverLayerShellSeatV1 as LayerSeat},
        wm::{
            river_pointer_binding_v1::{self as pointer, RiverPointerBindingV1 as Button},
            river_seat_v1 as seat,
        },
        xkb::river_xkb_binding_v1::{self as key, RiverXkbBindingV1 as Key},
    },
};

pub(super) fn spawn(command: &str, geometry: Option<Rect>) {
    let mut shell = Command::new("sh");
    const GEOMETRY: &str = "LIFT_FOCUSED_GEOMETRY";
    shell.env_remove(GEOMETRY);
    if let Some(Rect { x, y, w, h }) = geometry {
        shell.env(GEOMETRY, format!("{x},{y} {w}x{h}"));
    }
    match shell.args(["-c", command]).spawn() {
        Ok(mut child) => {
            thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("lift: cannot run {command:?}: {e}"),
    }
}

pub(super) enum Input {
    Action(Id, Action),
    Focus(Id),
    Fullscreen(Id, bool),
    StartDrag(Id, Id, Option<Edges>),
    Motion(Id, i32, i32),
    Release(Id),
    ResizeEnded(Id),
}

pub(super) struct SeatState {
    pub proxy: Seat,
    pub dirty: bool,
    pub focus: Option<Id>,
    pub layer_exclusive: bool,
    layer: Option<LayerSeat>,
    keys: Vec<Key>,
    buttons: Vec<Button>,
    over: Option<Id>,
    pointer: (i32, i32),
    entered: bool,
    moved: bool,
    drag: Option<Drag>,
}

struct Drag {
    window: Id,
    start: (i32, i32),
    delta: (i32, i32),
    rect: Rect,
    resize: Option<Edges>,
}

impl SeatState {
    pub fn new(proxy: Seat, layer: Option<LayerSeat>) -> Self {
        Self {
            proxy,
            layer,
            layer_exclusive: false,
            dirty: true,
            focus: None,
            keys: Vec::new(),
            buttons: Vec::new(),
            over: None,
            pointer: (0, 0),
            entered: false,
            moved: false,
            drag: None,
        }
    }

    fn unbind(&mut self) {
        for key in self.keys.drain(..) {
            key.destroy()
        }
        for button in self.buttons.drain(..) {
            button.destroy()
        }
    }

    fn end_drag(
        &mut self,
        clients: &std::collections::BTreeMap<Id, super::Client>,
    ) -> Option<Drag> {
        let drag = self.drag.take()?;
        self.proxy.op_end();
        if drag.resize.is_some()
            && let Some(client) = clients.get(&drag.window)
        {
            client.window.inform_resize_end();
        }
        Some(drag)
    }
}

impl River {
    pub(super) fn update_seats(&mut self, qh: &QueueHandle<Self>) {
        for (&key, seat) in &mut self.seats {
            // River can send an enter after a layout change under a stationary cursor.
            if !self.locked
                && !seat.layer_exclusive
                && seat.entered
                && seat.moved
                && seat.drag.is_none()
                && let Some(id) = seat.over
            {
                self.desktop.active_mut().focus(id);
            }
            seat.entered = false;
            seat.moved = false;
            if self.locked
                || self.outputs.is_empty()
                || seat
                    .drag
                    .as_ref()
                    .is_some_and(|d| !self.clients.contains_key(&d.window))
            {
                seat.end_drag(&self.clients);
            }
            if !seat.dirty {
                continue;
            }
            seat.dirty = false;
            seat.unbind();
            if self.locked {
                continue;
            }
            for (chord, action) in &self.config.bindings {
                let data = (key, action.clone());
                match chord.trigger {
                    Trigger::Key(sym) => {
                        let binding = self.keyboard.get_xkb_binding(
                            &seat.proxy,
                            sym,
                            chord.modifiers,
                            qh,
                            data,
                        );
                        if let Some(layout) = self.config.settings.binding_layout {
                            binding.set_layout_override(layout);
                        }
                        binding.enable();
                        seat.keys.push(binding);
                    }
                    Trigger::Button(button) => {
                        let binding =
                            seat.proxy
                                .get_pointer_binding(button, chord.modifiers, qh, data);
                        binding.enable();
                        seat.buttons.push(binding);
                    }
                }
            }
        }
    }

    pub(super) fn handle_inputs(&mut self, view: View) {
        for input in std::mem::take(&mut self.inputs) {
            match input {
                Input::Fullscreen(id, enabled) => {
                    self.desktop.active_mut().set_fullscreen(id, enabled)
                }
                Input::ResizeEnded(id) => {
                    if let Some(client) = self.clients.get(&id) {
                        client.window.inform_resize_end();
                    }
                }
                _ if self.locked => continue,
                Input::Focus(id) => self.desktop.active_mut().focus(id),
                Input::Action(seat, action) => self.execute(seat, action, view),
                Input::StartDrag(seat, id, edges) => self.start_drag(seat, id, edges, view),
                Input::Motion(seat, dx, dy) => self.motion(seat, dx, dy, view),
                Input::Release(seat) => self.release(seat, view),
            }
        }
        for seat in self.seats.values_mut() {
            if seat.drag.as_ref().is_some_and(|d| {
                self.desktop.active().focused() != Some(d.window)
                    || self.desktop.active().fullscreen.is_some()
            }) {
                seat.end_drag(&self.clients);
            }
        }
    }

    fn execute(&mut self, seat: Id, action: Action, view: View) {
        match action {
            Action::Exec(command) => {
                let active = self.desktop.active();
                let geometry = if active.fullscreen.is_some() {
                    self.outputs.first().map(|output| output.area)
                } else {
                    active
                        .positions(view)
                        .into_iter()
                        .find_map(|(id, rect)| (Some(id) == active.focused()).then_some(rect))
                };
                spawn(&command, geometry);
            }
            Action::ExitSession => self.manager.exit_session(),
            Action::Close => {
                if let Some(id) = self.desktop.active().focused() {
                    self.clients[&id].window.close()
                }
            }
            Action::DragMove | Action::DragResize => {
                let Some(state) = self.seats.get(&seat) else {
                    return;
                };
                let Some(id) = state.over else { return };
                let edges = (action == Action::DragResize).then_some(Edges::empty());
                self.start_drag(seat, id, edges, view);
            }
            _ => self.desktop.action(&action, view),
        }
    }

    fn start_drag(&mut self, seat: Id, key: Id, mut resize: Option<Edges>, view: View) {
        let Some(seat) = self.seats.get_mut(&seat) else {
            return;
        };
        let active = self.desktop.active_mut();
        if seat.drag.is_some() || active.fullscreen.is_some() {
            return;
        }
        let Some((_, rect)) = active
            .positions(view)
            .into_iter()
            .find(|(id, _)| *id == key)
        else {
            return;
        };
        active.focus(key);
        if let Some(edges) = &mut resize {
            if edges.is_empty() {
                let center = rect.center();
                *edges = if seat.pointer.0 < center.0 {
                    Edges::Left
                } else {
                    Edges::Right
                };
                *edges |= if seat.pointer.1 < center.1 {
                    Edges::Top
                } else {
                    Edges::Bottom
                };
            }
            self.clients[&key].window.inform_resize_start();
        }
        seat.proxy.op_start_pointer();
        seat.drag = Some(Drag {
            window: key,
            start: seat.pointer,
            delta: (0, 0),
            rect,
            resize,
        });
    }

    fn motion(&mut self, seat: Id, dx: i32, dy: i32, view: View) {
        let Some(drag) = self.seats.get_mut(&seat).and_then(|s| s.drag.as_mut()) else {
            return;
        };
        let active = self.desktop.active_mut();
        let (prev_x, prev_y) = std::mem::replace(&mut drag.delta, (dx, dy));
        if active.floating(drag.window) {
            let rect = drag.geometry(dx, dy);
            active.set_float_rect(drag.window, rect, view);
        } else if let Some(edges) = drag.resize {
            let x = if edges.intersects(Edges::Left | Edges::Right) {
                dx - prev_x
            } else {
                0
            };
            let y = if edges.intersects(Edges::Top | Edges::Bottom) {
                dy - prev_y
            } else {
                0
            };
            active.resize_tiles(drag.window, view, x, y);
        }
    }

    fn release(&mut self, seat: Id, view: View) {
        let Some(drag) = self
            .seats
            .get_mut(&seat)
            .and_then(|s| s.end_drag(&self.clients))
        else {
            return;
        };
        let active = self.desktop.active_mut();
        if drag.resize.is_some() || active.floating(drag.window) {
            return;
        }
        let point = (drag.start.0 + drag.delta.0, drag.start.1 + drag.delta.1);
        if let Some((other, _)) = active
            .positions(view)
            .into_iter()
            .find(|(_, rect)| rect.contains(point))
        {
            active.swap_tiles(drag.window, other);
        }
    }

    pub(super) fn render_drag(&self, view: View) {
        for drag in self.seats.values().filter_map(|s| s.drag.as_ref()) {
            if drag.resize.is_none() && !self.desktop.active().floating(drag.window) {
                let client = &self.clients[&drag.window];
                let pos = Frame::new(drag.rect, view.area, false, &self.config.settings).content;
                client
                    .node
                    .set_position(pos.x + drag.delta.0, pos.y + drag.delta.1);
                client.node.place_top();
            }
        }
    }
}

impl Drag {
    fn geometry(&self, dx: i32, dy: i32) -> Rect {
        let mut r = self.rect;
        if let Some(edges) = self.resize {
            if edges.contains(Edges::Left) {
                let change = dx.min(r.w - 32);
                r.x += change;
                r.w -= change;
            } else if edges.contains(Edges::Right) {
                r.w = (r.w + dx).max(32);
            }
            if edges.contains(Edges::Top) {
                let change = dy.min(r.h - 32);
                r.y += change;
                r.h -= change;
            } else if edges.contains(Edges::Bottom) {
                r.h = (r.h + dy).max(32);
            }
        } else {
            r.x += dx;
            r.y += dy;
        }
        r
    }
}

impl Dispatch<Seat, ()> for River {
    fn event(
        state: &mut Self,
        proxy: &Seat,
        event: seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let key = id(proxy);
        let Some(seat) = state.seats.get_mut(&key) else {
            return;
        };
        match event {
            seat::Event::Removed => {
                if let Some(Drag {
                    window,
                    resize: Some(_),
                    ..
                }) = &seat.drag
                {
                    state.inputs.push(Input::ResizeEnded(*window));
                }
                seat.unbind();
                if let Some(layer) = &seat.layer {
                    layer.destroy();
                }
                proxy.destroy();
                state.seats.remove(&key);
            }
            seat::Event::PointerPosition { x, y } => {
                seat.moved = seat.pointer != (x, y);
                seat.pointer = (x, y);
            }
            seat::Event::PointerEnter { window } => {
                seat.over = Some(id(&window));
                seat.entered = true;
            }
            seat::Event::PointerLeave => seat.over = None,
            seat::Event::WindowInteraction { window } => {
                state.inputs.push(Input::Focus(id(&window)))
            }
            seat::Event::OpDelta { dx, dy } => state.inputs.push(Input::Motion(key, dx, dy)),
            seat::Event::OpRelease => state.inputs.push(Input::Release(key)),
            _ => {}
        }
    }
}

impl Dispatch<LayerSeat, Id> for River {
    fn event(
        state: &mut Self,
        _: &LayerSeat,
        event: layer::Event,
        key: &Id,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seat) = state.seats.get_mut(key) else {
            return;
        };
        seat.layer_exclusive = matches!(event, layer::Event::FocusExclusive);
        if matches!(event, layer::Event::FocusNone) {
            seat.focus = None;
        }
    }
}

impl Dispatch<Key, (Id, Action)> for River {
    fn event(
        state: &mut Self,
        _: &Key,
        event: key::Event,
        data: &(Id, Action),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let key::Event::Pressed = event {
            state.inputs.push(Input::Action(data.0, data.1.clone()));
        }
    }
}

impl Dispatch<Button, (Id, Action)> for River {
    fn event(
        state: &mut Self,
        _: &Button,
        event: pointer::Event,
        data: &(Id, Action),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let pointer::Event::Pressed = event {
            state.inputs.push(Input::Action(data.0, data.1.clone()));
        }
    }
}
