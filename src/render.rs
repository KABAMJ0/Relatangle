//! Cairo / Pango rendering of diagrams plus the geometry used for hit testing.
use crate::model::*;
use gtk::cairo::Context;
use gtk::pango;
use pango::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f64::consts::PI;

// ───────────────────────────── colours ─────────────────────────────

#[derive(Clone, Copy, Debug)]
pub struct C(pub f64, pub f64, pub f64, pub f64);

impl C {
    pub fn hex(s: &str) -> C {
        let s = s.trim_start_matches('#');
        let p = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
        C(p(0), p(2), p(4), 1.0)
    }
    pub fn a(self, a: f64) -> C {
        C(self.0, self.1, self.2, a)
    }
}

pub const PALETTE: [&str; 8] = [
    "#3584e4", "#9141ac", "#26a269", "#e66100", "#e01b24", "#2190a4", "#c061cb", "#77767b",
];

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Theme {
    pub dark: bool,
    pub bg: C,
    pub grid: C,
    pub node: C,
    pub border: C,
    pub text: C,
    pub muted: C,
    pub edge: C,
    pub sel: C,
    pub note: C,
    pub note_border: C,
    pub note_text: C,
    pub container: C,
    pub container_border: C,
    pub solid: C,
    pub on_accent: C,
}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            dark: true,
            bg: C::hex("#1e1e20"),
            grid: C::hex("#3a3a3f"),
            node: C::hex("#2a2a2e"),
            border: C::hex("#46464d"),
            text: C::hex("#ececf0"),
            muted: C::hex("#9a9aa3"),
            edge: C::hex("#a3a3ad"),
            sel: C::hex("#62a0ea"),
            note: C::hex("#3b3523"),
            note_border: C::hex("#c8a94a"),
            note_text: C::hex("#f1e4b8"),
            container: C(1.0, 1.0, 1.0, 0.025),
            container_border: C::hex("#5a5a63"),
            solid: C::hex("#ececf0"),
            on_accent: C::hex("#ffffff"),
        }
    }
    pub fn light() -> Theme {
        Theme {
            dark: false,
            bg: C::hex("#fafafb"),
            grid: C::hex("#d2d2d8"),
            node: C::hex("#ffffff"),
            border: C::hex("#cfcfd6"),
            text: C::hex("#1f1f24"),
            muted: C::hex("#6c6c75"),
            edge: C::hex("#5e5e68"),
            sel: C::hex("#1c71d8"),
            note: C::hex("#fff7d1"),
            note_border: C::hex("#c9a227"),
            note_text: C::hex("#4a3f12"),
            container: C(0.0, 0.0, 0.0, 0.025),
            container_border: C::hex("#a8a8b2"),
            solid: C::hex("#2a2a30"),
            on_accent: C::hex("#ffffff"),
        }
    }
}

pub struct Paint {
    pub t: Theme,
    /// Icon mode: no text, used for palette / sidebar icons.
    pub icon: bool,
    pub sel_edge: Option<u64>,
}

pub fn accent(n: &Node) -> C {
    C::hex(PALETTE[n.color.unwrap_or(n.kind.default_color()) % PALETTE.len()])
}

// ───────────────────────────── text ─────────────────────────────

#[derive(Clone, Copy)]
pub struct F {
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub underline: bool,
}
pub const BODY: F = F { size: 13.0, bold: false, italic: false, mono: false, underline: false };
pub const BOLD: F = F { size: 13.0, bold: true, italic: false, mono: false, underline: false };
pub const TITLE: F = F { size: 14.0, bold: true, italic: false, mono: false, underline: false };
pub const SMALL: F = F { size: 11.0, bold: false, italic: false, mono: false, underline: false };
pub const MONO: F = F { size: 12.0, bold: false, italic: false, mono: true, underline: false };

