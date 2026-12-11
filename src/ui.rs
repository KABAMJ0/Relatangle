//! GTK4 / libadwaita user interface.
use crate::canvas;
use crate::examples;
use crate::layout;
use crate::model::*;
use crate::puml;
use crate::render::{self, *};
use crate::prefs::{Corner, Layout, PropsPos};
use crate::validate::{self, Severity, Target};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const APP_ID: &str = "io.github.kabamj0.Relatangle";
const OPERATORS: [&str; 12] =
    ["alt", "opt", "loop", "par", "break", "critical", "neg", "ref", "seq", "strict", "assert", "ignore"];

// ───────────────────────────── state ─────────────────────────────

#[derive(Clone, Debug)]
enum Drag {
    None,
    Pan { vx: f64, vy: f64, moved: bool },
    Move { items: Vec<(u64, f64, f64)>, changed: bool },
    Resize { id: u64, w0: f64, h0: f64, changed: bool },
    Msg { id: u64, y0: f64, changed: bool },
    Connect { from: u64, y: f64 },
    Marquee,
    /// Dragging inside the minimap (screen coordinates of the press).
    Mini { sx: f64, sy: f64 },
}

/// An alignment guide shown while moving: a vertical (x = pos) or horizontal (y = pos)
/// line from `a` to `b` in world coordinates.
#[derive(Clone, Copy, Debug)]
struct Guide {
    vertical: bool,
    pos: f64,
    a: f64,
    b: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    None,
    Resize(u64),
    ConnectHandle(u64),
    Node(u64, Part),
    Edge(u64),
}

pub struct State {
    project: Project,
    active: Option<u64>,
    sel_nodes: Vec<u64>,
    sel_edge: Option<u64>,
    drag: Drag,
    drag_start: Pt,
    pointer: Pt,
    pointer_screen: (f64, f64),
    connect_mode: bool,
    connect_kind: Option<EK>,
    connect_src: Option<(u64, f64)>,
    snap: bool,
    file: Option<PathBuf>,
    dirty: bool,
    hist: HashMap<u64, (Vec<String>, Vec<String>)>,
    clipboard: Option<(Vec<Node>, Vec<Edge>)>,
    prop_pushed: bool,
    find_idx: usize,
    autosave_pending: bool,
    dark: bool,
    notice: Option<String>,
    guides: Vec<Guide>,
    /// Space held: primary drag pans the canvas.
    space_pan: bool,
}

fn has_connect_handle(n: &Node, dt: DT) -> bool {
    !(matches!(n.kind, NK::Activation | NK::Fragment) || (dt == DT::Sequence && n.kind.is_lifeline()))
}
fn connect_handle_pos(n: &Node) -> Pt {
    pt(n.x + n.w + 16.0, n.cy())
}
fn dist(a: Pt, b: Pt) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

impl State {
    fn d(&self) -> Option<&Diagram> {
        self.project.diagram(self.active?)
    }
    fn dm(&mut self) -> Option<&mut Diagram> {
        let id = self.active?;
        self.project.diagram_mut(id)
    }
    fn zoom(&self) -> f64 {
        self.d().map_or(1.0, |d| d.view.zoom)
    }
    fn to_world(&self, x: f64, y: f64) -> Pt {
        match self.d() {
            Some(d) => pt((x - d.view.x) / d.view.zoom, (y - d.view.y) / d.view.zoom),
            None => pt(x, y),
        }
    }
    fn snapv(&self, v: f64) -> f64 {
        if self.snap {
            (v / 10.0).round() * 10.0
        } else {
            v
        }
    }
    fn snapshot(&self) -> Option<(u64, String)> {
        let d = self.d()?;
        Some((d.id, serde_json::to_string(&(&d.nodes, &d.edges)).ok()?))
    }
    fn push_hist(&mut self) {
        let Some((id, snap)) = self.snapshot() else { return };
        let h = self.hist.entry(id).or_default();
        if h.0.last() != Some(&snap) {
            h.0.push(snap);
            if h.0.len() > 300 {
                h.0.remove(0);
            }
        }
        h.1.clear();
        self.dirty = true;
    }
    fn restore(&mut self, s: &str) {
        if let Ok((nodes, edges)) = serde_json::from_str::<(Vec<Node>, Vec<Edge>)>(s) {
            if let Some(d) = self.dm() {
                d.nodes = nodes;
                d.edges = edges;
            }
        }
        self.sel_nodes.clear();
        self.sel_edge = None;
        self.dirty = true;
    }
    fn undo(&mut self) -> bool {
        let Some((id, cur)) = self.snapshot() else { return false };
        let h = self.hist.entry(id).or_default();
        let Some(prev) = h.0.pop() else { return false };
        h.1.push(cur);
        self.restore(&prev);
        true
    }
    fn redo(&mut self) -> bool {
        let Some((id, cur)) = self.snapshot() else { return false };
        let h = self.hist.entry(id).or_default();
        let Some(next) = h.1.pop() else { return false };
        h.0.push(cur);
        self.restore(&next);
        true
    }

    fn hit(&self, p: Pt) -> Hit {
        let Some(d) = self.d() else { return Hit::None };
        let z = d.view.zoom;
        let tol = 6.0 / z;
        if self.sel_nodes.len() == 1 {
            if let Some(n) = d.node(self.sel_nodes[0]) {
                if n.kind.resize() != Resize::None && dist(p, pt(n.x + n.w, n.y + n.h)) <= 9.0 / z {
                    return Hit::Resize(n.id);
                }
                if has_connect_handle(n, d.dtype) && dist(p, connect_handle_pos(n)) <= 10.0 / z {
                    return Hit::ConnectHandle(n.id);
                }
            }
        }
        let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
        let (conts, regular, frags) = draw_order(d);
        for &i in frags.iter().rev() {
            if let Some(part) = node_hit(&d.nodes[i], p) {
                return Hit::Node(d.nodes[i].id, part);
            }
        }
        let seq = d.dtype == DT::Sequence;
        if seq {
            for e in d.edges.iter().rev().filter(|e| e.kind.is_message()) {
                if edge_hit(d, e, &map, p, tol) {
                    return Hit::Edge(e.id);
                }
            }
        }
        // lifeline lines are thin targets: test other nodes first
        let mut line_hit = None;
        for &i in regular.iter().rev() {
            match node_hit(&d.nodes[i], p) {
                Some(Part::Line) => {
                    if line_hit.is_none() {
                        line_hit = Some(Hit::Node(d.nodes[i].id, Part::Line))
                    }
                }
                Some(part) => return Hit::Node(d.nodes[i].id, part),
                None => {}
            }
        }
        for e in d.edges.iter().rev().filter(|e| !(seq && e.kind.is_message())) {
            if edge_hit(d, e, &map, p, tol) {
                return Hit::Edge(e.id);
            }
        }
        if let Some(h) = line_hit {
            return h;
        }
        for &i in conts.iter().rev() {
            if let Some(part) = node_hit(&d.nodes[i], p) {
                return Hit::Node(d.nodes[i].id, part);
            }
        }
        Hit::None
    }

    fn node_at(&self, p: Pt, exclude: u64) -> Option<u64> {
        let d = self.d()?;
        let (conts, regular, frags) = draw_order(d);
        for &i in frags.iter().rev().chain(regular.iter().rev()).chain(conts.iter().rev()) {
            let n = &d.nodes[i];
            if n.id != exclude && node_hit(n, p).is_some() {
                return Some(n.id);
            }
        }
        // allow dropping back on the source itself (self loops)
        d.nodes.iter().find(|n| n.id == exclude && node_hit(n, p).is_some()).map(|n| n.id)
    }

    fn select_only(&mut self, id: u64) {
        self.sel_nodes = vec![id];
        self.sel_edge = None;
    }

    fn add_node(&mut self, kind: NK, cx: f64, cy: f64) -> Option<u64> {
        self.push_hist();
        let id = self.project.gen_id();
        let mut n = Node::new(kind, id, 0.0, 0.0);
        layout_node(&mut n);
        n.x = self.snapv(cx - n.w / 2.0);
        n.y = self.snapv(cy - n.h / 2.0);
        let d = self.dm()?;
        if kind == NK::Activation {
            snap_activation(d, &mut n);
        }
        if kind.is_lifeline() {
            // line lifelines up with existing ones
            if let Some(l) = d.nodes.iter().find(|m| m.kind.is_lifeline()) {
                n.y = l.y;
            }
        }
        d.nodes.push(n);
        self.select_only(id);
        Some(id)
    }

    fn create_edge(&mut self, a: u64, b: u64, y: f64) -> Option<u64> {
        let d = self.d()?;
        let dt = d.dtype;
        let (na, nb) = (d.node(a)?.kind, d.node(b)?.kind);
        let mut kind = self.connect_kind.unwrap_or(dt.default_edge());
        if !dt.edges().contains(&kind) {
            kind = dt.default_edge();
        }
        if na == NK::Note || nb == NK::Note {
            kind = EK::Anchor;
        }
        if dt == DT::Sequence && kind.is_message() && !(na.is_lifeline() && nb.is_lifeline()) {
            if na.is_lifeline() || nb.is_lifeline() || na == NK::Activation || nb == NK::Activation {
                // activation boxes connect via their lifeline
            }
        }
        // resolve activations to their lifelines in sequence diagrams
        let resolve = |id: u64| -> u64 {
            let Some(n) = d.node(id) else { return id };
            if n.kind == NK::Activation {
                if let Some(l) = d.nodes.iter().find(|l| l.kind.is_lifeline() && (l.cx() - n.cx()).abs() < 4.0) {
                    return l.id;
                }
            }
            id
        };
        let (a, b) = if dt == DT::Sequence { (resolve(a), resolve(b)) } else { (a, b) };
        let (ka, kb) = (d.node(a)?.kind, d.node(b)?.kind);
        if let Err(reason) = validate::edge_rule(dt, kind, ka, kb, a == b) {
            // pick the first relationship that UML allows between these elements
            let preferred: &[EK] = match kind {
                EK::Generalization => &[EK::Realization],
                EK::Realization => &[EK::Generalization, EK::Connector, EK::Usage],
                EK::Include | EK::Extend => &[EK::Association, EK::Generalization],
                EK::Association => &[EK::Generalization, EK::Include],
                EK::Deploy => &[EK::Manifest, EK::CommPath],
                _ => &[],
            };
            let alt = preferred
                .iter()
                .chain(dt.edges().iter())
                .copied()
                .filter(|k| dt.edges().contains(k))
                .find(|k| validate::edge_rule(dt, *k, ka, kb, a == b).is_ok());
            match alt {
                Some(k) => {
                    self.notice = Some(format!("{} — using {} instead", reason, k.label()));
                    kind = k;
                }
                None => {
                    self.notice = Some(format!("Not allowed in UML: {}", reason));
                    return None;
                }
            }
        }
        let seq_msg = dt == DT::Sequence && kind.is_message();
        let ortho = dt.ortho();
        let y = self.snapv(y);
        self.push_hist();
        let id = self.project.gen_id();
        let label = match kind {
            EK::Sync | EK::Async => "message()".to_string(),
            _ => String::new(),
        };
        let e = Edge {
            id,
            kind,
            from: a,
            to: b,
            label,
            src_mult: String::new(),
            tgt_mult: String::new(),
            ortho,
            y: if seq_msg && kind != EK::Anchor { Some(y) } else { None },
        };
        self.dm()?.edges.push(e);
        self.sel_nodes.clear();
        self.sel_edge = Some(id);
        Some(id)
    }

    fn start_move(&mut self) {
        let Some(d) = self.d() else { return };
        let mut ids: Vec<u64> = self.sel_nodes.clone();
        for &id in &self.sel_nodes {
            let Some(n) = d.node(id) else { continue };
            if n.kind.container() && n.kind != NK::Fragment {
                for m in &d.nodes {
                    if m.id != n.id && m.inside(n) && !ids.contains(&m.id) {
                        ids.push(m.id);
                    }
                }
            }
            if n.kind.is_lifeline() {
                for m in &d.nodes {
                    if m.kind == NK::Activation && (m.cx() - n.cx()).abs() < 4.0 && !ids.contains(&m.id) {
                        ids.push(m.id);
                    }
                }
            }
        }
        let items = ids.iter().filter_map(|id| d.node(*id).map(|n| (n.id, n.x, n.y))).collect();
        self.drag = Drag::Move { items, changed: false };
    }

    fn delete_selection(&mut self) -> bool {
        if self.sel_nodes.is_empty() && self.sel_edge.is_none() {
            return false;
        }
        self.push_hist();
        let nodes = std::mem::take(&mut self.sel_nodes);
        let edge = self.sel_edge.take();
        if let Some(d) = self.dm() {
            d.nodes.retain(|n| !nodes.contains(&n.id));
            d.edges.retain(|e| Some(e.id) != edge && !nodes.contains(&e.from) && !nodes.contains(&e.to));
        }
        true
    }

    fn copy(&mut self) {
        let Some(d) = self.d() else { return };
        let nodes: Vec<Node> = d.nodes.iter().filter(|n| self.sel_nodes.contains(&n.id)).cloned().collect();
        let edges: Vec<Edge> = d
            .edges
            .iter()
            .filter(|e| self.sel_nodes.contains(&e.from) && self.sel_nodes.contains(&e.to))
            .cloned()
            .collect();
        if !nodes.is_empty() {
            self.clipboard = Some((nodes, edges));
        }
    }

    fn paste(&mut self) {
        self.paste_off(30.0);
    }

    fn paste_off(&mut self, off: f64) {
        let Some((nodes, edges)) = self.clipboard.clone() else { return };
        self.push_hist();
        let mut map = HashMap::new();
        let mut new_nodes = vec![];
        for mut n in nodes {
            let id = self.project.gen_id();
            map.insert(n.id, id);
            n.id = id;
            n.x += off;
            n.y += off;
            new_nodes.push(n);
        }
        let mut new_edges = vec![];
        for mut e in edges {
            e.id = self.project.gen_id();
            e.from = map[&e.from];
            e.to = map[&e.to];
            if let Some(y) = e.y.as_mut() {
                *y += off;
            }
            new_edges.push(e);
        }
        self.sel_nodes = new_nodes.iter().map(|n| n.id).collect();
        self.sel_edge = None;
        // shift clipboard so repeated pastes cascade
        if let Some((cn, ce)) = self.clipboard.as_mut() {
            for n in cn.iter_mut() {
                n.x += off;
                n.y += off;
            }
            for e in ce.iter_mut() {
                if let Some(y) = e.y.as_mut() {
                    *y += off;
                }
            }
        }
        if let Some(d) = self.dm() {
            d.nodes.extend(new_nodes);
            d.edges.extend(new_edges);
        }
    }
}

fn snap_activation(d: &Diagram, n: &mut Node) {
    if let Some(l) = d
        .nodes
        .iter()
        .filter(|l| l.kind.is_lifeline())
        .min_by(|a, b| (a.cx() - n.cx()).abs().partial_cmp(&(b.cx() - n.cx()).abs()).unwrap())
    {
        if (l.cx() - n.cx()).abs() < 80.0 {
            n.x = l.cx() - n.w / 2.0;
        }
    }
}

// ───────────────────────────── app ─────────────────────────────

pub struct App {
    st: RefCell<State>,
    gapp: adw::Application,
    window: adw::ApplicationWindow,
    tab_view: adw::TabView,
    canvases: RefCell<HashMap<u64, canvas::Canvas>>,
    engines: RefCell<HashMap<u64, Engine>>,
    prefetch_queued: Cell<bool>,
    stack: gtk::Stack,
    overlay: gtk::Overlay,
    diagram_list: gtk::ListBox,
    list_ids: RefCell<Vec<u64>>,
    palette: gtk::ListBox,
    side_title: adw::WindowTitle,
    title: adw::WindowTitle,
    status: gtk::Label,
    zoom_label: gtk::Button,
    props_box: gtk::Box,
    props_rev: gtk::Revealer,
    props_card: gtk::Box,
    props_scroll: gtk::ScrolledWindow,
    props_head: gtk::Box,
    split: adw::OverlaySplitView,
    side_header: adw::HeaderBar,
    hbox: gtk::Box,
    content_tv: adw::ToolbarView,
    toolbar: gtk::Box,
    status_bar: gtk::Box,
    tab_bar: adw::TabBar,
    zoom_box: gtk::Box,
    palette_section: [gtk::Widget; 2],
    layout: RefCell<Layout>,
    toast: adw::ToastOverlay,
    connect_btn: gtk::ToggleButton,
    edge_dd: gtk::DropDown,
    add_btn: gtk::MenuButton,
    filter: gtk::SearchEntry,
    type_filter: gtk::DropDown,
    find: gtk::SearchEntry,
    ctx_menu: gtk::PopoverMenu,
    focus_target: RefCell<Option<gtk::Widget>>,
    recent_menu: gio::Menu,
    suppress: Cell<bool>,
}
type A = Rc<App>;

fn autosave_path() -> PathBuf {
    glib::user_data_dir().join("relatangle").join("autosave.json")
}

