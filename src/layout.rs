//! Automatic layout: a compact layered (Sugiyama-style) layout.
use crate::model::*;
use crate::render::prepare;
use std::collections::HashMap;

pub fn auto_layout(d: &mut Diagram) {
    prepare(d);
    match d.dtype {
        DT::Sequence => sequence_layout(d),
        DT::Timing => {
            let mut y = 60.0;
            let mut idx: Vec<usize> = (0..d.nodes.len()).collect();
            idx.sort_by(|&a, &b| d.nodes[a].y.partial_cmp(&d.nodes[b].y).unwrap());
            for i in idx {
                d.nodes[i].x = 60.0;
                d.nodes[i].y = y;
                y += d.nodes[i].h + 30.0;
            }
        }
        _ => layered(d),
    }
}

fn sequence_layout(d: &mut Diagram) {
    let mut lls: Vec<usize> = (0..d.nodes.len()).filter(|&i| d.nodes[i].kind.is_lifeline()).collect();
    lls.sort_by(|&a, &b| d.nodes[a].x.partial_cmp(&d.nodes[b].x).unwrap());
    let mut cursor = 60.0;
    for i in lls {
        let (cx, dx) = {
            let n = &d.nodes[i];
            (n.cx(), cursor - n.x)
        };
        let dy = 40.0 - d.nodes[i].y;
        for m in d.nodes.iter_mut() {
            if m.kind == NK::Activation && (m.cx() - cx).abs() < 4.0 {
                m.x += dx;
            }
        }
        let n = &mut d.nodes[i];
        n.x += dx;
        n.y += dy;
        n.h -= dy;
        cursor += n.w.max(110.0) + 100.0;
    }
}

