//! Hybrid CPU/GPU canvas.
//!
//! The diagram is rasterised on the CPU with Cairo (crisp text and shapes) into fixed-size
//! tiles that are uploaded once as GPU textures. Every frame the GPU only composites the
//! visible tiles at the current pan offset, plus a few cheap layers (grid, the items being
//! dragged, selection). Panning therefore costs almost nothing, whatever the diagram size;
//! tiles are only re-rendered when the content, zoom level, theme or display scale changes.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hasher;
use std::time::{Duration, Instant};

/// Tile edge in device pixels.
pub const TILE: i32 = 512;

// ───────────────────────────── widget ─────────────────────────────

type DrawFn = Box<dyn Fn(&Canvas, &gtk::Snapshot)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        pub draw: RefCell<Option<DrawFn>>,
        /// Minimum time between frames (frame-rate cap), None = follow the display.
        pub min_interval: Cell<Option<Duration>>,
        pub last_frame: Cell<Option<Instant>>,
        pub pending: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "RelatangleCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.last_frame.set(Some(Instant::now()));
            if let Some(f) = self.draw.borrow().as_ref() {
                f(&self.obj(), snapshot);
            }
        }
    }
}

glib::wrapper! {
    /// A widget that renders through a snapshot callback (GPU render nodes).
    pub struct Canvas(ObjectSubclass<imp::Canvas>) @extends gtk::Widget;
}

impl Default for Canvas {
    fn default() -> Self {
        let c: Canvas = glib::Object::new();
        // never paint outside our allocation (tiles extend past the edges)
        c.set_overflow(gtk::Overflow::Hidden);
        c
    }
}

impl Canvas {
    pub fn set_draw(&self, f: impl Fn(&Canvas, &gtk::Snapshot) + 'static) {
        *self.imp().draw.borrow_mut() = Some(Box::new(f));
    }

    /// Cap the frame rate (power saver), or None to draw at the display's refresh rate.
    pub fn set_max_fps(&self, fps: Option<u32>) {
        self.imp().min_interval.set(fps.map(|f| Duration::from_secs_f64(1.0 / f.max(1) as f64)));
    }

    /// Ask for a new frame, respecting the frame-rate cap: requests arriving sooner than
    /// the cap allows are merged into one frame drawn when the interval has passed.
    pub fn request_draw(&self) {
        let imp = self.imp();
        let Some(min) = imp.min_interval.get() else {
            self.queue_draw();
            return;
        };
        let since = imp.last_frame.get().map_or(min, |t| t.elapsed());
        if since >= min {
            self.queue_draw();
        } else if !imp.pending.replace(true) {
            let w = self.downgrade();
            glib::timeout_add_local_once(min - since, move || {
                if let Some(c) = w.upgrade() {
                    c.imp().pending.set(false);
                    c.queue_draw();
                }
            });
        }
    }

    /// Device pixels per logical pixel (fractional scaling aware).
    pub fn device_scale(&self) -> f64 {
        self.native()
            .and_then(|n| n.surface())
            .map(|s| s.scale())
            .filter(|s| *s > 0.0)
            .unwrap_or(self.scale_factor() as f64)
    }
}

// ───────────────────────────── change detection ─────────────────────────────

struct HashWriter(std::collections::hash_map::DefaultHasher);

impl std::io::Write for HashWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.write(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Cheap content fingerprint: streams the serialised items into a hasher (no allocation).
pub fn fingerprint<'a, T: serde::Serialize + 'a>(items: impl IntoIterator<Item = &'a T>, salt: u64) -> u64 {
    let mut w = HashWriter(Default::default());
    w.0.write_u64(salt);
    for it in items {
        let _ = serde_json::to_writer(&mut w, it);
        w.0.write_u8(0);
    }
    w.0.finish()
}

// ───────────────────────────── textures ─────────────────────────────

/// Upload a Cairo image surface as an immutable GPU texture.
pub fn texture_from_surface(mut surf: cairo::ImageSurface) -> Option<gdk::Texture> {
    surf.flush();
    let (w, h, stride) = (surf.width(), surf.height(), surf.stride() as usize);
    let data = surf.data().ok()?.to_vec();
    #[cfg(target_endian = "little")]
    let fmt = gdk::MemoryFormat::B8g8r8a8Premultiplied;
    #[cfg(target_endian = "big")]
    let fmt = gdk::MemoryFormat::A8r8g8b8Premultiplied;
    Some(gdk::MemoryTexture::new(w, h, fmt, &glib::Bytes::from_owned(data), stride).upcast())
}

// ───────────────────────────── tile cache ─────────────────────────────

/// Everything that changes what a tile looks like (pan offset deliberately excluded).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct TileKey {
    pub content: u64,
    pub zoom: u64,
    pub scale: u64,
    pub dark: bool,
}

impl TileKey {
    pub fn new(content: u64, zoom: f64, scale: f64, dark: bool) -> Self {
        TileKey { content, zoom: zoom.to_bits(), scale: scale.to_bits(), dark }
    }
}

