//! Example content for each diagram type.
use crate::model::*;

struct B<'a> {
    p: &'a mut Project,
    d: Diagram,
}

impl<'a> B<'a> {
    fn n(&mut self, k: NK, x: f64, y: f64, name: &str) -> u64 {
        let id = self.p.gen_id();
        let mut n = Node::new(k, id, x, y);
        if !name.is_empty() || matches!(k, NK::Decision) {
            n.name = name.to_string();
        }
        self.d.nodes.push(n);
        id
    }
    fn set(&mut self, id: u64, f: impl FnOnce(&mut Node)) {
        if let Some(n) = self.d.node_mut(id) {
            f(n)
        }
    }
    fn e(&mut self, k: EK, a: u64, b: u64, label: &str) -> u64 {
        let id = self.p.gen_id();
        self.d.edges.push(Edge {
            id,
            kind: k,
            from: a,
            to: b,
            label: label.into(),
            src_mult: String::new(),
            tgt_mult: String::new(),
            ortho: self.d.dtype.ortho(),
            y: None,
        });
        id
    }
    fn m(&mut self, k: EK, a: u64, b: u64, y: f64, label: &str) {
        let id = self.e(k, a, b, label);
        self.d.edge_mut(id).unwrap().y = Some(y);
    }
    fn mult(&mut self, id: u64, s: &str, t: &str) {
        let e = self.d.edge_mut(id).unwrap();
        e.src_mult = s.into();
        e.tgt_mult = t.into();
    }
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

pub fn new_diagram(p: &mut Project, dt: DT, name: &str, example: bool) -> Diagram {
    let id = p.gen_id();
    let d = Diagram { id, name: name.to_string(), dtype: dt, nodes: vec![], edges: vec![], view: View::default() };
    if !example {
        return d;
    }
    let mut b = B { p, d };
    fill(&mut b, dt);
    b.d
}

fn fill(b: &mut B, dt: DT) {
    use EK::*;
    use NK::*;
    match dt {
        DT::Class => {
            let cust = b.n(Class, 40.0, 60.0, "Customer");
            b.set(cust, |n| {
                n.attrs = v(&["- id: int", "- name: String", "- email: String"]);
                n.methods = v(&["+ placeOrder(cart: Cart): Order"]);
            });
            let order = b.n(Class, 420.0, 60.0, "Order");
            b.set(order, |n| {
                n.attrs = v(&["- number: String", "- date: LocalDate", "- status: OrderStatus"]);
                n.methods = v(&["+ total(): Money", "+ cancel(): void"]);
            });
            let line = b.n(Class, 420.0, 320.0, "OrderLine");
            b.set(line, |n| {
                n.attrs = v(&["- quantity: int"]);
                n.methods = v(&["+ subtotal(): Money"]);
            });
            let prod = b.n(Class, 800.0, 320.0, "Product");
            b.set(prod, |n| {
                n.attrs = v(&["- sku: String", "- price: Money"]);
                n.methods = vec![];
            });
            let pay = b.n(Interface, 800.0, 60.0, "Payable");
            b.set(pay, |n| n.methods = v(&["+ pay(method: PaymentMethod): Receipt"]));
            let st = b.n(Enumeration, 40.0, 320.0, "OrderStatus");
            b.set(st, |n| n.attrs = v(&["NEW", "PAID", "SHIPPED", "CANCELLED"]));
            let e = b.e(Association, cust, order, "places");
            b.mult(e, "1", "0..*");
            let e = b.e(Composition, order, line, "");
            b.mult(e, "1", "1..*");
            let e = b.e(Directed, line, prod, "");
            b.mult(e, "", "1");
            b.e(Realization, order, pay, "");
            let dep = b.e(Dependency, order, st, "");
            b.d.edge_mut(dep).unwrap().ortho = false;
        }
        DT::Object => {
            let a = b.n(Object, 60.0, 60.0, "alice : Customer");
            b.set(a, |n| n.attrs = v(&["name = \"Alice\"", "email = \"alice@example.com\""]));
            let o = b.n(Object, 440.0, 60.0, "o42 : Order");
            b.set(o, |n| n.attrs = v(&["number = \"42\"", "status = PAID"]));
            let l = b.n(Object, 440.0, 280.0, "l1 : OrderLine");
            b.set(l, |n| n.attrs = v(&["quantity = 2"]));
            let p = b.n(Object, 800.0, 280.0, "book : Product");
            b.set(p, |n| n.attrs = v(&["sku = \"B-001\"", "price = 19.99"]));
            b.e(Link, a, o, "places");
            b.e(Link, o, l, "");
            b.e(Link, l, p, "");
        }
        DT::Package => {
            let ui = b.n(Package, 60.0, 60.0, "ui");
            b.set(ui, |n| {
                n.w = 260.0;
                n.h = 170.0
            });
            let c = b.n(Class, 90.0, 110.0, "MainWindow");
            b.set(c, |n| {
                n.attrs = vec![];
                n.methods = vec![]
            });
            let dom = b.n(Package, 440.0, 60.0, "domain");
            b.set(dom, |n| {
                n.w = 260.0;
                n.h = 170.0
            });
            let c2 = b.n(Class, 470.0, 110.0, "Order");
            b.set(c2, |n| {
                n.attrs = vec![];
                n.methods = vec![]
            });
            let per = b.n(Package, 440.0, 330.0, "persistence");
            b.set(per, |n| {
                n.w = 260.0;
                n.h = 170.0
            });
            let c3 = b.n(Interface, 470.0, 380.0, "OrderRepository");
            b.set(c3, |n| n.methods = vec![]);
            b.e(Import, ui, dom, "");
            b.e(Access, per, dom, "");
            let _ = (c, c2, c3);
        }
        DT::Component => {
            let web = b.n(Component, 60.0, 80.0, "WebShop");
            let api = b.n(ProvidedInterface, 330.0, 105.0, "OrderAPI");
            let ord = b.n(Component, 460.0, 80.0, "OrderService");
            let ipay = b.n(ProvidedInterface, 730.0, 105.0, "IPayment");
            let pay = b.n(Component, 860.0, 80.0, "PaymentGateway");
            let jar = b.n(Artifact, 460.0, 280.0, "order-service.jar");
            b.e(Usage, web, api, "");
            b.e(Connector, ord, api, "");
            b.e(Usage, ord, ipay, "");
            b.e(Connector, pay, ipay, "");
            b.e(Manifest, jar, ord, "");
        }
        DT::CompositeStructure => {
            let car = b.n(Structured, 60.0, 60.0, "Car");
            b.set(car, |n| {
                n.w = 560.0;
                n.h = 260.0
            });
            let eng = b.n(Part, 100.0, 140.0, "e : Engine");
            let tr = b.n(Part, 360.0, 140.0, "t : Transmission");
            let wh = b.n(Part, 360.0, 240.0, "w : Wheel [4]");
            let port = b.n(Port, 612.0, 172.0, "fuel");
            b.e(Connector, eng, tr, "");
            b.e(Connector, tr, wh, "axle");
            b.e(Connector, eng, port, "");
        }
        DT::Deployment => {
            let web = b.n(DeployNode, 60.0, 60.0, "Web Server");
            b.set(web, |n| {
                n.stereotype = "device".into();
                n.w = 300.0;
                n.h = 220.0
            });
            let tom = b.n(ExecEnv, 90.0, 130.0, "Tomcat 10");
            b.set(tom, |n| {
                n.w = 240.0;
                n.h = 130.0
            });
            let war = b.n(Artifact, 110.0, 190.0, "shop.war");
            let dbs = b.n(Device, 520.0, 60.0, "DB Server");
            b.set(dbs, |n| {
                n.w = 280.0;
                n.h = 220.0
            });
            let pg = b.n(ExecEnv, 550.0, 130.0, "PostgreSQL 16");
            b.set(pg, |n| {
                n.w = 220.0;
                n.h = 120.0
            });
            let cl = b.n(Device, 60.0, 360.0, "Client PC");
            b.set(cl, |n| {
                n.w = 220.0;
                n.h = 110.0
            });
            b.e(CommPath, web, dbs, "«JDBC»");
            b.e(CommPath, cl, web, "«HTTPS»");
            let _ = (tom, pg);
            let _ = war;
        }
        DT::Profile => {
            let st = b.n(Stereotype, 60.0, 60.0, "Entity");
            b.set(st, |n| n.attrs = v(&["table: String"]));
            let st2 = b.n(Stereotype, 60.0, 260.0, "Service");
            b.set(st2, |n| n.attrs = v(&["transactional: Boolean"]));
            let mc = b.n(Metaclass, 460.0, 160.0, "Class");
            b.e(Extension, st, mc, "");
            b.e(Extension, st2, mc, "");
        }
        DT::UseCase => {
            let sys = b.n(Boundary, 240.0, 40.0, "Online Shop");
            b.set(sys, |n| {
                n.w = 420.0;
                n.h = 460.0
            });
            let c = b.n(Actor, 80.0, 140.0, "Customer");
            let a = b.n(Actor, 780.0, 380.0, "Admin");
            let browse = b.n(UseCase, 370.0, 100.0, "Browse products");
            let order = b.n(UseCase, 370.0, 200.0, "Place order");
            let pay = b.n(UseCase, 280.0, 300.0, "Make payment");
            let coupon = b.n(UseCase, 480.0, 300.0, "Apply coupon");
            let cat = b.n(UseCase, 400.0, 410.0, "Manage catalog");
            b.e(Association, c, browse, "");
            b.e(Association, c, order, "");
            b.e(Include, order, pay, "");
            b.e(Extend, coupon, order, "");
            b.e(Association, a, cat, "");
            b.e(Association, a, pay, "");
        }
        DT::Activity => {
            let l1 = b.n(Swimlane, 40.0, 30.0, "Customer");
            b.set(l1, |n| {
                n.w = 260.0;
                n.h = 700.0
            });
            let l2 = b.n(Swimlane, 300.0, 30.0, "Shop");
            b.set(l2, |n| {
                n.w = 420.0;
                n.h = 700.0
            });
            let i = b.n(Initial, 157.0, 90.0, "");
            let place = b.n(Action, 110.0, 150.0, "Place order");
            let recv = b.n(Action, 450.0, 150.0, "Receive order");
            let dec = b.n(Decision, 485.0, 240.0, "");
            let fork = b.n(Bar, 410.0, 340.0, "");
            b.set(fork, |n| n.w = 200.0);
            let ship = b.n(Action, 340.0, 400.0, "Ship goods");
            let inv = b.n(Action, 540.0, 400.0, "Send invoice");
            let join = b.n(Bar, 410.0, 490.0, "");
            b.set(join, |n| n.w = 200.0);
            let pay = b.n(Action, 110.0, 540.0, "Pay invoice");
            let fin = b.n(Final, 157.0, 640.0, "");
            let rej = b.n(Action, 110.0, 250.0, "Order rejected");
            let ff = b.n(FlowFinal, 157.0, 340.0, "");
            b.e(Flow, i, place, "");
            b.e(Flow, place, recv, "");
            b.e(Flow, recv, dec, "");
            b.e(Flow, dec, fork, "[in stock]");
            b.e(Flow, dec, rej, "[out of stock]");
            b.e(Flow, rej, ff, "");
            b.e(Flow, fork, ship, "");
            b.e(Flow, fork, inv, "");
            b.e(Flow, ship, join, "");
            b.e(Flow, inv, join, "");
            b.e(Flow, join, pay, "");
            b.e(Flow, pay, fin, "");
        }
        DT::StateMachine => {
            let i = b.n(Initial, 80.0, 180.0, "");
            let idle = b.n(State, 180.0, 160.0, "Idle");
            let ready = b.n(State, 460.0, 140.0, "Ready");
            b.set(ready, |n| n.attrs = v(&["entry / showMenu()", "do / blinkLed()"]));
            let disp = b.n(State, 460.0, 340.0, "Dispensing");
            b.set(disp, |n| n.attrs = v(&["entry / releaseItem()"]));
            let ch = b.n(Choice, 260.0, 360.0, "");
            let fin = b.n(Final, 120.0, 365.0, "");
            b.e(Transition, i, idle, "");
            b.e(Transition, idle, ready, "insertCoin");
            b.e(Transition, ready, idle, "cancel / refund()");
            b.e(Transition, ready, disp, "select(item)");
            b.e(Transition, disp, ch, "done");
            b.e(Transition, ch, idle, "[stock > 0]");
            b.e(Transition, ch, fin, "[stock == 0]");
        }
        DT::Sequence => {
            let u = b.n(ActorLifeline, 60.0, 40.0, "User");
            let ui = b.n(Lifeline, 230.0, 40.0, ":WebUI");
            let svc = b.n(Lifeline, 440.0, 40.0, ":AuthService");
            let db = b.n(Lifeline, 660.0, 40.0, ":Database");
            // activations at the lifeline centres (lifeline widths are auto sized; fixed by snapping after layout)
            let a1 = b.n(Activation, 0.0, 150.0, "");
            b.set(a1, |n| n.h = 280.0);
            let a2 = b.n(Activation, 0.0, 190.0, "");
            b.set(a2, |n| n.h = 150.0);
            b.m(Sync, u, ui, 150.0, "login(user, pwd)");
            b.m(Sync, ui, svc, 190.0, "authenticate(user, pwd)");
            b.m(Sync, svc, db, 230.0, "findUser(user)");
            b.m(Reply, db, svc, 270.0, "record");
            b.m(Sync, svc, svc, 290.0, "verifyHash()");
            b.m(Reply, svc, ui, 340.0, "token");
            b.m(Reply, ui, u, 410.0, "show dashboard");
            b.m(Reply, ui, u, 490.0, "show error");
            let fr = b.n(Fragment, 30.0, 360.0, "alt");
            b.set(fr, |n| {
                n.guards = v(&["[token valid]", "[else]"]);
                n.w = 400.0;
                n.h = 160.0;
            });
            b.d.view.zoom = 1.0;
            // centre activations on their lifelines once sizes are known
            crate::render::prepare(&mut b.d);
            let cx_ui = b.d.node(ui).unwrap().cx();
            let cx_svc = b.d.node(svc).unwrap().cx();
            b.set(a1, |n| n.x = cx_ui - 7.0);
            b.set(a2, |n| n.x = cx_svc - 7.0);
            let _ = db;
        }
        DT::Communication => {
            let c = b.n(Actor, 60.0, 120.0, "Client");
            let s = b.n(Object, 300.0, 100.0, ":OrderController");
            b.set(s, |n| n.attrs = vec![]);
            let r = b.n(Object, 640.0, 100.0, ":OrderRepository");
            b.set(r, |n| n.attrs = vec![]);
            let m = b.n(Object, 300.0, 300.0, ":Mailer");
            b.set(m, |n| n.attrs = vec![]);
            b.e(Link, c, s, "1: submit(order)");
            b.e(Link, s, r, "1.1: save(order)");
            b.e(Link, s, m, "1.2: sendConfirmation()");
        }
        DT::InteractionOverview => {
            let i = b.n(Initial, 207.0, 40.0, "");
            let r1 = b.n(InteractionRef, 120.0, 110.0, "Login");
            let dec = b.n(Decision, 195.0, 230.0, "");
            let r2 = b.n(InteractionRef, 20.0, 330.0, "Browse Catalog");
            let r3 = b.n(InteractionRef, 260.0, 330.0, "Show Error");
            let f = b.n(Final, 207.0, 460.0, "");
            b.e(Flow, i, r1, "");
            b.e(Flow, r1, dec, "");
            b.e(Flow, dec, r2, "[ok]");
            b.e(Flow, dec, r3, "[failed]");
            b.e(Flow, r2, f, "");
            b.e(Flow, r3, f, "");
        }
        DT::Timing => {
            let a = b.n(Timeline, 60.0, 60.0, "Sensor");
            let u = b.n(Timeline, 60.0, 250.0, "Controller");
            b.set(u, |n| {
                n.attrs = v(&["Processing", "Waiting"]);
                n.text = "0 Waiting\n27 Processing\n55 Waiting".into();
                n.color = Some(3);
            });
            b.e(Directed, a, u, "data ready");
        }
    }
}
