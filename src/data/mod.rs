// SPDX-License-Identifier: GPL-3.0-only
pub mod away;
pub mod directory;
pub mod fprint;
pub mod http;
pub mod guard;
pub mod keys;
pub mod later;
pub mod lock;
#[allow(dead_code)]
pub mod lockstate;
pub(crate) use crate::intact;
pub mod maps;
pub mod prefs;
pub mod reset;
pub mod save_as;
pub mod segments;
pub mod terrain;

use std::path::PathBuf;

/// The app's private data: maps, search, routing and terrain data, saved places (~/.local/share/mapsctrl).
pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join("mapsctrl")
}
