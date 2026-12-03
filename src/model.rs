//! Data model: node / edge / diagram kinds and the serialisable project.
use serde::{Deserialize, Serialize};

// ───────────────────────────── node kinds ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NK {
    Class,
    Interface,
    Abstract,
    Enumeration,
    Stereotype,
    Metaclass,
    Object,
    Part,
    Structured,
    Note,
    Package,
    Actor,
    UseCase,
    Boundary,
    Initial,
    Final,
    FlowFinal,
    Action,
    Decision,
    Bar,
    ObjectNode,
    SendSignal,
    AcceptEvent,
    Swimlane,
    InteractionRef,
    Lifeline,
    ActorLifeline,
    Activation,
    Fragment,
    State,
    CompositeState,
    Choice,
    History,
    Component,
    ProvidedInterface,
    Port,
    DeployNode,
    Device,
    ExecEnv,
    Artifact,
    Timeline,
    DeepHistory,
    Junction,
    Terminate,
    EntryPoint,
    ExitPoint,
    RequiredInterface,
    Collaboration,
    Pin,
    TimeEvent,
    Frame,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Rect,
    Ellipse,
    Circle,
    Diamond,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Resize {
    None,
    Both,
    Vertical,
}

/// Editable property fields shown in the inspector.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Name(&'static str),
    NameMulti(&'static str),
    Stereo,
    Attrs(&'static str, &'static str),
    Methods,
    Operator,
    Guards,
    Timeline,
    Duration,
    Color,
    Switch(&'static [NK]),
}

const CLASS_FAMILY: &[NK] = &[NK::Class, NK::Abstract, NK::Interface, NK::Enumeration];
const LIFELINES: &[NK] = &[NK::Lifeline, NK::ActorLifeline];
const DEPLOY: &[NK] = &[NK::DeployNode, NK::Device, NK::ExecEnv];
const FINALS: &[NK] = &[NK::Final, NK::FlowFinal];
const HISTORIES: &[NK] = &[NK::History, NK::DeepHistory];
const POINTS: &[NK] = &[NK::EntryPoint, NK::ExitPoint];
const IFACES: &[NK] = &[NK::ProvidedInterface, NK::RequiredInterface];

impl NK {
    pub fn label(self) -> &'static str {
        use NK::*;
        match self {
            Class => "Class",
            Interface => "Interface",
            Abstract => "Abstract Class",
            Enumeration => "Enumeration",
            Stereotype => "Stereotype",
            Metaclass => "Metaclass",
            Object => "Object",
            Part => "Part",
            Structured => "Structured Class",
            Note => "Note",
            Package => "Package",
            Actor => "Actor",
            UseCase => "Use Case",
            Boundary => "System Boundary",
            Initial => "Initial Node",
            Final => "Final Node",
            FlowFinal => "Flow Final",
            Action => "Action",
            Decision => "Decision / Merge",
            Bar => "Fork / Join",
            ObjectNode => "Object Node",
            SendSignal => "Send Signal",
            AcceptEvent => "Accept Event",
            Swimlane => "Swimlane",
            InteractionRef => "Interaction Use",
            Lifeline => "Lifeline",
            ActorLifeline => "Actor Lifeline",
            Activation => "Activation",
            Fragment => "Combined Fragment",
            State => "State",
            CompositeState => "Composite State",
            Choice => "Choice",
            History => "History",
            Component => "Component",
            ProvidedInterface => "Interface (Lollipop)",
            Port => "Port",
            DeployNode => "Node",
            Device => "Device",
            ExecEnv => "Execution Env.",
            Artifact => "Artifact",
            Timeline => "Timeline",
            DeepHistory => "Deep History",
            Junction => "Junction",
            Terminate => "Terminate",
            EntryPoint => "Entry Point",
            ExitPoint => "Exit Point",
            RequiredInterface => "Required Interface",
            Collaboration => "Collaboration",
            Pin => "Pin",
            TimeEvent => "Accept Time Event",
            Frame => "Interaction Frame (sd)",
        }
    }

    pub fn shape(self) -> Shape {
        use NK::*;
        match self {
            UseCase | Collaboration => Shape::Ellipse,
            Initial | Final | FlowFinal | History | DeepHistory | Junction | EntryPoint | ExitPoint | ProvidedInterface => {
                Shape::Circle
            }
            Decision | Choice => Shape::Diamond,
            _ => Shape::Rect,
        }
    }

    pub fn container(self) -> bool {
        use NK::*;
        matches!(
            self,
            Structured | Package | Boundary | Swimlane | Fragment | Frame | CompositeState | DeployNode | Device | ExecEnv
        )
    }

    pub fn resize(self) -> Resize {
        use NK::*;
        match self {
            Class | Interface | Abstract | Enumeration | Stereotype | Metaclass | Object => Resize::None,
            Actor | Initial | Final | FlowFinal | Decision | Choice | History | ProvidedInterface | Port | DeepHistory
            | Junction | Terminate | EntryPoint | ExitPoint | RequiredInterface | Pin | TimeEvent => {
                Resize::None
            }
            Lifeline | ActorLifeline | Activation => Resize::Vertical,
            _ => Resize::Both,
        }
    }

    pub fn class_like(self) -> bool {
        use NK::*;
        matches!(self, Class | Interface | Abstract | Enumeration | Stereotype | Metaclass | Object)
    }

    pub fn has_methods(self) -> bool {
        matches!(self, NK::Class | NK::Interface | NK::Abstract)
    }

    pub fn is_lifeline(self) -> bool {
        matches!(self, NK::Lifeline | NK::ActorLifeline)
    }

    /// Index into the colour palette used by default.
    pub fn default_color(self) -> usize {
        use NK::*;
        match self {
            Interface | Stereotype => 1,
            Enumeration => 2,
            Object | Part => 5,
            Metaclass => 7,
            Actor | ActorLifeline => 3,
            _ => 0,
        }
    }

    pub fn fields(self) -> Vec<Field> {
        use Field as F;
        use NK::*;
        match self {
            Class | Abstract | Interface | Enumeration => {
                let mut v = vec![F::Switch(CLASS_FAMILY), F::Name("Name"), F::Stereo];
                if self == Enumeration {
                    v.push(F::Attrs("Literals", "One literal per line"));
                } else {
                    v.push(F::Attrs("Attributes", "One per line, e.g.  - name: String"));
                    v.push(F::Methods);
                }
                v.push(F::Color);
                v
            }
            Stereotype | Metaclass => vec![
                F::Name("Name"),
                F::Stereo,
                F::Attrs("Tagged values", "One per line"),
                F::Color,
            ],
            Object => vec![
                F::Name("Name  (object : Class)"),
                F::Attrs("Slots", "One per line, e.g.  name = \"Alice\""),
                F::Color,
            ],
            Note => vec![F::NameMulti("Text")],
            Lifeline | ActorLifeline => vec![F::Switch(LIFELINES), F::Name("Name  (role : Type)"), F::Color],
            DeployNode | Device | ExecEnv => vec![F::Switch(DEPLOY), F::Name("Name"), F::Stereo, F::Color],
            Final | FlowFinal => vec![F::Switch(FINALS)],
            History | DeepHistory => vec![F::Switch(HISTORIES)],
            EntryPoint | ExitPoint => vec![F::Switch(POINTS), F::Name("Name")],
            ProvidedInterface | RequiredInterface => vec![F::Switch(IFACES), F::Name("Name")],
            Junction | Terminate => vec![],
            Frame => vec![F::Name("Interaction name")],
            Fragment => vec![F::Operator, F::Guards],
            State => vec![
                F::Name("Name"),
                F::Attrs("Internal activities", "e.g.  entry / init()"),
                F::Color,
            ],
            Timeline => vec![
                F::Name("Name"),
                F::Attrs("States (top → bottom)", "One state per line"),
                F::Timeline,
                F::Duration,
                F::Color,
            ],
            Initial | Bar | Activation | Port | Pin => vec![F::Name("Label")],
            TimeEvent => vec![F::Name("Time expression")],
            Component | Artifact => vec![F::Name("Name"), F::Stereo, F::Color],
            Action | UseCase | ObjectNode | SendSignal | AcceptEvent => {
                vec![F::NameMulti("Name"), F::Color]
            }
            _ => vec![F::Name("Name"), F::Color],
        }
    }
}

