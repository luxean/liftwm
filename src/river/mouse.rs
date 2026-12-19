use std::collections::{HashMap, HashSet};

use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, event_created_child, globals::GlobalList,
};

use super::River;
use crate::protocol::{
    input::{
        river_input_device_v1::{self as input, RiverInputDeviceV1 as InputDevice},
        river_input_manager_v1::{self as manager, RiverInputManagerV1 as InputManager},
    },
    libinput::{
        river_libinput_config_v1::{self as config, RiverLibinputConfigV1 as LibinputConfig},
        river_libinput_device_v1::{self as device, RiverLibinputDeviceV1 as Device},
        river_libinput_result_v1::{self as result, RiverLibinputResultV1 as LibinputResult},
    },
};

pub(super) struct Mice {
    globals: Option<GlobalList>,
    pointers: HashSet<InputDevice>,
    devices: HashMap<Device, Pointer>,
}

impl Mice {
    pub fn new(globals: GlobalList) -> Self {
        Self {
            globals: Some(globals),
            pointers: HashSet::new(),
            devices: HashMap::new(),
        }
    }

    pub fn configure(&mut self, sensitivity: Option<f64>, qh: &QueueHandle<River>) {
        if sensitivity.is_some()
            && let Some(globals) = self.globals.take()
        {
            // River associates libinput devices with input objects already bound by this client.
            if globals.bind::<InputManager, _, _>(qh, 1..=1, ()).is_err()
                || globals.bind::<LibinputConfig, _, _>(qh, 1..=1, ()).is_err()
            {
                eprintln!(
                    "lift: mouse_sensitivity requires River input management and libinput config"
                );
            }
        }
        for (device, pointer) in &mut self.devices {
            pointer.apply(device, sensitivity, qh);
        }
    }
}

#[derive(Default)]
struct Pointer {
    is_mouse: bool,
    current: Option<f64>,
    original: Option<f64>,
}

impl Pointer {
    fn update(&mut self, event: device::Event) -> bool {
        match event {
            // River reports mice and touchpads as pointers, even when tapping is disabled.
            device::Event::TapSupport { finger_count } => {
                self.is_mouse = finger_count == 0;
                self.is_mouse
            }
            device::Event::AccelSpeedCurrent { speed } => {
                let Ok(bytes) = speed.try_into() else {
                    return false;
                };
                let speed = f64::from_ne_bytes(bytes);
                self.current.replace(speed) != Some(speed)
            }
            _ => false,
        }
    }

    fn target(&mut self, sensitivity: Option<f64>) -> Option<f64> {
        if !self.is_mouse {
            return None;
        }
        let current = self.current?;
        let target = match sensitivity {
            Some(speed) => {
                self.original.get_or_insert(current);
                speed
            }
            None => self.original.take()?,
        };
        (target != current).then_some(target)
    }

    fn apply(&mut self, device: &Device, sensitivity: Option<f64>, qh: &QueueHandle<River>) {
        if let Some(speed) = self.target(sensitivity) {
            device.set_accel_speed(speed.to_ne_bytes().to_vec(), qh, ());
        }
    }
}

impl Dispatch<InputManager, ()> for River {
    event_created_child!(River, InputManager, [
        manager::EVT_INPUT_DEVICE_OPCODE => (InputDevice, ()),
    ]);

    fn event(
        _: &mut Self,
        proxy: &InputManager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Finished = event {
            proxy.destroy();
        }
    }
}

impl Dispatch<InputDevice, ()> for River {
    fn event(
        state: &mut Self,
        proxy: &InputDevice,
        event: input::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            input::Event::Type {
                _type: WEnum::Value(input::Type::Pointer),
            } => {
                state.mice.pointers.insert(proxy.clone());
            }
            input::Event::Removed => {
                state.mice.pointers.remove(proxy);
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<LibinputConfig, ()> for River {
    event_created_child!(River, LibinputConfig, [
        config::EVT_LIBINPUT_DEVICE_OPCODE => (Device, ()),
    ]);

    fn event(
        _: &mut Self,
        proxy: &LibinputConfig,
        event: config::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let config::Event::Finished = event {
            proxy.destroy();
        }
    }
}

impl Dispatch<Device, ()> for River {
    fn event(
        state: &mut Self,
        proxy: &Device,
        event: device::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let mice = &mut state.mice;
        if let device::Event::InputDevice { device } = event {
            if mice.pointers.contains(&device) {
                mice.devices.insert(proxy.clone(), Pointer::default());
            }
        } else if let device::Event::Removed = event {
            mice.devices.remove(proxy);
            proxy.destroy();
        } else if let Some(pointer) = mice.devices.get_mut(proxy)
            && pointer.update(event)
        {
            pointer.apply(proxy, state.config.settings.mouse_sensitivity, qh);
        }
    }
}

impl Dispatch<LibinputResult, ()> for River {
    fn event(
        _: &mut Self,
        _: &LibinputResult,
        event: result::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !matches!(event, result::Event::Success) {
            eprintln!("lift: could not set mouse_sensitivity: {event:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speed(value: f64) -> device::Event {
        device::Event::AccelSpeedCurrent {
            speed: value.to_ne_bytes().to_vec(),
        }
    }

    #[test]
    fn waits_for_speed_support_and_skips_touchpads() {
        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        assert_eq!(mouse.target(Some(0.5)), None);
        mouse.update(speed(0.0));
        assert_eq!(mouse.target(Some(0.5)), Some(0.5));

        let mut touchpad = Pointer::default();
        touchpad.update(speed(0.0));
        assert_eq!(touchpad.target(Some(0.5)), None);
        touchpad.update(device::Event::TapSupport { finger_count: 3 });
        assert_eq!(touchpad.target(Some(0.5)), None);
    }

    #[test]
    fn restores_the_original_speed_after_reloads() {
        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        mouse.update(speed(-0.25));
        assert_eq!(mouse.target(None), None);
        assert_eq!(mouse.target(Some(0.0)), Some(0.0));
        mouse.update(speed(0.0));
        assert_eq!(mouse.target(Some(0.0)), None);
        assert_eq!(mouse.target(Some(0.75)), Some(0.75));
        mouse.update(speed(0.75));
        assert_eq!(mouse.target(None), Some(-0.25));
        assert_eq!(mouse.target(None), None);
    }
}