impl F {
    fn it(mut self, v: bool) -> F {
        self.italic = v;
        self
    }
    fn ul(mut self, v: bool) -> F {
        self.underline = v;
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Al {
    L,
    C,
    R,
}

fn configure(l: &pango::Layout, s: &str, f: F, center: bool) {
    let mut fd = pango::FontDescription::new();
    fd.set_family(match (f.mono, cfg!(windows)) {
        (true, true) => "Consolas",
        (false, true) => "Segoe UI",
        (true, false) => "Monospace",
        (false, false) => "Sans",
    });
    fd.set_absolute_size(f.size * pango::SCALE as f64);
    if f.bold {
        fd.set_weight(pango::Weight::Bold);
    }
    if f.italic {
        fd.set_style(pango::Style::Italic);
    }
    l.set_font_description(Some(&fd));
    l.set_text(s);
    if center {
        l.set_alignment(pango::Alignment::Center);
    }
    if f.underline {
        let al = pango::AttrList::new();
        al.insert(pango::AttrInt::new_underline(pango::Underline::Single));
        l.set_attributes(Some(&al));
    }
}

thread_local! {
    static PCTX: pango::Context = pangocairo::FontMap::default().create_context();
}

/// Measure text in pixels (width, height).
pub fn measure(s: &str, f: F) -> (f64, f64) {
    if s.is_empty() {
        return (0.0, f.size * 1.3);
    }
    PCTX.with(|c| {
        let l = pango::Layout::new(c);
        configure(&l, s, f, false);
        let (w, h) = l.size();
        (w as f64 / pango::SCALE as f64, h as f64 / pango::SCALE as f64)
    })
}

/// Draw text with its vertical centre at `cy`.
pub fn text(cr: &Context, p: &Paint, s: &str, x: f64, cy: f64, f: F, col: C, al: Al) {
    if p.icon || s.is_empty() {
        return;
    }
    let l = pangocairo::functions::create_layout(cr);
    configure(&l, s, f, al == Al::C);
    let (w, h) = l.size();
    let (w, h) = (w as f64 / pango::SCALE as f64, h as f64 / pango::SCALE as f64);
    let x0 = match al {
        Al::L => x,
        Al::C => x - w / 2.0,
        Al::R => x - w,
    };
    cr.move_to(x0, cy - h / 2.0);
    set(cr, col);
    pangocairo::functions::show_layout(cr, &l);
}

/// Draw text with its top-left corner at (x, y).
fn text_top(cr: &Context, p: &Paint, s: &str, x: f64, y: f64, f: F, col: C) {
    if p.icon || s.is_empty() {
        return;
    }
    let l = pangocairo::functions::create_layout(cr);
    configure(&l, s, f, false);
    cr.move_to(x, y);
    set(cr, col);
    pangocairo::functions::show_layout(cr, &l);
}

// ───────────────────────────── primitives ─────────────────────────────

pub fn set(cr: &Context, c: C) {
    cr.set_source_rgba(c.0, c.1, c.2, c.3);
}

pub fn rrect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn top_rounded(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.move_to(x, y + h);
    cr.line_to(x, y + r);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.line_to(x + w - r, y);
    cr.arc(x + w - r, y + r, r, 1.5 * PI, 2.0 * PI);
    cr.line_to(x + w, y + h);
    cr.close_path();
}

fn fill_stroke(cr: &Context, fill: C, stroke: C, lw: f64) {
    set(cr, fill);
    cr.fill_preserve().ok();
    set(cr, stroke);
    cr.set_line_width(lw);
    cr.stroke().ok();
}

fn line(cr: &Context, x1: f64, y1: f64, x2: f64, y2: f64, c: C, lw: f64) {
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
    set(cr, c);
    cr.set_line_width(lw);
    cr.stroke().ok();
}

fn dashed(cr: &Context, on: bool) {
    if on {
        cr.set_dash(&[6.0, 4.0], 0.0);
    } else {
        cr.set_dash(&[], 0.0);
    }
}

fn circle(cr: &Context, cx: f64, cy: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(cx, cy, r, 0.0, 2.0 * PI);
    cr.close_path();
}

fn diamond(cr: &Context, x: f64, y: f64, w: f64, h: f64) {
    cr.move_to(x + w / 2.0, y);
    cr.line_to(x + w, y + h / 2.0);
    cr.line_to(x + w / 2.0, y + h);
    cr.line_to(x, y + h / 2.0);
    cr.close_path();
}

fn stick_figure(cr: &Context, cx: f64, y: f64, col: C) {
    set(cr, col);
    cr.set_line_width(2.0);
    circle(cr, cx, y + 10.0, 8.5);
    cr.stroke().ok();
    cr.move_to(cx, y + 19.0);
    cr.line_to(cx, y + 42.0);
    cr.move_to(cx - 15.0, y + 27.0);
    cr.line_to(cx + 15.0, y + 27.0);
    cr.move_to(cx, y + 42.0);
    cr.line_to(cx - 13.0, y + 60.0);
    cr.move_to(cx, y + 42.0);
    cr.line_to(cx + 13.0, y + 60.0);
    cr.stroke().ok();
}

// ───────────────────────────── sizing ─────────────────────────────

pub fn header_h(n: &Node) -> f64 {
    if n.stereotype.is_empty() {
        36.0
    } else {
        50.0
    }
}

fn sec_h(lines: &[String]) -> f64 {
    if lines.is_empty() {
        10.0
    } else {
        lines.len() as f64 * 22.0 + 12.0
    }
}

pub struct Row {
    pub vis: Option<char>,
    pub main: String,
    pub ty: String,
    pub stat: bool,
    pub abs: bool,
}

pub fn parse_row(s: &str) -> Row {
    let stat = s.contains("{static}");
    let abs = s.contains("{abstract}");
    let mut s = s.replace("{static}", "").replace("{abstract}", "").trim().to_string();
    let mut vis = None;
    if let Some(c) = s.chars().next() {
        if "+-#~".contains(c) && s.len() > 1 {
            vis = Some(c);
            s = s[1..].trim_start().to_string();
        }
    }
    let lp = s.rfind(')');
    let (main, ty) = match s.rfind(':') {
        Some(i) if i > 0 && lp.map_or(true, |p| i > p) && !s[i + 1..].contains('=') => {
            (s[..i].trim().to_string(), s[i + 1..].trim().to_string())
        }
        _ => (s.clone(), String::new()),
    };
    Row { vis, main, ty, stat, abs }
}

fn row_width(r: &Row) -> f64 {
    let mut w = 30.0 + measure(&r.main, BODY).0 + 16.0;
    if !r.ty.is_empty() {
        w += measure(" : ", BODY).0 + measure(&r.ty, BODY).0;
    }
    w
}

pub fn lifeline_head(n: &Node) -> f64 {
    if n.kind == NK::ActorLifeline {
        88.0
    } else {
        40.0
    }
}

fn timeline_label_w(n: &Node) -> f64 {
    let mut w = measure(&n.name, BOLD).0 + 24.0;
    for s in &n.attrs {
        w = w.max(measure(s, SMALL).0 + 24.0);
    }
    w.max(90.0)
}

fn package_tab_w(n: &Node) -> f64 {
    (measure(&n.name, BOLD).0 + 26.0).max(70.0)
}

// ───────────────────────────── fast hashing & size cache ─────────────────────────────

/// Small, fast non-cryptographic hasher (FxHash) for change detection and caches.
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);

impl std::hash::Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        let mut c = bytes.chunks_exact(8);
        for w in &mut c {
            self.add(u64::from_le_bytes(w.try_into().unwrap()));
        }
        for &b in c.remainder() {
            self.add(b as u64);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl Fx {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// Hash of everything that affects how a node looks (geometry, text, colour…).
pub fn hash_node(h: &mut Fx, n: &Node) {
    use std::hash::Hash;
    n.id.hash(h);
    n.kind.hash(h);
    for f in [n.x, n.y, n.w, n.h, n.duration] {
        f.to_bits().hash(h);
    }
    n.name.hash(h);
    n.stereotype.hash(h);
    n.attrs.hash(h);
    n.methods.hash(h);
    n.text.hash(h);
    n.guards.hash(h);
    n.color.hash(h);
}

/// Hash of everything that affects how an edge looks.
pub fn hash_edge(h: &mut Fx, e: &Edge) {
    use std::hash::Hash;
    e.id.hash(h);
    e.kind.hash(h);
    e.from.hash(h);
    e.to.hash(h);
    e.label.hash(h);
    e.src_mult.hash(h);
    e.tgt_mult.hash(h);
    e.ortho.hash(h);
    e.y.map(f64::to_bits).hash(h);
}

/// Content fingerprint of the drawable parts of a diagram (no allocation, no formatting).
pub fn diagram_hash(d: &Diagram, node_ok: &dyn Fn(&Node) -> bool, edge_ok: &dyn Fn(&Edge) -> bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = Fx::default();
    d.dtype.hash(&mut h);
    for n in d.nodes.iter().filter(|n| node_ok(n)) {
        hash_node(&mut h, n);
    }
    h.write_u64(u64::MAX);
    for e in d.edges.iter().filter(|e| edge_ok(e)) {
        hash_edge(&mut h, e);
    }
    h.finish()
}

thread_local! {
    /// Minimum node sizes keyed by (kind, text): measuring text with Pango is the costly part
    /// of layout, and while elements are dragged around their text doesn't change.
    static SIZE_CACHE: RefCell<HashMap<u64, (f64, f64)>> = RefCell::new(HashMap::new());
}

fn min_size(n: &Node) -> (f64, f64) {
    use std::hash::{Hash, Hasher};
    let mut h = Fx::default();
    n.kind.hash(&mut h);
    n.name.hash(&mut h);
    n.stereotype.hash(&mut h);
    n.attrs.hash(&mut h);
    n.methods.hash(&mut h);
    n.text.hash(&mut h);
    let key = h.finish();
    if let Some(s) = SIZE_CACHE.with(|c| c.borrow().get(&key).copied()) {
        return s;
    }
    let s = measure_min_size(n);
    SIZE_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 100_000 {
            c.clear();
        }
        c.insert(key, s);
    });
    s
}

fn measure_min_size(n: &Node) -> (f64, f64) {
    use NK::*;
    let (tw, th) = measure(&n.name, BODY);
    match n.kind {
        k if k.class_like() => {
            let name_f = if n.kind == Object { BOLD.ul(true) } else { TITLE };
            let mut w = 160f64.max(measure(&n.name, name_f).0 + 32.0);
            if !n.stereotype.is_empty() {
                w = w.max(measure(&format!("«{}»", n.stereotype), SMALL).0 + 32.0);
            }
            for l in n.attrs.iter().chain(n.methods.iter()) {
                w = w.max(row_width(&parse_row(l)));
            }
            let mut h = header_h(n) + sec_h(&n.attrs);
            if k.has_methods() {
                h += sec_h(&n.methods);
            }
            (w.ceil(), h)
        }
        Note => (120f64.max(tw + 30.0), 50f64.max(th + 22.0)),
        Actor => (50f64.max(tw + 12.0), 86.0),
        UseCase => (150f64.max(tw * 1.25 + 40.0), 60f64.max(th + 30.0)),
        Action | ObjectNode => (120f64.max(tw + 40.0), 44f64.max(th + 22.0)),
        SendSignal | AcceptEvent => (130f64.max(tw + 50.0), 44f64.max(th + 22.0)),
        State => {
            let mut w = 130f64.max(measure(&n.name, BOLD).0 + 40.0);
            for a in &n.attrs {
                w = w.max(measure(a, BODY).0 + 28.0);
            }
            let h = if n.attrs.is_empty() { 46.0 } else { 46.0 + n.attrs.len() as f64 * 18.0 + 10.0 };
            (w, h)
        }
        Component | Artifact => {
            let st = if n.stereotype.is_empty() { 0.0 } else { measure(&n.stereotype, SMALL).0 };
            (170f64.max(measure(&n.name, BOLD).0 + 70.0).max(st + 70.0), 72.0)
        }
        Part => (120f64.max(tw + 30.0), 50.0),
        InteractionRef => (180f64.max(tw + 70.0), 70.0),
        Lifeline => (110f64.max(measure(&n.name, BOLD).0 + 30.0), 140.0),
        ActorLifeline => (80f64.max(tw + 20.0), 160.0),
        Activation => (14.0, 24.0),
        Bar => (6.0, 6.0),
        Decision => (50.0, 50.0),
        Choice => (34.0, 34.0),
        Initial | Final | FlowFinal => (26.0, 26.0),
        History => (30.0, 30.0),
        ProvidedInterface => (22.0, 22.0),
        Port => (16.0, 16.0),
        Boundary => (160f64.max(tw + 40.0), 100.0),
        Package => ((package_tab_w(n) + 40.0).max(140.0), 90.0),
        Swimlane => (120f64.max(tw + 30.0), 200.0),
        Fragment => (160.0, 80.0),
        CompositeState | Structured => (160f64.max(tw + 40.0), 90.0),
        DeployNode | Device | ExecEnv => (160f64.max(measure(&n.name, BOLD).0 + 60.0), 100.0),
        Timeline => (timeline_label_w(n) + 240.0, 60.0 + n.attrs.len().max(1) as f64 * 26.0),
        DeepHistory => (30.0, 30.0),
        Junction => (16.0, 16.0),
        Terminate => (22.0, 22.0),
        EntryPoint | ExitPoint => (20.0, 20.0),
        RequiredInterface => (22.0, 22.0),
        Pin => (14.0, 14.0),
        TimeEvent => (24.0, 30.0),
        Collaboration => (160f64.max(tw * 1.25 + 40.0), 70f64.max(th + 30.0)),
        Frame => (200.0, 120.0),
        _ => (100.0, 40.0),
    }
}

/// Apply size constraints for a node (auto-size or minimum sizes).
pub fn layout_node(n: &mut Node) {
    let (mw, mh) = min_size(n);
    match n.kind.resize() {
        Resize::None => {
            n.w = mw;
            n.h = mh;
        }
        Resize::Both => {
            n.w = n.w.max(mw);
            n.h = n.h.max(mh);
        }
        Resize::Vertical => {
            n.w = mw;
            n.h = n.h.max(mh);
        }
    }
}

/// Lay out every node and stretch lifelines to cover all messages.
pub fn prepare(d: &mut Diagram) {
    for n in d.nodes.iter_mut() {
        layout_node(n);
    }
    if d.dtype == DT::Sequence {
        let max_y = d.edges.iter().filter_map(|e| e.y.map(|y| y + if e.from == e.to { 26.0 } else { 0.0 })).fold(0.0, f64::max);
        let max_a = d.nodes.iter().filter(|n| n.kind == NK::Activation).map(|n| n.y + n.h).fold(0.0, f64::max);
        let bottom = max_y.max(max_a) + 40.0;
        for n in d.nodes.iter_mut().filter(|n| n.kind.is_lifeline()) {
            if n.y + n.h < bottom {
                n.h = bottom - n.y;
            }
        }
    }
}

// ───────────────────────────── node drawing ─────────────────────────────

pub fn draw_node(cr: &Context, p: &Paint, n: &Node) {
    use NK::*;
    let t = &p.t;
    let (x, y, w, h) = (n.x, n.y, n.w, n.h);
    let ac = accent(n);
    cr.set_dash(&[], 0.0);
    match n.kind {
        k if k.class_like() => draw_class(cr, p, n),
        Note => {
            cr.move_to(x, y);
            cr.line_to(x + w - 14.0, y);
            cr.line_to(x + w, y + 14.0);
            cr.line_to(x + w, y + h);
            cr.line_to(x, y + h);
            cr.close_path();
            fill_stroke(cr, t.note, t.note_border, 1.2);
            cr.move_to(x + w - 14.0, y);
            cr.line_to(x + w - 14.0, y + 14.0);
            cr.line_to(x + w, y + 14.0);
            set(cr, t.note_border);
            cr.stroke().ok();
            text_top(cr, p, &n.name, x + 11.0, y + 10.0, BODY, t.note_text);
        }
        Actor => {
            set(cr, C(0.0, 0.0, 0.0, 0.0));
            stick_figure(cr, x + w / 2.0, y + 2.0, t.solid);
            text(cr, p, &n.name, x + w / 2.0, y + 76.0, BOLD, t.text, Al::C);
        }
        UseCase => {
            cr.save().ok();
            cr.translate(x + w / 2.0, y + h / 2.0);
            cr.scale(w / 2.0, h / 2.0);
            circle(cr, 0.0, 0.0, 1.0);
            cr.restore().ok();
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        Boundary => {
            rrect(cr, x, y, w, h, 6.0);
            fill_stroke(cr, t.container, t.container_border, 1.5);
            text(cr, p, &n.name, x + w / 2.0, y + 18.0, TITLE, t.text, Al::C);
        }
        Initial => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0);
            set(cr, t.solid);
            cr.fill().ok();
        }
        Final => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 0.8);
            set(cr, t.solid);
            cr.set_line_width(1.6);
            cr.stroke().ok();
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 5.5);
            cr.fill().ok();
        }
        FlowFinal => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 0.8);
            fill_stroke(cr, t.node, t.solid, 1.6);
            let o = w / 2.0 * 0.62;
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            line(cr, cx - o, cy - o, cx + o, cy + o, t.solid, 1.6);
            line(cr, cx - o, cy + o, cx + o, cy - o, t.solid, 1.6);
        }
        History => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 0.8);
            fill_stroke(cr, t.node, t.solid, 1.6);
            text(cr, p, "H", x + w / 2.0, y + h / 2.0, BOLD, t.text, Al::C);
        }
        Action => {
            rrect(cr, x, y, w, h, 16.0);
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        ObjectNode => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        SendSignal => {
            cr.move_to(x, y);
            cr.line_to(x + w - 18.0, y);
            cr.line_to(x + w, y + h / 2.0);
            cr.line_to(x + w - 18.0, y + h);
            cr.line_to(x, y + h);
            cr.close_path();
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + (w - 10.0) / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        AcceptEvent => {
            cr.move_to(x, y);
            cr.line_to(x + w, y);
            cr.line_to(x + w, y + h);
            cr.line_to(x, y + h);
            cr.line_to(x + 18.0, y + h / 2.0);
            cr.close_path();
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + (w + 14.0) / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        Decision | Choice => {
            diamond(cr, x, y, w, h);
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + w + 6.0, y + 2.0, SMALL, t.muted, Al::L);
        }
        Bar => {
            rrect(cr, x, y, w, h, 2.0);
            set(cr, t.solid);
            cr.fill().ok();
        }
        Swimlane => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.container, t.container_border, 1.3);
            cr.rectangle(x, y, w, 34.0);
            set(cr, ac.a(0.18));
            cr.fill().ok();
            line(cr, x, y + 34.0, x + w, y + 34.0, t.container_border, 1.3);
            text(cr, p, &n.name, x + w / 2.0, y + 17.0, BOLD, t.text, Al::C);
        }
        InteractionRef => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, ac, 1.5);
            frame_tag(cr, p, x, y, "ref", ac);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0 + 6.0, BODY, t.text, Al::C);
        }
        Lifeline | ActorLifeline => {
            let cx = x + w / 2.0;
            let head = lifeline_head(n);
            dashed(cr, true);
            line(cr, cx, y + head, cx, y + h, t.muted, 1.3);
            dashed(cr, false);
            if n.kind == Lifeline {
                rrect(cr, x, y, w, 40.0, 2.0);
                set(cr, ac);
                cr.fill().ok();
                text(cr, p, &n.name, cx, y + 20.0, BOLD, t.on_accent, Al::C);
            } else {
                stick_figure(cr, cx, y + 2.0, t.solid);
                text(cr, p, &n.name, cx, y + 76.0, BOLD, t.text, Al::C);
            }
        }
        Activation => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, t.edge, 1.3);
        }
        Fragment => {
            cr.rectangle(x, y, w, h);
            set(cr, t.muted);
            cr.set_line_width(1.4);
            cr.stroke().ok();
            let tw = frame_tag(cr, p, x, y, &n.name, t.muted);
            let ops = n.guards.len().max(1);
            for k in 0..ops {
                let oy = y + k as f64 * h / ops as f64;
                if k > 0 {
                    dashed(cr, true);
                    line(cr, x, oy, x + w, oy, t.muted, 1.2);
                    dashed(cr, false);
                }
                if let Some(g) = n.guards.get(k) {
                    let gx = if k == 0 { x + tw + 10.0 } else { x + 10.0 };
                    text(cr, p, g, gx, oy + 12.0, SMALL.it(false), t.text, Al::L);
                }
            }
        }
        State => {
            rrect(cr, x, y, w, h, 14.0);
            fill_stroke(cr, t.node, ac, 1.6);
            if n.attrs.is_empty() {
                text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BOLD, t.text, Al::C);
            } else {
                text(cr, p, &n.name, x + w / 2.0, y + 18.0, BOLD, t.text, Al::C);
                line(cr, x, y + 36.0, x + w, y + 36.0, ac.a(0.6), 1.0);
                for (i, a) in n.attrs.iter().enumerate() {
                    text(cr, p, a, x + 12.0, y + 36.0 + 14.0 + i as f64 * 18.0, BODY, t.muted, Al::L);
                }
            }
        }
        CompositeState => {
            rrect(cr, x, y, w, h, 14.0);
            fill_stroke(cr, t.container, ac, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + 17.0, BOLD, t.text, Al::C);
            line(cr, x, y + 34.0, x + w, y + 34.0, ac.a(0.6), 1.0);
        }
        Structured => {
            rrect(cr, x, y, w, h, 6.0);
            fill_stroke(cr, t.container, ac, 1.6);
            text(cr, p, &n.name, x + 14.0, y + 18.0, TITLE, t.text, Al::L);
            line(cr, x, y + 36.0, x + w, y + 36.0, ac.a(0.6), 1.0);
        }
        Part => {
            rrect(cr, x, y, w, h, 3.0);
            fill_stroke(cr, t.node, ac, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BODY, t.text, Al::C);
        }
        Component => {
            rrect(cr, x, y, w, h, 5.0);
            fill_stroke(cr, t.node, ac, 1.6);
            // component icon
            let (ix, iy) = (x + w - 30.0, y + 10.0);
            cr.rectangle(ix, iy, 18.0, 22.0);
            fill_stroke(cr, t.node, ac, 1.2);
            cr.rectangle(ix - 5.0, iy + 4.0, 10.0, 5.0);
            fill_stroke(cr, t.node, ac, 1.2);
            cr.rectangle(ix - 5.0, iy + 13.0, 10.0, 5.0);
            fill_stroke(cr, t.node, ac, 1.2);
            let st = if n.stereotype.is_empty() { "component" } else { &n.stereotype };
            text(cr, p, &format!("«{}»", st), x + w / 2.0 - 10.0, y + 24.0, SMALL, t.muted, Al::C);
            text(cr, p, &n.name, x + w / 2.0 - 10.0, y + 46.0, BOLD, t.text, Al::C);
        }
        Artifact => {
            rrect(cr, x, y, w, h, 5.0);
            fill_stroke(cr, t.node, ac, 1.6);
            let (ix, iy) = (x + w - 28.0, y + 9.0);
            cr.move_to(ix, iy);
            cr.line_to(ix + 11.0, iy);
            cr.line_to(ix + 17.0, iy + 6.0);
            cr.line_to(ix + 17.0, iy + 22.0);
            cr.line_to(ix, iy + 22.0);
            cr.close_path();
            fill_stroke(cr, t.node, ac, 1.2);
            cr.move_to(ix + 11.0, iy);
            cr.line_to(ix + 11.0, iy + 6.0);
            cr.line_to(ix + 17.0, iy + 6.0);
            cr.stroke().ok();
            let st = if n.stereotype.is_empty() { "artifact" } else { &n.stereotype };
            text(cr, p, &format!("«{}»", st), x + w / 2.0 - 10.0, y + 24.0, SMALL, t.muted, Al::C);
            text(cr, p, &n.name, x + w / 2.0 - 10.0, y + 46.0, BOLD, t.text, Al::C);
        }
        ProvidedInterface => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 1.0);
            fill_stroke(cr, t.node, t.solid, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h + 11.0, SMALL, t.text, Al::C);
        }
        Port => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, t.solid, 1.5);
            text(cr, p, &n.name, x + w + 4.0, y - 6.0, SMALL, t.muted, Al::L);
        }
        Package => {
            let tw = package_tab_w(n).min(w - 20.0);
            cr.rectangle(x, y + 24.0, w, h - 24.0);
            fill_stroke(cr, t.container, ac.a(0.8), 1.4);
            top_rounded(cr, x, y, tw, 24.0, 4.0);
            set(cr, ac);
            cr.fill().ok();
            text(cr, p, &n.name, x + 12.0, y + 12.0, BOLD, t.on_accent, Al::L);
        }
        DeployNode | Device | ExecEnv => {
            let dp = 12.0;
            // top face
            cr.move_to(x, y + dp);
            cr.line_to(x + dp, y);
            cr.line_to(x + w, y);
            cr.line_to(x + w - dp, y + dp);
            cr.close_path();
            fill_stroke(cr, ac.a(0.35), ac, 1.4);
            // side face
            cr.move_to(x + w - dp, y + dp);
            cr.line_to(x + w, y);
            cr.line_to(x + w, y + h - dp);
            cr.line_to(x + w - dp, y + h);
            cr.close_path();
            fill_stroke(cr, ac.a(0.2), ac, 1.4);
            cr.rectangle(x, y + dp, w - dp, h - dp);
            fill_stroke(cr, t.container, ac, 1.4);
            let mut ty = y + dp + 18.0;
            if !n.stereotype.is_empty() {
                text(cr, p, &format!("«{}»", n.stereotype), x + 12.0, ty, SMALL, t.muted, Al::L);
                ty += 17.0;
            }
            text(cr, p, &n.name, x + 12.0, ty, BOLD, t.text, Al::L);
        }
        Timeline => draw_timeline(cr, p, n),
        DeepHistory => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0 - 0.8);
            fill_stroke(cr, t.node, t.solid, 1.6);
            text(cr, p, "H*", x + w / 2.0, y + h / 2.0, BOLD, t.text, Al::C);
        }
        Junction => {
            circle(cr, x + w / 2.0, y + h / 2.0, w / 2.0);
            set(cr, t.solid);
            cr.fill().ok();
        }
        Terminate => {
            line(cr, x, y, x + w, y + h, t.solid, 2.2);
            line(cr, x, y + h, x + w, y, t.solid, 2.2);
        }
        EntryPoint | ExitPoint => {
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            circle(cr, cx, cy, w / 2.0 - 0.8);
            fill_stroke(cr, t.node, t.solid, 1.6);
            if n.kind == ExitPoint {
                let o = w / 2.0 * 0.6;
                line(cr, cx - o, cy - o, cx + o, cy + o, t.solid, 1.5);
                line(cr, cx - o, cy + o, cx + o, cy - o, t.solid, 1.5);
            }
            text(cr, p, &n.name, x + w / 2.0, y + h + 11.0, SMALL, t.text, Al::C);
        }
        RequiredInterface => {
            // socket: half circle opening away from the owner
            cr.new_sub_path();
            cr.arc(x + w, y + h / 2.0, w / 2.0, PI / 2.0, 1.5 * PI);
            set(cr, t.solid);
            cr.set_line_width(1.8);
            cr.stroke().ok();
            text(cr, p, &n.name, x + w / 2.0, y + h + 11.0, SMALL, t.text, Al::C);
        }
        Collaboration => {
            cr.save().ok();
            cr.translate(x + w / 2.0, y + h / 2.0);
            cr.scale(w / 2.0, h / 2.0);
            circle(cr, 0.0, 0.0, 1.0);
            cr.restore().ok();
            set(cr, t.container);
            cr.fill_preserve().ok();
            dashed(cr, true);
            set(cr, ac);
            cr.set_line_width(1.6);
            cr.stroke().ok();
            dashed(cr, false);
            text(cr, p, &n.name, x + w / 2.0, y + h / 2.0, BODY.it(true), t.text, Al::C);
        }
        Pin => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, t.solid, 1.5);
            text(cr, p, &n.name, x + w + 4.0, y - 6.0, SMALL, t.muted, Al::L);
        }
        TimeEvent => {
            // hourglass
            cr.move_to(x, y);
            cr.line_to(x + w, y);
            cr.line_to(x, y + h);
            cr.line_to(x + w, y + h);
            cr.close_path();
            fill_stroke(cr, t.node, t.solid, 1.6);
            text(cr, p, &n.name, x + w / 2.0, y + h + 11.0, SMALL, t.text, Al::C);
        }
        Frame => {
            cr.rectangle(x, y, w, h);
            set(cr, t.muted);
            cr.set_line_width(1.4);
            cr.stroke().ok();
            frame_tag(cr, p, x, y, &format!("sd {}", n.name), t.muted);
        }
        _ => {
            cr.rectangle(x, y, w, h);
            fill_stroke(cr, t.node, t.border, 1.2);
        }
    }
}