// ───────────────────────────── edge kinds ─────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EK {
    Association,
    Directed,
    Aggregation,
    Composition,
    Generalization,
    Realization,
    Dependency,
    Include,
    Extend,
    Import,
    Access,
    Merge,
    Deploy,
    Link,
    Connector,
    CommPath,
    Extension,
    Flow,
    Transition,
    Sync,
    Async,
    Reply,
    Create,
    Destroy,
    Anchor,
    Usage,
    Manifest,
    Containment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Marker {
    None,
    Open,
    Filled,
    Tri,
    TriFilled,
    DiamondH,
    DiamondF,
    Containment,
}

impl EK {
    pub fn label(self) -> &'static str {
        use EK::*;
        match self {
            Association => "Association",
            Directed => "Directed Association",
            Aggregation => "Aggregation",
            Composition => "Composition",
            Generalization => "Generalization",
            Realization => "Realization",
            Dependency => "Dependency",
            Include => "Include",
            Extend => "Extend",
            Import => "Import",
            Access => "Access",
            Merge => "Merge",
            Deploy => "Deploy",
            Link => "Link",
            Connector => "Connector",
            CommPath => "Communication Path",
            Extension => "Extension",
            Flow => "Control Flow",
            Transition => "Transition",
            Sync => "Synchronous Message",
            Async => "Asynchronous Message",
            Reply => "Reply Message",
            Create => "Create Message",
            Destroy => "Destroy Message",
            Anchor => "Note Link",
            Usage => "Usage «use»",
            Manifest => "Manifestation",
            Containment => "Containment (nesting)",
        }
    }
    pub fn dashed(self) -> bool {
        use EK::*;
        matches!(
            self,
            Realization | Dependency | Include | Extend | Import | Access | Merge | Deploy | Reply | Create | Anchor | Usage
                | Manifest
        )
    }
    pub fn start(self) -> Marker {
        match self {
            EK::Aggregation => Marker::DiamondH,
            EK::Composition => Marker::DiamondF,
            EK::Containment => Marker::Containment,
            _ => Marker::None,
        }
    }
    pub fn end(self) -> Marker {
        use EK::*;
        match self {
            Association | Aggregation | Composition | Link | Connector | CommPath | Anchor | Containment => Marker::None,
            Generalization | Realization => Marker::Tri,
            Extension => Marker::TriFilled,
            Sync | Destroy => Marker::Filled,
            _ => Marker::Open,
        }
    }
    pub fn stereo(self) -> Option<&'static str> {
        use EK::*;
        match self {
            Include => Some("include"),
            Extend => Some("extend"),
            Import => Some("import"),
            Access => Some("access"),
            Merge => Some("merge"),
            Deploy => Some("deploy"),
            Create => Some("create"),
            Destroy => Some("destroy"),
            Usage => Some("use"),
            Manifest => Some("manifest"),
            _ => None,
        }
    }
    pub fn is_message(self) -> bool {
        matches!(self, EK::Sync | EK::Async | EK::Reply | EK::Create | EK::Destroy)
    }
    pub fn has_mults(self) -> bool {
        use EK::*;
        matches!(self, Association | Directed | Aggregation | Composition | Link | Connector | CommPath)
    }
}