fn load_autosave() -> Option<(Project, Option<PathBuf>)> {
    let s = std::fs::read_to_string(autosave_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let mut p: Project = serde_json::from_value(v.get("project")?.clone()).ok()?;
    p.fix_ids();
    let file = v.get("file").and_then(|f| f.as_str()).map(PathBuf::from);
    Some((p, file))
}

fn default_project() -> Project {
    let mut p = Project::new("My UML Project");
    let d = examples::new_diagram(&mut p, DT::Class, "Domain Model", true);
    p.diagrams.push(d);
    let d = examples::new_diagram(&mut p, DT::Sequence, "Login Sequence", true);
    p.diagrams.push(d);
    let d = examples::new_diagram(&mut p, DT::Activity, "Order Process", true);
    p.diagrams.push(d);
    p
}

const CSS: &str = r#"
.sidebar-section { font-weight: 800; font-size: 0.78em; letter-spacing: 0.06em; opacity: 0.55; margin: 14px 18px 4px 18px; }
.count-label { font-size: 0.85em; opacity: 0.5; font-feature-settings: "tnum"; }
.canvas-toolbar { padding: 6px 10px; border-bottom: 1px solid alpha(currentColor, 0.08); background: alpha(@window_bg_color, 0.6); }
.status-bar { padding: 3px 14px; font-size: 0.85em; border-top: 1px solid alpha(currentColor, 0.08); }
.status-bar label { opacity: 0.65; }
.zoom-box { border-radius: 12px; padding: 4px; background: @popover_bg_color; box-shadow: 0 2px 8px alpha(black, 0.3); border: 1px solid alpha(currentColor, 0.1); }
.zoom-box button { min-width: 34px; }
.props-card { background: @popover_bg_color; color: @popover_fg_color; border-radius: 12px; border: 1px solid alpha(currentColor, 0.10); box-shadow: 0 4px 16px alpha(black, 0.30), 0 1px 3px alpha(black, 0.20); margin: 6px; }
.props-head { padding: 6px 6px 6px 14px; }
.props-card.docked { border-radius: 0; box-shadow: none; margin: 0; border: none; background: @sidebar_bg_color; }
.props-card.dock-left { border-right: 1px solid alpha(currentColor, 0.08); }
.props-card.dock-right { border-left: 1px solid alpha(currentColor, 0.08); }
.canvas-toolbar.at-bottom { border-bottom: none; border-top: 1px solid alpha(currentColor, 0.08); }
.swatch { min-width: 24px; min-height: 24px; padding: 0; border-radius: 999px; border: 2px solid transparent; }
.swatch.selected { border-color: @view_fg_color; }
.swatch-0 { background: #3584e4; } .swatch-1 { background: #9141ac; } .swatch-2 { background: #26a269; }
.swatch-3 { background: #e66100; } .swatch-4 { background: #e01b24; } .swatch-5 { background: #2190a4; }
.swatch-6 { background: #c061cb; } .swatch-7 { background: #77767b; }
.type-card { padding: 12px; border-radius: 12px; }
.type-card-title { font-weight: 700; }
.code-view { font-family: monospace; padding: 12px; }
.new-diagram-btn { margin: 10px 12px 12px 12px; padding: 10px; font-weight: 700; }
.palette-row { padding: 4px 6px; }
"#;

pub fn build(gapp: &adw::Application, open_file: Option<PathBuf>) {
    if let Some(w) = gapp.active_window() {
        w.present();
        return;
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let sm = adw::StyleManager::default();
    sm.set_color_scheme(adw::ColorScheme::PreferDark);

    // ── sidebar ──
    let side_title = adw::WindowTitle::new("Relatangle", "");
    let side_header = adw::HeaderBar::builder().show_end_title_buttons(false).title_widget(&side_title).build();
    let rename_proj = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text("Rename project").build();
    rename_proj.set_action_name(Some("win.rename-project"));
    side_header.pack_end(&rename_proj);

    let mut types: Vec<&str> = vec!["All diagram types"];
    types.extend(ALL_DT.iter().map(|d| d.label()));
    let type_filter = gtk::DropDown::from_strings(&types);
    type_filter.set_hexpand(true);
    let new_small = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("New diagram (Ctrl+N)").build();
    new_small.set_action_name(Some("win.new-diagram"));
    let row1 = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row1.append(&type_filter);
    row1.append(&new_small);
    let filter = gtk::SearchEntry::builder().placeholder_text("Filter diagrams…").build();

    let diagram_list = gtk::ListBox::new();
    diagram_list.add_css_class("navigation-sidebar");
    let palette = gtk::ListBox::new();
    palette.add_css_class("navigation-sidebar");
    palette.set_selection_mode(gtk::SelectionMode::None);

    let side_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let top = gtk::Box::new(gtk::Orientation::Vertical, 8);
    top.set_margin_start(12);
    top.set_margin_end(12);
    top.set_margin_top(6);
    top.set_margin_bottom(4);
    top.append(&row1);
    top.append(&filter);
    side_box.append(&top);
    let lbl = gtk::Label::builder().label("DIAGRAMS").xalign(0.0).css_classes(["sidebar-section"]).build();
    side_box.append(&lbl);
    let sc1 = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&diagram_list)
        .build();
    side_box.append(&sc1);
    let pal_lbl = gtk::Label::builder().label("ELEMENTS").xalign(0.0).css_classes(["sidebar-section"]).build();
    side_box.append(&pal_lbl);
    let sc2 = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&palette)
        .build();
    side_box.append(&sc2);
    let new_btn = gtk::Button::builder()
        .child(&adw::ButtonContent::builder().icon_name("view-grid-symbolic").label("New Diagram").build())
        .css_classes(["suggested-action", "pill", "new-diagram-btn"])
        .build();
    new_btn.set_action_name(Some("win.new-diagram"));

    let side_tv = adw::ToolbarView::new();
    side_tv.add_top_bar(&side_header);
    side_tv.set_content(Some(&side_box));
    side_tv.add_bottom_bar(&new_btn);

    // ── content header ──
    let title = adw::WindowTitle::new("Relatangle", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let side_toggle = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Toggle sidebar (F9)").build();
    header.pack_start(&side_toggle);
    let nd = gtk::Button::builder().icon_name("tab-new-symbolic").tooltip_text("New diagram (Ctrl+N)").build();
    nd.set_action_name(Some("win.new-diagram"));
    header.pack_start(&nd);

    let main_menu = gio::Menu::new();
    let s1 = gio::Menu::new();
    s1.append(Some("New Project"), Some("win.new-project"));
    s1.append(Some("Open…"), Some("win.open"));
    let recent_menu = gio::Menu::new();
    s1.append_submenu(Some("Open Recent"), &recent_menu);
    s1.append(Some("Save"), Some("win.save"));
    s1.append(Some("Save As…"), Some("win.save-as"));
    main_menu.append_section(None, &s1);
    let s2 = gio::Menu::new();
    s2.append(Some("Toggle Light / Dark"), Some("win.toggle-theme"));
    s2.append(Some("Layout…"), Some("win.layout"));
    s2.append(Some("Power Saver (30 fps)"), Some("win.power-saver"));
    s2.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    s2.append(Some("About Relatangle"), Some("win.about"));
    main_menu.append_section(None, &s2);
    let menu_btn = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&main_menu).tooltip_text("Main menu").build();
    header.pack_end(&menu_btn);
    let save_btn = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text("Save (Ctrl+S)").build();
    save_btn.set_action_name(Some("win.save"));
    header.pack_end(&save_btn);

    // ── tab bar + toolbar ──
    let tab_view = adw::TabView::new();
    let tab_bar = adw::TabBar::builder().view(&tab_view).autohide(false).build();

    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    toolbar.add_css_class("canvas-toolbar");
    let add_btn = gtk::MenuButton::builder()
        .child(&adw::ButtonContent::builder().icon_name("list-add-symbolic").label("Element").build())
        .tooltip_text("Add element")
        .css_classes(["flat"])
        .build();
    toolbar.append(&add_btn);
    let connect_btn = gtk::ToggleButton::builder()
        .child(&adw::ButtonContent::builder().icon_name("network-transmit-symbolic").label("Relationship").build())
        .tooltip_text("Relationship mode: click a source, then a target (R)")
        .css_classes(["flat"])
        .build();
    toolbar.append(&connect_btn);
    let edge_dd = gtk::DropDown::from_strings(&["Association"]);
    edge_dd.set_tooltip_text(Some("Relationship type for new connections"));
    edge_dd.add_css_class("flat");
    toolbar.append(&edge_dd);
    toolbar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    for (icon, action, tip) in [
        ("edit-undo-symbolic", "win.undo", "Undo (Ctrl+Z)"),
        ("edit-redo-symbolic", "win.redo", "Redo (Ctrl+Shift+Z)"),
    ] {
        let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat"]).build();
        b.set_action_name(Some(action));
        toolbar.append(&b);
    }
    toolbar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    let al = gtk::Button::builder()
        .child(&adw::ButtonContent::builder().icon_name("view-grid-symbolic").label("Auto Layout").build())
        .tooltip_text("Arrange elements automatically (Ctrl+L)")
        .css_classes(["flat"])
        .build();
    al.set_action_name(Some("win.auto-layout"));
    toolbar.append(&al);
    let vb = gtk::Button::builder()
        .child(&adw::ButtonContent::builder().icon_name("emblem-ok-symbolic").label("Validate").build())
        .tooltip_text("Check the diagram against UML rules (Ctrl+K)")
        .css_classes(["flat"])
        .build();
    vb.set_action_name(Some("win.validate"));
    toolbar.append(&vb);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    toolbar.append(&spacer);
    let find = gtk::SearchEntry::builder().placeholder_text("Find element…").width_chars(22).build();
    toolbar.append(&find);
    let pu = gtk::Button::builder()
        .child(&adw::ButtonContent::builder().icon_name("text-x-generic-symbolic").label("PlantUML").build())
        .tooltip_text("Show PlantUML source")
        .css_classes(["flat"])
        .build();
    pu.set_action_name(Some("win.plantuml"));
    toolbar.append(&pu);
    let export_menu = gio::Menu::new();
    export_menu.append(Some("PNG image"), Some("win.export-png"));
    export_menu.append(Some("PNG image (light)"), Some("win.export-png-light"));
    export_menu.append(Some("SVG image"), Some("win.export-svg"));
    export_menu.append(Some("SVG image (light)"), Some("win.export-svg-light"));
    export_menu.append(Some("PlantUML file (.puml)"), Some("win.export-puml"));
    export_menu.append(Some("Copy as image (Ctrl+Shift+C)"), Some("win.copy-image"));
    let export_btn = gtk::MenuButton::builder()
        .child(&adw::ButtonContent::builder().icon_name("image-x-generic-symbolic").label("Export").build())
        .menu_model(&export_menu)
        .css_classes(["flat"])
        .build();
    toolbar.append(&export_btn);

    // ── canvas area ──
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&tab_view));
    let zoom_box = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    zoom_box.add_css_class("zoom-box");
    zoom_box.set_halign(gtk::Align::End);
    zoom_box.set_valign(gtk::Align::End);
    zoom_box.set_margin_end(18);
    zoom_box.set_margin_bottom(18);
    let zo = gtk::Button::builder().icon_name("zoom-out-symbolic").css_classes(["flat"]).tooltip_text("Zoom out (Ctrl+-)").build();
    zo.set_action_name(Some("win.zoom-out"));
    let zoom_label = gtk::Button::builder().label("100%").css_classes(["flat"]).tooltip_text("Reset zoom").build();
    zoom_label.set_action_name(Some("win.zoom-reset"));
    let zi = gtk::Button::builder().icon_name("zoom-in-symbolic").css_classes(["flat"]).tooltip_text("Zoom in (Ctrl++)").build();
    zi.set_action_name(Some("win.zoom-in"));
    let zf = gtk::Button::builder().icon_name("zoom-fit-best-symbolic").css_classes(["flat"]).tooltip_text("Fit to window (Ctrl+0)").build();
    zf.set_action_name(Some("win.zoom-fit"));
    zoom_box.append(&zo);
    zoom_box.append(&zoom_label);
    zoom_box.append(&zi);
    zoom_box.append(&zf);
    overlay.add_overlay(&zoom_box);

    let ctx = gio::Menu::new();
    let c1 = gio::Menu::new();
    c1.append(Some("Duplicate"), Some("win.duplicate"));
    c1.append(Some("Copy as Image"), Some("win.copy-image"));
    c1.append(Some("Zoom to Selection"), Some("win.zoom-selection"));
    c1.append(Some("Bring to Front"), Some("win.raise"));
    c1.append(Some("Send to Back"), Some("win.lower"));
    ctx.append_section(None, &c1);
    let c2 = gio::Menu::new();
    c2.append(Some("Delete"), Some("win.delete"));
    ctx.append_section(None, &c2);
    let ctx_menu = gtk::PopoverMenu::from_model(Some(&ctx));
    ctx_menu.set_parent(&overlay);
    ctx_menu.set_has_arrow(false);
    ctx_menu.set_halign(gtk::Align::Start);

    let props_box = gtk::Box::new(gtk::Orientation::Vertical, 14);
    props_box.set_margin_start(14);
    props_box.set_margin_end(14);
    props_box.set_margin_top(14);
    props_box.set_margin_bottom(14);
    let props_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(620)
        .width_request(320)
        .child(&props_box)
        .build();
    // Floating properties card drawn above the canvas (does not resize it).
    let props_title = gtk::Label::builder().label("Properties").xalign(0.0).hexpand(true).css_classes(["heading"]).build();
    let props_close = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Close")
        .css_classes(["flat", "circular"])
        .valign(gtk::Align::Center)
        .build();
    let props_head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    props_head.add_css_class("props-head");
    props_head.append(&props_title);
    props_head.append(&props_close);
    let props_card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    props_card.add_css_class("props-card");
    props_card.append(&props_head);
    props_card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    props_card.append(&props_scroll);
    let props_rev = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::Crossfade)
        .transition_duration(150)
        .child(&props_card)
        .reveal_child(false)
        .hexpand(false)
        .build();
    {
        let r = props_rev.clone();
        props_close.connect_clicked(move |_| r.set_reveal_child(false));
    }

    let empty_btn = gtk::Button::builder().label("New Diagram").css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
    empty_btn.set_action_name(Some("win.new-diagram"));
    let empty = adw::StatusPage::builder()
        .icon_name("view-grid-symbolic")
        .title("No Diagram Open")
        .description("Pick a diagram from the sidebar or create a new one")
        .child(&empty_btn)
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&overlay, Some("canvas"));
    stack.add_named(&empty, Some("empty"));
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    hbox.append(&stack);

    let status = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let snap_chk = gtk::CheckButton::with_label("Snap to grid");
    snap_chk.set_active(true);
    let status_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    status_bar.add_css_class("status-bar");
    status_bar.append(&status);
    status_bar.append(&snap_chk);

    let content_tv = adw::ToolbarView::new();
    content_tv.add_top_bar(&header);
    content_tv.add_top_bar(&tab_bar);
    content_tv.add_top_bar(&toolbar);
    content_tv.set_content(Some(&hbox));
    content_tv.add_bottom_bar(&status_bar);
    let toast = adw::ToastOverlay::new();
    toast.set_child(Some(&content_tv));

    let split = adw::OverlaySplitView::builder()
        .sidebar(&side_tv)
        .content(&toast)
        .min_sidebar_width(250.0)
        .max_sidebar_width(320.0)
        .build();
    split.bind_property("show-sidebar", &side_toggle, "active").bidirectional().sync_create().build();

    let window = adw::ApplicationWindow::builder()
        .application(gapp)
        .title("Relatangle")
        .icon_name(APP_ID)
        .default_width(1440)
        .default_height(900)
        .width_request(720)
        .height_request(480)
        .content(&split)
        .build();
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 860sp").unwrap());
    bp.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(bp);

    // ── state ──
    let (project, file) = match open_file.as_ref().and_then(|p| read_project(p).ok().map(|pr| (pr, Some(p.clone())))) {
        Some(x) => x,
        None => load_autosave().unwrap_or_else(|| (default_project(), None)),
    };
    let st = State {
        project,
        active: None,
        sel_nodes: vec![],
        sel_edge: None,
        drag: Drag::None,
        drag_start: pt(0.0, 0.0),
        pointer: pt(0.0, 0.0),
        pointer_screen: (0.0, 0.0),
        connect_mode: false,
        connect_kind: None,
        connect_src: None,
        snap: true,
        file,
        dirty: false,
        hist: HashMap::new(),
        clipboard: None,
        prop_pushed: false,
        find_idx: 0,
        autosave_pending: false,
        dark: sm.is_dark(),
        notice: None,
        guides: vec![],
        space_pan: false,
    };

    let app: A = Rc::new(App {
        st: RefCell::new(st),
        gapp: gapp.clone(),
        window: window.clone(),
        tab_view: tab_view.clone(),
        canvases: RefCell::new(HashMap::new()),
        engines: RefCell::new(HashMap::new()),
        prefetch_queued: Cell::new(false),
        stack,
        overlay,
        diagram_list,
        list_ids: RefCell::new(vec![]),
        palette,
        side_title,
        title,
        status,
        zoom_label,
        props_box,
        props_rev,
        props_card,
        props_scroll,
        props_head,
        split: split.clone(),
        side_header,
        hbox,
        content_tv,
        toolbar,
        status_bar,
        tab_bar,
        zoom_box,
        palette_section: [pal_lbl.upcast(), sc2.upcast()],
        layout: RefCell::new(Layout::load()),
        toast,
        connect_btn,
        edge_dd,
        add_btn,
        filter,
        type_filter,
        find,
        ctx_menu,
        focus_target: RefCell::new(None),
        recent_menu,
        suppress: Cell::new(false),
    });

    setup_actions(&app);
    connect_signals(&app, &snap_chk);
    apply_layout(&app);
    setup_props_drag(&app);
    if let Some(f) = app.st.borrow().file.clone() {
        crate::prefs::add_recent(&f);
    }
    refresh_recent(&app);

    {
        let a = app.clone();
        sm.connect_dark_notify(move |sm| {
            a.st.borrow_mut().dark = sm.is_dark();
            refresh_sidebar(&a);
            rebuild_palette(&a);
            redraw(&a);
        });
    }

    let first = app.st.borrow().project.diagrams.first().map(|d| d.id);
    on_active_changed(&app);
    if let Some(id) = first {
        open_diagram(&app, id);
    }
    window.present();
}

fn read_project(p: &std::path::Path) -> Result<Project, String> {
    let s = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
    let mut pr: Project = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    pr.fix_ids();
    Ok(pr)
}

// ───────────────────────────── refresh helpers ─────────────────────────────

fn toast(app: &A, msg: &str) {
    app.toast.add_toast(adw::Toast::builder().title(msg).timeout(2).build());
}

fn active_area(app: &A) -> Option<canvas::Canvas> {
    let id = app.st.borrow().active?;
    app.canvases.borrow().get(&id).cloned()
}

fn redraw(app: &A) {
    // Never panic if called re-entrantly while state is borrowed (e.g. from a signal
    // emitted inside a handler): defer to the main loop instead.
    let notice = match app.st.try_borrow_mut() {
        Ok(mut st) => st.notice.take(),
        Err(_) => {
            let a = app.clone();
            glib::idle_add_local_once(move || redraw(&a));
            return;
        }
    };
    if let Some(n) = notice {
        toast(app, &n);
    }
    if let Some(a) = active_area(app) {
        a.request_draw();
    }
    let Ok(st) = app.st.try_borrow() else { return };
    if let Some(d) = st.d() {
        let rel = d.edges.len();
        let mode = if st.connect_mode {
            if st.connect_src.is_some() {
                "Relationship mode · click the target element · Esc to cancel".to_string()
            } else {
                "Relationship mode · click the source element · Esc to cancel".to_string()
            }
        } else {
            "Drag to pan · Ctrl+scroll to zoom · Shift+drag to select · Double-click to add/edit".to_string()
        };
        app.status.set_text(&format!(
            "{} element{}  ·  {} relationship{}  ·  {}",
            d.nodes.len(),
            if d.nodes.len() == 1 { "" } else { "s" },
            rel,
            if rel == 1 { "" } else { "s" },
            mode
        ));
        app.zoom_label.set_label(&format!("{}%", (d.view.zoom * 100.0).round()));
    } else {
        app.status.set_text("No diagram open");
    }
}

fn mark_changed(app: &A) {
    {
        let mut st = app.st.borrow_mut();
        st.dirty = true;
        if st.autosave_pending {
            drop(st);
            refresh_headers(app);
            return;
        }
        st.autosave_pending = true;
    }
    let a = app.clone();
    glib::timeout_add_local_once(Duration::from_millis(800), move || {
        autosave(&a);
    });
    refresh_headers(app);
}

fn autosave(app: &A) {
    let mut st = app.st.borrow_mut();
    st.autosave_pending = false;
    let v = serde_json::json!({ "project": &st.project, "file": st.file.as_ref().map(|p| p.to_string_lossy().to_string()) });
    let path = autosave_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, serde_json::to_string(&v).unwrap_or_default());
}

fn refresh_headers(app: &A) {
    let st = app.st.borrow();
    let n = st.project.diagrams.len();
    let file = st
        .file
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "not saved yet".into());
    app.side_title.set_title(&st.project.name);
    app.side_title.set_subtitle(&format!(
        "{} diagram{} · {}{}",
        n,
        if n == 1 { "" } else { "s" },
        file,
        if st.dirty && st.file.is_some() { " •" } else { "" }
    ));
    if let Some(d) = st.d() {
        app.title.set_title(&d.name);
        app.title.set_subtitle(&format!("{} · {}", st.project.name, d.dtype.label()));
        app.window.set_title(Some(&format!("{} — Relatangle", d.name)));
    } else {
        app.title.set_title("Relatangle");
        app.title.set_subtitle(&st.project.name);
        app.window.set_title(Some("Relatangle"));
    }
    // tab titles
    for (id, area) in app.canvases.borrow().iter() {
        if let Some(d) = st.project.diagram(*id) {
            let page = app.tab_view.page(area);
            if page.title() != d.name {
                page.set_title(&d.name);
            }
        }
    }
}

fn paint_icon(cr: &gtk::cairo::Context, kind: NK, w: f64, h: f64) {
    let dark = adw::StyleManager::default().is_dark();
    let mut n = Node::new(kind, 0, 0.0, 0.0);
    match kind {
        NK::Lifeline | NK::ActorLifeline => n.h = 150.0,
        NK::Swimlane => {
            n.w = 120.0;
            n.h = 160.0
        }
        NK::Boundary | NK::Package | NK::Structured | NK::CompositeState | NK::DeployNode | NK::Device | NK::ExecEnv => {
            n.w = 160.0;
            n.h = 120.0
        }
        NK::Fragment => {
            n.w = 160.0;
            n.h = 110.0
        }
        NK::Bar => {
            n.w = 90.0;
            n.h = 12.0
        }
        NK::Activation => n.h = 60.0,
        NK::Timeline => {
            n.w = 320.0;
            n.h = 140.0
        }
        _ => {}
    }
    layout_node(&mut n);
    let s = ((w - 2.0) / n.w).min((h - 2.0) / n.h).min(1.0);
    cr.translate((w - n.w * s) / 2.0, (h - n.h * s) / 2.0);
    cr.scale(s, s);
    let p = Paint { t: if dark { Theme::dark() } else { Theme::light() }, icon: true, sel_edge: None };
    draw_node(cr, &p, &n);
}

fn icon_widget(kind: NK, w: i32, h: i32) -> gtk::DrawingArea {
    let a = gtk::DrawingArea::builder().content_width(w).content_height(h).valign(gtk::Align::Center).build();
    a.set_draw_func(move |_, cr, w, h| paint_icon(cr, kind, w as f64, h as f64));
    a
}

