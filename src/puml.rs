//! PlantUML source generation.
use crate::model::*;
use crate::render::parse_timeline;
use std::collections::HashMap;

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'").replace('\n', "\\n"))
}

fn arrow(k: EK) -> (&'static str, Option<&'static str>) {
    use EK::*;
    match k {
        Association | Link | Connector | CommPath => ("--", None),
        Directed | Flow | Transition => ("-->", None),
        Aggregation => ("o--", None),
        Composition => ("*--", None),
        Generalization | Extension => ("--|>", None),
        Realization => ("..|>", None),
        Dependency => ("..>", None),
        Anchor => ("..", None),
        Include => ("..>", Some("<<include>>")),
        Extend => ("..>", Some("<<extend>>")),
        Import => ("..>", Some("<<import>>")),
        Access => ("..>", Some("<<access>>")),
        Merge => ("..>", Some("<<merge>>")),
        Deploy => ("..>", Some("<<deploy>>")),
        Usage => ("..>", Some("<<use>>")),
        Manifest => ("..>", Some("<<manifest>>")),
        Containment => ("+--", None),
        Sync | Create | Destroy => ("->", None),
        Async => ("->>", None),
        Reply => ("-->", None),
    }
}

pub fn generate(d: &Diagram) -> String {
    let alias: HashMap<u64, String> = d.nodes.iter().enumerate().map(|(i, n)| (n.id, format!("n{}", i + 1))).collect();
    let mut out = vec!["@startuml".to_string(), format!("title {}", d.name)];
    match d.dtype {
        DT::Sequence => sequence(d, &alias, &mut out),
        DT::Activity | DT::InteractionOverview => activity(d, &alias, &mut out),
        DT::StateMachine => state(d, &alias, &mut out),
        DT::Timing => timing(d, &alias, &mut out),
        _ => structural(d, &alias, &mut out),
    }
    out.push("@enduml".into());
    out.join("\n") + "\n"
}

fn edge_line(e: &Edge, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    let (Some(a), Some(b)) = (alias.get(&e.from), alias.get(&e.to)) else { return };
    let (arr, st) = arrow(e.kind);
    let sm = if e.src_mult.is_empty() { String::new() } else { format!(" {}", q(&e.src_mult)) };
    let tm = if e.tgt_mult.is_empty() { String::new() } else { format!("{} ", q(&e.tgt_mult)) };
    let mut lbl = String::new();
    if let Some(s) = st {
        lbl.push_str(s);
    }
    if !e.label.is_empty() {
        if !lbl.is_empty() {
            lbl.push(' ');
        }
        lbl.push_str(&e.label.replace('\n', " "));
    }
    let lbl = if lbl.is_empty() { String::new() } else { format!(" : {}", lbl) };
    out.push(format!("{}{} {} {}{}{}", a, sm, arr, tm, b, lbl));
}

fn parent_map(d: &Diagram) -> HashMap<u64, u64> {
    let mut m = HashMap::new();
    for n in &d.nodes {
        let mut best: Option<&Node> = None;
        for c in d.nodes.iter().filter(|c| c.kind.container() && c.kind != NK::Fragment && c.id != n.id) {
            if n.inside(c) && best.map_or(true, |b| c.w * c.h < b.w * b.h) {
                best = Some(c);
            }
        }
        if let Some(b) = best {
            m.insert(n.id, b.id);
        }
    }
    m
}

