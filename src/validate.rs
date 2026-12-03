//! UML 2.5 well-formedness rules.
//!
//! `edge_rule` decides whether a relationship kind may connect two element
//! kinds (used when connecting and when checking). `check` runs the full set
//! of diagram-level rules and returns a list of problems.
use crate::model::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    Node(u64),
    Edge(u64),
    Diagram,
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub severity: Severity,
    pub target: Target,
    pub msg: String,
}

fn classifier(k: NK) -> bool {
    use NK::*;
    matches!(k, Class | Abstract | Interface | Enumeration | Stereotype | Metaclass | Component | Part | Structured)
}
fn node_like(k: NK) -> bool {
    matches!(k, NK::DeployNode | NK::Device | NK::ExecEnv)
}
fn activity_node(k: NK) -> bool {
    use NK::*;
    matches!(
        k,
        Initial | Final | FlowFinal | Action | Decision | Bar | ObjectNode | Pin | SendSignal | AcceptEvent | TimeEvent
            | InteractionRef | Frame
    )
}
fn state_vertex(k: NK) -> bool {
    use NK::*;
    matches!(
        k,
        Initial | Final | State | CompositeState | Choice | Junction | History | DeepHistory | Bar | EntryPoint | ExitPoint
            | Terminate
    )
}