fn refresh_sidebar(app: &A) {
    refresh_headers(app);
    app.suppress.set(true);
    app.diagram_list.remove_all();
    let mut ids = vec![];
    let st = app.st.borrow();
    let q = app.filter.text().to_lowercase();
    let tf = app.type_filter.selected() as usize;
    let mut active_row = None;
    for d in &st.project.diagrams {
        if !q.is_empty() && !d.name.to_lowercase().contains(&q) {
            continue;
        }
        if tf > 0 && ALL_DT[tf - 1] != d.dtype {
            continue;
        }
        let row = gtk::ListBoxRow::new();
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        bx.set_margin_top(2);
        bx.set_margin_bottom(2);
        bx.append(&icon_widget(d.dtype.icon_kind(), 26, 20));
        let v = gtk::Box::new(gtk::Orientation::Vertical, 0);
        v.set_hexpand(true);
        v.append(&gtk::Label::builder().label(&d.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
        v.append(
            &gtk::Label::builder()
                .label(d.dtype.short())
                .xalign(0.0)
                .css_classes(["count-label"])
                .build(),
        );
        bx.append(&v);
        bx.append(&gtk::Label::builder().label(&format!("{}", d.nodes.len())).css_classes(["count-label"]).tooltip_text("Elements").build());
        let m = gio::Menu::new();
        m.append(Some("Rename…"), Some(&format!("win.rename-diagram::{}", d.id)));
        m.append(Some("Duplicate"), Some(&format!("win.duplicate-diagram::{}", d.id)));
        m.append(Some("Delete"), Some(&format!("win.delete-diagram::{}", d.id)));
        let mb = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&m).css_classes(["flat"]).valign(gtk::Align::Center).build();
        bx.append(&mb);
        row.set_child(Some(&bx));
        app.diagram_list.append(&row);
        if st.active == Some(d.id) {
            active_row = Some(row.clone());
        }
        ids.push(d.id);
    }
    drop(st);
    *app.list_ids.borrow_mut() = ids;
    if let Some(r) = active_row {
        app.diagram_list.select_row(Some(&r));
    } else {
        app.diagram_list.unselect_all();
    }
    app.suppress.set(false);
}

fn rebuild_palette(app: &A) {
    app.palette.remove_all();
    let dt = app.st.borrow().d().map(|d| d.dtype);
    let Some(dt) = dt else { return };
    for &k in dt.nodes() {
        let row = gtk::ListBoxRow::new();
        row.set_tooltip_text(Some(&format!("{} — click to add, or drag onto the canvas", k.label())));
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bx.add_css_class("palette-row");
        bx.append(&icon_widget(k, 30, 22));
        bx.append(&gtk::Label::builder().label(k.label()).xalign(0.0).hexpand(true).build());
        row.set_child(Some(&bx));
        let src = gtk::DragSource::new();
        src.set_actions(gdk::DragAction::COPY);
        src.connect_prepare(move |_, _, _| {
            let s = serde_json::to_string(&k).unwrap_or_default();
            Some(gdk::ContentProvider::for_value(&s.to_value()))
        });
        row.add_controller(src);
        let a = app.clone();
        let gc = gtk::GestureClick::new();
        gc.connect_released(move |_, n, _, _| {
            if n == 1 {
                add_at_center(&a, k);
            }
        });
        row.add_controller(gc);
        app.palette.append(&row);
    }
    // add-element menu
    let m = gio::Menu::new();
    for &k in dt.nodes() {
        let name = serde_json::to_string(&k).unwrap_or_default().trim_matches('"').to_string();
        m.append(Some(k.label()), Some(&format!("win.add-node::{}", name)));
    }
    app.add_btn.set_menu_model(Some(&m));
}

fn rebuild_edge_dd(app: &A) {
    let dt = app.st.borrow().d().map(|d| d.dtype);
    app.suppress.set(true);
    if let Some(dt) = dt {
        let labels: Vec<&str> = dt.edges().iter().map(|e| e.label()).collect();
        app.edge_dd.set_model(Some(&gtk::StringList::new(&labels)));
        app.edge_dd.set_selected(0);
    }
    app.st.borrow_mut().connect_kind = None;
    app.suppress.set(false);
}

fn on_active_changed(app: &A) {
    let has = app.st.borrow().d().is_some();
    app.stack.set_visible_child_name(if has { "canvas" } else { "empty" });
    {
        let mut st = app.st.borrow_mut();
        st.connect_src = None;
    }
    rebuild_palette(app);
    rebuild_edge_dd(app);
    refresh_sidebar(app);
    rebuild_props(app);
    redraw(app);
}

fn add_at_center(app: &A, kind: NK) {
    let Some(area) = active_area(app) else { return };
    let (w, h) = (area.width() as f64, area.height() as f64);
    {
        let mut st = app.st.borrow_mut();
        let c = st.to_world(w / 2.0, h / 2.0);
        // offset a bit so repeated adds don't stack exactly
        let k = (st.d().map_or(0, |d| d.nodes.len()) % 6) as f64 * 20.0;
        st.add_node(kind, c.x + k, c.y + k);
    }
    after_structure_change(app);
}

fn after_structure_change(app: &A) {
    rebuild_props(app);
    refresh_sidebar(app);
    mark_changed(app);
    redraw(app);
}

// ───────────────────────────── tabs ─────────────────────────────

fn open_diagram(app: &A, did: u64) {
    let existing = app.canvases.borrow().get(&did).cloned();
    let area = match existing {
        Some(a) => a,
        None => {
            let area = make_canvas(app, did);
            app.canvases.borrow_mut().insert(did, area.clone());
            let name = app.st.borrow().project.diagram(did).map(|d| d.name.clone()).unwrap_or_default();
            let page = app.tab_view.append(&area);
            page.set_title(&name);
            area
        }
    };
    let page = app.tab_view.page(&area);
    app.tab_view.set_selected_page(&page);
    // in case the signal didn't fire (already selected)
    if app.st.borrow().active != Some(did) {
        app.st.borrow_mut().active = Some(did);
        on_active_changed(app);
    }
    area.grab_focus();
}

fn close_diagram_tab(app: &A, did: u64) {
    let area = app.canvases.borrow().get(&did).cloned();
    if let Some(area) = area {
        let page = app.tab_view.page(&area);
        app.tab_view.close_page(&page);
    }
}

fn diagram_for_page(app: &A, page: &adw::TabPage) -> Option<u64> {
    let child = page.child();
    app.canvases.borrow().iter().find(|(_, a)| a.upcast_ref::<gtk::Widget>() == &child).map(|(id, _)| *id)
}

// ───────────────────────────── canvas ─────────────────────────────

fn make_canvas(app: &A, did: u64) -> canvas::Canvas {
    let area = canvas::Canvas::default();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_focusable(true);
    area.set_can_focus(true);
    {
        let a = app.clone();
        area.set_draw(move |w, sn| snapshot_canvas(&a, did, w, sn));
        area.set_max_fps(app.layout.borrow().power_saver.then_some(30));
    }

    // primary drag: select / move / connect / pan
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    {
        let a = app.clone();
        let ar = area.clone();
        drag.connect_drag_begin(move |g, x, y| {
            ar.grab_focus();
            let m = g.current_event_state();
            on_press(&a, x, y, m.contains(gdk::ModifierType::SHIFT_MASK), m.contains(gdk::ModifierType::ALT_MASK));
        });
    }
    {
        let a = app.clone();
        drag.connect_drag_update(move |_, ox, oy| on_drag(&a, ox, oy));
    }
    {
        let a = app.clone();
        drag.connect_drag_end(move |_, _, _| on_release(&a));
    }
    area.add_controller(drag);

    // middle drag: pan
    let pan = gtk::GestureDrag::new();
    pan.set_button(gdk::BUTTON_MIDDLE);
    {
        let a = app.clone();
        pan.connect_drag_begin(move |_, _, _| {
            let mut st = a.st.borrow_mut();
            if let Some(d) = st.d() {
                let (vx, vy) = (d.view.x, d.view.y);
                st.drag = Drag::Pan { vx, vy, moved: true };
            }
        });
    }
    {
        let a = app.clone();
        pan.connect_drag_update(move |_, ox, oy| on_drag(&a, ox, oy));
    }
    {
        let a = app.clone();
        pan.connect_drag_end(move |_, _, _| {
            a.st.borrow_mut().drag = Drag::None;
        });
    }
    area.add_controller(pan);

    // double click
    let dbl = gtk::GestureClick::new();
    dbl.set_button(gdk::BUTTON_PRIMARY);
    {
        let a = app.clone();
        dbl.connect_pressed(move |_, n, x, y| {
            if n == 2 {
                on_double(&a, x, y);
            }
        });
    }
    area.add_controller(dbl);

    // right click
    let rc = gtk::GestureClick::new();
    rc.set_button(gdk::BUTTON_SECONDARY);
    {
        let a = app.clone();
        let ar = area.clone();
        rc.connect_pressed(move |_, _, x, y| {
            let hit = {
                let st = a.st.borrow();
                let p = st.to_world(x, y);
                st.hit(p)
            };
            let changed = {
                let mut st = a.st.borrow_mut();
                match hit {
                    Hit::Node(id, _) => {
                        if !st.sel_nodes.contains(&id) {
                            st.select_only(id);
                            true
                        } else {
                            false
                        }
                    }
                    Hit::Edge(id) => {
                        st.sel_nodes.clear();
                        st.sel_edge = Some(id);
                        true
                    }
                    _ => false,
                }
            };
            if changed {
                rebuild_props(&a);
                redraw(&a);
            }
            if hit != Hit::None {
                if let Some(p) = ar.compute_point(&a.overlay, &gtk::graphene::Point::new(x as f32, y as f32)) {
                    a.ctx_menu.set_pointing_to(Some(&gdk::Rectangle::new(p.x() as i32, p.y() as i32, 1, 1)));
                    a.ctx_menu.popup();
                }
            }
        });
    }
    area.add_controller(rc);

    // scroll / zoom
    let sc = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    {
        let a = app.clone();
        sc.connect_scroll(move |c, dx, dy| {
            let mods = c.current_event_state();
            let wheel = c.unit() == gdk::ScrollUnit::Wheel;
            if mods.contains(gdk::ModifierType::CONTROL_MASK) {
                let f = if wheel { (-dy * 0.15).exp() } else { (-dy * 0.01).exp() };
                let (sx, sy) = a.st.borrow().pointer_screen;
                zoom_at(&a, sx, sy, f);
            } else {
                let k = if wheel { 40.0 } else { 1.0 };
                let (dx, dy) = if mods.contains(gdk::ModifierType::SHIFT_MASK) { (dy, dx) } else { (dx, dy) };
                let mut st = a.st.borrow_mut();
                if let Some(d) = st.dm() {
                    d.view.x -= dx * k;
                    d.view.y -= dy * k;
                }
                drop(st);
                redraw(&a);
            }
            glib::Propagation::Stop
        });
    }
    area.add_controller(sc);

    // pointer tracking
    let mo = gtk::EventControllerMotion::new();
    {
        let a = app.clone();
        mo.connect_motion(move |_, x, y| {
            let need = {
                let mut st = a.st.borrow_mut();
                st.pointer_screen = (x, y);
                if matches!(st.drag, Drag::None) {
                    st.pointer = st.to_world(x, y);
                }
                st.connect_src.is_some()
            };
            if need {
                redraw(&a);
            }
        });
    }
    area.add_controller(mo);

    // keyboard
    let key = gtk::EventControllerKey::new();
    {
        let a = app.clone();
        key.connect_key_pressed(move |_, k, _, mods| on_key(&a, k, mods));
    }
    {
        let (a, ar) = (app.clone(), area.clone());
        key.connect_key_released(move |_, k, _, _| {
            if k == gdk::Key::space {
                a.st.borrow_mut().space_pan = false;
                ar.set_cursor(None::<&gdk::Cursor>);
            }
        });
    }
    // touchpad / touchscreen pinch to zoom
    let pinch = gtk::GestureZoom::new();
    let last = Rc::new(Cell::new(1.0f64));
    {
        let last = last.clone();
        pinch.connect_begin(move |_, _| last.set(1.0));
    }
    {
        let a = app.clone();
        pinch.connect_scale_changed(move |g, scale| {
            let f = scale / last.get();
            last.set(scale);
            if let Some((cx, cy)) = g.bounding_box_center() {
                zoom_at(&a, cx, cy, f);
            }
        });
    }
    area.add_controller(pinch);
    area.add_controller(key);

    // drop from palette
    let dt = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
    {
        let a = app.clone();
        dt.connect_drop(move |_, v, x, y| {
            let Ok(s) = v.get::<String>() else { return false };
            let Ok(kind) = serde_json::from_str::<NK>(&s) else { return false };
            {
                let mut st = a.st.borrow_mut();
                let p = st.to_world(x, y);
                st.add_node(kind, p.x, p.y);
            }
            after_structure_change(&a);
            true
        });
    }
    area.add_controller(dt);
    area
}

fn zoom_at(app: &A, sx: f64, sy: f64, factor: f64) {
    {
        let mut st = app.st.borrow_mut();
        let Some(d) = st.dm() else { return };
        let z = d.view.zoom;
        let nz = (z * factor).clamp(0.1, 4.0);
        let wx = (sx - d.view.x) / z;
        let wy = (sy - d.view.y) / z;
        d.view.zoom = nz;
        d.view.x = sx - wx * nz;
        d.view.y = sy - wy * nz;
    }
    redraw(app);
}

fn zoom_center(app: &A, factor: f64) {
    if let Some(a) = active_area(app) {
        zoom_at(app, a.width() as f64 / 2.0, a.height() as f64 / 2.0, factor);
    }
}

fn fit_view(app: &A) {
    fit_to(app, false);
}

/// Centre the view on a world point.
fn center_view(app: &A, p: Pt) {
    let Some(area) = active_area(app) else { return };
    let (w, h) = (area.width() as f64, area.height() as f64);
    let mut st = app.st.borrow_mut();
    if let Some(d) = st.dm() {
        d.view.x = w / 2.0 - p.x * d.view.zoom;
        d.view.y = h / 2.0 - p.y * d.view.zoom;
    }
}

fn fit_to(app: &A, selection: bool) {
    let Some(area) = active_area(app) else { return };
    let (w, h) = (area.width() as f64, area.height() as f64);
    if w < 10.0 || h < 10.0 {
        return;
    }
    {
        let mut st = app.st.borrow_mut();
        let sel: Vec<u64> = if selection { st.sel_nodes.clone() } else { vec![] };
        let Some(d) = st.dm() else { return };
        render::prepare(d);
        let b = if sel.is_empty() {
            render::bounds(d)
        } else {
            let ns: Vec<&Node> = d.nodes.iter().filter(|n| sel.contains(&n.id)).collect();
            let x0 = ns.iter().map(|n| n.x).fold(f64::MAX, f64::min);
            let y0 = ns.iter().map(|n| n.y).fold(f64::MAX, f64::min);
            let x1 = ns.iter().map(|n| n.x + n.w).fold(f64::MIN, f64::max);
            let y1 = ns.iter().map(|n| n.y + n.h).fold(f64::MIN, f64::max);
            (!ns.is_empty()).then(|| (x0, y0, x1 - x0, y1 - y0))
        };
        let Some((bx, by, bw, bh)) = b else {
            d.view = View::default();
            return;
        };
        let z = ((w - 100.0) / bw).min((h - 100.0) / bh).clamp(0.1, 1.5);
        d.view.zoom = z;
        d.view.x = (w - bw * z) / 2.0 - bx * z;
        d.view.y = (h - bh * z) / 2.0 - by * z;
    }
    redraw(app);
}

fn on_press(app: &A, x: f64, y: f64, shift: bool, alt: bool) {
    let mut sel_changed = false;
    let mut structure = false;
    // minimap: jump there and keep following the pointer while dragging
    let active = app.st.borrow().active;
    let mini = active.and_then(|did| app.engines.borrow().get(&did).and_then(|e| e.mini_world(x, y, false)));
    if let Some(wp) = mini {
        center_view(app, wp);
        app.st.borrow_mut().drag = Drag::Mini { sx: x, sy: y };
        redraw(app);
        return;
    }
    {
        let mut st = app.st.borrow_mut();
        let st = &mut *st;
        let Some(d) = st.d() else { return };
        let view = (d.view.x, d.view.y);
        let seq = d.dtype == DT::Sequence;
        let p = st.to_world(x, y);
        st.drag_start = p;
        st.pointer = p;
        let hit = if st.space_pan { Hit::None } else { st.hit(p) };
        st.drag = Drag::None;
        st.guides.clear();
        match hit {
            Hit::Resize(id) => {
                let n = st.d().unwrap().node(id).unwrap();
                st.drag = Drag::Resize { id, w0: n.w, h0: n.h, changed: false };
            }
            Hit::ConnectHandle(id) => st.drag = Drag::Connect { from: id, y: p.y },
            _ if st.connect_mode => {
                if let Hit::Node(id, _) = hit {
                    if let Some((src, sy)) = st.connect_src.take() {
                        st.create_edge(src, id, sy);
                        sel_changed = true;
                        structure = true;
                    } else {
                        st.connect_src = Some((id, p.y));
                    }
                } else {
                    st.connect_src = None;
                }
            }
            Hit::Edge(id) => {
                if st.sel_edge != Some(id) || !st.sel_nodes.is_empty() {
                    sel_changed = true;
                }
                st.sel_nodes.clear();
                st.sel_edge = Some(id);
                let e = st.d().unwrap().edge(id).unwrap();
                if seq && e.kind.is_message() {
                    st.drag = Drag::Msg { id, y0: e.y.unwrap_or(0.0), changed: false };
                }
            }
            Hit::Node(id, part) => {
                let kind = st.d().unwrap().node(id).unwrap().kind;
                if seq && kind.is_lifeline() && part == Part::Line && !shift {
                    st.drag = Drag::Connect { from: id, y: p.y };
                } else if shift {
                    if let Some(i) = st.sel_nodes.iter().position(|&s| s == id) {
                        st.sel_nodes.remove(i);
                    } else {
                        st.sel_nodes.push(id);
                    }
                    st.sel_edge = None;
                    sel_changed = true;
                } else {
                    if !st.sel_nodes.contains(&id) {
                        st.select_only(id);
                        sel_changed = true;
                    }
                    if alt {
                        // Alt+drag: drag a copy, leaving the original in place
                        let saved = st.clipboard.take();
                        st.copy();
                        st.paste_off(0.0);
                        st.clipboard = saved;
                        sel_changed = true;
                        structure = true;
                    }
                    st.start_move();
                }
            }
            Hit::None => {
                st.drag = if shift && !st.space_pan {
                    Drag::Marquee
                } else {
                    // a space-drag never clears the selection
                    Drag::Pan { vx: view.0, vy: view.1, moved: st.space_pan }
                };
            }
        }
    }
    if sel_changed {
        rebuild_props(app);
    }
    if structure {
        refresh_sidebar(app);
        mark_changed(app);
    }
    redraw(app);
}

fn on_drag(app: &A, ox: f64, oy: f64) {
    // minimap navigation (handled before taking the state borrow: center_view needs it)
    let mini = match (&app.st.borrow().drag, app.st.borrow().active) {
        (Drag::Mini { sx, sy }, Some(did)) => Some((*sx, *sy, did)),
        _ => None,
    };
    if let Some((sx, sy, did)) = mini {
        let wp = app.engines.borrow().get(&did).and_then(|e| e.mini_world(sx + ox, sy + oy, true));
        if let Some(wp) = wp {
            center_view(app, wp);
        }
        return redraw(app);
    }
    {
        let mut st = app.st.borrow_mut();
        let st = &mut *st;
        let z = st.zoom();
        let p = pt(st.drag_start.x + ox / z, st.drag_start.y + oy / z);
        let (dx, dy) = (p.x - st.drag_start.x, p.y - st.drag_start.y);
        match st.drag.clone() {
            Drag::Mini { .. } => {}
            Drag::Pan { vx, vy, .. } => {
                if let Some(d) = st.dm() {
                    d.view.x = vx + ox;
                    d.view.y = vy + oy;
                }
                if ox.abs() + oy.abs() > 3.0 {
                    if let Drag::Pan { moved, .. } = &mut st.drag {
                        *moved = true;
                    }
                }
                // panning shifts the world under the pointer; the start stays in screen terms
                // (fall through: the borrow ends before redraw below)
            }
            Drag::Move { items, changed } => {
                if !changed {
                    if (ox * ox + oy * oy).sqrt() < 3.0 {
                        return;
                    }
                    st.push_hist();
                    if let Drag::Move { changed, .. } = &mut st.drag {
                        *changed = true;
                    }
                }
                let Some(&(_, fx, fy)) = items.first() else { return };
                let mut ndx = st.snapv(fx + dx) - fx;
                let mut ndy = st.snapv(fy + dy) - fy;
                st.guides.clear();
                if st.snap {
                    if let Some(d) = st.d() {
                        let (gx, gy, guides) = align_guides(d, &items, dx, dy, 6.0 / z);
                        if let Some(gx) = gx {
                            ndx = gx;
                        }
                        if let Some(gy) = gy {
                            ndy = gy;
                        }
                        st.guides = guides;
                    }
                }
                if let Some(d) = st.dm() {
                    for (id, x0, y0) in items {
                        if let Some(n) = d.node_mut(id) {
                            n.x = x0 + ndx;
                            n.y = y0 + ndy;
                        }
                    }
                }
            }
            Drag::Resize { id, w0, h0, changed } => {
                if !changed {
                    st.push_hist();
                    if let Drag::Resize { changed, .. } = &mut st.drag {
                        *changed = true;
                    }
                }
                let nw = st.snapv(w0 + dx).max(6.0);
                let nh = st.snapv(h0 + dy).max(6.0);
                if let Some(n) = st.dm().and_then(|d| d.node_mut(id)) {
                    n.w = nw;
                    n.h = nh;
                }
            }
            Drag::Msg { id, y0, changed } => {
                if !changed {
                    if oy.abs() < 2.0 {
                        return;
                    }
                    st.push_hist();
                    if let Drag::Msg { changed, .. } = &mut st.drag {
                        *changed = true;
                    }
                }
                let ny = st.snapv(y0 + dy);
                if let Some(e) = st.dm().and_then(|d| d.edge_mut(id)) {
                    e.y = Some(ny);
                }
            }
            _ => {}
        }
        st.pointer = p;
    }
    redraw(app);
}

fn on_release(app: &A) {
    let mut sel_changed = false;
    let mut structure = false;
    let mut moved = false;
    {
        let mut st = app.st.borrow_mut();
        let st = &mut *st;
        let drag = std::mem::replace(&mut st.drag, Drag::None);
        st.guides.clear();
        let z = st.zoom();
        match drag {
            Drag::Pan { moved: false, .. } => {
                if !st.sel_nodes.is_empty() || st.sel_edge.is_some() {
                    st.sel_nodes.clear();
                    st.sel_edge = None;
                    sel_changed = true;
                }
            }
            Drag::Move { items, changed: true } => {
                moved = true;
                if let Some(d) = st.dm() {
                    if d.dtype == DT::Sequence {
                        let ids: Vec<u64> = items.iter().map(|i| i.0).collect();
                        let snapshot = d.clone();
                        for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id) && n.kind == NK::Activation) {
                            snap_activation(&snapshot, n);
                        }
                    }
                }
            }
            Drag::Resize { changed: true, .. } | Drag::Msg { changed: true, .. } => moved = true,
            Drag::Connect { from, y } => {
                let p = st.pointer;
                let travelled = dist(p, st.drag_start) * z;
                let seq = st.d().map_or(false, |d| d.dtype == DT::Sequence);
                if let Some(t) = st.node_at(p, from) {
                    if t != from || (travelled > 12.0) {
                        if st.create_edge(from, t, y).is_some() {
                            sel_changed = true;
                            structure = true;
                        }
                    }
                } else if !seq && travelled > 30.0 {
                    // dropped on empty canvas: create a new element of the same kind and connect it
                    let kind = st.d().and_then(|d| d.node(from)).map(|n| n.kind);
                    if let Some(kind) = kind.filter(|k| *k != NK::Note && !k.container()) {
                        let (cx, cy) = (p.x, p.y);
                        if let Some(nid) = st.add_node(kind, cx, cy) {
                            st.create_edge(from, nid, y);
                            sel_changed = true;
                            structure = true;
                        }
                    }
                }
            }
            Drag::Marquee => {
                let (a, b) = (st.drag_start, st.pointer);
                let (x0, y0, x1, y1) = (a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
                if let Some(d) = st.d() {
                    let ids: Vec<u64> = d
                        .nodes
                        .iter()
                        .filter(|n| n.x >= x0 && n.y >= y0 && n.x + n.w <= x1 && n.y + n.h <= y1)
                        .map(|n| n.id)
                        .collect();
                    st.sel_nodes = ids;
                    st.sel_edge = None;
                    sel_changed = true;
                }
            }
            _ => {}
        }
    }
    if sel_changed {
        rebuild_props(app);
    }
    if structure {
        refresh_sidebar(app);
    }
    if structure || moved {
        mark_changed(app);
    }
    redraw(app);
}