fn structural(d: &Diagram, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    if d.dtype == DT::UseCase {
        out.push("left to right direction".into());
    }
    let parents = parent_map(d);
    fn emit(d: &Diagram, n: &Node, alias: &HashMap<u64, String>, parents: &HashMap<u64, u64>, ind: usize, out: &mut Vec<String>) {
        let pad = "  ".repeat(ind);
        let al = &alias[&n.id];
        let kids: Vec<&Node> = d.nodes.iter().filter(|c| parents.get(&c.id) == Some(&n.id)).collect();
        let st = |default: &str| -> String {
            if !n.stereotype.is_empty() && n.stereotype != default {
                format!(" <<{}>>", n.stereotype)
            } else {
                String::new()
            }
        };
        use NK::*;
        let head = match n.kind {
            Class | Abstract | Interface | Enumeration | Stereotype | Metaclass => {
                let kw = match n.kind {
                    Abstract => "abstract class",
                    Interface => "interface",
                    Enumeration => "enum",
                    _ => "class",
                };
                let def = match n.kind {
                    Interface => "interface",
                    Enumeration => "enumeration",
                    _ => "",
                };
                out.push(format!("{}{} {} as {}{} {{", pad, kw, q(&n.name), al, st(def)));
                for a in n.attrs.iter().chain(n.methods.iter()) {
                    out.push(format!("{}  {}", pad, a));
                }
                out.push(format!("{}}}", pad));
                return;
            }
            Object => {
                out.push(format!("{}object {} as {} {{", pad, q(&n.name), al));
                for a in &n.attrs {
                    out.push(format!("{}  {}", pad, a));
                }
                out.push(format!("{}}}", pad));
                return;
            }
            Actor | ActorLifeline => "actor",
            UseCase => "usecase",
            Component => "component",
            ProvidedInterface | RequiredInterface => "interface",
            Collaboration => "usecase",
            Artifact => "artifact",
            Note => {
                out.push(format!("{}note {} as {}", pad, q(&n.name), al));
                return;
            }
            Package => "package",
            DeployNode | ExecEnv => "node",
            Device => "node",
            Port => "portin",
            _ => "rectangle",
        };
        let stereo = match n.kind {
            DeployNode | Device | ExecEnv | Component | Artifact => st(""),
            _ => String::new(),
        };
        let name = if n.name.is_empty() { " ".to_string() } else { n.name.clone() };
        if kids.is_empty() {
            if n.kind == Port {
                out.push(format!("{}rectangle {} as {}", pad, q(&name), al));
            } else {
                out.push(format!("{}{} {} as {}{}", pad, head, q(&name), al, stereo));
            }
        } else {
            out.push(format!("{}{} {} as {}{} {{", pad, head, q(&name), al, stereo));
            for k in kids {
                emit(d, k, alias, parents, ind + 1, out);
            }
            out.push(format!("{}}}", pad));
        }
    }
    for n in d.nodes.iter().filter(|n| !parents.contains_key(&n.id)) {
        emit(d, n, alias, &parents, 0, out);
    }
    out.push(String::new());
    for e in &d.edges {
        edge_line(e, alias, out);
    }
}

fn activity(d: &Diagram, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    // Legacy activity syntax maps cleanly onto an arbitrary graph.
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    let mut declared: std::collections::HashSet<u64> = Default::default();
    let mut bars = 0;
    let mut bar_names: HashMap<u64, String> = HashMap::new();
    for n in d.nodes.iter().filter(|n| n.kind == NK::Bar) {
        bars += 1;
        bar_names.insert(n.id, format!("===B{}===", bars));
    }
    let mut r = |id: u64| -> String {
        let n = map[&id];
        match n.kind {
            NK::Initial | NK::Final | NK::FlowFinal => "(*)".into(),
            NK::Bar => bar_names[&id].clone(),
            _ => {
                if declared.insert(id) {
                    let name = if n.name.is_empty() { "◇".to_string() } else { n.name.clone() };
                    format!("{} as {}", q(&name), alias[&id])
                } else {
                    alias[&id].clone()
                }
            }
        }
    };
    for e in d.edges.iter().filter(|e| e.kind != EK::Anchor) {
        if !map.contains_key(&e.from) || !map.contains_key(&e.to) {
            continue;
        }
        let a = r(e.from);
        let b = r(e.to);
        let g = if e.label.is_empty() {
            String::new()
        } else if e.label.starts_with('[') {
            format!(" {}", e.label)
        } else {
            format!(" [{}]", e.label)
        };
        out.push(format!("{} -->{} {}", a, g, b));
    }
}

fn state(d: &Diagram, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    let parents = parent_map(d);
    fn emit(d: &Diagram, n: &Node, alias: &HashMap<u64, String>, parents: &HashMap<u64, u64>, ind: usize, out: &mut Vec<String>) {
        let pad = "  ".repeat(ind);
        let al = &alias[&n.id];
        match n.kind {
            NK::State | NK::CompositeState => {
                let kids: Vec<&Node> = d.nodes.iter().filter(|c| parents.get(&c.id) == Some(&n.id)).collect();
                if kids.is_empty() {
                    out.push(format!("{}state {} as {}", pad, q(&n.name), al));
                } else {
                    out.push(format!("{}state {} as {} {{", pad, q(&n.name), al));
                    for k in kids {
                        emit(d, k, alias, parents, ind + 1, out);
                    }
                    out.push(format!("{}}}", pad));
                }
                for a in &n.attrs {
                    out.push(format!("{}{} : {}", pad, al, a));
                }
            }
            NK::Choice | NK::Junction => out.push(format!("{}state {} <<choice>>", pad, al)),
            NK::EntryPoint => out.push(format!("{}state {} <<entryPoint>>", pad, al)),
            NK::ExitPoint => out.push(format!("{}state {} <<exitPoint>>", pad, al)),
            NK::Terminate => out.push(format!("{}state {} <<end>>", pad, al)),
            NK::Bar => out.push(format!("{}state {} <<fork>>", pad, al)),
            NK::Note => out.push(format!("{}note {} as {}", pad, q(&n.name), al)),
            _ => {}
        }
    }
    for n in d.nodes.iter().filter(|n| !parents.contains_key(&n.id)) {
        emit(d, n, alias, &parents, 0, out);
    }
    let map: HashMap<u64, &Node> = d.nodes.iter().map(|n| (n.id, n)).collect();
    let r = |id: u64| -> String {
        match map[&id].kind {
            NK::Initial | NK::Final | NK::FlowFinal => "[*]".into(),
            NK::History => "[H]".into(),
            NK::DeepHistory => "[H*]".into(),
            _ => alias[&id].clone(),
        }
    };
    for e in &d.edges {
        if !map.contains_key(&e.from) || !map.contains_key(&e.to) {
            continue;
        }
        let arr = if e.kind == EK::Anchor { ".." } else { "-->" };
        let l = if e.label.is_empty() { String::new() } else { format!(" : {}", e.label) };
        out.push(format!("{} {} {}{}", r(e.from), arr, r(e.to), l));
    }
}