/// May relationship `k` go from an element of kind `a` to one of kind `b`?
pub fn edge_rule(dt: DT, k: EK, a: NK, b: NK, self_loop: bool) -> Result<(), String> {
    use NK::*;
    if k == EK::Anchor {
        return if a == Note || b == Note {
            Ok(())
        } else {
            Err("A note link must have a note at one end".into())
        };
    }
    if a == Note || b == Note {
        return Err("Notes are attached with a note link (dashed line)".into());
    }
    match k {
        // ── structural ──
        EK::Generalization => {
            if self_loop {
                return Err("A classifier cannot specialize itself".into());
            }
            let same = (a == Actor && b == Actor)
                || (a == UseCase && b == UseCase)
                || (classifier(a) && classifier(b) && (a == Interface) == (b == Interface));
            if !same && classifier(a) && b == Interface {
                return Err("A class implements an interface with a realization, not a generalization".into());
            }
            if !same {
                return Err("Generalization connects two elements of the same kind (child → parent)".into());
            }
            Ok(())
        }
        EK::Realization => {
            if self_loop {
                return Err("An element cannot realize itself".into());
            }
            if matches!(b, ProvidedInterface | RequiredInterface) {
                return Err("Ball/socket interfaces are attached with a plain connector line".into());
            }
            if !(b == Interface || classifier(b)) || !(classifier(a) || a == UseCase || a == Collaboration) {
                return Err("A realization goes from an implementing classifier to its specification".into());
            }
            if a == Interface && b == Interface {
                return Err("An interface cannot realize another interface; use generalization".into());
            }
            Ok(())
        }
        EK::Extension => {
            if a == Stereotype && b == Metaclass {
                Ok(())
            } else {
                Err("An extension goes from a «stereotype» to the «metaclass» it extends".into())
            }
        }
        EK::Aggregation | EK::Composition => {
            if (classifier(a) || a == Object) && (classifier(b) || b == Object) && b != Interface {
                Ok(())
            } else {
                Err("Aggregation/composition connect a whole to a part; interfaces cannot be parts".into())
            }
        }
        EK::Association | EK::Directed => {
            if dt == DT::UseCase {
                return if (a == Actor) != (b == Actor) && (a == UseCase || b == UseCase) {
                    Ok(())
                } else {
                    Err("In use case diagrams an association connects an actor with a use case".into())
                };
            }
            if matches!(a, UseCase | Boundary | Package) || matches!(b, UseCase | Boundary | Package) {
                return Err("Associations connect classifiers".into());
            }
            Ok(())
        }
        EK::Include | EK::Extend => {
            if self_loop {
                Err("A use case cannot include or extend itself".into())
            } else if a == UseCase && b == UseCase {
                Ok(())
            } else {
                Err("«include» and «extend» connect two use cases".into())
            }
        }
        EK::Import | EK::Access => {
            if a == Package && (b == Package || classifier(b)) {
                Ok(())
            } else {
                Err("A package import/access goes from a package to a package or element".into())
            }
        }
        EK::Merge => {
            if a == Package && b == Package && !self_loop {
                Ok(())
            } else {
                Err("A package merge connects two different packages".into())
            }
        }
        EK::Containment => {
            if matches!(a, Package | Class | Abstract | Interface | Component) && !self_loop {
                Ok(())
            } else {
                Err("Containment goes from the owning package/classifier to the nested element".into())
            }
        }
        EK::Deploy => {
            if matches!(a, Artifact | Component) && node_like(b) {
                Ok(())
            } else {
                Err("«deploy» goes from an artifact to a node / device / execution environment".into())
            }
        }
        EK::Manifest => {
            if a == Artifact && b != Artifact {
                Ok(())
            } else {
                Err("«manifest» goes from an artifact to the element it manifests".into())
            }
        }
        EK::CommPath => {
            if node_like(a) && node_like(b) {
                Ok(())
            } else {
                Err("A communication path connects nodes / devices / execution environments".into())
            }
        }
        EK::Connector => {
            if self_loop {
                Err("A connector needs two different ends".into())
            } else {
                Ok(())
            }
        }
        EK::Link => {
            if matches!(a, Object | Actor) && matches!(b, Object | Actor) {
                Ok(())
            } else {
                Err("Links connect objects (instances)".into())
            }
        }
        EK::Dependency | EK::Usage => {
            if self_loop {
                Err("An element cannot depend on itself".into())
            } else {
                Ok(())
            }
        }
        // ── behavioural ──
        EK::Flow => {
            if !activity_node(a) || !activity_node(b) {
                return Err("Flows connect activity nodes (not partitions)".into());
            }
            if b == Initial {
                return Err("An initial node cannot have incoming flows".into());
            }
            if matches!(a, Final | FlowFinal) {
                return Err("Final nodes cannot have outgoing flows".into());
            }
            Ok(())
        }
        EK::Transition => {
            if !state_vertex(a) || !state_vertex(b) {
                return Err("Transitions connect states and pseudostates".into());
            }
            if b == Initial {
                return Err("An initial pseudostate cannot have incoming transitions".into());
            }
            if matches!(a, Final | Terminate) {
                return Err("A final state / terminate cannot have outgoing transitions".into());
            }
            if matches!(b, History | DeepHistory) && self_loop {
                return Err("Invalid transition".into());
            }
            Ok(())
        }
        EK::Sync | EK::Async | EK::Reply | EK::Create | EK::Destroy => {
            if a.is_lifeline() && b.is_lifeline() {
                if self_loop && matches!(k, EK::Create | EK::Destroy) {
                    Err("A lifeline cannot create or destroy itself with a self message".into())
                } else {
                    Ok(())
                }
            } else {
                Err("Messages are exchanged between lifelines".into())
            }
        }
        EK::Anchor => Ok(()),
    }
}

fn edge_ok(d: &Diagram, e: &Edge) -> Result<(), String> {
    let (Some(a), Some(b)) = (d.node(e.from), d.node(e.to)) else {
        return Err("Relationship end is missing".into());
    };
    if !d.dtype.edges().contains(&e.kind) && e.kind != EK::Anchor {
        return Err(format!("{} is not used in a {}", e.kind.label(), d.dtype.label()));
    }
    edge_rule(d.dtype, e.kind, a.kind, b.kind, e.from == e.to)
}