/// Pentagon tag in the top-left corner of a frame. Returns its width.
fn frame_tag(cr: &Context, p: &Paint, x: f64, y: f64, label: &str, stroke: C) -> f64 {
    let tw = measure(label, BOLD).0 + 24.0;
    cr.move_to(x, y);
    cr.line_to(x + tw, y);
    cr.line_to(x + tw, y + 14.0);
    cr.line_to(x + tw - 8.0, y + 22.0);
    cr.line_to(x, y + 22.0);
    cr.close_path();
    fill_stroke(cr, p.t.node, stroke, 1.3);
    text(cr, p, label, x + 9.0, y + 11.0, BOLD, p.t.text, Al::L);
    tw
}

fn draw_class(cr: &Context, p: &Paint, n: &Node) {
    let t = &p.t;
    let (x, y, w, h) = (n.x, n.y, n.w, n.h);
    let ac = accent(n);
    let hh = header_h(n);
    rrect(cr, x, y, w, h, 6.0);
    fill_stroke(cr, t.node, t.border, 1.2);
    top_rounded(cr, x + 0.6, y + 0.6, w - 1.2, hh - 0.6, 5.5);
    set(cr, ac);
    cr.fill().ok();
    let mut ny = y + hh / 2.0;
    if !n.stereotype.is_empty() {
        text(cr, p, &format!("«{}»", n.stereotype), x + w / 2.0, y + 15.0, SMALL, t.on_accent.a(0.85), Al::C);
        ny = y + 33.0;
    }
    // UML: classifier name centred & bold, abstract in italics, instances underlined
    let f = if n.kind == NK::Object { BOLD.ul(true) } else { TITLE.it(n.kind == NK::Abstract) };
    text(cr, p, &n.name, x + w / 2.0, ny, f, t.on_accent, Al::C);

    let mut cy = y + hh;
    let mut sections: Vec<&Vec<String>> = vec![&n.attrs];
    if n.kind.has_methods() {
        sections.push(&n.methods);
    }
    for (si, sec) in sections.iter().enumerate() {
        if si > 0 {
            line(cr, x, cy, x + w, cy, t.border, 1.0);
        }
        let top = cy + 6.0;
        for (i, l) in sec.iter().enumerate() {
            let r = parse_row(l);
            let ry = top + i as f64 * 22.0 + 11.0;
            let mut tx = x + 12.0;
            if let Some(v) = r.vis {
                // UML visibility markers: + public, - private, # protected, ~ package
                let col = match v {
                    '+' => C::hex("#33d17a"),
                    '-' => C::hex("#f66151"),
                    '#' => C::hex("#f6d32d"),
                    _ => C::hex("#62a0ea"),
                };
                text(cr, p, &v.to_string(), tx + 4.0, ry, MONO, col, Al::C);
                tx += 16.0;
            }
            let mf = BODY.it(r.abs).ul(r.stat);
            text(cr, p, &r.main, tx, ry, mf, t.text, Al::L);
            if !r.ty.is_empty() {
                let mw = measure(&r.main, mf).0;
                text(cr, p, &format!(" : {}", r.ty), tx + mw, ry, BODY, t.muted, Al::L);
            }
        }
        cy += sec_h(sec);
    }
}