fn layered(d: &mut Diagram) {
    let lr = d.dtype == DT::UseCase;
    let lanes: Vec<usize> = (0..d.nodes.len()).filter(|&i| d.nodes[i].kind == NK::Swimlane).collect();

    // remember container membership before moving anything
    let conts: Vec<(usize, Vec<usize>)> = (0..d.nodes.len())
        .filter(|&i| d.nodes[i].kind.container() && d.nodes[i].kind != NK::Swimlane && d.nodes[i].kind != NK::Fragment)
        .map(|i| {
            let kids = (0..d.nodes.len()).filter(|&j| j != i && d.nodes[j].inside(&d.nodes[i])).collect();
            (i, kids)
        })
        .collect();
    // lane of every node (by centre x)
    let lane_of: HashMap<usize, usize> = (0..d.nodes.len())
        .filter_map(|j| {
            let n = &d.nodes[j];
            if n.kind.container() {
                return None;
            }
            lanes
                .iter()
                .position(|&l| {
                    let l = &d.nodes[l];
                    n.cx() >= l.x && n.cx() <= l.x + l.w
                })
                .map(|li| (j, li))
        })
        .collect();

    let ids: Vec<usize> = (0..d.nodes.len()).filter(|&i| !d.nodes[i].kind.container()).collect();
    if ids.is_empty() {
        return;
    }
    let local: HashMap<u64, usize> = ids.iter().enumerate().map(|(k, &i)| (d.nodes[i].id, k)).collect();
    let n = ids.len();
    let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
    let mut indeg = vec![0usize; n];
    for e in &d.edges {
        let (Some(&a), Some(&b)) = (local.get(&e.from), local.get(&e.to)) else { continue };
        if a == b {
            continue;
        }
        let (u, v) = match e.kind {
            EK::Generalization | EK::Realization | EK::Extension => (b, a),
            _ => (a, b),
        };
        if !adj[u].contains(&v) {
            adj[u].push(v);
            indeg[v] += 1;
        }
    }

    // DFS ordering, ignoring back edges
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&k| {
        let kind = d.nodes[ids[k]].kind;
        (kind != NK::Initial && kind != NK::Actor, indeg[k] > 0)
    });
    let mut state = vec![0u8; n];
    let mut post = vec![];
    let mut fwd: Vec<Vec<usize>> = vec![vec![]; n];
    fn dfs(u: usize, adj: &[Vec<usize>], st: &mut [u8], post: &mut Vec<usize>, fwd: &mut [Vec<usize>]) {
        st[u] = 1;
        for &v in &adj[u] {
            if st[v] == 1 {
                continue; // back edge
            }
            fwd[u].push(v);
            if st[v] == 0 {
                dfs(v, adj, st, post, fwd);
            }
        }
        st[u] = 2;
        post.push(u);
    }
    for &s in &order {
        if state[s] == 0 {
            dfs(s, &adj, &mut state, &mut post, &mut fwd);
        }
    }
    post.reverse(); // topological order
    let mut rank = vec![0usize; n];
    for &u in &post {
        for &v in &fwd[u] {
            rank[v] = rank[v].max(rank[u] + 1);
        }
    }
    // pull single-parent leaves (e.g. actors) next to their neighbour in LR use-case layout
    let max_r = *rank.iter().max().unwrap_or(&0);
    let mut layers: Vec<Vec<usize>> = vec![vec![]; max_r + 1];
    for k in 0..n {
        layers[rank[k]].push(k);
    }
    let pos_key = |k: usize| {
        let nd = &d.nodes[ids[k]];
        if lr {
            nd.y
        } else {
            nd.x
        }
    };
    for l in layers.iter_mut() {
        l.sort_by(|&a, &b| pos_key(a).partial_cmp(&pos_key(b)).unwrap());
    }
    // barycentre sweeps
    let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
    for u in 0..n {
        for &v in &fwd[u] {
            preds[v].push(u);
        }
    }
    for _ in 0..4 {
        let mut pos = vec![0.0; n];
        for l in &layers {
            for (i, &k) in l.iter().enumerate() {
                pos[k] = i as f64;
            }
        }
        for r in 1..layers.len() {
            let mut l = layers[r].clone();
            l.sort_by(|&a, &b| {
                let ba = bary(&preds[a], &pos).unwrap_or(pos[a]);
                let bb = bary(&preds[b], &pos).unwrap_or(pos[b]);
                ba.partial_cmp(&bb).unwrap()
            });
            for (i, &k) in l.iter().enumerate() {
                pos[k] = i as f64;
            }
            layers[r] = l;
        }
        for r in (0..layers.len().saturating_sub(1)).rev() {
            let mut l = layers[r].clone();
            l.sort_by(|&a, &b| {
                let ba = bary(&fwd[a], &pos).unwrap_or(pos[a]);
                let bb = bary(&fwd[b], &pos).unwrap_or(pos[b]);
                ba.partial_cmp(&bb).unwrap()
            });
            for (i, &k) in l.iter().enumerate() {
                pos[k] = i as f64;
            }
            layers[r] = l;
        }
    }

    let (gap_main, gap_cross) = if lr { (140.0, 40.0) } else { (70.0, 50.0) };

    if !lanes.is_empty() && !lr {
        lane_layout(d, &ids, &layers, &lanes, &lane_of, gap_main);
        return;
    }

    // place layers
    let mut main = 80.0;
    let max_cross: f64 = layers
        .iter()
        .map(|l| {
            l.iter().map(|&k| if lr { d.nodes[ids[k]].h } else { d.nodes[ids[k]].w }).sum::<f64>()
                + gap_cross * (l.len().saturating_sub(1)) as f64
        })
        .fold(0.0, f64::max);
    for l in &layers {
        let thick = l.iter().map(|&k| if lr { d.nodes[ids[k]].w } else { d.nodes[ids[k]].h }).fold(0.0, f64::max);
        let total: f64 = l.iter().map(|&k| if lr { d.nodes[ids[k]].h } else { d.nodes[ids[k]].w }).sum::<f64>()
            + gap_cross * (l.len().saturating_sub(1)) as f64;
        let mut c = 80.0 + (max_cross - total) / 2.0;
        for &k in l {
            let nd = &mut d.nodes[ids[k]];
            if lr {
                nd.x = (main + (thick - nd.w) / 2.0).round();
                nd.y = c.round();
                c += nd.h + gap_cross;
            } else {
                nd.y = main.round();
                nd.x = c.round();
                c += nd.w + gap_cross;
            }
        }
        main += thick + gap_main;
    }

    // refit containers around their children (smallest first)
    let mut conts = conts;
    conts.sort_by(|a, b| {
        let (na, nb) = (&d.nodes[a.0], &d.nodes[b.0]);
        (na.w * na.h).partial_cmp(&(nb.w * nb.h)).unwrap()
    });
    for (ci, kids) in conts {
        if kids.is_empty() {
            continue;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &k in &kids {
            let m = &d.nodes[k];
            x0 = x0.min(m.x);
            y0 = y0.min(m.y);
            x1 = x1.max(m.x + m.w);
            y1 = y1.max(m.y + m.h);
        }
        let c = &mut d.nodes[ci];
        c.x = x0 - 30.0;
        c.y = y0 - 50.0;
        c.w = x1 - x0 + 60.0;
        c.h = y1 - y0 + 80.0;
    }
}