fn sequence(d: &Diagram, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    let mut lls: Vec<&Node> = d.nodes.iter().filter(|n| n.kind.is_lifeline()).collect();
    lls.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    for n in &lls {
        let kw = if n.kind == NK::ActorLifeline { "actor" } else { "participant" };
        out.push(format!("{} {} as {}", kw, q(&n.name), alias[&n.id]));
    }
    out.push(String::new());
    let lifeline_at = |x: f64| lls.iter().find(|l| (l.cx() - x).abs() < 4.0).map(|l| alias[&l.id].clone());
    // events sorted by y: (y, order, text)
    let mut ev: Vec<(f64, u8, Vec<String>)> = vec![];
    for e in d.edges.iter().filter(|e| e.kind.is_message()) {
        let (Some(a), Some(b)) = (alias.get(&e.from), alias.get(&e.to)) else { continue };
        let (arr, _) = arrow(e.kind);
        let mut lbl = e.label.clone();
        if e.kind == EK::Create {
            lbl = format!("<<create>> {}", lbl);
        }
        let mut lines = vec![];
        if e.kind == EK::Create {
            lines.push(format!("create {}", b));
        }
        lines.push(format!("{} {} {} : {}", a, arr, b, lbl.trim()));
        if e.kind == EK::Destroy {
            lines.push(format!("destroy {}", b));
        }
        ev.push((e.y.unwrap_or(0.0), 2, lines));
    }
    for n in &d.nodes {
        match n.kind {
            NK::Activation => {
                if let Some(l) = lifeline_at(n.cx()) {
                    ev.push((n.y, 1, vec![format!("activate {}", l)]));
                    ev.push((n.y + n.h, 3, vec![format!("deactivate {}", l)]));
                }
            }
            NK::Fragment => {
                let ops = n.guards.len().max(1);
                for k in 0..ops {
                    let g = n.guards.get(k).cloned().unwrap_or_default();
                    let g = g.trim_start_matches('[').trim_end_matches(']').to_string();
                    let y = n.y + k as f64 * n.h / ops as f64;
                    let line = if k == 0 { format!("{} {}", n.name, g) } else { format!("else {}", g) };
                    ev.push((y, 0, vec![line.trim().to_string()]));
                }
                ev.push((n.y + n.h, 4, vec!["end".into()]));
            }
            NK::Note => {
                // attach note to nearest lifeline
                if let Some(l) = lls.iter().min_by(|a, b| (a.cx() - n.cx()).abs().partial_cmp(&(b.cx() - n.cx()).abs()).unwrap()) {
                    let side = if n.cx() >= l.cx() { "right" } else { "left" };
                    ev.push((n.y, 2, vec![format!("note {} of {} : {}", side, alias[&l.id], n.name.replace('\n', "\\n"))]));
                }
            }
            _ => {}
        }
    }
    ev.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap().then(a.1.cmp(&b.1)));
    let mut depth = 0usize;
    for (_, kind, lines) in ev {
        if kind == 4 {
            depth = depth.saturating_sub(1);
        }
        for l in lines {
            let ind = if l.starts_with("else") { depth.saturating_sub(1) } else { depth };
            out.push(format!("{}{}", "  ".repeat(ind), l));
        }
        if kind == 0 && !out.last().map_or(false, |l| l.trim_start().starts_with("else")) {
            depth += 1;
        }
    }
}

fn timing(d: &Diagram, alias: &HashMap<u64, String>, out: &mut Vec<String>) {
    let tls: Vec<&Node> = d.nodes.iter().filter(|n| n.kind == NK::Timeline).collect();
    for n in &tls {
        out.push(format!("robust {} as {}", q(&n.name), alias[&n.id]));
    }
    let mut times: Vec<(f64, String, String)> = vec![];
    for n in &tls {
        for (t, s) in parse_timeline(&n.text) {
            times.push((t, alias[&n.id].clone(), s));
        }
    }
    times.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let mut last: Option<f64> = None;
    for (t, al, s) in times {
        if last != Some(t) {
            out.push(String::new());
            out.push(format!("@{}", t));
            last = Some(t);
        }
        out.push(format!("{} is {}", al, s.replace(' ', "_")));
    }
}