fn nice_step(raw: f64) -> f64 {
    if raw <= 0.0 {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * mag >= raw {
            return m * mag;
        }
    }
    10.0 * mag
}

pub fn parse_timeline(s: &str) -> Vec<(f64, String)> {
    let mut v: Vec<(f64, String)> = s
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let (a, b) = l.split_once(|c: char| c.is_whitespace() || c == ':')?;
            Some((a.trim().parse::<f64>().ok()?, b.trim().to_string()))
        })
        .collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    v
}

fn draw_timeline(cr: &Context, p: &Paint, n: &Node) {
    let t = &p.t;
    let (x, y, w, h) = (n.x, n.y, n.w, n.h);
    let ac = accent(n);
    rrect(cr, x, y, w, h, 6.0);
    fill_stroke(cr, t.node, t.border, 1.2);
    let lw = timeline_label_w(n);
    line(cr, x + lw, y, x + lw, y + h, t.border, 1.0);
    text(cr, p, &n.name, x + 12.0, y + 16.0, BOLD, t.text, Al::L);
    let states = if n.attrs.is_empty() { vec!["".to_string()] } else { n.attrs.clone() };
    let top = y + 34.0;
    let bottom = y + h - 28.0;
    let band = (bottom - top) / states.len() as f64;
    let level = |s: &str| -> f64 {
        let k = states.iter().position(|x| x == s).unwrap_or(states.len() - 1);
        top + band * (k as f64 + 0.5)
    };
    let x0 = x + lw + 12.0;
    let x1 = x + w - 16.0;
    for s in &states {
        let ly = level(s);
        text(cr, p, s, x + lw - 10.0, ly, SMALL, t.muted, Al::R);
        cr.set_dash(&[2.0, 4.0], 0.0);
        line(cr, x0, ly, x1, ly, t.grid, 1.0);
        cr.set_dash(&[], 0.0);
    }
    let ch = parse_timeline(&n.text);
    let maxt = ch.iter().map(|c| c.0).fold(0.0, f64::max);
    let dur = if n.duration > 0.0 { n.duration } else { (maxt * 1.1).max(10.0) };
    let tx = |tm: f64| x0 + (tm / dur).clamp(0.0, 1.0) * (x1 - x0);
    if !ch.is_empty() {
        let mut py = 0.0;
        for (i, (tm, st)) in ch.iter().enumerate() {
            let (cx, cy) = (tx(*tm), level(st));
            if i == 0 {
                cr.move_to(cx, cy);
            } else {
                cr.line_to(cx, py);
                cr.line_to(cx, cy);
            }
            py = cy;
        }
        cr.line_to(x1, py);
        set(cr, ac);
        cr.set_line_width(2.2);
        cr.stroke().ok();
    }
    // time axis
    let ay = y + h - 22.0;
    line(cr, x0, ay, x1, ay, t.border, 1.0);
    let step = nice_step(dur / 8.0);
    let mut tm = 0.0;
    while tm <= dur + 1e-9 {
        let cx = tx(tm);
        line(cr, cx, ay, cx, ay + 4.0, t.muted, 1.0);
        let lbl = if step.fract() == 0.0 { format!("{}", tm as i64) } else { format!("{:.1}", tm) };
        text(cr, p, &lbl, cx, ay + 12.0, SMALL, t.muted, Al::C);
        tm += step;
    }
}