fn on_double(app: &A, x: f64, y: f64) {
    let hit = {
        let st = app.st.borrow();
        st.hit(st.to_world(x, y))
    };
    match hit {
        Hit::Node(..) | Hit::Edge(..) => {
            // selection was already set by the press; focus the first field
            let w = app.focus_target.borrow().clone();
            if let Some(w) = w {
                w.grab_focus();
            }
        }
        Hit::None => {
            let kind = app.st.borrow().d().map(|d| d.dtype.nodes()[0]);
            if let Some(kind) = kind {
                {
                    let mut st = app.st.borrow_mut();
                    let p = st.to_world(x, y);
                    st.add_node(kind, p.x, p.y);
                }
                after_structure_change(app);
            }
        }
        _ => {}
    }
}

fn on_key(app: &A, k: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
    let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
    let lk = k.to_lower();
    let mut handled = true;
    match k {
        gdk::Key::Delete | gdk::Key::BackSpace | gdk::Key::KP_Delete => {
            if app.st.borrow_mut().delete_selection() {
                after_structure_change(app);
            }
        }
        gdk::Key::Escape => {
            {
                let mut st = app.st.borrow_mut();
                st.connect_src = None;
                st.sel_nodes.clear();
                st.sel_edge = None;
            }
            app.connect_btn.set_active(false);
            rebuild_props(app);
            redraw(app);
        }
        gdk::Key::Up | gdk::Key::Down | gdk::Key::Left | gdk::Key::Right => {
            let step = if shift { 10.0 } else { 1.0 };
            let (dx, dy) = match k {
                gdk::Key::Up => (0.0, -step),
                gdk::Key::Down => (0.0, step),
                gdk::Key::Left => (-step, 0.0),
                _ => (step, 0.0),
            };
            let any = {
                let mut st = app.st.borrow_mut();
                if st.sel_nodes.is_empty() {
                    false
                } else {
                    st.push_hist();
                    let ids = st.sel_nodes.clone();
                    if let Some(d) = st.dm() {
                        for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                            n.x += dx;
                            n.y += dy;
                        }
                    }
                    true
                }
            };
            if any {
                mark_changed(app);
                redraw(app);
            } else {
                handled = false;
            }
        }
        _ if ctrl && !shift && lk == gdk::Key::c => app.st.borrow_mut().copy(),
        gdk::Key::space if !ctrl => {
            let first = !std::mem::replace(&mut app.st.borrow_mut().space_pan, true);
            if first {
                if let Some(a) = active_area(app) {
                    a.set_cursor_from_name(Some("grab"));
                }
            }
        }
        gdk::Key::F2 => {
            let w = app.focus_target.borrow().clone();
            match w {
                Some(w) => {
                    w.grab_focus();
                }
                None => handled = false,
            }
        }
        _ if ctrl && lk == gdk::Key::x => {
            app.st.borrow_mut().copy();
            if app.st.borrow_mut().delete_selection() {
                after_structure_change(app);
            }
        }
        _ if ctrl && lk == gdk::Key::v => {
            app.st.borrow_mut().paste();
            after_structure_change(app);
        }
        _ if ctrl && lk == gdk::Key::d => duplicate(app),
        _ if ctrl && lk == gdk::Key::a => {
            {
                let mut st = app.st.borrow_mut();
                let ids = st.d().map(|d| d.nodes.iter().map(|n| n.id).collect()).unwrap_or_default();
                st.sel_nodes = ids;
                st.sel_edge = None;
            }
            rebuild_props(app);
            redraw(app);
        }
        _ if !ctrl && lk == gdk::Key::r => app.connect_btn.set_active(!app.connect_btn.is_active()),
        _ => handled = false,
    }
    if handled {
        glib::Propagation::Stop
    } else {
        glib::Propagation::Proceed
    }
}

fn duplicate(app: &A) {
    {
        let mut st = app.st.borrow_mut();
        let saved = st.clipboard.take();
        st.copy();
        st.paste();
        st.clipboard = saved;
    }
    after_structure_change(app);
}

// ───────────────────────────── properties panel ─────────────────────────────

fn clear_box(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
    }
}

fn edit_node(app: &A, id: u64, f: impl FnOnce(&mut Node)) {
    if app.suppress.get() {
        return;
    }
    {
        let mut st = app.st.borrow_mut();
        if !st.prop_pushed {
            st.push_hist();
            st.prop_pushed = true;
        }
        if let Some(n) = st.dm().and_then(|d| d.node_mut(id)) {
            f(n);
        }
    }
    mark_changed(app);
    redraw(app);
}

fn edit_edge(app: &A, id: u64, f: impl FnOnce(&mut Edge)) {
    if app.suppress.get() {
        return;
    }
    {
        let mut st = app.st.borrow_mut();
        if !st.prop_pushed {
            st.push_hist();
            st.prop_pushed = true;
        }
        if let Some(e) = st.dm().and_then(|d| d.edge_mut(id)) {
            f(e);
        }
    }
    mark_changed(app);
    redraw(app);
}

fn text_area(title: &str, desc: &str, init: &str, mono: bool, on_change: impl Fn(String) + 'static) -> (adw::PreferencesGroup, gtk::TextView) {
    let g = adw::PreferencesGroup::builder().title(title).build();
    if !desc.is_empty() {
        g.set_description(Some(desc));
    }
    let tv = gtk::TextView::builder()
        .monospace(mono)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(10)
        .right_margin(10)
        .accepts_tab(false)
        .build();
    tv.buffer().set_text(init);
    tv.buffer().connect_changed(move |b| on_change(b.text(&b.start_iter(), &b.end_iter(), false).to_string()));
    let fr = gtk::Frame::builder().child(&tv).height_request(84).css_classes(["view"]).build();
    g.add(&fr);
    (g, tv)
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(|l| l.trim_end().to_string()).filter(|l| !l.trim().is_empty()).collect()
}

fn later(app: &A, f: impl FnOnce(&A) + 'static) {
    let a = app.clone();
    glib::idle_add_local_once(move || f(&a));
}

fn rebuild_props(app: &A) {
    app.suppress.set(true);
    clear_box(&app.props_box);
    *app.focus_target.borrow_mut() = None;
    app.st.borrow_mut().prop_pushed = false;
    let st = app.st.borrow();
    let Some(d) = st.d() else {
        app.props_rev.set_reveal_child(false);
        app.suppress.set(false);
        return;
    };
    let dt = d.dtype;
    if let Some(eid) = st.sel_edge {
        if let Some(e) = d.edge(eid).cloned() {
            drop(st);
            edge_props(app, dt, e);
            app.props_rev.set_reveal_child(true);
        } else {
            app.props_rev.set_reveal_child(false);
        }
    } else if st.sel_nodes.len() == 1 {
        if let Some(n) = d.node(st.sel_nodes[0]).cloned() {
            drop(st);
            node_props(app, n);
            app.props_rev.set_reveal_child(true);
        }
    } else if st.sel_nodes.len() > 1 {
        let count = st.sel_nodes.len();
        drop(st);
        multi_props(app, count);
        app.props_rev.set_reveal_child(true);
    } else {
        app.props_rev.set_reveal_child(false);
    }
    app.suppress.set(false);
}

fn header_label(text: &str, sub: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.append(&gtk::Label::builder().label(text).xalign(0.0).css_classes(["title-3"]).build());
    b.append(&gtk::Label::builder().label(sub).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    b
}

fn node_props(app: &A, n: Node) {
    let pb = &app.props_box;
    pb.append(&header_label(n.kind.label(), "Element properties"));
    let id = n.id;
    let mut first_focus: Option<gtk::Widget> = None;
    let mut grp = adw::PreferencesGroup::new();
    let mut grp_used = false;
    for f in n.kind.fields() {
        match f {
            Field::Switch(kinds) => {
                let row = adw::ComboRow::builder().title("Type").build();
                let labels: Vec<&str> = kinds.iter().map(|k| k.label()).collect();
                row.set_model(Some(&gtk::StringList::new(&labels)));
                row.set_selected(kinds.iter().position(|k| *k == n.kind).unwrap_or(0) as u32);
                let a = app.clone();
                row.connect_selected_notify(move |r| {
                    let k = kinds[r.selected() as usize];
                    edit_node(&a, id, |n| {
                        let old = n.kind;
                        n.kind = k;
                        let def = |k: NK| match k {
                            NK::Interface => "interface",
                            NK::Enumeration => "enumeration",
                            NK::Device => "device",
                            NK::ExecEnv => "executionEnvironment",
                            _ => "",
                        };
                        if n.stereotype == def(old) {
                            n.stereotype = def(k).to_string();
                        }
                    });
                    later(&a, rebuild_props);
                });
                grp.add(&row);
                grp_used = true;
            }
            Field::Name(t) => {
                let row = adw::EntryRow::builder().title(t).text(&n.name).build();
                let a = app.clone();
                row.connect_changed(move |r| {
                    let s = r.text().to_string();
                    edit_node(&a, id, |n| n.name = s);
                });
                if first_focus.is_none() {
                    first_focus = Some(row.clone().upcast());
                }
                grp.add(&row);
                grp_used = true;
            }
            Field::Stereo => {
                let row = adw::EntryRow::builder().title("Stereotype").text(&n.stereotype).build();
                let a = app.clone();
                row.connect_changed(move |r| {
                    let s = r.text().trim_matches(|c| c == '«' || c == '»' || c == '<' || c == '>').to_string();
                    edit_node(&a, id, |n| n.stereotype = s);
                });
                grp.add(&row);
                grp_used = true;
            }
            Field::Operator => {
                let row = adw::ComboRow::builder().title("Operator").build();
                row.set_model(Some(&gtk::StringList::new(&OPERATORS)));
                row.set_selected(OPERATORS.iter().position(|o| *o == n.name).unwrap_or(0) as u32);
                let a = app.clone();
                row.connect_selected_notify(move |r| {
                    let s = OPERATORS[r.selected() as usize].to_string();
                    edit_node(&a, id, |n| n.name = s);
                });
                grp.add(&row);
                grp_used = true;
            }
            Field::Duration => {
                let row = adw::SpinRow::with_range(1.0, 1_000_000.0, 1.0);
                row.set_title("Duration");
                row.set_value(if n.duration > 0.0 { n.duration } else { 100.0 });
                let a = app.clone();
                row.connect_value_notify(move |r| {
                    let v = r.value();
                    edit_node(&a, id, |n| n.duration = v);
                });
                grp.add(&row);
                grp_used = true;
            }
            _ => {}
        }
    }
    if grp_used {
        pb.append(&grp);
    }
    grp = adw::PreferencesGroup::new();
    let _ = &grp;
    for f in n.kind.fields() {
        let a = app.clone();
        match f {
            Field::NameMulti(t) => {
                let (g, tv) = text_area(t, "", &n.name, false, move |s| edit_node(&a, id, |n| n.name = s));
                if first_focus.is_none() {
                    first_focus = Some(tv.upcast());
                }
                pb.append(&g);
            }
            Field::Attrs(t, desc) => {
                let (g, _) = text_area(t, desc, &n.attrs.join("\n"), true, move |s| edit_node(&a, id, |n| n.attrs = lines(&s)));
                pb.append(&g);
            }
            Field::Methods => {
                let (g, _) = text_area(
                    "Operations",
                    "e.g.  + save(o: Order): void   ·   {static} {abstract}",
                    &n.methods.join("\n"),
                    true,
                    move |s| edit_node(&a, id, |n| n.methods = lines(&s)),
                );
                pb.append(&g);
            }
            Field::Guards => {
                let (g, tv) = text_area(
                    "Operands",
                    "One guard per line — each line adds an operand",
                    &n.guards.join("\n"),
                    false,
                    move |s| edit_node(&a, id, |n| n.guards = lines(&s)),
                );
                if first_focus.is_none() {
                    first_focus = Some(tv.upcast());
                }
                pb.append(&g);
            }
            Field::Timeline => {
                let (g, _) = text_area(
                    "State changes",
                    "One per line: time state   (e.g.  10 Idle)",
                    &n.text,
                    true,
                    move |s| edit_node(&a, id, |n| n.text = s),
                );
                pb.append(&g);
            }
            Field::Color => {
                let g = adw::PreferencesGroup::builder().title("Color").build();
                let bx = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                let cur = n.color.unwrap_or(n.kind.default_color());
                for i in 0..PALETTE.len() {
                    let b = gtk::Button::builder().css_classes(["swatch", &format!("swatch-{}", i)]).tooltip_text(PALETTE[i]).build();
                    if i == cur {
                        b.add_css_class("selected");
                    }
                    let a = app.clone();
                    b.connect_clicked(move |_| {
                        edit_node(&a, id, |n| n.color = Some(i));
                        later(&a, rebuild_props);
                    });
                    bx.append(&b);
                }
                g.add(&bx);
                pb.append(&g);
            }
            _ => {}
        }
    }
    // actions
    let g = adw::PreferencesGroup::builder().title("Arrange").build();
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bx.set_homogeneous(true);
    for (label, action) in [("Duplicate", "win.duplicate"), ("To Front", "win.raise"), ("To Back", "win.lower")] {
        let b = gtk::Button::with_label(label);
        b.set_action_name(Some(action));
        bx.append(&b);
    }
    g.add(&bx);
    pb.append(&g);
    let del = gtk::Button::builder().label("Delete Element").css_classes(["destructive-action"]).build();
    del.set_action_name(Some("win.delete"));
    pb.append(&del);
    *app.focus_target.borrow_mut() = first_focus;
}

fn edge_props(app: &A, dt: DT, e: Edge) {
    let pb = &app.props_box;
    pb.append(&header_label(e.kind.label(), "Relationship properties"));
    let id = e.id;
    let g = adw::PreferencesGroup::new();
    let mut kinds: Vec<EK> = dt.edges().to_vec();
    if !kinds.contains(&EK::Anchor) {
        kinds.push(EK::Anchor);
    }
    if !kinds.contains(&e.kind) {
        kinds.push(e.kind);
    }
    let row = adw::ComboRow::builder().title("Type").build();
    let labels: Vec<&str> = kinds.iter().map(|k| k.label()).collect();
    row.set_model(Some(&gtk::StringList::new(&labels)));
    row.set_selected(kinds.iter().position(|k| *k == e.kind).unwrap_or(0) as u32);
    {
        let a = app.clone();
        let kinds = kinds.clone();
        row.connect_selected_notify(move |r| {
            let k = kinds[r.selected() as usize];
            {
                let st = a.st.borrow();
                if let Some(d) = st.d() {
                    if let Some(e) = d.edge(id) {
                        if let (Some(na), Some(nb)) = (d.node(e.from), d.node(e.to)) {
                            if let Err(m) = validate::edge_rule(dt, k, na.kind, nb.kind, e.from == e.to) {
                                drop(st);
                                toast(&a, &format!("UML: {}", m));
                            }
                        }
                    }
                }
            }
            edit_edge(&a, id, |e| {
                e.kind = k;
            });
            // message <-> non message conversion in sequence diagrams
            {
                let mut st = a.st.borrow_mut();
                let fy = st.d().and_then(|d| d.edge(id)).and_then(|e| {
                    let d = st.d().unwrap();
                    d.node(e.from).map(|n| n.y + 100.0)
                });
                if let Some(e) = st.dm().and_then(|d| d.edge_mut(id)) {
                    if dt == DT::Sequence && k.is_message() && e.y.is_none() {
                        e.y = fy;
                    }
                    if !k.is_message() {
                        e.y = None;
                    }
                }
            }
            later(&a, |a| {
                rebuild_props(a);
                redraw(a);
            });
        });
    }
    g.add(&row);
    let label_title = match dt {
        DT::Sequence => "Message",
        DT::Activity | DT::InteractionOverview => "Guard  [condition]",
        DT::StateMachine => "Trigger [guard] / effect",
        DT::Communication => "Message  (e.g. 1: call())",
        _ => "Label",
    };
    let lr = adw::EntryRow::builder().title(label_title).text(&e.label).build();
    {
        let a = app.clone();
        lr.connect_changed(move |r| {
            let s = r.text().to_string();
            edit_edge(&a, id, |e| e.label = s);
        });
    }
    g.add(&lr);
    *app.focus_target.borrow_mut() = Some(lr.upcast());
    let is_msg = dt == DT::Sequence && e.kind.is_message();
    if e.kind.has_mults() && !is_msg {
        for (title, src) in [("Source multiplicity", true), ("Target multiplicity", false)] {
            let r = adw::EntryRow::builder().title(title).text(if src { &e.src_mult } else { &e.tgt_mult }).build();
            let a = app.clone();
            r.connect_changed(move |r| {
                let s = r.text().to_string();
                edit_edge(&a, id, |e| if src { e.src_mult = s } else { e.tgt_mult = s });
            });
            g.add(&r);
        }
    }
    if !is_msg {
        let sw = adw::SwitchRow::builder().title("Orthogonal routing").active(e.ortho).build();
        let a = app.clone();
        sw.connect_active_notify(move |s| {
            let v = s.is_active();
            edit_edge(&a, id, |e| e.ortho = v);
        });
        g.add(&sw);
    }
    pb.append(&g);
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bx.set_homogeneous(true);
    let rev = gtk::Button::with_label("Reverse Direction");
    {
        let a = app.clone();
        rev.connect_clicked(move |_| {
            edit_edge(&a, id, |e| {
                std::mem::swap(&mut e.from, &mut e.to);
                std::mem::swap(&mut e.src_mult, &mut e.tgt_mult);
            });
            later(&a, rebuild_props);
        });
    }
    bx.append(&rev);
    let del = gtk::Button::builder().label("Delete").css_classes(["destructive-action"]).build();
    del.set_action_name(Some("win.delete"));
    bx.append(&del);
    pb.append(&bx);
}

fn multi_props(app: &A, count: usize) {
    let pb = &app.props_box;
    pb.append(&header_label(&format!("{} elements", count), "Multiple selection"));
    let g = adw::PreferencesGroup::builder().title("Align").build();
    let grid = gtk::Grid::builder().row_spacing(6).column_spacing(6).column_homogeneous(true).build();
    let ops = [
        ("Left", 0),
        ("Center", 1),
        ("Right", 2),
        ("Top", 3),
        ("Middle", 4),
        ("Bottom", 5),
        ("Distribute ↔", 6),
        ("Distribute ↕", 7),
    ];
    for (i, (label, op)) in ops.iter().enumerate() {
        let b = gtk::Button::with_label(label);
        let a = app.clone();
        let op = *op;
        b.connect_clicked(move |_| align(&a, op));
        grid.attach(&b, (i % 3) as i32, (i / 3) as i32, 1, 1);
    }
    g.add(&grid);
    pb.append(&g);
    let del = gtk::Button::builder().label("Delete Selection").css_classes(["destructive-action"]).build();
    del.set_action_name(Some("win.delete"));
    pb.append(&del);
}

fn align(app: &A, op: i32) {
    {
        let mut st = app.st.borrow_mut();
        st.push_hist();
        let ids = st.sel_nodes.clone();
        let Some(d) = st.dm() else { return };
        let ns: Vec<&Node> = d.nodes.iter().filter(|n| ids.contains(&n.id)).collect();
        if ns.is_empty() {
            return;
        }
        let x0 = ns.iter().map(|n| n.x).fold(f64::MAX, f64::min);
        let x1 = ns.iter().map(|n| n.x + n.w).fold(f64::MIN, f64::max);
        let y0 = ns.iter().map(|n| n.y).fold(f64::MAX, f64::min);
        let y1 = ns.iter().map(|n| n.y + n.h).fold(f64::MIN, f64::max);
        let mut order: Vec<(u64, f64, f64, f64, f64)> = ns.iter().map(|n| (n.id, n.x, n.y, n.w, n.h)).collect();
        let total_w: f64 = order.iter().map(|o| o.3).sum();
        let total_h: f64 = order.iter().map(|o| o.4).sum();
        let cnt = order.len() as f64;
        match op {
            6 => order.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap()),
            7 => order.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap()),
            _ => {}
        }
        let gap_w = if cnt > 1.0 { ((x1 - x0) - total_w) / (cnt - 1.0) } else { 0.0 };
        let gap_h = if cnt > 1.0 { ((y1 - y0) - total_h) / (cnt - 1.0) } else { 0.0 };
        let mut cx = x0;
        let mut cy = y0;
        for (id, _, _, w, h) in order {
            let n = d.node_mut(id).unwrap();
            match op {
                0 => n.x = x0,
                1 => n.x = (x0 + x1) / 2.0 - w / 2.0,
                2 => n.x = x1 - w,
                3 => n.y = y0,
                4 => n.y = (y0 + y1) / 2.0 - h / 2.0,
                5 => n.y = y1 - h,
                6 => {
                    n.x = cx.round();
                    cx += w + gap_w;
                }
                _ => {
                    n.y = cy.round();
                    cy += h + gap_h;
                }
            }
        }
    }
    mark_changed(app);
    redraw(app);
}

// ───────────────────────────── signals ─────────────────────────────

