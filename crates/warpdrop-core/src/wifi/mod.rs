pub mod netinfo;
pub mod server;
pub mod share_handlers;
pub mod upload_handlers;

pub use netinfo::{
    detect_lan_ips, generate_token, render_svg_qr, render_terminal_qr, LanInterface,
};
pub use server::{WifiMode, WifiServer};