// ───────────────────────────── geometry ─────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}
pub fn pt(x: f64, y: f64) -> Pt {
    Pt { x, y }
}

/// Point on the outline of `n` in the direction of `to`.
pub fn clip(n: &Node, to: Pt) -> Pt {
    let c = pt(n.cx(), n.cy());
    let (dx, dy) = (to.x - c.x, to.y - c.y);
    if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
        return c;
    }
    let (hw, hh) = (n.w / 2.0, n.h / 2.0);
    let k = match n.kind.shape() {
        Shape::Rect => {
            let kx = if dx.abs() > 1e-9 { hw / dx.abs() } else { f64::INFINITY };
            let ky = if dy.abs() > 1e-9 { hh / dy.abs() } else { f64::INFINITY };
            kx.min(ky)
        }
        Shape::Ellipse | Shape::Circle => 1.0 / ((dx / hw).powi(2) + (dy / hh).powi(2)).sqrt(),
        Shape::Diamond => 1.0 / (dx.abs() / hw + dy.abs() / hh),
    };
    pt(c.x + dx * k, c.y + dy * k)
}

/// Is `p` inside the outline of `n`?
fn inside(n: &Node, p: Pt) -> bool {
    let (dx, dy) = ((p.x - n.cx()) / (n.w / 2.0), (p.y - n.cy()) / (n.h / 2.0));
    match n.kind.shape() {
        Shape::Rect => dx.abs() <= 1.0 && dy.abs() <= 1.0,
        Shape::Ellipse | Shape::Circle => dx * dx + dy * dy <= 1.0,
        Shape::Diamond => dx.abs() + dy.abs() <= 1.0,
    }
}

/// Point where a ray from `o` (inside `n`) in direction `u` leaves the outline of `n`.
fn exit(n: &Node, o: Pt, u: (f64, f64)) -> Pt {
    let (mut lo, mut hi) = (0.0, n.w + n.h);
    for _ in 0..24 {
        let m = (lo + hi) / 2.0;
        if inside(n, pt(o.x + u.0 * m, o.y + u.1 * m)) {
            lo = m;
        } else {
            hi = m;
        }
    }
    pt(o.x + u.0 * lo, o.y + u.1 * lo)
}

/// Is `v` inside both spans [a0, a0+al] and [b0, b0+bl]?
fn overlap(a0: f64, al: f64, b0: f64, bl: f64, v: f64) -> bool {
    v > a0 + 2.0 && v < a0 + al - 2.0 && v > b0 + 2.0 && v < b0 + bl - 2.0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    L,
    R,
    T,
    B,
}

