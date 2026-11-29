//! Client bindings generated from the vendored river protocol XML files.
#![allow(dead_code, non_upper_case_globals, non_camel_case_types, clippy::all)]

pub mod wm {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/river-window-management-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../protocols/river-window-management-v1.xml");
}

pub mod xkb {
    use super::wm::*;
    use wayland_client;

    pub mod __interfaces {
        use super::super::wm::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/river-xkb-bindings-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../../protocols/river-xkb-bindings-v1.xml");
}