fn bary(list: &[usize], pos: &[f64]) -> Option<f64> {
    if list.is_empty() {
        None
    } else {
        Some(list.iter().map(|&k| pos[k]).sum::<f64>() / list.len() as f64)
    }
}

/// Activity diagrams with swimlanes: ranks go down, lanes stay as columns.
fn lane_layout(
    d: &mut Diagram,
    ids: &[usize],
    layers: &[Vec<usize>],
    lanes: &[usize],
    lane_of: &HashMap<usize, usize>,
    gap_y: f64,
) {
    let mut lanes_sorted: Vec<usize> = lanes.to_vec();
    lanes_sorted.sort_by(|&a, &b| d.nodes[a].x.partial_cmp(&d.nodes[b].x).unwrap());
    let lane_rank: HashMap<usize, usize> = lanes.iter().enumerate().map(|(li, &l)| (li, lanes_sorted.iter().position(|&x| x == l).unwrap())).collect();
    let nl = lanes.len();
    // width of each lane column
    let mut widths = vec![200.0f64; nl];
    for l in layers {
        let mut per = vec![0.0f64; nl];
        for &k in l {
            let li = lane_of.get(&ids[k]).map(|x| lane_rank[x]).unwrap_or(0);
            per[li] += d.nodes[ids[k]].w + 40.0;
        }
        for i in 0..nl {
            widths[i] = widths[i].max(per[i] + 40.0);
        }
    }
    let mut lx = vec![0.0; nl];
    let mut x = 60.0;
    for i in 0..nl {
        lx[i] = x;
        x += widths[i];
    }
    let mut y = 60.0 + 34.0 + 30.0;
    for l in layers {
        let thick = l.iter().map(|&k| d.nodes[ids[k]].h).fold(0.0, f64::max);
        for li in 0..nl {
            let members: Vec<usize> = l
                .iter()
                .copied()
                .filter(|&k| lane_of.get(&ids[k]).map(|x| lane_rank[x]).unwrap_or(0) == li)
                .collect();
            let total: f64 = members.iter().map(|&k| d.nodes[ids[k]].w).sum::<f64>() + 40.0 * (members.len().saturating_sub(1)) as f64;
            let mut cx = lx[li] + (widths[li] - total) / 2.0;
            for k in members {
                let nd = &mut d.nodes[ids[k]];
                nd.x = cx.round();
                nd.y = (y + (thick - nd.h) / 2.0).round();
                cx += nd.w + 40.0;
            }
        }
        y += thick + gap_y;
    }
    for (rank, &l) in lanes_sorted.iter().enumerate() {
        let n = &mut d.nodes[l];
        n.x = lx[rank];
        n.y = 60.0;
        n.w = widths[rank];
        n.h = y - 60.0;
    }
}