/// Which side of `a` and of `b` an orthogonal connector between them leaves and enters.
fn ortho_sides(a: &Node, b: &Node) -> (Side, Side) {
    let (dx, dy) = (b.cx() - a.cx(), b.cy() - a.cy());
    let gx = dx.abs() - (a.w + b.w) / 2.0;
    let gy = dy.abs() - (a.h + b.h) / 2.0;
    if gx >= gy {
        if dx > 0.0 { (Side::R, Side::L) } else { (Side::L, Side::R) }
    } else if dy > 0.0 {
        (Side::B, Side::T)
    } else {
        (Side::T, Side::B)
    }
}

/// Edges that are routed between two distinct nodes (not sequence messages, not self loops).
fn routed<'a>(d: &Diagram, e: &Edge, map: &HashMap<u64, &'a Node>) -> Option<(&'a Node, &'a Node)> {
    if e.from == e.to || (d.dtype == DT::Sequence && e.kind.is_message()) {
        return None;
    }
    Some((*map.get(&e.from)?, *map.get(&e.to)?))
}

/// Generalization and realization arrows into the same parent are drawn as one tree,
/// sharing a single arrowhead (UML convention).
fn tree_into(e: &Edge, n: u64) -> bool {
    e.to == n && matches!(e.kind, EK::Generalization | EK::Realization)
}

/// Port of the end of edge `eid` on `side` of node `n`, so that several orthogonal
/// connectors on the same side of a box are spread out instead of meeting in one point.
/// Returns (offset along the side, distance of the slot from the middle, number of slots).
fn port_offset(d: &Diagram, map: &HashMap<u64, &Node>, n: &Node, side: Side, eid: u64) -> (f64, f64, usize) {
    if n.kind.shape() != Shape::Rect {
        return (0.0, 0.0, 1);
    }
    const TREE: u64 = u64::MAX;
    let horiz = matches!(side, Side::L | Side::R);
    let mut slots: Vec<(f64, u64)> = Vec::new();
    let mut me = eid;
    for e in d.edges.iter().filter(|e| e.ortho && (e.from == n.id || e.to == n.id)) {
        let Some((a, b)) = routed(d, e, map) else { continue };
        let (sa, sb) = ortho_sides(a, b);
        let (s, other) = if e.from == n.id { (sa, b) } else { (sb, a) };
        if s != side {
            continue;
        }
        if tree_into(e, n.id) {
            if e.id == eid {
                me = TREE;
            }
            if !slots.iter().any(|x| x.1 == TREE) {
                slots.push((if horiz { n.cy() } else { n.cx() }, TREE));
            }
        } else {
            slots.push((if horiz { other.cy() } else { other.cx() }, e.id));
        }
    }
    let cnt = slots.len();
    if cnt < 2 {
        return (0.0, 0.0, cnt.max(1));
    }
    slots.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal).then(x.1.cmp(&y.1)));
    let rel = slots.iter().position(|x| x.1 == me).unwrap_or(0) as f64 - (cnt as f64 - 1.0) / 2.0;
    let len = if horiz { n.h } else { n.w };
    let gap = (len / (cnt as f64 + 1.0)).min(24.0);
    ((rel * gap).round(), rel.abs(), cnt)
}

fn ortho(d: &Diagram, map: &HashMap<u64, &Node>, e: &Edge, a: &Node, b: &Node) -> Vec<Pt> {
    let (sa, sb) = ortho_sides(a, b);
    let (oa, ra, na) = port_offset(d, map, a, sa, e.id);
    let (ob, rb, nb) = port_offset(d, map, b, sb, e.id);
    // Stagger the bend of spread connectors: outer ones bend closer to the shared box,
    // so their middle segments don't run on top of each other or cross.
    let stagger = |from: f64, to: f64| {
        let mid = (from + to) / 2.0;
        let (r, toward) = if nb > na || (nb == na && rb >= ra) { (rb, to) } else { (ra, from) };
        let room = (toward - mid).abs() * 0.7;
        (mid + (toward - mid).signum() * (r * 12.0).min(room)).round()
    };
    let (ca, cb) = (pt(a.cx(), a.cy()), pt(b.cx(), b.cy()));
    if matches!(sa, Side::L | Side::R) {
        let p1 = pt(if sa == Side::R { a.x + a.w } else { a.x }, ca.y + oa);
        let p2 = pt(if sb == Side::L { b.x } else { b.x + b.w }, cb.y + ob);
        if (p1.y - p2.y).abs() < 14.0 && overlap(a.y, a.h, b.y, b.h, (p1.y + p2.y) / 2.0) {
            let y = (p1.y + p2.y) / 2.0;
            return vec![pt(p1.x, y), pt(p2.x, y)];
        }
        let mx = stagger(p1.x, p2.x);
        vec![p1, pt(mx, p1.y), pt(mx, p2.y), p2]
    } else {
        let p1 = pt(ca.x + oa, if sa == Side::B { a.y + a.h } else { a.y });
        let p2 = pt(cb.x + ob, if sb == Side::T { b.y } else { b.y + b.h });
        if (p1.x - p2.x).abs() < 14.0 && overlap(a.x, a.w, b.x, b.w, (p1.x + p2.x) / 2.0) {
            let x = (p1.x + p2.x) / 2.0;
            return vec![pt(x, p1.y), pt(x, p2.y)];
        }
        let my = stagger(p1.y, p2.y);
        vec![p1, pt(p1.x, my), pt(p2.x, my), p2]
    }
}

/// Sideways offset for straight edges that connect the same two nodes, so they don't overlap.
fn parallel_offset(d: &Diagram, map: &HashMap<u64, &Node>, e: &Edge) -> f64 {
    let mut ids: Vec<u64> = d
        .edges
        .iter()
        .filter(|o| !o.ortho && ((o.from == e.from && o.to == e.to) || (o.from == e.to && o.to == e.from)))
        .filter(|o| routed(d, o, map).is_some())
        .map(|o| o.id)
        .collect();
    if ids.len() < 2 {
        return 0.0;
    }
    ids.sort_unstable();
    let i = ids.iter().position(|&x| x == e.id).unwrap_or(0) as f64;
    let off = (i - (ids.len() as f64 - 1.0) / 2.0) * 26.0;
    // measure in the direction lower id -> higher id so reversed edges get consistent sides
    if e.from < e.to { off } else { -off }
}

/// Horizontal offset of an activation bar on a lifeline at height y.
fn act_off(d: &Diagram, l: &Node, y: f64) -> f64 {
    let cx = l.cx();
    let mut off: f64 = 0.0;
    for m in &d.nodes {
        if m.kind == NK::Activation && (m.cx() - cx).abs() < 4.0 && y >= m.y - 1.0 && y <= m.y + m.h + 1.0 {
            off = off.max(m.w / 2.0);
        }
    }
    off
}

pub fn edge_points(d: &Diagram, e: &Edge, map: &HashMap<u64, &Node>) -> Option<Vec<Pt>> {
    let a = *map.get(&e.from)?;
    let b = *map.get(&e.to)?;
    if d.dtype == DT::Sequence && e.kind.is_message() {
        let y = e.y.unwrap_or(a.y + 80.0);
        let (ca, cb) = (a.cx(), b.cx());
        if a.id == b.id {
            let x = ca + act_off(d, a, y);
            let y2 = y + 26.0;
            return Some(vec![pt(x, y), pt(x + 44.0, y), pt(x + 44.0, y2), pt(ca + act_off(d, a, y2), y2)]);
        }
        let s = if cb >= ca { 1.0 } else { -1.0 };
        let x1 = ca + s * act_off(d, a, y);
        let x2 = if e.kind == EK::Create { cb - s * b.w / 2.0 } else { cb - s * act_off(d, b, y) };
        return Some(vec![pt(x1, y), pt(x2, y)]);
    }
    if a.id == b.id {
        let (x, y, w, h) = (a.x, a.y, a.w, a.h);
        return Some(vec![
            pt(x + w * 0.7, y),
            pt(x + w * 0.7, y - 30.0),
            pt(x + w + 30.0, y - 30.0),
            pt(x + w + 30.0, y + h * 0.3),
            pt(x + w, y + h * 0.3),
        ]);
    }
    if e.ortho {
        return Some(ortho(d, map, e, a, b));
    }
    let (ca, cb) = (pt(a.cx(), a.cy()), pt(b.cx(), b.cy()));
    let off = parallel_offset(d, map, e);
    if off == 0.0 {
        return Some(vec![clip(a, cb), clip(b, ca)]);
    }
    // shift the whole line sideways, then cut it at both outlines
    let (ux, uy) = unit(ca, cb);
    let lim = |n: &Node| off.abs().min(0.4 * n.w.min(n.h)) * off.signum();
    let (oa, ob) = (lim(a), lim(b));
    let sa = pt(ca.x - uy * oa, ca.y + ux * oa);
    let sb = pt(cb.x - uy * ob, cb.y + ux * ob);
    Some(vec![exit(a, sa, unit(sa, sb)), exit(b, sb, unit(sb, sa))])
}