fn connect_signals(app: &A, snap_chk: &gtk::CheckButton) {
    {
        let a = app.clone();
        app.tab_view.connect_selected_page_notify(move |tv| {
            let did = tv.selected_page().and_then(|p| diagram_for_page(&a, &p));
            let changed = {
                let mut st = a.st.borrow_mut();
                if st.active != did {
                    st.active = did;
                    st.sel_nodes.clear();
                    st.sel_edge = None;
                    true
                } else {
                    false
                }
            };
            if changed {
                on_active_changed(&a);
            }
        });
    }
    {
        let a = app.clone();
        app.tab_view.connect_close_page(move |tv, page| {
            if let Some(did) = diagram_for_page(&a, page) {
                a.canvases.borrow_mut().remove(&did);
                a.engines.borrow_mut().remove(&did);
            }
            tv.close_page_finish(page, true);
            if tv.n_pages() == 0 {
                a.st.borrow_mut().active = None;
                let a2 = a.clone();
                glib::idle_add_local_once(move || on_active_changed(&a2));
            }
            glib::Propagation::Stop
        });
    }
    {
        let a = app.clone();
        app.diagram_list.connect_row_activated(move |_, row| {
            let id = a.list_ids.borrow().get(row.index() as usize).copied();
            if let Some(id) = id {
                open_diagram(&a, id);
            }
        });
    }
    {
        let a = app.clone();
        app.diagram_list.connect_row_selected(move |_, row| {
            if a.suppress.get() {
                return;
            }
            if let Some(row) = row {
                let id = a.list_ids.borrow().get(row.index() as usize).copied();
                if let Some(id) = id {
                    let a2 = a.clone();
                    glib::idle_add_local_once(move || open_diagram(&a2, id));
                }
            }
        });
    }
    {
        let a = app.clone();
        app.filter.connect_search_changed(move |_| refresh_sidebar(&a));
    }
    {
        let a = app.clone();
        app.type_filter.connect_selected_notify(move |_| refresh_sidebar(&a));
    }
    {
        let a = app.clone();
        app.connect_btn.connect_toggled(move |b| {
            {
                let mut st = a.st.borrow_mut();
                st.connect_mode = b.is_active();
                st.connect_src = None;
            }
            redraw(&a);
        });
    }
    {
        let a = app.clone();
        app.edge_dd.connect_selected_notify(move |dd| {
            if a.suppress.get() {
                return;
            }
            let mut st = a.st.borrow_mut();
            let k = st.d().and_then(|d| d.dtype.edges().get(dd.selected() as usize).copied());
            st.connect_kind = k;
            drop(st);
            a.connect_btn.set_active(true);
        });
    }
    {
        let a = app.clone();
        snap_chk.connect_toggled(move |c| a.st.borrow_mut().snap = c.is_active());
    }
    {
        let a = app.clone();
        app.find.connect_activate(move |e| find_next(&a, &e.text()));
    }
    {
        let a = app.clone();
        app.find.connect_search_changed(move |_| a.st.borrow_mut().find_idx = 0);
    }
    {
        let a = app.clone();
        app.window.connect_close_request(move |_| {
            autosave(&a);
            glib::Propagation::Proceed
        });
    }
}

fn find_next(app: &A, q: &str) {
    let q = q.to_lowercase();
    if q.is_empty() {
        return;
    }
    let found = {
        let mut st = app.st.borrow_mut();
        let Some(d) = st.d() else { return };
        let matches: Vec<u64> = d
            .nodes
            .iter()
            .filter(|n| n.name.to_lowercase().contains(&q) || n.attrs.iter().chain(n.methods.iter()).any(|a| a.to_lowercase().contains(&q)))
            .map(|n| n.id)
            .collect();
        if matches.is_empty() {
            None
        } else {
            let id = matches[st.find_idx % matches.len()];
            st.find_idx += 1;
            st.select_only(id);
            Some(id)
        }
    };
    match found {
        Some(id) => {
            center_on(app, id);
            rebuild_props(app);
        }
        None => toast(app, "No matching element"),
    }
}

fn center_on(app: &A, id: u64) {
    let Some(area) = active_area(app) else { return };
    let (w, h) = (area.width() as f64, area.height() as f64);
    {
        let mut st = app.st.borrow_mut();
        let Some(d) = st.dm() else { return };
        let Some(n) = d.node(id).cloned() else { return };
        let z = d.view.zoom;
        d.view.x = w / 2.0 - n.cx() * z;
        d.view.y = h / 2.0 - n.cy() * z;
    }
    redraw(app);
}

// ───────────────────────────── actions ─────────────────────────────

fn action(app: &A, name: &str, accels: &[&str], f: impl Fn(&A) + 'static) {
    let act = gio::SimpleAction::new(name, None);
    let a = app.clone();
    act.connect_activate(move |_, _| f(&a));
    app.window.add_action(&act);
    if !accels.is_empty() {
        app.gapp.set_accels_for_action(&format!("win.{}", name), accels);
    }
}

fn action_s(app: &A, name: &str, f: impl Fn(&A, String) + 'static) {
    let act = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
    let a = app.clone();
    act.connect_activate(move |_, v| {
        if let Some(s) = v.and_then(|v| v.get::<String>()) {
            f(&a, s);
        }
    });
    app.window.add_action(&act);
}

fn setup_actions(app: &A) {
    action(app, "new-diagram", &["<Ctrl>n"], new_diagram_dialog);
    action(app, "new-project", &["<Ctrl><Shift>n"], |a| {
        let dirty = a.st.borrow().dirty;
        if dirty {
            confirm(a, "Start a new project?", "Unsaved changes in the current project will be lost.", "New Project", |a| {
                load_project(a, Project::new("Untitled Project"), None);
                new_diagram_dialog(a);
            });
        } else {
            load_project(a, Project::new("Untitled Project"), None);
            new_diagram_dialog(a);
        }
    });
    action(app, "open", &["<Ctrl>o"], open_project);
    action(app, "save", &["<Ctrl>s"], |a| save_project(a, false));
    action(app, "save-as", &["<Ctrl><Shift>s"], |a| save_project(a, true));
    action(app, "undo", &["<Ctrl>z"], |a| {
        let ok = a.st.borrow_mut().undo();
        if ok {
            after_structure_change(a);
        }
    });
    action(app, "redo", &["<Ctrl><Shift>z", "<Ctrl>y"], |a| {
        let ok = a.st.borrow_mut().redo();
        if ok {
            after_structure_change(a);
        }
    });
    action(app, "delete", &[], |a| {
        if a.st.borrow_mut().delete_selection() {
            after_structure_change(a);
        }
    });
    action(app, "duplicate", &[], duplicate);
    action(app, "raise", &[], |a| reorder(a, true));
    action(app, "lower", &[], |a| reorder(a, false));
    action(app, "zoom-in", &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"], |a| zoom_center(a, 1.2));
    action(app, "zoom-out", &["<Ctrl>minus", "<Ctrl>KP_Subtract"], |a| zoom_center(a, 1.0 / 1.2));
    action(app, "zoom-reset", &["<Ctrl>1"], |a| {
        let z = a.st.borrow().zoom();
        zoom_center(a, 1.0 / z);
    });
    action(app, "zoom-fit", &["<Ctrl>0"], fit_view);
    action(app, "auto-layout", &["<Ctrl>l"], |a| {
        {
            let mut st = a.st.borrow_mut();
            st.push_hist();
            if let Some(d) = st.dm() {
                layout::auto_layout(d);
            }
        }
        mark_changed(a);
        fit_view(a);
    });
    action(app, "plantuml", &["<Ctrl>u"], plantuml_dialog);
    action(app, "validate", &["<Ctrl>k"], validate_dialog);
    action(app, "export-png", &["<Ctrl>e"], |a| export(a, "png", None));
    action(app, "export-png-light", &[], |a| export(a, "png", Some(false)));
    action(app, "export-svg", &[], |a| export(a, "svg", None));
    action(app, "export-svg-light", &[], |a| export(a, "svg", Some(false)));
    action(app, "export-puml", &[], |a| export(a, "puml", None));
    action(app, "toggle-sidebar", &["F9"], |a| {
        if let Some(split) = a.window.content().and_downcast::<adw::OverlaySplitView>() {
            split.set_show_sidebar(!split.shows_sidebar());
        }
    });
    action(app, "layout", &["<Ctrl>comma"], layout_dialog);
    {
        let on = app.layout.borrow().power_saver;
        let act = gio::SimpleAction::new_stateful("power-saver", None, &on.to_variant());
        let a = app.clone();
        act.connect_activate(move |act, _| {
            let on = !act.state().and_then(|v| v.get::<bool>()).unwrap_or(true);
            act.set_state(&on.to_variant());
            update_layout(&a, |l| l.power_saver = on);
            toast(&a, if on { "Power saver on: canvas capped at 30 fps" } else { "Power saver off: canvas follows your display's refresh rate" });
        });
        app.window.add_action(&act);
    }
    action(app, "zoom-selection", &["<Ctrl>2"], |a| fit_to(a, true));
    action(app, "copy-image", &["<Ctrl><Shift>c"], copy_image);
    action(app, "clear-recent", &[], |a| {
        crate::prefs::clear_recent();
        refresh_recent(a);
    });
    action_s(app, "open-recent", |a, s| open_path(a, PathBuf::from(s)));
    action(app, "toggle-theme", &[], |_| {
        let sm = adw::StyleManager::default();
        sm.set_color_scheme(if sm.is_dark() { adw::ColorScheme::ForceLight } else { adw::ColorScheme::ForceDark });
    });
    action(app, "shortcuts", &["<Ctrl>question"], shortcuts_dialog);
    action(app, "about", &[], |a| {
        let d = adw::AboutDialog::builder()
            .application_name("Relatangle")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .developer_name("Relatangle contributors")
            .license_type(gtk::License::MitX11)
            .comments("A native GNOME editor for all 14 UML diagram types.")
            .build();
        d.present(Some(&a.window));
    });
    action(app, "rename-project", &[], |a| {
        let cur = a.st.borrow().project.name.clone();
        prompt(a, "Rename Project", &cur, "Rename", |a, s| {
            a.st.borrow_mut().project.name = s;
            mark_changed(a);
        });
    });
    action_s(app, "add-node", |a, s| {
        if let Ok(k) = serde_json::from_str::<NK>(&format!("\"{}\"", s)) {
            add_at_center(a, k);
        }
    });
    action_s(app, "rename-diagram", |a, s| {
        let Ok(id) = s.parse::<u64>() else { return };
        let cur = a.st.borrow().project.diagram(id).map(|d| d.name.clone()).unwrap_or_default();
        prompt(a, "Rename Diagram", &cur, "Rename", move |a, s| {
            if let Some(d) = a.st.borrow_mut().project.diagram_mut(id) {
                d.name = s;
            }
            refresh_sidebar(a);
            mark_changed(a);
        });
    });
    action_s(app, "duplicate-diagram", |a, s| {
        let Ok(id) = s.parse::<u64>() else { return };
        let nid = {
            let mut st = a.st.borrow_mut();
            let Some(mut d) = st.project.diagram(id).cloned() else { return };
            let nid = st.project.gen_id();
            d.id = nid;
            d.name = format!("{} (copy)", d.name);
            let pos = st.project.diagrams.iter().position(|x| x.id == id).unwrap_or(0);
            st.project.diagrams.insert(pos + 1, d);
            nid
        };
        refresh_sidebar(a);
        mark_changed(a);
        open_diagram(a, nid);
    });
    action_s(app, "delete-diagram", |a, s| {
        let Ok(id) = s.parse::<u64>() else { return };
        let name = a.st.borrow().project.diagram(id).map(|d| d.name.clone()).unwrap_or_default();
        confirm(a, &format!("Delete “{}”?", name), "This diagram will be removed from the project.", "Delete", move |a| {
            close_diagram_tab(a, id);
            a.st.borrow_mut().project.diagrams.retain(|d| d.id != id);
            refresh_sidebar(a);
            mark_changed(a);
        });
    });
}

fn reorder(app: &A, front: bool) {
    {
        let mut st = app.st.borrow_mut();
        st.push_hist();
        let ids = st.sel_nodes.clone();
        let Some(d) = st.dm() else { return };
        let (sel, rest): (Vec<Node>, Vec<Node>) = d.nodes.drain(..).partition(|n| ids.contains(&n.id));
        d.nodes = if front { rest.into_iter().chain(sel).collect() } else { sel.into_iter().chain(rest).collect() };
    }
    mark_changed(app);
    redraw(app);
}

// ───────────────────────────── dialogs ─────────────────────────────

fn confirm(app: &A, heading: &str, body: &str, ok: &str, f: impl Fn(&A) + 'static) {
    let d = adw::AlertDialog::new(Some(heading), Some(body));
    d.add_responses(&[("cancel", "Cancel"), ("ok", ok)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
    d.set_close_response("cancel");
    let a = app.clone();
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            f(&a);
        }
    });
    d.present(Some(&app.window));
}