// ─────────────────────────── diagram types ────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DT {
    Class,
    Object,
    Package,
    Component,
    CompositeStructure,
    Deployment,
    Profile,
    UseCase,
    Activity,
    StateMachine,
    Sequence,
    Communication,
    InteractionOverview,
    Timing,
}

pub const ALL_DT: [DT; 14] = [
    DT::Class,
    DT::Object,
    DT::Package,
    DT::Component,
    DT::CompositeStructure,
    DT::Deployment,
    DT::Profile,
    DT::UseCase,
    DT::Activity,
    DT::StateMachine,
    DT::Sequence,
    DT::Communication,
    DT::InteractionOverview,
    DT::Timing,
];

impl DT {
    pub fn label(self) -> &'static str {
        use DT::*;
        match self {
            Class => "Class Diagram",
            Object => "Object Diagram",
            Package => "Package Diagram",
            Component => "Component Diagram",
            CompositeStructure => "Composite Structure",
            Deployment => "Deployment Diagram",
            Profile => "Profile Diagram",
            UseCase => "Use Case Diagram",
            Activity => "Activity Diagram",
            StateMachine => "State Machine",
            Sequence => "Sequence Diagram",
            Communication => "Communication Diagram",
            InteractionOverview => "Interaction Overview",
            Timing => "Timing Diagram",
        }
    }
    pub fn short(self) -> &'static str {
        use DT::*;
        match self {
            Class => "Class",
            Object => "Object",
            Package => "Package",
            Component => "Component",
            CompositeStructure => "Composite",
            Deployment => "Deployment",
            Profile => "Profile",
            UseCase => "Use Case",
            Activity => "Activity",
            StateMachine => "State",
            Sequence => "Sequence",
            Communication => "Communication",
            InteractionOverview => "Overview",
            Timing => "Timing",
        }
    }
    pub fn structural(self) -> bool {
        use DT::*;
        matches!(self, Class | Object | Package | Component | CompositeStructure | Deployment | Profile)
    }
    pub fn desc(self) -> &'static str {
        use DT::*;
        match self {
            Class => "Classes, interfaces and their relationships",
            Object => "A snapshot of instances at runtime",
            Package => "How the model is organised into packages",
            Component => "Components and the interfaces they provide",
            CompositeStructure => "The internal parts of a classifier",
            Deployment => "Hardware nodes and deployed artifacts",
            Profile => "Stereotypes extending UML metaclasses",
            UseCase => "Actors and the goals they achieve",
            Activity => "Workflows with decisions and parallelism",
            StateMachine => "States and event-driven transitions",
            Sequence => "Messages between lifelines over time",
            Communication => "Numbered messages over object links",
            InteractionOverview => "Control flow between interactions",
            Timing => "State changes along a time axis",
        }
    }
    pub fn nodes(self) -> &'static [NK] {
        use NK::*;
        match self {
            DT::Class => &[Class, Interface, Abstract, Enumeration, Package, Note],
            DT::Object => &[Object, Note],
            DT::Package => &[Package, Class, Interface, Note],
            DT::Component => &[Component, ProvidedInterface, RequiredInterface, Port, Artifact, Package, Note],
            DT::CompositeStructure => &[Structured, Part, Port, ProvidedInterface, RequiredInterface, Collaboration, Note],
            DT::Deployment => &[DeployNode, Device, ExecEnv, Artifact, Component, Note],
            DT::Profile => &[Stereotype, Metaclass, Class, Enumeration, Package, Note],
            DT::UseCase => &[Actor, UseCase, Boundary, Note],
            DT::Activity => &[
                Initial, Action, Decision, Bar, Final, FlowFinal, ObjectNode, Pin, SendSignal, AcceptEvent, TimeEvent, Swimlane,
                Note,
            ],
            DT::StateMachine => &[
                Initial, State, CompositeState, Choice, Junction, History, DeepHistory, Bar, EntryPoint, ExitPoint, Final,
                Terminate, Note,
            ],
            DT::Sequence => &[Lifeline, ActorLifeline, Activation, Fragment, Frame, Note],
            DT::Communication => &[Object, Actor, Note],
            DT::InteractionOverview => &[Initial, InteractionRef, Frame, Decision, Bar, Final, Note],
            DT::Timing => &[Timeline, Note],
        }
    }
    pub fn edges(self) -> &'static [EK] {
        use EK::*;
        match self {
            DT::Class => &[
                Association, Directed, Aggregation, Composition, Generalization, Realization, Dependency, Usage,
            ],
            DT::Object => &[Link, Directed, Dependency],
            DT::Package => &[Dependency, Import, Access, Merge, Containment, Usage],
            DT::Component => &[Usage, Realization, Dependency, Connector, Manifest, Association],
            DT::CompositeStructure => &[Connector, Dependency, Realization],
            DT::Deployment => &[CommPath, Deploy, Manifest, Dependency],
            DT::Profile => &[Extension, Generalization, Dependency],
            DT::UseCase => &[Association, Include, Extend, Generalization],
            DT::Activity | DT::InteractionOverview => &[Flow],
            DT::StateMachine => &[Transition],
            DT::Sequence => &[Sync, Async, Reply, Create, Destroy],
            DT::Communication => &[Link],
            DT::Timing => &[Directed, Dependency],
        }
    }
    pub fn default_edge(self) -> EK {
        self.edges()[0]
    }
    pub fn ortho(self) -> bool {
        self.structural()
    }
    pub fn icon_kind(self) -> NK {
        use DT::*;
        match self {
            Class => NK::Class,
            Object => NK::Object,
            Package => NK::Package,
            Component => NK::Component,
            CompositeStructure => NK::Part,
            Deployment => NK::DeployNode,
            Profile => NK::Stereotype,
            UseCase => NK::UseCase,
            Activity => NK::Action,
            StateMachine => NK::State,
            Sequence => NK::Lifeline,
            Communication => NK::Object,
            InteractionOverview => NK::InteractionRef,
            Timing => NK::Timeline,
        }
    }
}

