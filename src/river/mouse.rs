use std::collections::{HashMap, HashSet};

use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, event_created_child, globals::GlobalList,
};

use super::River;
use crate::config::{MouseAccelProfile, Settings};
use crate::protocol::{
    input::{
        river_input_device_v1::{self as input, RiverInputDeviceV1 as InputDevice},
        river_input_manager_v1::{self as manager, RiverInputManagerV1 as InputManager},
    },
    libinput::{
        river_libinput_config_v1::{self as config, RiverLibinputConfigV1 as LibinputConfig},
        river_libinput_device_v1::{
            self as device, AccelProfile, AccelProfiles, RiverLibinputDeviceV1 as Device,
        },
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

    pub fn configure(&mut self, settings: &Settings, qh: &QueueHandle<River>) {
        if (settings.mouse_sensitivity.is_some() || settings.mouse_accel_profile.is_some())
            && let Some(globals) = self.globals.take()
        {
            // River associates libinput devices with input objects already bound by this client.
            if globals.bind::<InputManager, _, _>(qh, 1..=1, ()).is_err()
                || globals.bind::<LibinputConfig, _, _>(qh, 1..=1, ()).is_err()
            {
                eprintln!(
                    "lift: mouse settings require River input management and libinput config"
                );
            }
        }
        for (device, pointer) in &mut self.devices {
            pointer.apply(device, settings, Update::Both, qh);
        }
    }
}

#[derive(Default)]
struct Pointer {
    is_mouse: bool,
    profiles: Option<AccelProfiles>,
    profile: Option<AccelProfile>,
    original_profile: Option<AccelProfile>,
    speed: Option<f64>,
    original_speed: Option<f64>,
}

enum Update {
    Both,
    Profile,
    Speed,
}

fn target<T: Copy + PartialEq>(
    current: Option<T>,
    original: &mut Option<T>,
    requested: Option<T>,
) -> Option<T> {
    let current = current?;
    let target = match requested {
        Some(value) => {
            original.get_or_insert(current);
            value
        }
        None => original.take()?,
    };
    (target != current).then_some(target)
}

impl Pointer {
    fn update(&mut self, event: device::Event) -> Option<Update> {
        match event {
            // River reports mice and touchpads as pointers, even when tapping is disabled.
            device::Event::TapSupport { finger_count } => {
                self.is_mouse = finger_count == 0;
                self.is_mouse.then_some(Update::Both)
            }
            device::Event::AccelProfilesSupport { profiles } => {
                self.profiles = Some(AccelProfiles::from_bits_truncate(profiles.into()));
                Some(Update::Profile)
            }
            device::Event::AccelProfileCurrent { profile } => {
                let profile = profile.into_result().ok();
                let previous = std::mem::replace(&mut self.profile, profile);
                (previous != profile).then_some(Update::Profile)
            }
            device::Event::AccelSpeedCurrent { speed } => {
                let speed = f64::from_ne_bytes(speed.try_into().ok()?);
                (self.speed.replace(speed) != Some(speed)).then_some(Update::Speed)
            }
            _ => None,
        }
    }

    fn profile_target(&mut self, requested: Option<MouseAccelProfile>) -> Option<AccelProfile> {
        // River cannot report the curve needed to restore a custom profile.
        if !self.is_mouse || !matches!(self.profile?, AccelProfile::Flat | AccelProfile::Adaptive) {
            return None;
        }
        let profiles = self.profiles?;
        let profile = match requested {
            Some(MouseAccelProfile::Flat) if profiles.contains(AccelProfiles::Flat) => {
                Some(AccelProfile::Flat)
            }
            Some(MouseAccelProfile::Adaptive) if profiles.contains(AccelProfiles::Adaptive) => {
                Some(AccelProfile::Adaptive)
            }
            Some(_) => return None,
            None => None,
        };
        target(self.profile, &mut self.original_profile, profile)
    }

    fn speed_target(&mut self, sensitivity: Option<f64>) -> Option<f64> {
        if !self.is_mouse {
            return None;
        }
        target(self.speed, &mut self.original_speed, sensitivity)
    }

    fn apply(
        &mut self,
        device: &Device,
        settings: &Settings,
        update: Update,
        qh: &QueueHandle<River>,
    ) {
        if matches!(update, Update::Both | Update::Profile)
            && let Some(profile) = self.profile_target(settings.mouse_accel_profile)
        {
            device.set_accel_profile(profile, qh, "mouse_accel_profile");
        }
        if matches!(update, Update::Both | Update::Speed)
            && let Some(speed) = self.speed_target(settings.mouse_sensitivity)
        {
            device.set_accel_speed(speed.to_ne_bytes().to_vec(), qh, "mouse_sensitivity");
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
            && let Some(update) = pointer.update(event)
        {
            pointer.apply(proxy, &state.config.settings, update, qh);
        }
    }
}

impl Dispatch<LibinputResult, &'static str> for River {
    fn event(
        _: &mut Self,
        _: &LibinputResult,
        event: result::Event,
        setting: &&'static str,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if !matches!(event, result::Event::Success) {
            eprintln!("lift: could not set {setting}: {event:?}");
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

    fn profile(value: AccelProfile) -> device::Event {
        device::Event::AccelProfileCurrent {
            profile: WEnum::Value(value),
        }
    }

    #[test]
    fn changes_and_restores_profile_and_speed_independently() {
        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        mouse.update(device::Event::AccelProfilesSupport {
            profiles: WEnum::Value(AccelProfiles::Flat | AccelProfiles::Adaptive),
        });
        let flat = Some(MouseAccelProfile::Flat);
        assert_eq!(mouse.profile_target(flat), None);
        mouse.update(profile(AccelProfile::Adaptive));
        assert_eq!(mouse.profile_target(None), None);
        assert_eq!(mouse.profile_target(flat), Some(AccelProfile::Flat));
        mouse.update(profile(AccelProfile::Flat));
        assert_eq!(mouse.profile_target(flat), None);

        mouse.update(speed(0.0));
        assert_eq!(mouse.speed_target(Some(-0.5)), Some(-0.5));
        mouse.update(speed(-0.5));
        assert_eq!(mouse.profile_target(None), Some(AccelProfile::Adaptive));
        mouse.update(profile(AccelProfile::Adaptive));
        assert_eq!(mouse.speed_target(Some(-0.5)), None);
        assert_eq!(mouse.speed_target(None), Some(0.0));
    }

    #[test]
    fn skips_unsupported_profiles_touchpads_and_custom_curves() {
        let mut pointer = Pointer::default();
        let flat = Some(MouseAccelProfile::Flat);
        pointer.update(profile(AccelProfile::Adaptive));
        pointer.update(device::Event::AccelProfilesSupport {
            profiles: WEnum::Value(AccelProfiles::Adaptive),
        });
        pointer.update(device::Event::TapSupport { finger_count: 0 });
        assert_eq!(pointer.profile_target(flat), None);

        let mut touchpad = Pointer::default();
        touchpad.update(device::Event::AccelProfilesSupport {
            profiles: WEnum::Value(AccelProfiles::all()),
        });
        touchpad.update(profile(AccelProfile::Adaptive));
        touchpad.update(device::Event::TapSupport { finger_count: 3 });
        assert_eq!(touchpad.profile_target(flat), None);

        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        mouse.update(device::Event::AccelProfilesSupport {
            profiles: WEnum::Value(AccelProfiles::all()),
        });
        mouse.update(profile(AccelProfile::Custom));
        assert_eq!(mouse.profile_target(flat), None);
    }

    #[test]
    fn waits_for_speed_support_and_skips_touchpads() {
        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        assert_eq!(mouse.speed_target(Some(0.5)), None);
        mouse.update(speed(0.0));
        assert_eq!(mouse.speed_target(Some(0.5)), Some(0.5));

        let mut touchpad = Pointer::default();
        touchpad.update(speed(0.0));
        assert_eq!(touchpad.speed_target(Some(0.5)), None);
        touchpad.update(device::Event::TapSupport { finger_count: 3 });
        assert_eq!(touchpad.speed_target(Some(0.5)), None);
    }

    #[test]
    fn restores_the_original_speed_after_reloads() {
        let mut mouse = Pointer::default();
        mouse.update(device::Event::TapSupport { finger_count: 0 });
        mouse.update(speed(-0.25));
        assert_eq!(mouse.speed_target(None), None);
        assert_eq!(mouse.speed_target(Some(0.0)), Some(0.0));
        mouse.update(speed(0.0));
        assert_eq!(mouse.speed_target(Some(0.0)), None);
        assert_eq!(mouse.speed_target(Some(0.75)), Some(0.75));
        mouse.update(speed(0.75));
        assert_eq!(mouse.speed_target(None), Some(-0.25));
        assert_eq!(mouse.speed_target(None), None);
    }
}