fn unit(a: Pt, b: Pt) -> (f64, f64) {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l = (dx * dx + dy * dy).sqrt().max(1e-6);
    (dx / l, dy / l)
}

fn midpoint(pts: &[Pt]) -> Pt {
    let total: f64 = pts.windows(2).map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt()).sum();
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let l = ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt();
        if acc + l >= total / 2.0 && l > 0.0 {
            let k = (total / 2.0 - acc) / l;
            return pt(w[0].x + (w[1].x - w[0].x) * k, w[0].y + (w[1].y - w[0].y) * k);
        }
        acc += l;
    }
    pts[0]
}

fn draw_marker(cr: &Context, m: Marker, tip: Pt, u: (f64, f64), col: C, bg: C) {
    let (ux, uy) = u;
    let (px, py) = (-uy, ux);
    let at = |back: f64, side: f64| pt(tip.x - ux * back + px * side, tip.y - uy * back + py * side);
    cr.set_dash(&[], 0.0);
    match m {
        Marker::None => {}
        Marker::Open => {
            let (a, b) = (at(12.0, 6.0), at(12.0, -6.0));
            cr.move_to(a.x, a.y);
            cr.line_to(tip.x, tip.y);
            cr.line_to(b.x, b.y);
            set(cr, col);
            cr.set_line_width(1.6);
            cr.stroke().ok();
        }
        Marker::Filled => {
            let (a, b) = (at(12.0, 5.5), at(12.0, -5.5));
            cr.move_to(a.x, a.y);
            cr.line_to(tip.x, tip.y);
            cr.line_to(b.x, b.y);
            cr.close_path();
            set(cr, col);
            cr.fill().ok();
        }
        Marker::Tri | Marker::TriFilled => {
            let (a, b) = (at(15.0, 8.0), at(15.0, -8.0));
            cr.move_to(a.x, a.y);
            cr.line_to(tip.x, tip.y);
            cr.line_to(b.x, b.y);
            cr.close_path();
            fill_stroke(cr, if m == Marker::Tri { bg } else { col }, col, 1.5);
        }
        Marker::Containment => {
            let c = at(8.0, 0.0);
            circle(cr, c.x, c.y, 8.0);
            fill_stroke(cr, bg, col, 1.5);
            let (a, b) = (at(8.0, 5.0), at(8.0, -5.0));
            let (e, f) = (at(3.0, 0.0), at(13.0, 0.0));
            line(cr, a.x, a.y, b.x, b.y, col, 1.5);
            line(cr, e.x, e.y, f.x, f.y, col, 1.5);
        }
        Marker::DiamondH | Marker::DiamondF => {
            let (a, b, c) = (at(10.0, 6.0), at(20.0, 0.0), at(10.0, -6.0));
            cr.move_to(tip.x, tip.y);
            cr.line_to(a.x, a.y);
            cr.line_to(b.x, b.y);
            cr.line_to(c.x, c.y);
            cr.close_path();
            fill_stroke(cr, if m == Marker::DiamondH { bg } else { col }, col, 1.5);
        }
    }
}

fn label_box(cr: &Context, p: &Paint, s: &str, at: Pt, f: F, col: C) {
    if p.icon || s.is_empty() {
        return;
    }
    let (w, h) = measure(s, f);
    rrect(cr, at.x - w / 2.0 - 4.0, at.y - h / 2.0 - 1.0, w + 8.0, h + 2.0, 4.0);
    set(cr, p.t.bg.a(0.88));
    cr.fill().ok();
    text(cr, p, s, at.x, at.y, f, col, Al::C);
}

pub fn draw_edge(cr: &Context, p: &Paint, d: &Diagram, e: &Edge, map: &HashMap<u64, &Node>) {
    let Some(pts) = edge_points(d, e, map) else { return };
    if pts.len() < 2 {
        return;
    }
    let t = &p.t;
    let selected = p.sel_edge == Some(e.id);
    let col = if selected { t.sel } else { t.edge };
    dashed(cr, e.kind.dashed());
    cr.move_to(pts[0].x, pts[0].y);
    for q in &pts[1..] {
        cr.line_to(q.x, q.y);
    }
    set(cr, col);
    cr.set_line_width(if selected { 2.4 } else { 1.5 });
    cr.stroke().ok();
    dashed(cr, false);
    let n = pts.len();
    draw_marker(cr, e.kind.end(), pts[n - 1], unit(pts[n - 2], pts[n - 1]), col, t.bg);
    draw_marker(cr, e.kind.start(), pts[0], unit(pts[1], pts[0]), col, t.bg);
    if e.kind == EK::Destroy {
        let q = pts[n - 1];
        line(cr, q.x - 8.0, q.y - 8.0, q.x + 8.0, q.y + 8.0, col, 2.0);
        line(cr, q.x - 8.0, q.y + 8.0, q.x + 8.0, q.y - 8.0, col, 2.0);
    }

    let mut lbl = String::new();
    if let Some(st) = e.kind.stereo() {
        lbl.push_str(&format!("«{}»", st));
    }
    if !e.label.is_empty() {
        if !lbl.is_empty() {
            lbl.push(' ');
        }
        // UML: guards leaving a decision / choice are written in square brackets
        let src_branch = map.get(&e.from).map_or(false, |n| matches!(n.kind, NK::Decision | NK::Choice));
        let l = e.label.trim();
        if src_branch && matches!(e.kind, EK::Flow | EK::Transition) && !l.starts_with('[') {
            lbl.push_str(&format!("[{}]", l));
        } else {
            lbl.push_str(&e.label);
        }
    }
    if d.dtype == DT::Communication && e.kind == EK::Link && !lbl.is_empty() {
        // UML communication diagram: message arrow drawn alongside the link
        let mut best = 0;
        let mut bl = 0.0;
        for i in 0..n - 1 {
            let l = ((pts[i + 1].x - pts[i].x).powi(2) + (pts[i + 1].y - pts[i].y).powi(2)).sqrt();
            if l > bl {
                bl = l;
                best = i;
            }
        }
        let (a, b) = (pts[best], pts[best + 1]);
        let (ux, uy) = unit(a, b);
        let (px, py) = if -uy * 0.0 + ux >= 0.0 { (uy, -ux) } else { (-uy, ux) };
        let m = pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let s0 = pt(m.x - ux * 18.0 + px * 12.0, m.y - uy * 18.0 + py * 12.0);
        let s1 = pt(m.x + ux * 18.0 + px * 12.0, m.y + uy * 18.0 + py * 12.0);
        line(cr, s0.x, s0.y, s1.x, s1.y, col, 1.5);
        draw_marker(cr, Marker::Filled, s1, (ux, uy), col, t.bg);
        let (lw, lh) = measure(&lbl, BODY);
        let off = 22.0 + px.abs() * lw / 2.0 + py.abs() * lh / 2.0;
        label_box(cr, p, &lbl, pt(m.x + px * off, m.y + py * off), BODY, if selected { t.sel } else { t.text });
        return;
    }
    let is_msg = d.dtype == DT::Sequence && e.kind.is_message();
    if is_msg {
        if e.from == e.to {
            text(cr, p, &lbl, pts[1].x + 6.0, pts[1].y + 13.0, BODY, t.text, Al::L);
        } else {
            text(cr, p, &lbl, (pts[0].x + pts[1].x) / 2.0, pts[0].y - 10.0, BODY, t.text, Al::C);
        }
    } else {
        label_box(cr, p, &lbl, midpoint(&pts), BODY, if selected { t.sel } else { t.text });
        let mult = |s: &str, a: Pt, b: Pt| {
            if s.is_empty() {
                return;
            }
            let (ux, uy) = unit(a, b);
            let q = pt(a.x + ux * 20.0 - uy * 11.0, a.y + uy * 20.0 + ux * 11.0);
            text(cr, p, s, q.x, q.y, SMALL, t.muted, Al::C);
        };
        mult(&e.src_mult, pts[0], pts[1]);
        mult(&e.tgt_mult, pts[n - 1], pts[n - 2]);
    }
}

