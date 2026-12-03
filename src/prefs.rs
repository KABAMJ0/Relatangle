//! User-configurable window layout, persisted as JSON in the user config dir.

use gtk::glib;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PropsPos {
    /// Floating card above the canvas (can be dragged by its title).
    #[default]
    Floating,
    DockLeft,
    DockRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub sidebar_right: bool,
    pub props: PropsPos,
    /// Top-left position of the floating card inside the canvas; None = top-right corner.
    pub float_pos: Option<(i32, i32)>,
    pub toolbar_bottom: bool,
    pub zoom: Corner,
    pub show_palette: bool,
    pub show_tabs: bool,
    pub show_status: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            sidebar_right: false,
            props: PropsPos::Floating,
            float_pos: None,
            toolbar_bottom: false,
            zoom: Corner::BottomRight,
            show_palette: true,
            show_tabs: true,
            show_status: true,
        }
    }
}

fn path() -> PathBuf {
    glib::user_config_dir().join("relatangle").join("layout.json")
}

impl Layout {
    pub fn load() -> Layout {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_partial() {
        let l = Layout { sidebar_right: true, props: PropsPos::DockLeft, float_pos: Some((10, 20)), ..Default::default() };
        let s = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&s).unwrap(), l);
        // Missing fields fall back to defaults (forward/backward compatible files).
        let p: Layout = serde_json::from_str(r#"{"toolbar_bottom":true}"#).unwrap();
        assert!(p.toolbar_bottom && p.show_palette && p.props == PropsPos::Floating);
    }
}