struct Tile {
    /// None = nothing intersects this tile (nothing to upload or composite).
    tex: Option<gdk::Texture>,
    used: u64,
}

#[derive(Default)]
pub struct Tiles {
    key: TileKey,
    tiles: HashMap<(i64, i64), Tile>,
    frame: u64,
}

impl Tiles {
    /// Switch to a new key; all tiles rendered for another key are dropped.
    pub fn set_key(&mut self, key: TileKey) {
        if key != self.key {
            self.key = key;
            self.tiles.clear();
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
    }

    pub fn has(&self, ij: (i64, i64)) -> bool {
        self.tiles.contains_key(&ij)
    }

    /// Cached tile, or render it now with `render`.
    pub fn get(&mut self, ij: (i64, i64), render: impl FnOnce() -> Option<gdk::Texture>) -> Option<gdk::Texture> {
        let frame = self.frame;
        let t = self.tiles.entry(ij).or_insert_with(|| Tile { tex: render(), used: frame });
        t.used = frame;
        t.tex.clone()
    }

    /// Render a tile ahead of time (prefetch), without marking it as used this frame.
    pub fn prefetch(&mut self, ij: (i64, i64), render: impl FnOnce() -> Option<gdk::Texture>) {
        let frame = self.frame.saturating_sub(1);
        self.tiles.entry(ij).or_insert_with(|| Tile { tex: render(), used: frame });
    }

    /// Keep memory bounded: drop the least recently used tiles beyond `max`.
    pub fn evict(&mut self, max: usize) {
        if self.tiles.len() <= max {
            return;
        }
        let mut v: Vec<((i64, i64), u64)> = self.tiles.iter().map(|(k, t)| (*k, t.used)).collect();
        v.sort_by_key(|x| x.1);
        let n = self.tiles.len() - max;
        for (k, _) in v.into_iter().take(n) {
            self.tiles.remove(&k);
        }
    }

    /// All rendered (non-empty) tiles, consuming the cache.
    pub fn into_textures(self) -> Vec<((i64, i64), gdk::Texture)> {
        self.tiles.into_iter().filter_map(|(k, t)| t.tex.map(|x| (k, x))).collect()
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    pub fn textures(&self) -> usize {
        self.tiles.values().filter(|t| t.tex.is_some()).count()
    }
}

/// Tile indices covering the logical rect [x0, x1) × [y0, y1) in zoomed-world space,
/// where one tile spans `t` logical pixels.
pub fn tile_range(x0: f64, y0: f64, x1: f64, y1: f64, t: f64) -> (i64, i64, i64, i64) {
    ((x0 / t).floor() as i64, (y0 / t).floor() as i64, ((x1 / t).ceil() as i64) - 1, ((y1 / t).ceil() as i64) - 1)
}

// ───────────────────────────── frame statistics ─────────────────────────────

/// Rolling frame statistics for the optional FPS overlay.
#[derive(Default)]
pub struct Stats {
    frames: std::collections::VecDeque<Instant>,
    cpu: Duration,
    pub tiles_rendered: usize,
}

impl Stats {
    pub fn frame(&mut self, cpu: Duration) {
        let now = Instant::now();
        self.frames.push_back(now);
        while self.frames.front().map_or(false, |t| now.duration_since(*t) > Duration::from_secs(1)) {
            self.frames.pop_front();
        }
        // exponential moving average of the CPU time spent building a frame
        self.cpu = if self.cpu.is_zero() { cpu } else { self.cpu.mul_f64(0.9) + cpu.mul_f64(0.1) };
    }

    /// Frames drawn in the last second.
    pub fn fps(&self) -> usize {
        self.frames.len()
    }

    pub fn cpu_ms(&self) -> f64 {
        self.cpu.as_secs_f64() * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_range_covers_viewport() {
        // 1000 logical px wide starting at -10 with 256 px tiles: tiles -1..=3
        assert_eq!(tile_range(-10.0, 0.0, 990.0, 256.0, 256.0), (-1, 0, 3, 0));
        assert_eq!(tile_range(0.0, 0.0, 512.0, 512.0, 256.0), (0, 0, 1, 1));
    }

    #[test]
    fn fingerprint_changes_with_content() {
        let a = vec![1u32, 2, 3];
        let b = vec![1u32, 2, 4];
        assert_eq!(fingerprint(&a, 0), fingerprint(&a, 0));
        assert_ne!(fingerprint(&a, 0), fingerprint(&b, 0));
        assert_ne!(fingerprint(&a, 0), fingerprint(&a, 1));
    }

    #[test]
    fn tiles_lru_eviction() {
        let mut t = Tiles::default();
        for i in 0..10 {
            t.begin_frame();
            t.get((i, 0), || None);
        }
        t.evict(4);
        assert_eq!(t.len(), 4);
        assert!(t.has((9, 0)) && !t.has((0, 0)));
    }
}
