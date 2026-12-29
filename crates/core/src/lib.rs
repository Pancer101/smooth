//! Everything the shell decides without asking Windows. All of it is unit-tested.
pub mod agents;
pub mod banner;
pub mod batteries;
pub mod bluetooth;
pub mod bubble;
pub mod calc;
pub mod codes;
pub mod config;
pub mod date;
pub mod edit;
pub mod feeds;
pub mod folders;
pub mod games;
pub mod i18n;
pub mod ics;
pub mod island;
pub mod layout;
pub mod looks;
pub mod media;
pub mod quickadd;
pub mod release;
pub mod removal;
pub mod search;
pub mod shortcut;
pub mod start;
pub mod start_import;
pub mod stash;
pub mod store;
pub mod tasks;
pub mod telegram;
pub mod toast;
pub mod tray_menu;
pub mod usage;
pub mod window_motion;

pub use smooth_shapes::{color, geom, rect, Rect};

/// The one place the product name lives.
pub const APP: &str = "Smooth";
