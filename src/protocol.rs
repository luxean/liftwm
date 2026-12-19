// Stable XML from River 0.5.2, under the MIT license included in each file.
pub mod wm {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/river-window-management-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/river-window-management-v1.xml");
}

pub mod xkb {
    use super::wm::river_seat_v1;
    use wayland_client;
    pub mod __interfaces {
        use super::super::wm::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/river-xkb-bindings-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/river-xkb-bindings-v1.xml");
}

pub mod layer {
    use super::wm::{river_output_v1, river_seat_v1};
    use wayland_client;
    pub mod __interfaces {
        use super::super::wm::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/river-layer-shell-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/river-layer-shell-v1.xml");
}