fn prompt(app: &A, heading: &str, init: &str, ok: &str, f: impl Fn(&A, String) + 'static) {
    let d = adw::AlertDialog::new(Some(heading), None);
    let entry = gtk::Entry::builder().text(init).activates_default(true).build();
    d.set_extra_child(Some(&entry));
    d.add_responses(&[("cancel", "Cancel"), ("ok", ok)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    let a = app.clone();
    let e2 = entry.clone();
    d.connect_response(None, move |_, r| {
        let s = e2.text().trim().to_string();
        if r == "ok" && !s.is_empty() {
            f(&a, s);
        }
    });
    d.present(Some(&app.window));
    entry.grab_focus();
}

fn new_diagram_dialog(app: &A) {
    let dlg = adw::Dialog::builder().title("New Diagram").content_width(760).content_height(680).build();
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    let create = gtk::Button::builder().label("Create").css_classes(["suggested-action"]).build();
    hb.pack_end(&create);
    tv.add_top_bar(&hb);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.set_margin_top(12);
    body.set_margin_bottom(18);
    let grp = adw::PreferencesGroup::new();
    let name_row = adw::EntryRow::builder().title("Diagram name").text(DT::Class.label()).build();
    let ex = adw::SwitchRow::builder().title("Start with example content").subtitle("A small sample you can edit or delete").active(true).build();
    grp.add(&name_row);
    grp.add(&ex);
    body.append(&grp);
    body.append(&gtk::Label::builder().label("DIAGRAM TYPE").xalign(0.0).css_classes(["sidebar-section"]).margin_start(0).build());

    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .max_children_per_line(3)
        .min_children_per_line(2)
        .homogeneous(true)
        .row_spacing(10)
        .column_spacing(10)
        .build();
    for dt in ALL_DT {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("type-card");
        card.add_css_class("card");
        let icon = icon_widget(dt.icon_kind(), 72, 46);
        icon.set_halign(gtk::Align::Start);
        card.append(&icon);
        card.append(&gtk::Label::builder().label(dt.label()).xalign(0.0).css_classes(["type-card-title"]).build());
        card.append(
            &gtk::Label::builder()
                .label(dt.desc())
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(26)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        flow.insert(&card, -1);
    }
    if let Some(c) = flow.child_at_index(0) {
        flow.select_child(&c);
    }
    body.append(&flow);
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&body).vexpand(true).build();
    tv.set_content(Some(&scroll));
    dlg.set_child(Some(&tv));

    let edited = Rc::new(Cell::new(false));
    let setting = Rc::new(Cell::new(false));
    {
        let (edited, setting) = (edited.clone(), setting.clone());
        name_row.connect_changed(move |_| {
            if !setting.get() {
                edited.set(true);
            }
        });
    }
    {
        let (edited, setting, nr) = (edited.clone(), setting.clone(), name_row.clone());
        flow.connect_selected_children_changed(move |f| {
            if let Some(c) = f.selected_children().first() {
                if !edited.get() {
                    setting.set(true);
                    nr.set_text(ALL_DT[c.index() as usize].label());
                    setting.set(false);
                }
            }
        });
    }
    let do_create = {
        let a = app.clone();
        let (flow, nr, ex, dlg) = (flow.clone(), name_row.clone(), ex.clone(), dlg.clone());
        Rc::new(move || {
            let idx = flow.selected_children().first().map(|c| c.index() as usize).unwrap_or(0);
            let dt = ALL_DT[idx];
            let name = nr.text().trim().to_string();
            let name = if name.is_empty() { dt.label().to_string() } else { name };
            let id = {
                let mut st = a.st.borrow_mut();
                let d = examples::new_diagram(&mut st.project, dt, &name, ex.is_active());
                let id = d.id;
                st.project.diagrams.push(d);
                id
            };
            dlg.close();
            refresh_sidebar(&a);
            mark_changed(&a);
            open_diagram(&a, id);
            if ex.is_active() {
                let a2 = a.clone();
                glib::timeout_add_local_once(Duration::from_millis(80), move || fit_view(&a2));
            }
        })
    };
    {
        let f = do_create.clone();
        create.connect_clicked(move |_| f());
    }
    {
        let f = do_create.clone();
        flow.connect_child_activated(move |_, _| f());
    }
    {
        let f = do_create.clone();
        name_row.connect_entry_activated(move |_| f());
    }
    dlg.present(Some(&app.window));
}

fn plantuml_dialog(app: &A) {
    let src = {
        let st = app.st.borrow();
        let Some(d) = st.d() else { return };
        puml::generate(d)
    };
    let dlg = adw::Dialog::builder().title("PlantUML Source").content_width(720).content_height(640).build();
    let tv = adw::ToolbarView::new();
    let hb = adw::HeaderBar::new();
    let copy = gtk::Button::builder().icon_name("edit-copy-symbolic").tooltip_text("Copy to clipboard").build();
    let save = gtk::Button::builder().label("Save…").build();
    hb.pack_start(&copy);
    hb.pack_end(&save);
    tv.add_top_bar(&hb);
    let view = gtk::TextView::builder()
        .monospace(true)
        .editable(false)
        .top_margin(14)
        .bottom_margin(14)
        .left_margin(16)
        .right_margin(16)
        .build();
    view.buffer().set_text(&src);
    let sc = gtk::ScrolledWindow::builder().child(&view).vexpand(true).build();
    tv.set_content(Some(&sc));
    dlg.set_child(Some(&tv));
    {
        let a = app.clone();
        let s = src.clone();
        copy.connect_clicked(move |_| {
            a.window.clipboard().set_text(&s);
            toast(&a, "PlantUML copied to clipboard");
        });
    }
    {
        let a = app.clone();
        let d2 = dlg.clone();
        save.connect_clicked(move |_| {
            d2.close();
            export(&a, "puml", None);
        });
    }
    dlg.present(Some(&app.window));
}

fn validate_dialog(app: &A) {
    let (issues, name) = {
        let st = app.st.borrow();
        let Some(d) = st.d() else { return };
        (validate::check(d), d.name.clone())
    };
    let dlg = adw::Dialog::builder().title("UML Check").content_width(600).content_height(560).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    if issues.is_empty() {
        let sp = adw::StatusPage::builder()
            .icon_name("emblem-ok-symbolic")
            .title("No Problems Found")
            .description(format!("“{}” follows the UML rules that Relatangle checks.", name))
            .build();
        tv.set_content(Some(&sp));
    } else {
        let errors = issues.iter().filter(|i| i.severity == Severity::Error).count();
        let page = adw::PreferencesPage::new();
        let g = adw::PreferencesGroup::builder()
            .title(format!("{} error{}, {} warning{}", errors, if errors == 1 { "" } else { "s" }, issues.len() - errors, if issues.len() - errors == 1 { "" } else { "s" }))
            .description("Click a problem to select the element")
            .build();
        for is in issues {
            let r = adw::ActionRow::builder().title(glib::markup_escape_text(&is.msg).as_str()).activatable(true).build();
            let icon = gtk::Image::from_icon_name(if is.severity == Severity::Error { "dialog-error-symbolic" } else { "dialog-warning-symbolic" });
            icon.add_css_class(if is.severity == Severity::Error { "error" } else { "warning" });
            r.add_prefix(&icon);
            let a = app.clone();
            let d2 = dlg.clone();
            r.connect_activated(move |_| {
                {
                    let mut st = a.st.borrow_mut();
                    match is.target {
                        Target::Node(id) => st.select_only(id),
                        Target::Edge(id) => {
                            st.sel_nodes.clear();
                            st.sel_edge = Some(id);
                        }
                        Target::Diagram => {}
                    }
                }
                if let Target::Node(id) = is.target {
                    center_on(&a, id);
                }
                rebuild_props(&a);
                redraw(&a);
                d2.close();
            });
            g.add(&r);
        }
        page.add(&g);
        tv.set_content(Some(&page));
    }
    dlg.set_child(Some(&tv));
    dlg.present(Some(&app.window));
}

fn shortcuts_dialog(app: &A) {
    let dlg = adw::Dialog::builder().title("Keyboard Shortcuts").content_width(520).content_height(640).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let page = adw::PreferencesPage::new();
    let groups: [(&str, &[(&str, &str)]); 3] = [
        (
            "Canvas",
            &[
                ("Drag empty space / middle mouse", "Pan"),
                ("Space + drag", "Pan (also over elements)"),
                ("Ctrl + scroll / pinch", "Zoom"),
                ("Alt + drag element", "Drag a copy"),
                ("Click / drag the minimap", "Jump there"),
                ("Shift + drag", "Box select"),
                ("Shift + click", "Add to selection"),
                ("Double-click canvas", "Add element"),
                ("Double-click element", "Edit"),
                ("Drag the + handle", "Connect elements"),
                ("Drag a lifeline's dashed line", "Create message"),
                ("R", "Toggle relationship mode"),
                ("Arrow keys (Shift = 10px)", "Nudge selection"),
                ("Delete", "Delete selection"),
            ],
        ),
        (
            "Editing",
            &[
                ("Ctrl+Z / Ctrl+Shift+Z", "Undo / redo"),
                ("Ctrl+C / Ctrl+X / Ctrl+V", "Copy / cut / paste"),
                ("Ctrl+D", "Duplicate"),
                ("Ctrl+A", "Select all"),
                ("Ctrl+L", "Auto layout"),
                ("Ctrl+K", "Check UML rules"),
                ("Ctrl+0 / Ctrl+1 / Ctrl+2", "Fit / 100% / zoom to selection"),
                ("Ctrl+Shift+C", "Copy selection or diagram as image"),
                ("F2", "Rename / edit the selected element"),
            ],
        ),
        (
            "Files",
            &[
                ("Ctrl+N", "New diagram"),
                ("Ctrl+Shift+N", "New project"),
                ("Ctrl+O / Ctrl+S", "Open / save"),
                ("Ctrl+E", "Export PNG"),
                ("Ctrl+U", "PlantUML source"),
                ("F9", "Toggle sidebar"),
                ("Ctrl+,", "Layout preferences"),
            ],
        ),
    ];
    for (title, rows) in groups {
        let g = adw::PreferencesGroup::builder().title(title).build();
        for (k, v) in rows {
            let r = adw::ActionRow::builder().title(*v).build();
            r.add_suffix(&gtk::Label::builder().label(*k).css_classes(["dim-label"]).build());
            g.add(&r);
        }
        page.add(&g);
    }
    tv.set_content(Some(&page));
    dlg.set_child(Some(&tv));
    dlg.present(Some(&app.window));
}

// ───────────────────────────── files ─────────────────────────────

fn file_filter(name: &str, patterns: &[&str]) -> gio::ListStore {
    let f = gtk::FileFilter::new();
    f.set_name(Some(name));
    for p in patterns {
        f.add_pattern(p);
    }
    let store = gio::ListStore::new::<gtk::FileFilter>();
    store.append(&f);
    store
}

fn write_project(app: &A, path: PathBuf) {
    let json = serde_json::to_string_pretty(&app.st.borrow().project).unwrap_or_default();
    match std::fs::write(&path, json) {
        Ok(_) => {
            {
                let mut st = app.st.borrow_mut();
                st.file = Some(path);
                st.dirty = false;
            }
            if let Some(f) = app.st.borrow().file.clone() {
                crate::prefs::add_recent(&f);
            }
            refresh_recent(app);
            autosave(app);
            refresh_headers(app);
            toast(app, "Project saved");
        }
        Err(e) => toast(app, &format!("Could not save: {}", e)),
    }
}

fn save_project(app: &A, save_as: bool) {
    let file = app.st.borrow().file.clone();
    if let (Some(f), false) = (file, save_as) {
        write_project(app, f);
        return;
    }
    let name = format!("{}.uml.json", app.st.borrow().project.name);
    let dlg = gtk::FileDialog::builder().title("Save Project").initial_name(&name).modal(true).build();
    dlg.set_filters(Some(&file_filter("Relatangle projects", &["*.uml.json", "*.json"])));
    let a = app.clone();
    dlg.save(Some(&app.window), gio::Cancellable::NONE, move |res| {
        if let Ok(f) = res {
            if let Some(p) = f.path() {
                write_project(&a, p);
            }
        }
    });
}

fn open_project(app: &A) {
    let dlg = gtk::FileDialog::builder().title("Open Project").modal(true).build();
    dlg.set_filters(Some(&file_filter("Relatangle projects", &["*.uml.json", "*.json"])));
    let a = app.clone();
    dlg.open(Some(&app.window), gio::Cancellable::NONE, move |res| {
        if let Ok(f) = res {
            if let Some(p) = f.path() {
                open_path(&a, p);
            }
        }
    });
}

fn load_project(app: &A, project: Project, file: Option<PathBuf>) {
    let ids: Vec<u64> = app.canvases.borrow().keys().copied().collect();
    for id in ids {
        close_diagram_tab(app, id);
    }
    let first = project.diagrams.first().map(|d| d.id);
    {
        let mut st = app.st.borrow_mut();
        st.project = project;
        st.file = file;
        st.active = None;
        st.sel_nodes.clear();
        st.sel_edge = None;
        st.hist.clear();
        st.dirty = false;
    }
    on_active_changed(app);
    if let Some(id) = first {
        open_diagram(app, id);
    }
    autosave(app);
}

fn render_export(d: &mut Diagram, dark: bool, cr: &gtk::cairo::Context, bx: f64, by: f64, w: f64, h: f64) {
    let theme = if dark { Theme::dark() } else { Theme::light() };
    set(cr, theme.bg);
    cr.rectangle(0.0, 0.0, w, h);
    cr.fill().ok();
    cr.translate(-bx, -by);
    let p = Paint { t: theme, icon: false, sel_edge: None };
    draw_diagram(cr, &p, d);
}

fn export(app: &A, fmt: &'static str, dark_override: Option<bool>) {
    let (name, dark) = {
        let st = app.st.borrow();
        let Some(d) = st.d() else { return };
        (d.name.clone(), dark_override.unwrap_or(st.dark))
    };
    let dlg = gtk::FileDialog::builder().title("Export").initial_name(&format!("{}.{}", name, fmt)).modal(true).build();
    dlg.set_filters(Some(&file_filter(&format!("{} files", fmt.to_uppercase()), &[&format!("*.{}", fmt)])));
    let a = app.clone();
    dlg.save(Some(&app.window), gio::Cancellable::NONE, move |res| {
        let Ok(f) = res else { return };
        let Some(path) = f.path() else { return };
        let r = (|| -> Result<(), String> {
            let mut st = a.st.borrow_mut();
            let d = st.dm().ok_or("no diagram")?;
            if fmt == "puml" {
                return std::fs::write(&path, puml::generate(d)).map_err(|e| e.to_string());
            }
            render::prepare(d);
            let (x, y, w, h) = render::bounds(d).ok_or("diagram is empty")?;
            let pad = 40.0;
            let (bx, by, bw, bh) = (x - pad, y - pad, w + pad * 2.0, h + pad * 2.0);
            if fmt == "png" {
                let scale = 2.0;
                let surf = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, (bw * scale) as i32, (bh * scale) as i32)
                    .map_err(|e| e.to_string())?;
                {
                    let cr = gtk::cairo::Context::new(&surf).map_err(|e| e.to_string())?;
                    cr.scale(scale, scale);
                    render_export(d, dark, &cr, bx, by, bw, bh);
                }
                let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                surf.write_to_png(&mut file).map_err(|e| e.to_string())?;
            } else {
                let surf = gtk::cairo::SvgSurface::new(bw, bh, Some(&path)).map_err(|e| e.to_string())?;
                {
                    let cr = gtk::cairo::Context::new(&surf).map_err(|e| e.to_string())?;
                    render_export(d, dark, &cr, bx, by, bw, bh);
                }
                surf.finish();
            }
            Ok(())
        })();
        match r {
            Ok(_) => toast(&a, &format!("Exported {}", path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())),
            Err(e) => toast(&a, &format!("Export failed: {}", e)),
        }
    });
}

/// Headless export used by `relatangle --export`.
pub fn export_headless(project: &mut Project, index: usize, out: &std::path::Path, dark: bool) -> Result<(), String> {
    let d = project.diagrams.get_mut(index).ok_or("no such diagram")?;
    render::prepare(d);
    let (x, y, w, h) = render::bounds(d).ok_or("diagram is empty")?;
    let pad = 40.0;
    let (bx, by, bw, bh) = (x - pad, y - pad, w + pad * 2.0, h + pad * 2.0);
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("png");
    match ext {
        "svg" => {
            let surf = gtk::cairo::SvgSurface::new(bw, bh, Some(out)).map_err(|e| e.to_string())?;
            {
                let cr = gtk::cairo::Context::new(&surf).map_err(|e| e.to_string())?;
                render_export(d, dark, &cr, bx, by, bw, bh);
            }
            surf.finish();
        }
        "puml" => std::fs::write(out, puml::generate(d)).map_err(|e| e.to_string())?,
        _ => {
            let surf = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, (bw * 2.0) as i32, (bh * 2.0) as i32)
                .map_err(|e| e.to_string())?;
            {
                let cr = gtk::cairo::Context::new(&surf).map_err(|e| e.to_string())?;
                cr.scale(2.0, 2.0);
                render_export(d, dark, &cr, bx, by, bw, bh);
            }
            let mut f = std::fs::File::create(out).map_err(|e| e.to_string())?;
            surf.write_to_png(&mut f).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn examples_project() -> Project {
    let mut p = Project::new("All UML Diagrams");
    for dt in ALL_DT {
        let d = examples::new_diagram(&mut p, dt, dt.label(), true);
        p.diagrams.push(d);
    }
    p
}

// ───────────────────────────── configurable layout ─────────────────────────────

/// Place every movable part of the window according to the saved layout.
fn apply_layout(app: &A) {
    let l = app.layout.borrow().clone();
    let cap = l.power_saver.then_some(30);
    for c in app.canvases.borrow().values() {
        c.set_max_fps(cap);
    }
    if let Some(a) = active_area(app) {
        a.request_draw();
    }

    app.split.set_sidebar_position(if l.sidebar_right { gtk::PackType::End } else { gtk::PackType::Start });
    // window buttons belong to whichever header bar sits at that edge of the window
    app.side_header.set_show_end_title_buttons(l.sidebar_right);
    app.side_header.set_show_start_title_buttons(!l.sidebar_right);

    // toolbar above the canvas or below it (always above the status bar)
    app.content_tv.remove(&app.toolbar);
    app.content_tv.remove(&app.status_bar);
    if l.toolbar_bottom {
        app.toolbar.add_css_class("at-bottom");
        app.content_tv.add_bottom_bar(&app.toolbar);
    } else {
        app.toolbar.remove_css_class("at-bottom");
        app.content_tv.add_top_bar(&app.toolbar);
    }
    app.content_tv.add_bottom_bar(&app.status_bar);
    app.status_bar.set_visible(l.show_status);
    app.tab_bar.set_visible(l.show_tabs);
    for w in &app.palette_section {
        w.set_visible(l.show_palette);
    }

    let z = &app.zoom_box;
    let (h, v) = match l.zoom {
        Corner::TopLeft => (gtk::Align::Start, gtk::Align::Start),
        Corner::TopRight => (gtk::Align::End, gtk::Align::Start),
        Corner::BottomLeft => (gtk::Align::Start, gtk::Align::End),
        Corner::BottomRight => (gtk::Align::End, gtk::Align::End),
    };
    z.set_halign(h);
    z.set_valign(v);
    for f in [gtk::Widget::set_margin_start, gtk::Widget::set_margin_end, gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom] {
        f(z.upcast_ref(), 18);
    }

    // properties editor: floating card in the canvas overlay, or docked beside the canvas
    let r = &app.props_rev;
    if let Some(parent) = r.parent() {
        if parent == *app.overlay.upcast_ref::<gtk::Widget>() {
            app.overlay.remove_overlay(r);
        } else if let Ok(b) = parent.downcast::<gtk::Box>() {
            b.remove(r);
        }
    }
    let card = &app.props_card;
    for c in ["docked", "dock-left", "dock-right"] {
        card.remove_css_class(c);
    }
    match l.props {
        PropsPos::Floating => {
            r.set_transition_type(gtk::RevealerTransitionType::Crossfade);
            r.set_valign(gtk::Align::Start);
            r.set_margin_top(12);
            r.set_margin_bottom(if matches!(l.zoom, Corner::BottomLeft | Corner::BottomRight) { 64 } else { 12 });
            match l.float_pos {
                Some((x, y)) => {
                    r.set_halign(gtk::Align::Start);
                    r.set_margin_start(x.max(0));
                    r.set_margin_top(y.max(0));
                    r.set_margin_end(0);
                }
                None => {
                    r.set_halign(gtk::Align::End);
                    r.set_margin_start(0);
                    r.set_margin_end(12);
                }
            }
            app.props_scroll.set_vexpand(false);
            app.props_head.set_cursor_from_name(Some("grab"));
            app.props_head.set_tooltip_text(Some("Drag to move"));
            app.overlay.add_overlay(r);
        }
        PropsPos::DockLeft | PropsPos::DockRight => {
            let left = l.props == PropsPos::DockLeft;
            r.set_transition_type(if left { gtk::RevealerTransitionType::SlideRight } else { gtk::RevealerTransitionType::SlideLeft });
            r.set_halign(gtk::Align::Fill);
            r.set_valign(gtk::Align::Fill);
            for f in [gtk::Widget::set_margin_start, gtk::Widget::set_margin_end, gtk::Widget::set_margin_top, gtk::Widget::set_margin_bottom] {
                f(r.upcast_ref(), 0);
            }
            card.add_css_class("docked");
            card.add_css_class(if left { "dock-left" } else { "dock-right" });
            app.props_scroll.set_vexpand(true);
            app.props_head.set_cursor(None::<&gdk::Cursor>);
            app.props_head.set_tooltip_text(None);
            if left {
                app.hbox.prepend(r);
            } else {
                app.hbox.append(r);
            }
        }
    }
}

fn update_layout(app: &A, f: impl FnOnce(&mut Layout)) {
    {
        let mut l = app.layout.borrow_mut();
        f(&mut l);
        l.save();
    }
    apply_layout(app);
}

/// Drag the floating properties card around by its title bar.
fn setup_props_drag(app: &A) {
    let g = gtk::GestureDrag::new();
    let start = Rc::new(Cell::new((0.0f64, 0.0f64)));
    {
        let (a, start) = (app.clone(), start.clone());
        g.connect_drag_begin(move |g, _, _| {
            if a.layout.borrow().props != PropsPos::Floating {
                g.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            let p = a
                .props_rev
                .compute_point(&a.overlay, &gtk::graphene::Point::new(0.0, 0.0))
                .map(|p| (p.x() as f64, p.y() as f64))
                .unwrap_or((0.0, 0.0));
            start.set(p);
            a.props_head.set_cursor_from_name(Some("grabbing"));
        });
    }
    {
        let (a, start) = (app.clone(), start.clone());
        g.connect_drag_update(move |_, dx, dy| {
            if dx.abs() + dy.abs() < 3.0 {
                return;
            }
            let (sx, sy) = start.get();
            let max_x = (a.overlay.width() - a.props_rev.width()).max(0) as f64;
            let max_y = (a.overlay.height() - 48).max(0) as f64;
            let x = (sx + dx).clamp(0.0, max_x) as i32;
            let y = (sy + dy).clamp(0.0, max_y) as i32;
            let r = &a.props_rev;
            r.set_halign(gtk::Align::Start);
            r.set_margin_end(0);
            r.set_margin_start(x);
            r.set_margin_top(y);
            a.layout.borrow_mut().float_pos = Some((x, y));
        });
    }
    {
        let a = app.clone();
        g.connect_drag_end(move |_, _, _| {
            if a.layout.borrow().props == PropsPos::Floating {
                a.props_head.set_cursor_from_name(Some("grab"));
                a.layout.borrow().save();
            }
        });
    }
    app.props_head.add_controller(g);
}

fn layout_dialog(app: &A) {
    let dlg = adw::PreferencesDialog::builder().title("Layout").build();
    let page = adw::PreferencesPage::builder().title("Layout").icon_name("view-grid-symbolic").build();
    let l = app.layout.borrow().clone();

    let combo = |title: &str, sub: &str, items: &[&str], sel: u32, f: Box<dyn Fn(&mut Layout, u32)>| {
        let row = adw::ComboRow::builder().title(title).subtitle(sub).build();
        row.set_model(Some(&gtk::StringList::new(items)));
        row.set_selected(sel);
        let a = app.clone();
        row.connect_selected_notify(move |r| {
            let i = r.selected();
            update_layout(&a, |l| f(l, i));
        });
        row
    };
    let switch = |title: &str, sub: &str, on: bool, f: Box<dyn Fn(&mut Layout, bool)>| {
        let row = adw::SwitchRow::builder().title(title).subtitle(sub).active(on).build();
        let a = app.clone();
        row.connect_active_notify(move |r| {
            let v = r.is_active();
            update_layout(&a, |l| f(l, v));
        });
        row
    };

    let panels = adw::PreferencesGroup::builder().title("Panels").build();
    panels.add(&combo(
        "Sidebar",
        "Diagram list and element palette",
        &["Left", "Right"],
        l.sidebar_right as u32,
        Box::new(|l, i| l.sidebar_right = i == 1),
    ));
    let props_sel = match l.props {
        PropsPos::Floating => 0,
        PropsPos::DockLeft => 1,
        PropsPos::DockRight => 2,
    };
    panels.add(&combo(
        "Properties editor",
        "Floating card can be dragged by its title",
        &["Floating card", "Docked left", "Docked right"],
        props_sel,
        Box::new(|l, i| {
            l.props = match i {
                1 => PropsPos::DockLeft,
                2 => PropsPos::DockRight,
                _ => PropsPos::Floating,
            }
        }),
    ));
    let reset_pos = gtk::Button::builder().label("Reset").valign(gtk::Align::Center).build();
    let pos_row = adw::ActionRow::builder().title("Floating card position").subtitle("Move it back to the top-right corner").build();
    pos_row.add_suffix(&reset_pos);
    {
        let a = app.clone();
        reset_pos.connect_clicked(move |_| update_layout(&a, |l| l.float_pos = None));
    }
    panels.add(&pos_row);
    page.add(&panels);

    let controls = adw::PreferencesGroup::builder().title("Toolbar and Controls").build();
    controls.add(&combo(
        "Toolbar",
        "Element, relationship, layout and export tools",
        &["Above canvas", "Below canvas"],
        l.toolbar_bottom as u32,
        Box::new(|l, i| l.toolbar_bottom = i == 1),
    ));
    let corners = [Corner::BottomRight, Corner::BottomLeft, Corner::TopRight, Corner::TopLeft];
    controls.add(&combo(
        "Zoom controls",
        "Corner of the canvas",
        &["Bottom right", "Bottom left", "Top right", "Top left"],
        corners.iter().position(|c| *c == l.zoom).unwrap_or(0) as u32,
        Box::new(move |l, i| l.zoom = corners[i as usize % 4]),
    ));
    page.add(&controls);

    let show = adw::PreferencesGroup::builder().title("Show").build();
    show.add(&switch("Element palette", "In the sidebar, below the diagram list", l.show_palette, Box::new(|l, v| l.show_palette = v)));
    show.add(&switch("Tab bar", "Open diagrams as tabs", l.show_tabs, Box::new(|l, v| l.show_tabs = v)));
    show.add(&switch("Status bar", "Counts, hints and the Snap to grid toggle", l.show_status, Box::new(|l, v| l.show_status = v)));
    show.add(&switch("Grid", "Dotted background grid", l.show_grid, Box::new(|l, v| l.show_grid = v)));
    show.add(&switch("Minimap", "Overview of the whole diagram; click or drag it to navigate", l.show_minimap, Box::new(|l, v| l.show_minimap = v)));
    show.add(&switch("Performance overlay", "Frames per second and render time", l.show_fps, Box::new(|l, v| l.show_fps = v)));
    page.add(&show);

    let perf = adw::PreferencesGroup::builder().title("Performance").build();
    {
        let row = adw::SwitchRow::builder()
            .title("GPU rendering")
            .subtitle("Draw with the graphics card instead of the CPU. Takes effect after restarting Relatangle")
            .active(l.gpu_rendering)
            .build();
        let a = app.clone();
        row.connect_active_notify(move |r| {
            let on = r.is_active();
            if a.layout.borrow().gpu_rendering != on {
                update_layout(&a, |l| l.gpu_rendering = on);
                toast(&a, "Restart Relatangle to apply the renderer change");
            }
        });
        perf.add(&row);
    }
    page.add(&perf);

    let reset = adw::PreferencesGroup::new();
    let reset_all = gtk::Button::builder().label("Reset Layout to Defaults").halign(gtk::Align::Center).css_classes(["pill"]).build();
    {
        let (a, d) = (app.clone(), dlg.clone());
        reset_all.connect_clicked(move |_| {
            update_layout(&a, |l| *l = Layout::default());
            d.close();
            layout_dialog(&a);
        });
    }
    reset.add(&reset_all);
    page.add(&reset);

    dlg.add(&page);
    dlg.present(Some(&app.window));
}

// ───────────────────────────── canvas rendering (hybrid CPU / GPU) ─────────────────────────────

/// Per-diagram render cache.
#[derive(Default)]
struct Engine {
    /// Content fingerprint after the last `render::prepare`.
    prep_fp: u64,
    tiles: canvas::Tiles,
    /// Last complete tile set at a previous zoom, shown scaled by the GPU while the
    /// tiles for a new zoom level are rendered progressively.
    stale: Option<(f64, Vec<((i64, i64), gdk::Texture)>)>,
    /// Tiles around the viewport still to pre-render when idle.
    pending: Vec<(i64, i64)>,
    params: Option<TileParams>,
    mini: Option<Minimap>,
    stats: canvas::Stats,
    /// What is baked into the current tiles: per-item hash + extent, and stacking order.
    /// Used to redraw only the tiles touched by what actually changed.
    items: HashMap<ItemKey, (u64, [f64; 4])>,
    order: Vec<ItemKey>,
    items_content: u64,
    items_key: Option<canvas::TileKey>,
}

/// (is_node, id)
type ItemKey = (bool, u64);
const NO_EXTENT: [f64; 4] = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];

/// What the cached tiles were rendered with (used by the idle pre-renderer).
#[derive(Clone)]
struct TileParams {
    content: u64,
    zoom: f64,
    scale: f64,
    dark: bool,
    ex_nodes: HashSet<u64>,
    ex_edges: HashSet<u64>,
}

struct Minimap {
    key: (u64, bool, u64),
    tex: Option<gdk::Texture>,
    /// World bounds shown in the minimap and world→minimap scale.
    world: [f64; 4],
    k: f64,
    /// Where it was last drawn on screen [x, y, w, h].
    rect: [f64; 4],
}

const MINI_W: f64 = 200.0;
const MINI_H: f64 = 140.0;

fn rgba(c: C) -> gdk::RGBA {
    gdk::RGBA::new(c.0 as f32, c.1 as f32, c.2 as f32, c.3 as f32)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> gtk::graphene::Rect {
    gtk::graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
}

fn content_fp(d: &Diagram) -> u64 {
    render::diagram_hash(d, &|_| true, &|_| true)
}

/// Items being dragged right now: drawn every frame in a live layer, left out of the tiles.
fn live_items(st: &State, d: &Diagram) -> (HashSet<u64>, HashSet<u64>) {
    let mut nodes = HashSet::new();
    let mut edges = HashSet::new();
    match &st.drag {
        Drag::Move { items, changed: true } => nodes.extend(items.iter().map(|i| i.0)),
        Drag::Resize { id, changed: true, .. } => {
            nodes.insert(*id);
        }
        Drag::Msg { id, changed: true, .. } => {
            edges.insert(*id);
        }
        _ => {}
    }
    if !nodes.is_empty() {
        edges.extend(d.edges.iter().filter(|e| nodes.contains(&e.from) || nodes.contains(&e.to)).map(|e| e.id));
    }
    (nodes, edges)
}

/// Rasterise one tile on the CPU and upload it as a texture (None if the tile is empty).
fn render_tile(d: &Diagram, theme: Theme, tp: &TileParams, ij: (i64, i64)) -> Option<gdk::Texture> {
    let t = canvas::TILE as f64 / tp.scale; // logical px per tile
    let (x0, y0) = (ij.0 as f64 * t, ij.1 as f64 * t); // zoomed-world px
    let clip = [x0 / tp.zoom, y0 / tp.zoom, (x0 + t) / tp.zoom, (y0 + t) / tp.zoom];
    // cheap emptiness test before allocating a surface
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    let any = d.nodes.iter().any(|n| !tp.ex_nodes.contains(&n.id) && render::intersects(&clip, &render::node_extent(n)))
        || d.edges.iter().any(|e| {
            !tp.ex_edges.contains(&e.id) && render::edge_extent(d, e, &map).map_or(false, |x| render::intersects(&clip, &x))
        });
    if !any {
        return None;
    }
    let surf = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, canvas::TILE, canvas::TILE).ok()?;
    let drawn = {
        let cr = gtk::cairo::Context::new(&surf).ok()?;
        cr.scale(tp.scale, tp.scale);
        cr.translate(-x0, -y0);
        cr.scale(tp.zoom, tp.zoom);
        let p = Paint { t: theme, icon: false, sel_edge: None };
        render::draw_diagram_where(&cr, &p, d, Some(clip), &|n| !tp.ex_nodes.contains(&n.id), &|e| !tp.ex_edges.contains(&e.id))
    };
    if drawn == 0 {
        return None;
    }
    canvas::texture_from_surface(surf)
}

fn snapshot_canvas(app: &A, did: u64, wdg: &canvas::Canvas, sn: &gtk::Snapshot) {
    let t0 = Instant::now();
    let (w, h) = (wdg.width() as f64, wdg.height() as f64);
    let scale = wdg.device_scale();
    let layout = app.layout.borrow().clone();
    let (Ok(mut stg), Ok(mut engines)) = (app.st.try_borrow_mut(), app.engines.try_borrow_mut()) else {
        wdg.request_draw();
        return;
    };
    let st = &mut *stg;
    let eng = engines.entry(did).or_default();
    eng.tiles.begin_frame();

    // Re-measure element sizes only when the content actually changed.
    {
        let Some(d) = st.project.diagram_mut(did) else { return };
        let fp = content_fp(d);
        if fp != eng.prep_fp {
            render::prepare(d);
            eng.prep_fp = content_fp(d);
        }
    }
    let theme = if st.dark { Theme::dark() } else { Theme::light() };
    let is_active = st.active == Some(did);
    let Some(d) = st.project.diagram(did) else { return };
    let v = d.view.clone();

    // ── background + dotted grid: pure GPU nodes ──
    sn.append_color(&rgba(theme.bg), &rect(0.0, 0.0, w, h));
    let g = 20.0 * v.zoom;
    if layout.show_grid && g >= 7.0 {
        let (gx, gy) = (v.x.rem_euclid(g), v.y.rem_euclid(g));
        let r = (1.1 * v.zoom.sqrt()).max(0.8);
        // one dot centred in a g×g cell, repeated over the whole canvas
        let cell = rect(gx - g * 1.5, gy - g * 1.5, g, g);
        sn.push_repeat(&rect(0.0, 0.0, w, h), Some(&cell));
        sn.append_color(&rgba(theme.grid), &rect(gx - g - r / 2.0, gy - g - r / 2.0, r, r));
        sn.pop();
    }

    // ── diagram tiles: CPU-rasterised once, GPU-composited every frame ──
    let (ex_nodes, ex_edges) = if is_active { live_items(st, d) } else { Default::default() };
    let content = if ex_nodes.is_empty() && ex_edges.is_empty() {
        eng.prep_fp
    } else {
        render::diagram_hash(d, &|n| !ex_nodes.contains(&n.id), &|e| !ex_edges.contains(&e.id)) ^ 0x9e37_79b9
    };
    // the key holds what affects every tile; content changes are handled per item below
    let key = canvas::TileKey::new(0, v.zoom, scale, st.dark);
    let prev = eng.params.clone();
    let other_changed = prev.as_ref().map_or(true, |p| p.content != content || p.scale != scale || p.dark != st.dark);
    let zoom_changed = prev.as_ref().map_or(false, |p| p.zoom != v.zoom);
    if other_changed {
        eng.stale = None;
    } else if zoom_changed && eng.stale.is_none() {
        // keep the last complete tile set to show (GPU-scaled) until the new zoom level is ready
        let z0 = prev.as_ref().map_or(v.zoom, |p| p.zoom);
        eng.stale = Some((z0, std::mem::take(&mut eng.tiles).into_textures()));
    }
    eng.tiles.set_key(key);
    if eng.items_key != Some(key) || eng.items_content != content {
        let (items, order) = item_map(d, &ex_nodes, &ex_edges);
        if eng.items_key == Some(key) {
            match dirty_rects(&eng.items, &eng.order, &items, &order) {
                Some(rects) => {
                    // redraw only tiles touching the old or new place of something that changed
                    let tw = canvas::TILE as f64 / scale / v.zoom; // tile size in world units
                    let n = eng.tiles.invalidate(|(i, j)| {
                        let r = [i as f64 * tw, j as f64 * tw, (i + 1) as f64 * tw, (j + 1) as f64 * tw];
                        rects.iter().any(|x| render::intersects(&r, x))
                    });
                    eng.stats.tiles_invalidated += n;
                }
                None => eng.tiles.clear(), // stacking order changed: everything may differ
            }
        }
        eng.items = items;
        eng.order = order;
        eng.items_content = content;
        eng.items_key = Some(key);
    }
    let tp = TileParams { content, zoom: v.zoom, scale, dark: st.dark, ex_nodes: ex_nodes.clone(), ex_edges: ex_edges.clone() };
    eng.params = Some(tp.clone());

    let t = canvas::TILE as f64 / scale;
    // pan offset snapped to device pixels so tiles stay pixel-exact (no blur, no seams)
    let (ox, oy) = ((v.x * scale).round() / scale, (v.y * scale).round() / scale);
    let (i0, j0, i1, j1) = canvas::tile_range(-ox, -oy, w - ox, h - oy, t);
    let deadline = eng.stale.as_ref().map(|_| t0 + Duration::from_millis(6));
    let mut ready = vec![];
    let mut complete = true;
    for j in j0..=j1 {
        for i in i0..=i1 {
            let ij = (i, j);
            if !eng.tiles.has(ij) && deadline.map_or(false, |dl| Instant::now() > dl) {
                complete = false;
                continue;
            }
            let mut rendered = false;
            let tex = eng.tiles.get(ij, || {
                rendered = true;
                render_tile(d, theme, &tp, ij)
            });
            if rendered {
                eng.stats.tiles_rendered += 1;
            }
            if let Some(tex) = tex {
                ready.push((ij, tex));
            }
        }
    }
    sn.save();
    sn.translate(&gtk::graphene::Point::new(ox as f32, oy as f32));
    if complete {
        eng.stale = None;
        for ((i, j), tex) in &ready {
            sn.append_texture(tex, &rect(*i as f64 * t, *j as f64 * t, t, t));
        }
    } else if let Some((z0, tiles)) = &eng.stale {
        // GPU-scaled previous zoom level while the new one renders over the next frames
        let f = v.zoom / z0;
        for ((i, j), tex) in tiles {
            sn.append_texture(tex, &rect(*i as f64 * t * f, *j as f64 * t * f, t * f, t * f));
        }
        wdg.request_draw();
    }
    sn.restore();

    // ── live layer: whatever is being dragged, drawn fresh each frame ──
    if !ex_nodes.is_empty() || !ex_edges.is_empty() {
        let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut grow = |r: [f64; 4]| b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
        d.nodes.iter().filter(|n| ex_nodes.contains(&n.id)).for_each(|n| grow(render::node_extent(n)));
        d.edges.iter().filter(|e| ex_edges.contains(&e.id)).filter_map(|e| render::edge_extent(d, e, &map)).for_each(&mut grow);
        if let Some(sr) = screen_rect(b, &v, ox, oy, w, h) {
            let cr = sn.append_cairo(&rect(sr[0], sr[1], sr[2], sr[3]));
            cr.translate(ox, oy);
            cr.scale(v.zoom, v.zoom);
            let p = Paint { t: theme, icon: false, sel_edge: None };
            render::draw_diagram_where(&cr, &p, d, Some(b), &|n| ex_nodes.contains(&n.id), &|e| ex_edges.contains(&e.id));
        }
    }

    // ── selection, handles, previews, guides ──
    if is_active {
        draw_overlay(st, d, theme, sn, ox, oy, w, h);
    }
    if d.nodes.is_empty() {
        let cr = sn.append_cairo(&rect(0.0, h / 2.0 - 40.0, w, 80.0));
        let p = Paint { t: theme, icon: false, sel_edge: None };
        text(&cr, &p, "Empty diagram", w / 2.0, h / 2.0 - 14.0, render::TITLE, theme.muted, Al::C);
        text(&cr, &p, "Drag elements from the sidebar, or double-click the canvas to add one", w / 2.0, h / 2.0 + 10.0, render::BODY, theme.muted, Al::C);
    }

    // ── minimap ──
    eng.mini_draw(d, theme, &layout, st.dark, scale, &v, w, h, sn, matches!(st.drag, Drag::None | Drag::Mini { .. }));

    // ── housekeeping: memory bound, idle pre-render of the ring around the viewport ──
    let visible = ((i1 - i0 + 1) * (j1 - j0 + 1)) as usize;
    eng.pending = (j0 - 1..=j1 + 1)
        .flat_map(|j| (i0 - 1..=i1 + 1).map(move |i| (i, j)))
        .filter(|ij| !eng.tiles.has(*ij))
        .collect();
    eng.tiles.evict(visible * 2 + 2 * ((i1 - i0 + 3) + (j1 - j0 + 3)) as usize + 8);
    eng.stats.frame(t0.elapsed());
    if layout.show_fps {
        let s = format!(
            "{} fps · {:.2} ms CPU/frame · {} tiles ({} cached, {} rendered, {} invalidated)",
            eng.stats.fps(),
            eng.stats.cpu_ms(),
            visible,
            eng.tiles.textures(),
            eng.stats.tiles_rendered,
            eng.stats.tiles_invalidated
        );
        let cr = sn.append_cairo(&rect(8.0, 8.0, 560.0, 26.0));
        let (tw, _) = render::measure(&s, render::SMALL);
        rrect(&cr, 8.0, 8.0, tw + 16.0, 24.0, 6.0);
        set(&cr, C(0.0, 0.0, 0.0, 0.55));
        cr.fill().ok();
        let p = Paint { t: theme, icon: false, sel_edge: None };
        text(&cr, &p, &s, 16.0, 20.0, render::SMALL, C(1.0, 1.0, 1.0, 1.0), Al::L);
        // keep measuring while the overlay is visible
        wdg.request_draw();
    }
    // power saver: no background work, tiles are rendered only when they come into view
    let need_prefetch = is_active && !layout.power_saver && !eng.pending.is_empty();
    drop(engines);
    drop(stg);
    if need_prefetch {
        queue_prefetch(app, did);
    }
}

/// World rect → on-screen rect clipped to the widget ([x, y, w, h]), None if off-screen.
fn screen_rect(b: [f64; 4], v: &View, ox: f64, oy: f64, w: f64, h: f64) -> Option<[f64; 4]> {
    if b[0] > b[2] {
        return None;
    }
    let x0 = (b[0] * v.zoom + ox).max(0.0);
    let y0 = (b[1] * v.zoom + oy).max(0.0);
    let x1 = (b[2] * v.zoom + ox).min(w);
    let y1 = (b[3] * v.zoom + oy).min(h);
    (x1 > x0 && y1 > y0).then(|| [x0.floor(), y0.floor(), (x1 - x0.floor()).ceil(), (y1 - y0.floor()).ceil()])
}

/// Pre-render tiles around the viewport in idle time (a few ms per slice), so panning
/// into new areas never has to wait for the CPU.
fn queue_prefetch(app: &A, did: u64) {
    if app.prefetch_queued.replace(true) {
        return;
    }
    let a = app.clone();
    glib::idle_add_local_full(glib::Priority::LOW, move || {
        let (Ok(st), Ok(mut engines)) = (a.st.try_borrow(), a.engines.try_borrow_mut()) else {
            return glib::ControlFlow::Continue;
        };
        let done = (|| {
            let eng = engines.get_mut(&did)?;
            let d = st.project.diagram(did)?;
            let tp = eng.params.clone()?;
            let theme = if tp.dark { Theme::dark() } else { Theme::light() };
            let start = Instant::now();
            while let Some(ij) = eng.pending.pop() {
                if !eng.tiles.has(ij) {
                    eng.tiles.prefetch(ij, || render_tile(d, theme, &tp, ij));
                }
                if start.elapsed() > Duration::from_millis(4) {
                    return Some(eng.pending.is_empty());
                }
            }
            Some(true)
        })()
        .unwrap_or(true);
        if done {
            a.prefetch_queued.set(false);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

impl Engine {
    #[allow(clippy::too_many_arguments)]
    fn mini_draw(&mut self, d: &Diagram, theme: Theme, layout: &Layout, dark: bool, scale: f64, v: &View, w: f64, h: f64, sn: &gtk::Snapshot, idle: bool) {
        if !layout.show_minimap || d.nodes.is_empty() || w < 500.0 || h < 300.0 {
            self.mini = None;
            return;
        }
        let key = (self.prep_fp, dark, scale.to_bits());
        if self.mini.as_ref().map_or(true, |m| m.key != key) && (idle || self.mini.is_none()) {
            // re-render (outline only, no text) when content settles
            let Some(m) = render_minimap(d, theme, scale, key) else { return };
            self.mini = Some(m);
        }
        let Some(m) = self.mini.as_mut() else { return };
        let (mw, mh) = ((m.world[2] - m.world[0]) * m.k, (m.world[3] - m.world[1]) * m.k);
        let right = !matches!(layout.zoom, Corner::BottomRight | Corner::TopRight);
        let x = if right { w - mw - 16.0 } else { 16.0 };
        let y = h - mh - 16.0;
        m.rect = [x, y, mw, mh];
        let rr = gtk::gsk::RoundedRect::from_rect(rect(x - 6.0, y - 6.0, mw + 12.0, mh + 12.0), 10.0);
        let card = if dark { C(0.17, 0.17, 0.19, 0.92) } else { C(1.0, 1.0, 1.0, 0.92) };
        sn.push_rounded_clip(&rr);
        sn.append_color(&rgba(card), &rect(x - 6.0, y - 6.0, mw + 12.0, mh + 12.0));
        if let Some(tex) = &m.tex {
            sn.append_texture(tex, &rect(x, y, mw, mh));
        }
        // visible area
        let vx0 = ((-v.x / v.zoom - m.world[0]) * m.k).max(0.0);
        let vy0 = ((-v.y / v.zoom - m.world[1]) * m.k).max(0.0);
        let vx1 = (((w - v.x) / v.zoom - m.world[0]) * m.k).min(mw);
        let vy1 = (((h - v.y) / v.zoom - m.world[1]) * m.k).min(mh);
        if vx1 > vx0 && vy1 > vy0 {
            let vr = rect(x + vx0, y + vy0, vx1 - vx0, vy1 - vy0);
            sn.append_color(&rgba(theme.sel.a(0.12)), &vr);
            let s = rgba(theme.sel);
            sn.append_border(&gtk::gsk::RoundedRect::from_rect(vr, 2.0), &[1.5; 4], &[s, s, s, s]);
        }
        sn.pop();
        let b = rgba(C(0.5, 0.5, 0.55, 0.35));
        sn.append_border(&rr, &[1.0; 4], &[b, b, b, b]);
    }

    /// Minimap point (screen) → world point, if the point is on the minimap.
    fn mini_world(&self, x: f64, y: f64, clamp: bool) -> Option<Pt> {
        let m = self.mini.as_ref()?;
        let [rx, ry, rw, rh] = m.rect;
        let inside = x >= rx - 6.0 && x <= rx + rw + 6.0 && y >= ry - 6.0 && y <= ry + rh + 6.0;
        if !inside && !clamp {
            return None;
        }
        let (mx, my) = ((x - rx).clamp(0.0, rw), (y - ry).clamp(0.0, rh));
        Some(pt(m.world[0] + mx / m.k, m.world[1] + my / m.k))
    }
}

/// Selection outlines, resize/connect handles, connect preview, marquee and alignment guides.
#[allow(clippy::too_many_arguments)]
fn draw_overlay(st: &State, d: &Diagram, theme: Theme, sn: &gtk::Snapshot, ox: f64, oy: f64, w: f64, h: f64) {
    let v = d.view.clone();
    let z = v.zoom;
    let selc = theme.sel;
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();

    // marquee: GPU fill + border
    if let Drag::Marquee = st.drag {
        let (a, b) = (st.drag_start, st.pointer);
        let r = rect(a.x.min(b.x) * z + ox, a.y.min(b.y) * z + oy, (a.x - b.x).abs() * z, (a.y - b.y).abs() * z);
        sn.append_color(&rgba(selc.a(0.12)), &r);
        let s = rgba(selc);
        sn.append_border(&gtk::gsk::RoundedRect::from_rect(r, 0.0), &[1.0; 4], &[s, s, s, s]);
    }

    // everything else: one small CPU layer covering just the overlay items
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut grow = |r: [f64; 4]| b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
    let pad = 24.0 / z;
    for id in &st.sel_nodes {
        if let Some(n) = d.node(*id) {
            grow([n.x - pad, n.y - pad, n.x + n.w + pad, n.y + n.h + pad]);
        }
    }
    if let Some(e) = st.sel_edge.and_then(|id| d.edge(id)) {
        if let Some(x) = render::edge_extent(d, e, &map) {
            grow(x);
        }
    }
    let preview: Option<(u64, f64)> = match st.drag {
        Drag::Connect { from, y } => Some((from, y)),
        _ if st.connect_mode => st.connect_src,
        _ => None,
    };
    if let Some((from, y)) = preview {
        if let Some(n) = d.node(from) {
            grow([n.x - pad, n.y - pad, n.x + n.w + pad, n.y + n.h + pad]);
            let p = st.pointer;
            grow([p.x.min(n.cx()) - pad, p.y.min(y).min(n.cy()) - pad, p.x.max(n.cx()) + pad, p.y.max(y).max(n.cy()) + pad]);
            if let Some(tn) = st.node_at(p, from).and_then(|t| d.node(t)) {
                grow([tn.x - pad, tn.y - pad, tn.x + tn.w + pad, tn.y + tn.h + pad]);
            }
        }
    }
    for g in &st.guides {
        if g.vertical {
            grow([g.pos - pad, g.a - pad, g.pos + pad, g.b + pad]);
        } else {
            grow([g.a - pad, g.pos - pad, g.b + pad, g.pos + pad]);
        }
    }
    let Some(sr) = screen_rect(b, &v, ox, oy, w, h) else { return };
    let cr = sn.append_cairo(&rect(sr[0], sr[1], sr[2], sr[3]));
    cr.translate(ox, oy);
    cr.scale(z, z);

    // selected relationship drawn again on top, highlighted
    if let Some(e) = st.sel_edge.and_then(|id| d.edge(id)) {
        render::draw_edge(&cr, &Paint { t: theme, icon: false, sel_edge: Some(e.id) }, d, e, &map);
    }
    for id in &st.sel_nodes {
        if let Some(n) = d.node(*id) {
            cr.set_dash(&[5.0 / z, 3.0 / z], 0.0);
            cr.rectangle(n.x - 4.0, n.y - 4.0, n.w + 8.0, n.h + 8.0);
            set(&cr, selc);
            cr.set_line_width(1.5 / z);
            cr.stroke().ok();
            cr.set_dash(&[], 0.0);
        }
    }
    if st.sel_nodes.len() == 1 {
        if let Some(n) = d.node(st.sel_nodes[0]) {
            if n.kind.resize() != Resize::None {
                let s = 9.0 / z;
                cr.rectangle(n.x + n.w - s / 2.0, n.y + n.h - s / 2.0, s, s);
                set(&cr, selc);
                cr.fill().ok();
            }
            if has_connect_handle(n, d.dtype) && !matches!(st.drag, Drag::Move { changed: true, .. }) {
                let hp = connect_handle_pos(n);
                let r = 8.0 / z;
                cr.new_sub_path();
                cr.arc(hp.x, hp.y, r, 0.0, std::f64::consts::TAU);
                set(&cr, selc);
                cr.fill().ok();
                set(&cr, C(1.0, 1.0, 1.0, 1.0));
                cr.set_line_width(1.6 / z);
                cr.move_to(hp.x - r * 0.5, hp.y);
                cr.line_to(hp.x + r * 0.5, hp.y);
                cr.move_to(hp.x, hp.y - r * 0.5);
                cr.line_to(hp.x, hp.y + r * 0.5);
                cr.stroke().ok();
            }
        }
    }
    if let Some((from, y)) = preview {
        if let Some(n) = d.node(from) {
            let start = if d.dtype == DT::Sequence && n.kind.is_lifeline() { pt(n.cx(), y) } else { pt(n.cx(), n.cy()) };
            let p = st.pointer;
            if let Some(tn) = st.node_at(p, from).and_then(|t| d.node(t)) {
                rrect(&cr, tn.x - 5.0, tn.y - 5.0, tn.w + 10.0, tn.h + 10.0, 6.0);
                set(&cr, selc.a(0.15));
                cr.fill_preserve().ok();
                set(&cr, selc);
                cr.set_line_width(2.0 / z);
                cr.stroke().ok();
            }
            rrect(&cr, n.x - 5.0, n.y - 5.0, n.w + 10.0, n.h + 10.0, 6.0);
            set(&cr, selc);
            cr.set_line_width(2.0 / z);
            cr.stroke().ok();
            cr.set_dash(&[6.0 / z, 4.0 / z], 0.0);
            cr.move_to(start.x, start.y);
            if d.dtype == DT::Sequence && n.kind.is_lifeline() {
                cr.line_to(p.x, y);
            } else {
                cr.line_to(p.x, p.y);
            }
            cr.set_line_width(2.0 / z);
            cr.stroke().ok();
            cr.set_dash(&[], 0.0);
        }
    }
    // alignment guides (magenta, like most design tools)
    let gc = C(0.93, 0.25, 0.62, 0.95);
    for g in &st.guides {
        set(&cr, gc);
        cr.set_line_width(1.0 / z);
        if g.vertical {
            cr.move_to(g.pos, g.a);
            cr.line_to(g.pos, g.b);
        } else {
            cr.move_to(g.a, g.pos);
            cr.line_to(g.b, g.pos);
        }
        cr.stroke().ok();
    }
}

/// `relatangle --bench <project> [index]`: compare the old full-redraw cost per frame with the
/// tiled renderer (CPU side only; compositing is done by the GPU).
pub fn bench(path: &std::path::Path, idx: usize) -> Result<(), String> {
    let mut p = read_project(path)?;
    let d = p.diagrams.get_mut(idx).ok_or("no such diagram")?;
    render::prepare(d);
    let theme = Theme::dark();
    let (w, h, frames) = (1400, 900, 30);
    let time = |f: &mut dyn FnMut()| {
        let t = Instant::now();
        for _ in 0..frames {
            f();
        }
        t.elapsed().as_secs_f64() * 1000.0 / frames as f64
    };
    // old: every frame repaints the whole viewport, every element
    let full = time(&mut || {
        let s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h).unwrap();
        let cr = gtk::cairo::Context::new(&s).unwrap();
        render::draw_diagram(&cr, &Paint { t: theme, icon: false, sel_edge: None }, d);
    });
    // new: a tile is rendered once (only what intersects it), then reused while panning
    let tp = TileParams { content: 0, zoom: 1.0, scale: 1.0, dark: true, ex_nodes: HashSet::new(), ex_edges: HashSet::new() };
    let tiles: Vec<(i64, i64)> = (0..2).flat_map(|j| (0..3).map(move |i| (i, j))).collect();
    let per_tile = time(&mut || {
        for ij in &tiles {
            let _ = render_tile(d, theme, &tp, *ij);
        }
    }) / tiles.len() as f64;
    let fp = time(&mut || {
        let _ = content_fp(d);
    });
    // dragging an element: element sizes are re-measured and the change check runs every frame
    let moving: HashSet<u64> = [d.nodes[0].id].into();
    let drag = time(&mut || {
        d.nodes[0].x += 1.0;
        render::prepare(d);
        let _ = content_fp(d);
        let _ = render::diagram_hash(d, &|n| !moving.contains(&n.id), &|e| !moving.contains(&e.from) && !moving.contains(&e.to));
    });
    // minimap: the whole diagram, outlines only, ~200x140 px
    let mini = time(&mut || {
        let _ = render_minimap(d, theme, 1.0, (0, true, 0));
    });
    println!("{} elements, {} relationships, viewport {}x{}", d.nodes.len(), d.edges.len(), w, h);
    println!("old renderer, every frame (full CPU redraw):  {:7.2} ms  -> max {:.0} fps", full, 1000.0 / full);
    println!("new renderer, panning frame (change check):   {:7.2} ms  (tiles reused, GPU composites)", fp);
    println!("new renderer, one new {}px tile:              {:7.2} ms  (only when new area scrolls in)", canvas::TILE, per_tile);
    println!("new renderer, dragging an element (CPU part): {:7.2} ms  (+ live layer for the dragged item)", drag);
    println!("minimap refresh (after an edit):              {:7.2} ms", mini);
    Ok(())
}

/// Snap a moving selection to the edges / centres of the other elements.
/// Returns the adjusted world offsets (if snapped) and the guide lines to draw.
fn align_guides(d: &Diagram, items: &[(u64, f64, f64)], dx: f64, dy: f64, thr: f64) -> (Option<f64>, Option<f64>, Vec<Guide>) {
    let moving: HashSet<u64> = items.iter().map(|i| i.0).collect();
    // bounding box of the selection at the raw (unsnapped) position
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (id, x0, y0) in items {
        if let Some(n) = d.node(*id) {
            b = [b[0].min(x0 + dx), b[1].min(y0 + dy), b[2].max(x0 + dx + n.w), b[3].max(y0 + dy + n.h)];
        }
    }
    if b[0] > b[2] {
        return (None, None, vec![]);
    }
    let xs = [b[0], (b[0] + b[2]) / 2.0, b[2]];
    let ys = [b[1], (b[1] + b[3]) / 2.0, b[3]];
    let others: Vec<&Node> = d.nodes.iter().filter(|n| !moving.contains(&n.id) && !n.kind.container() && n.w > 0.0).collect();
    // best correction per axis
    let mut best_x: Option<(f64, f64)> = None; // (correction, target value)
    let mut best_y: Option<(f64, f64)> = None;
    for n in &others {
        for t in [n.x, n.cx(), n.x + n.w] {
            for v in xs {
                let c = t - v;
                if c.abs() <= thr && best_x.map_or(true, |(bc, _)| c.abs() < bc.abs()) {
                    best_x = Some((c, t));
                }
            }
        }
        for t in [n.y, n.cy(), n.y + n.h] {
            for v in ys {
                let c = t - v;
                if c.abs() <= thr && best_y.map_or(true, |(bc, _)| c.abs() < bc.abs()) {
                    best_y = Some((c, t));
                }
            }
        }
    }
    let mut guides = vec![];
    let (cx, cy) = (best_x.map_or(0.0, |b| b.0), best_y.map_or(0.0, |b| b.0));
    let sb = [b[0] + cx, b[1] + cy, b[2] + cx, b[3] + cy];
    if let Some((_, t)) = best_x {
        // span every element touching this line
        let (mut a, mut z) = (sb[1], sb[3]);
        for n in others.iter().filter(|n| [n.x, n.cx(), n.x + n.w].iter().any(|v| (v - t).abs() < 0.5)) {
            a = a.min(n.y);
            z = z.max(n.y + n.h);
        }
        guides.push(Guide { vertical: true, pos: t, a: a - 8.0, b: z + 8.0 });
    }
    if let Some((_, t)) = best_y {
        let (mut a, mut z) = (sb[0], sb[2]);
        for n in others.iter().filter(|n| [n.y, n.cy(), n.y + n.h].iter().any(|v| (v - t).abs() < 0.5)) {
            a = a.min(n.x);
            z = z.max(n.x + n.w);
        }
        guides.push(Guide { vertical: false, pos: t, a: a - 8.0, b: z + 8.0 });
    }
    (best_x.map(|(c, _)| dx + c), best_y.map(|(c, _)| dy + c), guides)
}

fn open_path(app: &A, p: PathBuf) {
    match read_project(&p) {
        Ok(pr) => {
            load_project(app, pr, Some(p.clone()));
            crate::prefs::add_recent(&p);
            refresh_recent(app);
            toast(app, "Project opened");
        }
        Err(e) => toast(app, &format!("Could not open file: {}", e)),
    }
}

fn refresh_recent(app: &A) {
    let m = &app.recent_menu;
    m.remove_all();
    let list = crate::prefs::recent();
    let files = gio::Menu::new();
    for p in &list {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let dir = p.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
        let item = gio::MenuItem::new(Some(&format!("{}  —  {}", name, dir)), None);
        item.set_action_and_target_value(Some("win.open-recent"), Some(&p.to_string_lossy().to_string().to_variant()));
        files.append_item(&item);
    }
    if list.is_empty() {
        files.append(Some("No recent projects"), Some("win.none"));
    }
    m.append_section(None, &files);
    if !list.is_empty() {
        let c = gio::Menu::new();
        c.append(Some("Clear Recent"), Some("win.clear-recent"));
        m.append_section(None, &c);
    }
}

/// Render the selection (or the whole diagram) at 2× and put it on the clipboard as an image.
fn copy_image(app: &A) {
    let (tex, what) = {
        let mut st = app.st.borrow_mut();
        let dark = st.dark;
        let sel = st.sel_nodes.clone();
        let Some(d) = st.dm() else { return };
        render::prepare(d);
        let d = &*d;
        let theme = if dark { Theme::dark() } else { Theme::light() };
        let only = !sel.is_empty();
        let node_ok = |n: &Node| !only || sel.contains(&n.id);
        let edge_ok = |e: &Edge| !only || (sel.contains(&e.from) && sel.contains(&e.to));
        let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for n in d.nodes.iter().filter(|n| node_ok(n)) {
            b = [b[0].min(n.x), b[1].min(n.y), b[2].max(n.x + n.w), b[3].max(n.y + n.h)];
        }
        for e in d.edges.iter().filter(|e| edge_ok(e)) {
            for q in render::edge_points(d, e, &map).unwrap_or_default() {
                b = [b[0].min(q.x), b[1].min(q.y - 20.0), b[2].max(q.x), b[3].max(q.y)];
            }
        }
        if b[0] > b[2] {
            drop(st);
            toast(app, "Nothing to copy");
            return;
        }
        let (pad, k) = (24.0, 2.0);
        let (w, h) = (((b[2] - b[0] + 2.0 * pad) * k).ceil() as i32, ((b[3] - b[1] + 2.0 * pad) * k).ceil() as i32);
        let tex = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w.min(16000), h.min(16000)).ok().and_then(|surf| {
            {
                let cr = gtk::cairo::Context::new(&surf).ok()?;
                set(&cr, theme.bg);
                cr.paint().ok();
                cr.scale(k, k);
                cr.translate(pad - b[0], pad - b[1]);
                render::draw_diagram_where(&cr, &Paint { t: theme, icon: false, sel_edge: None }, d, None, &node_ok, &edge_ok);
            }
            canvas::texture_from_surface(surf)
        });
        (tex, if only { "Selection" } else { "Diagram" })
    };
    match tex {
        Some(t) => {
            app.window.clipboard().set_texture(&t);
            toast(app, &format!("{} copied as image", what));
        }
        None => toast(app, "Could not render the image"),
    }
}

/// Draw the whole diagram as a small outline picture for the minimap.
fn render_minimap(d: &Diagram, theme: Theme, scale: f64, key: (u64, bool, u64)) -> Option<Minimap> {
    let (bx, by, bw, bh) = render::bounds(d)?;
    let pad = 40.0;
    let world = [bx - pad, by - pad, bx + bw + pad, by + bh + pad];
    let (ww, wh) = (world[2] - world[0], world[3] - world[1]);
    let k = (MINI_W / ww).min(MINI_H / wh);
    let (pw, ph) = (((ww * k * scale).ceil() as i32).max(1), ((wh * k * scale).ceil() as i32).max(1));
    let tex = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, pw, ph).ok().and_then(|surf| {
        {
            let cr = gtk::cairo::Context::new(&surf).ok()?;
            cr.scale(k * scale, k * scale);
            cr.translate(-world[0], -world[1]);
            draw_minimap_shapes(&cr, d, theme, k * scale);
        }
        canvas::texture_from_surface(surf)
    });
    Some(Minimap { key, tex, world, k, rect: [0.0; 4] })
}

/// Simplified drawing for the overview: boxes with their colour band, containers as outlines and
/// straight connector lines. At minimap size details are invisible, and this is ~50× cheaper.
fn draw_minimap_shapes(cr: &gtk::cairo::Context, d: &Diagram, theme: Theme, px: f64) {
    let one = 1.0 / px; // one device pixel in world units
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    // connectors
    set(cr, theme.edge.a(0.55));
    cr.set_line_width(one);
    for e in &d.edges {
        if let (Some(a), Some(b)) = (map.get(&e.from), map.get(&e.to)) {
            match e.y {
                Some(y) => {
                    cr.move_to(a.cx(), y);
                    cr.line_to(b.cx(), y);
                }
                None => {
                    cr.move_to(a.cx(), a.cy());
                    cr.line_to(b.cx(), b.cy());
                }
            }
        }
    }
    cr.stroke().ok();
    // containers: outlines
    set(cr, theme.container_border.a(0.7));
    for n in d.nodes.iter().filter(|n| n.kind.container()) {
        cr.rectangle(n.x, n.y, n.w, n.h);
    }
    cr.stroke().ok();
    // elements: body + colour band (one fill per colour keeps it cheap)
    set(cr, theme.node);
    for n in d.nodes.iter().filter(|n| !n.kind.container()) {
        cr.rectangle(n.x, n.y, n.w.max(one), n.h.max(one));
    }
    cr.fill().ok();
    let mut by_color: HashMap<u64, (C, Vec<&Node>)> = HashMap::new();
    for n in d.nodes.iter().filter(|n| !n.kind.container()) {
        let c = render::accent(n);
        let key = (c.0 * 255.0) as u64 | ((c.1 * 255.0) as u64) << 8 | ((c.2 * 255.0) as u64) << 16;
        by_color.entry(key).or_insert((c, vec![])).1.push(n);
    }
    for (_, (c, ns)) in by_color {
        set(cr, c);
        for n in ns {
            cr.rectangle(n.x, n.y, n.w.max(one), (n.h * 0.3).min(36.0).max(one).min(n.h.max(one)));
        }
        cr.fill().ok();
    }
}

/// Per-item fingerprint and extent of everything drawn into the tiles, plus the drawing order.
fn item_map(d: &Diagram, ex_nodes: &HashSet<u64>, ex_edges: &HashSet<u64>) -> (HashMap<ItemKey, (u64, [f64; 4])>, Vec<ItemKey>) {
    use std::hash::Hasher;
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    let seq = d.dtype == DT::Sequence;
    // sequence messages are offset by activation bars, so every message depends on them
    let act = if seq {
        let mut h = render::Fx::default();
        d.nodes.iter().filter(|n| n.kind == NK::Activation).for_each(|n| render::hash_node(&mut h, n));
        h.finish()
    } else {
        0
    };
    let mut items = HashMap::with_capacity(d.nodes.len() + d.edges.len());
    for n in d.nodes.iter().filter(|n| !ex_nodes.contains(&n.id)) {
        let mut h = render::Fx::default();
        render::hash_node(&mut h, n);
        items.insert((true, n.id), (h.finish(), render::node_extent(n)));
    }
    let mut adj: HashMap<u64, Vec<&Edge>> = HashMap::new();
    for e in &d.edges {
        adj.entry(e.from).or_default().push(e);
        if e.to != e.from {
            adj.entry(e.to).or_default().push(e);
        }
    }
    for e in d.edges.iter().filter(|e| !ex_edges.contains(&e.id)) {
        // an edge's route and label depend on both ends, and on the other edges at those ends
        // (they share the side of a box or run in parallel)
        let mut h = render::Fx::default();
        render::hash_edge(&mut h, e);
        for id in [e.from, e.to] {
            if let Some(n) = map.get(&id) {
                render::hash_node(&mut h, n);
            }
            for o in adj.get(&id).map(|v| v.as_slice()).unwrap_or(&[]) {
                render::hash_edge(&mut h, o);
                for oid in [o.from, o.to] {
                    if let Some(n) = map.get(&oid) {
                        render::hash_node(&mut h, n);
                    }
                }
            }
        }
        h.write_u64(act);
        items.insert((false, e.id), (h.finish(), render::edge_extent(d, e, &map).unwrap_or(NO_EXTENT)));
    }
    let (conts, regular, frags) = render::draw_order(d);
    let mut order = Vec::with_capacity(items.len());
    let push_nodes = |v: Vec<usize>, o: &mut Vec<ItemKey>| {
        o.extend(v.into_iter().map(|i| d.nodes[i].id).filter(|id| !ex_nodes.contains(id)).map(|id| (true, id)))
    };
    let push_edges = |o: &mut Vec<ItemKey>| o.extend(d.edges.iter().filter(|e| !ex_edges.contains(&e.id)).map(|e| (false, e.id)));
    push_nodes(conts, &mut order);
    if !seq {
        push_edges(&mut order);
    }
    push_nodes(regular, &mut order);
    if seq {
        push_edges(&mut order);
    }
    push_nodes(frags, &mut order);
    (items, order)
}

/// World rects to redraw between two item maps, or None if the stacking order changed
/// (then every tile has to be redrawn).
fn dirty_rects(
    old: &HashMap<ItemKey, (u64, [f64; 4])>,
    old_order: &[ItemKey],
    new: &HashMap<ItemKey, (u64, [f64; 4])>,
    new_order: &[ItemKey],
) -> Option<Vec<[f64; 4]>> {
    let mut rects = vec![];
    for (k, (h, ext)) in new {
        match old.get(k) {
            Some((oh, _)) if oh == h => {}
            Some((_, oext)) => {
                rects.push(*oext);
                rects.push(*ext);
            }
            None => rects.push(*ext),
        }
    }
    for (k, (_, oext)) in old {
        if !new.contains_key(k) {
            rects.push(*oext);
        }
    }
    // items present before and after must still be stacked the same way
    let a = old_order.iter().filter(|k| new.contains_key(k));
    let b = new_order.iter().filter(|k| old.contains_key(k));
    if !a.eq(b) {
        return None;
    }
    rects.retain(|r| r[0] <= r[2]);
    Some(rects)
}

#[cfg(test)]
mod dirty_tests {
    use super::*;

    fn diagram() -> Diagram {
        serde_json::from_str(
            r#"{"id":1,"name":"d","type":"class","nodes":[
                {"id":1,"kind":"class","x":0,"y":0,"w":160,"h":80,"name":"A"},
                {"id":2,"kind":"class","x":2000,"y":0,"w":160,"h":80,"name":"B"},
                {"id":3,"kind":"class","x":4000,"y":0,"w":160,"h":80,"name":"C"}],
              "edges":[{"id":10,"kind":"association","from":1,"to":2}]}"#,
        )
        .unwrap()
    }

    fn rects(a: &Diagram, b: &Diagram) -> Option<Vec<[f64; 4]>> {
        let none = HashSet::new();
        let (oi, oo) = item_map(a, &none, &none);
        let (ni, no) = item_map(b, &none, &none);
        dirty_rects(&oi, &oo, &ni, &no)
    }

    #[test]
    fn unchanged_diagram_has_nothing_to_redraw() {
        let d = diagram();
        assert_eq!(rects(&d, &d), Some(vec![]));
    }

    #[test]
    fn moving_a_node_dirties_old_and_new_place_and_its_edges_only() {
        let a = diagram();
        let mut b = diagram();
        b.nodes[0].x = 300.0; // move A
        let r = rects(&a, &b).unwrap();
        // A (old + new) and the A–B edge (old + new); C far away is untouched
        assert_eq!(r.len(), 4);
        let c = render::node_extent(&b.nodes[2]);
        assert!(!r.iter().any(|x| render::intersects(x, &c)));
        assert!(r.iter().any(|x| render::intersects(x, &render::node_extent(&a.nodes[0]))));
        assert!(r.iter().any(|x| render::intersects(x, &render::node_extent(&b.nodes[0]))));
    }

    #[test]
    fn renaming_dirties_the_node_and_attached_edges() {
        let a = diagram();
        let mut b = diagram();
        b.nodes[2].name = "Renamed".into(); // C has no edges
        assert_eq!(rects(&a, &b).unwrap().len(), 2);
    }

    #[test]
    fn delete_and_add_are_dirty() {
        let a = diagram();
        let mut b = diagram();
        b.nodes.remove(2);
        assert_eq!(rects(&a, &b).unwrap().len(), 1);
        assert_eq!(rects(&b, &a).unwrap().len(), 1);
    }

    #[test]
    fn restacking_redraws_everything() {
        let a = diagram();
        let mut b = diagram();
        b.nodes.swap(0, 2); // "bring to front" / "send to back"
        assert_eq!(rects(&a, &b), None);
    }

    #[test]
    fn excluded_items_leave_the_tiles() {
        // starting a drag takes the dragged node and its edges out of the tiles
        let d = diagram();
        let none = HashSet::new();
        let (oi, oo) = item_map(&d, &none, &none);
        let (ni, no) = item_map(&d, &[1].into(), &[10].into());
        assert_eq!(dirty_rects(&oi, &oo, &ni, &no).unwrap().len(), 2);
    }
}
