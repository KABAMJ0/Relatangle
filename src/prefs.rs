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
    pub show_grid: bool,
    pub show_minimap: bool,
    /// Frame-rate / render-time overlay on the canvas.
    pub show_fps: bool,
    /// Cap the canvas at 30 fps and skip background pre-rendering.
    pub power_saver: bool,
    /// Draw the window with the GPU (GTK's GL/Vulkan renderer). Off = software rendering
    /// with Cairo, which works everywhere. Applied at startup.
    pub gpu_rendering: bool,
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
            show_grid: true,
            show_minimap: true,
            show_fps: false,
            power_saver: true,
            gpu_rendering: false,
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

// ───────────────────────────── recent projects ─────────────────────────────

const MAX_RECENT: usize = 8;

fn recent_path() -> PathBuf {
    glib::user_config_dir().join("relatangle").join("recent.json")
}

/// Recently opened or saved projects, newest first (missing files are left out).
pub fn recent() -> Vec<PathBuf> {
    std::fs::read_to_string(recent_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.exists())
        .collect()
}

fn save_recent(list: &[PathBuf]) {
    let p = recent_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(p, s);
    }
}

pub fn add_recent(path: &std::path::Path) {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut list = recent();
    list.retain(|p| p != &path);
    list.insert(0, path);
    list.truncate(MAX_RECENT);
    save_recent(&list);
}

pub fn clear_recent() {
    save_recent(&[]);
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
        assert!(!p.gpu_rendering && p.power_saver);
    }
}