// ───────────────────────────── data ─────────────────────────────

fn s(v: &str) -> String {
    v.to_string()
}
fn sv(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: u64,
    pub kind: NK,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub w: f64,
    #[serde(default)]
    pub h: f64,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stereotype: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guards: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<usize>,
    #[serde(default)]
    pub duration: f64,
}

impl Node {
    pub fn new(kind: NK, id: u64, x: f64, y: f64) -> Node {
        let mut n = Node {
            id,
            kind,
            x,
            y,
            w: 0.0,
            h: 0.0,
            name: String::new(),
            stereotype: String::new(),
            attrs: vec![],
            methods: vec![],
            text: String::new(),
            guards: vec![],
            color: None,
            duration: 0.0,
        };
        use NK::*;
        match kind {
            Class => {
                n.name = s("ClassName");
                n.attrs = sv(&["- id: int", "- name: String"]);
                n.methods = sv(&["+ getName(): String"]);
            }
            Interface => {
                n.name = s("Interface");
                n.stereotype = s("interface");
                n.methods = sv(&["+ execute(): void"]);
            }
            Abstract => {
                n.name = s("AbstractClass");
                n.attrs = sv(&["# id: int"]);
                n.methods = sv(&["+ process(): void {abstract}"]);
            }
            Enumeration => {
                n.name = s("Status");
                n.stereotype = s("enumeration");
                n.attrs = sv(&["ACTIVE", "INACTIVE"]);
            }
            Stereotype => {
                n.name = s("MyStereotype");
                n.stereotype = s("stereotype");
                n.attrs = sv(&["version: String"]);
            }
            Metaclass => {
                n.name = s("Class");
                n.stereotype = s("metaclass");
            }
            Object => {
                n.name = s("obj : Class");
                n.attrs = sv(&["attribute = value"]);
            }
            Part => n.name = s("part : Type"),
            Structured => {
                n.name = s("Structured");
                n.w = 380.0;
                n.h = 240.0;
            }
            Note => n.name = s("Note text"),
            Package => {
                n.name = s("package");
                n.w = 280.0;
                n.h = 200.0;
            }
            Actor => n.name = s("Actor"),
            UseCase => n.name = s("Use case"),
            Boundary => {
                n.name = s("System");
                n.w = 340.0;
                n.h = 380.0;
            }
            Action => n.name = s("Action"),
            Bar => {
                n.w = 120.0;
                n.h = 8.0;
            }
            ObjectNode => n.name = s("Object"),
            SendSignal => n.name = s("Send signal"),
            AcceptEvent => n.name = s("Accept event"),
            Swimlane => {
                n.name = s("Lane");
                n.w = 260.0;
                n.h = 500.0;
            }
            InteractionRef => n.name = s("Interaction"),
            Lifeline => {
                n.name = s(":Object");
                n.h = 420.0;
            }
            ActorLifeline => {
                n.name = s("User");
                n.h = 420.0;
            }
            Activation => n.h = 80.0,
            Fragment => {
                n.name = s("alt");
                n.guards = sv(&["[condition]", "[else]"]);
                n.w = 380.0;
                n.h = 160.0;
            }
            State => n.name = s("State"),
            CompositeState => {
                n.name = s("Composite");
                n.w = 340.0;
                n.h = 220.0;
            }
            Component => n.name = s("Component"),
            ProvidedInterface => n.name = s("IService"),
            DeployNode => {
                n.name = s("Server");
                n.w = 280.0;
                n.h = 170.0;
            }
            Device => {
                n.name = s("Device");
                n.stereotype = s("device");
                n.w = 240.0;
                n.h = 150.0;
            }
            ExecEnv => {
                n.name = s("Runtime");
                n.stereotype = s("executionEnvironment");
                n.w = 240.0;
                n.h = 150.0;
            }
            Artifact => n.name = s("app.jar"),
            Timeline => {
                n.name = s("Sensor");
                n.attrs = sv(&["Active", "Idle", "Off"]);
                n.text = s("0 Off\n10 Idle\n25 Active\n60 Idle\n80 Off");
                n.duration = 100.0;
                n.w = 560.0;
                n.h = 160.0;
            }
            DeepHistory | Junction | Terminate | EntryPoint | ExitPoint | Pin => {}
            RequiredInterface => n.name = s("IRequired"),
            Collaboration => n.name = s("Collaboration"),
            TimeEvent => n.name = s("after 5 min"),
            Frame => {
                n.name = s("Interaction");
                n.w = 600.0;
                n.h = 480.0;
            }
            Initial | Final | FlowFinal | Decision | Choice | History | Port => {}
        }
        n
    }