pub fn check(d: &Diagram) -> Vec<Issue> {
    let mut v: Vec<Issue> = vec![];
    let mut err = |t: Target, m: &str| v.push(Issue { severity: Severity::Error, target: t, msg: m.to_string() });
    let mut warns: Vec<Issue> = vec![];
    let mut warn = |t: Target, m: String| warns.push(Issue { severity: Severity::Warning, target: t, msg: m });

    for e in &d.edges {
        if let Err(m) = edge_ok(d, e) {
            err(Target::Edge(e.id), &m);
        }
    }
    let real: Vec<&Edge> = d.edges.iter().filter(|e| e.kind != EK::Anchor).collect();
    let outs = |id: u64| real.iter().filter(move |e| e.from == id).copied().collect::<Vec<_>>();
    let ins = |id: u64| real.iter().filter(move |e| e.to == id).copied().collect::<Vec<_>>();

    // names
    let needs_name = |k: NK| {
        use NK::*;
        k.class_like() || matches!(k, Actor | UseCase | Action | State | Lifeline | ActorLifeline | Component | Package | Artifact)
    };
    for n in &d.nodes {
        if needs_name(n.kind) && n.name.trim().is_empty() {
            warn(Target::Node(n.id), format!("{} has no name", n.kind.label()));
        }
    }

    match d.dtype {
        DT::Class | DT::Package | DT::Profile | DT::Component | DT::CompositeStructure => {
            // duplicate classifier names within the same diagram
            let mut seen: HashMap<String, u64> = HashMap::new();
            for n in d.nodes.iter().filter(|n| classifier(n.kind) && n.kind != NK::Part) {
                if let Some(_) = seen.insert(n.name.trim().to_string(), n.id) {
                    warn(Target::Node(n.id), format!("Another element is already named “{}”", n.name));
                }
            }
            // a part has at most one composite owner
            for n in &d.nodes {
                let owners = ins(n.id).iter().filter(|e| e.kind == EK::Composition).count();
                if owners > 1 {
                    err(Target::Node(n.id), "An element can have only one composite owner (composition is exclusive)");
                }
            }
            // cyclic generalization
            let parents: HashMap<u64, Vec<u64>> = d.nodes.iter().map(|n| {
                (n.id, real.iter().filter(|e| e.from == n.id && e.kind == EK::Generalization).map(|e| e.to).collect())
            }).collect();
            for n in &d.nodes {
                let mut stack = parents.get(&n.id).cloned().unwrap_or_default();
                let mut seen = HashSet::new();
                while let Some(p) = stack.pop() {
                    if p == n.id {
                        err(Target::Node(n.id), "Generalization cycle: an element cannot be its own ancestor");
                        break;
                    }
                    if seen.insert(p) {
                        stack.extend(parents.get(&p).cloned().unwrap_or_default());
                    }
                }
            }
            for n in d.nodes.iter().filter(|n| n.kind == NK::Interface) {
                if n.attrs.iter().any(|a| a.trim_start().starts_with('-')) {
                    warn(Target::Node(n.id), "Interface features should be public (+)".into());
                }
            }
            for n in d.nodes.iter().filter(|n| n.kind == NK::Stereotype) {
                let ext = outs(n.id).iter().any(|e| e.kind == EK::Extension) || ins(n.id).iter().any(|e| e.kind == EK::Generalization);
                if d.dtype == DT::Profile && !ext {
                    warn(Target::Node(n.id), format!("Stereotype “{}” does not extend any metaclass", n.name));
                }
            }
        }
        DT::UseCase => {
            for n in &d.nodes {
                if matches!(n.kind, NK::Actor | NK::UseCase) && ins(n.id).is_empty() && outs(n.id).is_empty() {
                    warn(Target::Node(n.id), format!("{} “{}” is not connected to anything", n.kind.label(), n.name));
                }
            }
            for n in d.nodes.iter().filter(|n| n.kind == NK::Actor) {
                if d.nodes.iter().any(|b| b.kind == NK::Boundary && n.inside(b)) {
                    warn(Target::Node(n.id), "Actors are outside the system boundary".into());
                }
            }
        }
        DT::Activity | DT::InteractionOverview => {
            let inits: Vec<&Node> = d.nodes.iter().filter(|n| n.kind == NK::Initial).collect();
            if inits.is_empty() && !d.nodes.is_empty() {
                warn(Target::Diagram, "The activity has no initial node".into());
            }
            for n in &d.nodes {
                let (i, o) = (ins(n.id), outs(n.id));
                match n.kind {
                    NK::Initial => {
                        if o.len() != 1 {
                            warn(Target::Node(n.id), "An initial node should have exactly one outgoing flow".into());
                        }
                    }
                    NK::Final | NK::FlowFinal => {
                        if i.is_empty() {
                            warn(Target::Node(n.id), format!("{} is never reached", n.kind.label()));
                        }
                    }
                    NK::Decision => {
                        if o.len() >= 2 {
                            if o.iter().any(|e| e.label.trim().is_empty()) {
                                err(Target::Node(n.id), "Every flow leaving a decision needs a guard, e.g. [ok] or [else]");
                            }
                            let mut g: Vec<String> = o.iter().map(|e| e.label.trim().to_lowercase()).collect();
                            g.sort();
                            g.dedup();
                            if g.len() < o.len() {
                                err(Target::Node(n.id), "Guards leaving a decision must be different");
                            }
                        } else if !(i.len() >= 2 && o.len() == 1) {
                            warn(Target::Node(n.id), "A decision needs ≥2 outgoing guarded flows (or a merge ≥2 incoming, 1 outgoing)".into());
                        }
                    }
                    NK::Bar => {
                        let fork = i.len() == 1 && o.len() >= 2;
                        let join = i.len() >= 2 && o.len() == 1;
                        if !fork && !join {
                            warn(Target::Node(n.id), "A fork has 1 incoming and ≥2 outgoing flows; a join ≥2 incoming and 1 outgoing".into());
                        }
                    }
                    NK::Action | NK::SendSignal | NK::AcceptEvent | NK::InteractionRef | NK::ObjectNode => {
                        if i.is_empty() && n.kind != NK::AcceptEvent {
                            warn(Target::Node(n.id), format!("“{}” has no incoming flow", n.name));
                        }
                        if o.is_empty() {
                            warn(Target::Node(n.id), format!("“{}” has no outgoing flow", n.name));
                        }
                    }
                    _ => {}
                }
            }
        }
        DT::StateMachine => {
            // one initial pseudostate per region (top level = not inside a composite state)
            let comps: Vec<&Node> = d.nodes.iter().filter(|n| n.kind == NK::CompositeState).collect();
            let region = |n: &Node| comps.iter().filter(|c| n.inside(c)).min_by(|a, b| (a.w * a.h).partial_cmp(&(b.w * b.h)).unwrap()).map(|c| c.id);
            let mut per: HashMap<Option<u64>, usize> = HashMap::new();
            for n in d.nodes.iter().filter(|n| n.kind == NK::Initial) {
                *per.entry(region(n)).or_default() += 1;
                if per[&region(n)] > 1 {
                    err(Target::Node(n.id), "A region can contain only one initial pseudostate");
                }
            }
            for n in &d.nodes {
                let (i, o) = (ins(n.id), outs(n.id));
                match n.kind {
                    NK::Initial => {
                        if o.len() != 1 {
                            err(Target::Node(n.id), "An initial pseudostate has exactly one outgoing transition");
                        } else {
                            let l = o[0].label.trim();
                            if !l.is_empty() && !l.starts_with('/') {
                                err(Target::Edge(o[0].id), "The initial transition cannot have a trigger or guard (only “/ effect”)");
                            }
                        }
                    }
                    NK::Choice => {
                        if i.is_empty() || o.is_empty() {
                            err(Target::Node(n.id), "A choice needs at least one incoming and one outgoing transition");
                        }
                        if o.len() >= 2 && o.iter().any(|e| e.label.trim().is_empty()) {
                            err(Target::Node(n.id), "Transitions leaving a choice need guards, e.g. [x > 0] / [else]");
                        }
                    }
                    NK::State | NK::CompositeState => {
                        if i.is_empty() {
                            warn(Target::Node(n.id), format!("State “{}” is unreachable (no incoming transition)", n.name));
                        }
                    }
                    NK::Final => {
                        if i.is_empty() {
                            warn(Target::Node(n.id), "Final state is never reached".into());
                        }
                    }
                    NK::Bar => {
                        if !((i.len() == 1 && o.len() >= 2) || (i.len() >= 2 && o.len() == 1)) {
                            warn(Target::Node(n.id), "A fork has 1 incoming and ≥2 outgoing; a join ≥2 incoming and 1 outgoing".into());
                        }
                    }
                    _ => {}
                }
            }
        }
        DT::Sequence => {
            let mut msgs: Vec<&Edge> = d.edges.iter().filter(|e| e.kind.is_message()).collect();
            msgs.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal));
            for (i, m) in msgs.iter().enumerate() {
                let y = m.y.unwrap_or(0.0);
                match m.kind {
                    EK::Reply => {
                        let call = msgs[..i].iter().any(|c| matches!(c.kind, EK::Sync) && c.from == m.to && c.to == m.from);
                        if !call {
                            err(Target::Edge(m.id), "A reply must answer an earlier synchronous call in the opposite direction");
                        }
                    }
                    EK::Create => {
                        if msgs.iter().any(|o| (o.to == m.to || o.from == m.to) && o.id != m.id && o.y.unwrap_or(0.0) < y) {
                            err(Target::Edge(m.id), "A lifeline cannot take part in messages before it is created");
                        }
                    }
                    EK::Destroy => {
                        if msgs.iter().any(|o| (o.to == m.to || o.from == m.to) && o.id != m.id && o.y.unwrap_or(0.0) > y) {
                            err(Target::Edge(m.id), "No messages can involve a lifeline after it is destroyed");
                        }
                    }
                    _ => {}
                }
            }
            for n in d.nodes.iter().filter(|n| n.kind == NK::Activation) {
                let on = d.nodes.iter().any(|l| l.kind.is_lifeline() && (l.cx() - n.cx()).abs() < 4.0 && n.y >= l.y && n.y + n.h <= l.y + l.h + 1.0);
                if !on {
                    err(Target::Node(n.id), "An activation (execution specification) must sit on a lifeline");
                }
            }
            for n in d.nodes.iter().filter(|n| n.kind == NK::Fragment) {
                let need_guards = matches!(n.name.as_str(), "alt" | "opt" | "loop" | "break");
                if need_guards && n.guards.iter().all(|g| g.trim().is_empty()) {
                    warn(Target::Node(n.id), format!("The “{}” fragment should have a guard", n.name));
                }
                if matches!(n.name.as_str(), "opt" | "loop" | "break") && n.guards.len() > 1 {
                    err(Target::Node(n.id), &format!("A “{}” fragment has exactly one operand", n.name));
                }
                if n.name == "alt" && n.guards.len() < 2 {
                    warn(Target::Node(n.id), "An “alt” fragment usually has ≥2 operands (one may be [else])".into());
                }
            }
        }
        DT::Communication => {
            let mut nums: HashSet<String> = HashSet::new();
            for e in d.edges.iter().filter(|e| e.kind == EK::Link && !e.label.trim().is_empty()) {
                for part in e.label.split(',') {
                    if let Some((num, _)) = part.split_once(':') {
                        let num = num.trim().to_string();
                        if !nums.insert(num.clone()) {
                            err(Target::Edge(e.id), &format!("Sequence number {} is used twice", num));
                        }
                    } else {
                        warn(Target::Edge(e.id), "Communication messages are numbered, e.g. “1.2: save()”".into());
                    }
                }
            }
        }
        _ => {}
    }
    v.extend(warns);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diag(dt: DT, kinds: &[NK], edges: &[(EK, usize, usize, &str)]) -> Diagram {
        let nodes: Vec<Node> = kinds.iter().enumerate().map(|(i, k)| Node::new(*k, i as u64 + 1, i as f64 * 300.0, 0.0)).collect();
        let edges = edges
            .iter()
            .enumerate()
            .map(|(i, (k, a, b, l))| Edge {
                id: 100 + i as u64,
                kind: *k,
                from: *a as u64 + 1,
                to: *b as u64 + 1,
                label: l.to_string(),
                src_mult: String::new(),
                tgt_mult: String::new(),
                ortho: false,
                y: if k.is_message() { Some(100.0 + i as f64 * 40.0) } else { None },
            })
            .collect();
        Diagram { id: 1, name: "t".into(), dtype: dt, nodes, edges, view: View::default() }
    }
    fn errors(d: &Diagram) -> usize {
        check(d).iter().filter(|i| i.severity == Severity::Error).count()
    }

    #[test]
    fn use_case_rules() {
        assert!(edge_rule(DT::UseCase, EK::Association, NK::Actor, NK::Actor, false).is_err());
        assert!(edge_rule(DT::UseCase, EK::Association, NK::Actor, NK::UseCase, false).is_ok());
        assert!(edge_rule(DT::UseCase, EK::Include, NK::Actor, NK::UseCase, false).is_err());
        assert!(edge_rule(DT::UseCase, EK::Generalization, NK::Actor, NK::Actor, false).is_ok());
    }

    #[test]
    fn class_rules() {
        assert!(edge_rule(DT::Class, EK::Generalization, NK::Class, NK::Interface, false).is_err());
        assert!(edge_rule(DT::Class, EK::Realization, NK::Class, NK::Interface, false).is_ok());
        assert!(edge_rule(DT::Class, EK::Generalization, NK::Class, NK::Class, true).is_err());
        let d = diag(DT::Class, &[NK::Class, NK::Class], &[(EK::Generalization, 0, 1, ""), (EK::Generalization, 1, 0, "")]);
        assert!(errors(&d) >= 1, "cycle must be reported");
        let d = diag(DT::Class, &[NK::Class, NK::Class, NK::Class], &[(EK::Composition, 0, 2, ""), (EK::Composition, 1, 2, "")]);
        assert!(errors(&d) >= 1, "two composite owners must be reported");
    }

    #[test]
    fn activity_rules() {
        assert!(edge_rule(DT::Activity, EK::Flow, NK::Action, NK::Initial, false).is_err());
        assert!(edge_rule(DT::Activity, EK::Flow, NK::Final, NK::Action, false).is_err());
        let d = diag(
            DT::Activity,
            &[NK::Initial, NK::Decision, NK::Action, NK::Action],
            &[(EK::Flow, 0, 1, ""), (EK::Flow, 1, 2, ""), (EK::Flow, 1, 3, "[x]")],
        );
        assert!(errors(&d) >= 1, "unguarded decision branch must be reported");
    }

    #[test]
    fn state_rules() {
        let d = diag(DT::StateMachine, &[NK::Initial, NK::State], &[(EK::Transition, 0, 1, "go")]);
        assert!(errors(&d) >= 1, "trigger on initial transition must be reported");
        assert!(edge_rule(DT::StateMachine, EK::Transition, NK::Final, NK::State, false).is_err());
    }

    #[test]
    fn sequence_rules() {
        let d = diag(DT::Sequence, &[NK::Lifeline, NK::Lifeline], &[(EK::Reply, 0, 1, "r")]);
        assert!(errors(&d) >= 1, "reply without call must be reported");
        let d = diag(DT::Sequence, &[NK::Lifeline, NK::Lifeline], &[(EK::Sync, 0, 1, "c"), (EK::Reply, 1, 0, "r")]);
        assert_eq!(errors(&d), 0);
        let d = diag(DT::Sequence, &[NK::Lifeline, NK::Lifeline], &[(EK::Destroy, 0, 1, ""), (EK::Sync, 0, 1, "late")]);
        assert!(errors(&d) >= 1, "message after destroy must be reported");
    }

    #[test]
    fn profile_rules() {
        assert!(edge_rule(DT::Profile, EK::Extension, NK::Stereotype, NK::Metaclass, false).is_ok());
        assert!(edge_rule(DT::Profile, EK::Extension, NK::Class, NK::Metaclass, false).is_err());
    }
}
