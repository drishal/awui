//! Connector metadata remains available alongside the other native view models, while the
//! blocking client and server share its wire shapes through `awui-api` without a crate cycle.
pub use awui_api::mcp_inventory::*;