    pub fn cx(&self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f64 {
        self.y + self.h / 2.0
    }
    /// Is `self` fully inside `other`?
    pub fn inside(&self, o: &Node) -> bool {
        self.x >= o.x && self.y >= o.y && self.x + self.w <= o.x + o.w && self.y + self.h <= o.y + o.h
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub id: u64,
    pub kind: EK,
    pub from: u64,
    pub to: u64,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub src_mult: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tgt_mult: String,
    #[serde(default)]
    pub ortho: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl Default for View {
    fn default() -> Self {
        View { x: 60.0, y: 40.0, zoom: 1.0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Diagram {
    pub id: u64,
    pub name: String,
    #[serde(rename = "type")]
    pub dtype: DT,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub view: View,
}

impl Diagram {
    pub fn node(&self, id: u64) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn node_mut(&mut self, id: u64) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
    pub fn edge(&self, id: u64) -> Option<&Edge> {
        self.edges.iter().find(|e| e.id == id)
    }
    pub fn edge_mut(&mut self, id: u64) -> Option<&mut Edge> {
        self.edges.iter_mut().find(|e| e.id == id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    #[serde(default)]
    pub diagrams: Vec<Diagram>,
    #[serde(default)]
    pub next_id: u64,
}

impl Project {
    pub fn new(name: &str) -> Project {
        Project { name: name.to_string(), diagrams: vec![], next_id: 1 }
    }
    pub fn gen_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    /// Make sure next_id is above every id in use (after loading a file).
    pub fn fix_ids(&mut self) {
        let mut m = self.next_id;
        for d in &self.diagrams {
            m = m.max(d.id);
            for n in &d.nodes {
                m = m.max(n.id);
            }
            for e in &d.edges {
                m = m.max(e.id);
            }
        }
        self.next_id = m + 1;
    }
    pub fn diagram(&self, id: u64) -> Option<&Diagram> {
        self.diagrams.iter().find(|d| d.id == id)
    }
    pub fn diagram_mut(&mut self, id: u64) -> Option<&mut Diagram> {
        self.diagrams.iter_mut().find(|d| d.id == id)
    }
}