// ───────────────────────────── whole diagram ─────────────────────────────

pub fn draw_order(d: &Diagram) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
    // returns (containers, regular nodes, fragments) as indices into d.nodes
    let mut conts: Vec<usize> = (0..d.nodes.len())
        .filter(|&i| d.nodes[i].kind.container() && !matches!(d.nodes[i].kind, NK::Fragment | NK::Frame))
        .collect();
    conts.sort_by(|&a, &b| {
        let (na, nb) = (&d.nodes[a], &d.nodes[b]);
        (nb.w * nb.h).partial_cmp(&(na.w * na.h)).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut regular: Vec<usize> = (0..d.nodes.len()).filter(|&i| !d.nodes[i].kind.container()).collect();
    // activations above lifelines
    regular.sort_by_key(|&i| (d.nodes[i].kind == NK::Activation) as u8);
    let frags = (0..d.nodes.len()).filter(|&i| matches!(d.nodes[i].kind, NK::Fragment | NK::Frame)).collect();
    (conts, regular, frags)
}

pub fn draw_diagram(cr: &Context, p: &Paint, d: &Diagram) {
    draw_diagram_where(cr, p, d, None, &|_| true, &|_| true);
}

/// World-space margin around a node that its drawing may reach (labels under actors, pins, shadows…).
pub const NODE_MARGIN: f64 = 60.0;
/// World-space margin around an edge's path for its labels, multiplicities and markers.
pub const EDGE_MARGIN: f64 = 90.0;

/// Extent [x0, y0, x1, y1] a node may paint into.
pub fn node_extent(n: &Node) -> [f64; 4] {
    [n.x - NODE_MARGIN, n.y - NODE_MARGIN, n.x + n.w + NODE_MARGIN, n.y + n.h + NODE_MARGIN]
}

/// Extent [x0, y0, x1, y1] an edge may paint into.
pub fn edge_extent(d: &Diagram, e: &Edge, map: &HashMap<u64, &Node>) -> Option<[f64; 4]> {
    let pts = edge_points(d, e, map)?;
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for q in &pts {
        r = [r[0].min(q.x), r[1].min(q.y), r[2].max(q.x), r[3].max(q.y)];
    }
    Some([r[0] - EDGE_MARGIN, r[1] - EDGE_MARGIN, r[2] + EDGE_MARGIN, r[3] + EDGE_MARGIN])
}

pub fn intersects(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// Draw the diagram in UML stacking order, skipping anything outside `clip` (world coordinates)
/// and anything the filters reject. Returns how many items were drawn.
pub fn draw_diagram_where(
    cr: &Context,
    p: &Paint,
    d: &Diagram,
    clip: Option<[f64; 4]>,
    node_ok: &dyn Fn(&Node) -> bool,
    edge_ok: &dyn Fn(&Edge) -> bool,
) -> usize {
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    let (conts, regular, frags) = draw_order(d);
    let mut drawn = 0;
    let node = |i: usize, drawn: &mut usize| {
        let n = &d.nodes[i];
        if node_ok(n) && clip.map_or(true, |c| intersects(&c, &node_extent(n))) {
            draw_node(cr, p, n);
            *drawn += 1;
        }
    };
    let edges = |drawn: &mut usize| {
        for e in &d.edges {
            if !edge_ok(e) {
                continue;
            }
            if let Some(c) = clip {
                match edge_extent(d, e, &map) {
                    Some(x) if intersects(&c, &x) => {}
                    _ => continue,
                }
            }
            draw_edge(cr, p, d, e, &map);
            *drawn += 1;
        }
    };
    for i in conts {
        node(i, &mut drawn);
    }
    let seq = d.dtype == DT::Sequence;
    if !seq {
        edges(&mut drawn);
    }
    for i in regular {
        node(i, &mut drawn);
    }
    if seq {
        edges(&mut drawn);
    }
    for i in frags {
        node(i, &mut drawn);
    }
    drawn
}

/// Bounding box of everything in the diagram (x, y, w, h).
pub fn bounds(d: &Diagram) -> Option<(f64, f64, f64, f64)> {
    if d.nodes.is_empty() {
        return None;
    }
    let mut x0 = f64::MAX;
    let mut y0 = f64::MAX;
    let mut x1 = f64::MIN;
    let mut y1 = f64::MIN;
    for n in &d.nodes {
        x0 = x0.min(n.x);
        y0 = y0.min(n.y);
        x1 = x1.max(n.x + n.w);
        y1 = y1.max(n.y + n.h);
    }
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    for e in &d.edges {
        if let Some(pts) = edge_points(d, e, &map) {
            for q in pts {
                x0 = x0.min(q.x);
                y0 = y0.min(q.y - 20.0);
                x1 = x1.max(q.x);
                y1 = y1.max(q.y);
            }
        }
    }
    Some((x0, y0, x1 - x0, y1 - y0))
}

// ───────────────────────────── hit testing ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Body,
    Line,
}

pub fn node_hit(n: &Node, p: Pt) -> Option<Part> {
    let inb = p.x >= n.x - 2.0 && p.x <= n.x + n.w + 2.0 && p.y >= n.y - 2.0 && p.y <= n.y + n.h + 2.0;
    match n.kind {
        NK::Fragment | NK::Frame => {
            if !inb {
                return None;
            }
            let tag_text = if n.kind == NK::Frame { format!("sd {}", n.name) } else { n.name.clone() };
            let tw = measure(&tag_text, BOLD).0 + 24.0;
            let tag = p.x <= n.x + tw && p.y <= n.y + 22.0;
            let border = p.x - n.x < 6.0 || n.x + n.w - p.x < 6.0 || p.y - n.y < 6.0 || n.y + n.h - p.y < 6.0;
            (tag || border).then_some(Part::Body)
        }
        NK::Lifeline | NK::ActorLifeline => {
            let head = lifeline_head(n);
            if inb && p.y <= n.y + head {
                Some(Part::Body)
            } else if (p.x - n.cx()).abs() < 9.0 && p.y >= n.y && p.y <= n.y + n.h {
                Some(Part::Line)
            } else {
                None
            }
        }
        _ => inb.then_some(Part::Body),
    }
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-9 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    let (qx, qy) = (a.x + dx * t, a.y + dy * t);
    ((p.x - qx).powi(2) + (p.y - qy).powi(2)).sqrt()
}

pub fn edge_hit(d: &Diagram, e: &Edge, map: &HashMap<u64, &Node>, p: Pt, tol: f64) -> bool {
    if let Some(pts) = edge_points(d, e, map) {
        pts.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= tol)
    } else {
        false
    }
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    /// If a field is added to Node or Edge, it must be added to hash_node / hash_edge too,
    /// otherwise the canvas would not notice when it changes.
    #[test]
    fn hash_covers_every_field() {
        let n = serde_json::to_value(Node {
            id: 1, kind: NK::Class, x: 1.0, y: 1.0, w: 1.0, h: 1.0, name: "a".into(), stereotype: "s".into(),
            attrs: vec!["a".into()], methods: vec!["m".into()], text: "t".into(), guards: vec!["g".into()],
            color: Some(1), duration: 1.0,
        })
        .unwrap();
        let mut keys: Vec<_> = n.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["attrs", "color", "duration", "guards", "h", "id", "kind", "methods", "name", "stereotype", "text", "w", "x", "y"]);
        let e = serde_json::to_value(Edge {
            id: 1, kind: EK::Association, from: 1, to: 2, label: "l".into(), src_mult: "1".into(), tgt_mult: "*".into(), ortho: true, y: Some(1.0),
        })
        .unwrap();
        let mut keys: Vec<_> = e.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["from", "id", "kind", "label", "ortho", "src_mult", "tgt_mult", "to", "y"]);
    }

    #[test]
    fn hash_sees_moves_and_text() {
        let mut d: Diagram = serde_json::from_str(r#"{"id":1,"name":"d","type":"class","nodes":[{"id":1,"kind":"class","x":0,"y":0,"name":"A"}],"edges":[]}"#).unwrap();
        let all = |_: &Node| true;
        let alle = |_: &Edge| true;
        let h0 = diagram_hash(&d, &all, &alle);
        d.nodes[0].x = 5.0;
        let h1 = diagram_hash(&d, &all, &alle);
        d.nodes[0].name = "B".into();
        let h2 = diagram_hash(&d, &all, &alle);
        assert!(h0 != h1 && h1 != h2 && h0 != h2);
    }
}
