//! Compile-time State-Machine Graph Verifier and Mermaid Diagram Exporter (`foar graph`).
//!
//! Verifies every `view` (and its parallel `region`s) at compile time:
//! - `E203` — Multiple `initial state` declarations in the same view/region
//! - `E204` — View has no `state` declarations
//! - `W201` — Unreachable state (no transition path from initial state via BFS)
//! - `W202` — Dead-end / trap state (non-terminal state with no outgoing transitions in multi-state views)
//! - `W203` — Orphan effect (declared in a state but never wired in `render`, `a11y.escape`, `on_key`, or lifecycle hooks)
//! - `W306` — Dead `animate From -> To` edge (no transition exists from `From` to `To`) or single-use orphan `.morph(id)`
use crate::ast::{Program, RegionDecl, StateDecl, UiElement, ViewDecl};
use crate::diagnostics::Diagnostic;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TransitionEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    #[serde(rename = "async")]
    pub is_async: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateNodeInfo {
    pub name: String,
    pub params: Vec<(String, String)>,
    #[serde(rename = "isTerminal")]
    pub is_terminal: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewFsmGraph {
    #[serde(rename = "viewName")]
    pub view_name: String,
    #[serde(rename = "initialState")]
    pub initial_state: Option<String>,
    pub states: Vec<StateNodeInfo>,
    pub edges: Vec<TransitionEdge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<ViewFsmGraph>,
}

/// Extract graphs and run compile-time FSM graph verification across an entire Program.
pub fn verify_program(src: &str, program: &Program) -> (Vec<ViewFsmGraph>, Vec<Diagnostic>) {
    let mut graphs = Vec::new();
    let mut diags = Vec::new();

    for view in &program.views {
        let g = verify_view(src, view, &mut diags);
        graphs.push(g);
    }

    (graphs, diags)
}

fn find_decl_offset_from(src: &str, start: usize, keyword: &str, name: &str) -> usize {
    let pat = format!("{} {}", keyword, name);
    let hay = src.get(start..).unwrap_or("");
    hay.find(&pat)
        .map(|i| start + i)
        .or_else(|| src.find(&pat))
        .unwrap_or(start)
}

fn find_decl_offset(src: &str, keyword: &str, name: &str) -> usize {
    find_decl_offset_from(src, 0, keyword, name)
}

fn verify_view(src: &str, view: &ViewDecl, diags: &mut Vec<Diagnostic>) -> ViewFsmGraph {
    let view_off = find_decl_offset(src, "view", &view.name);
    if view.states.is_empty() {
        diags.push(Diagnostic::error(
            src,
            view_off,
            view.name.len(),
            "E204",
            format!("view '{}' must define at least one state", view.name),
        ));
        return ViewFsmGraph {
            view_name: view.name.clone(),
            initial_state: None,
            states: Vec::new(),
            edges: Vec::new(),
            regions: Vec::new(),
        };
    }

    let explicit_initials: Vec<&StateDecl> = view.states.iter().filter(|s| s.is_initial).collect();
    if explicit_initials.len() > 1 {
        for dup in explicit_initials.iter().skip(1) {
            let off = find_decl_offset_from(src, view_off, "state", &dup.name);
            diags.push(Diagnostic::error(
                src,
                off,
                dup.name.len(),
                "E203",
                format!("view '{}' declares multiple initial states (duplicate '{}')", view.name, dup.name),
            ));
        }
    }

    let initial_state = view
        .initial_state
        .clone()
        .or_else(|| explicit_initials.first().map(|s| s.name.clone()))
        .unwrap_or_else(|| view.states[0].name.clone());

    let state_infos: Vec<StateNodeInfo> = view
        .states
        .iter()
        .map(|s| StateNodeInfo {
            name: s.name.clone(),
            params: s.params.iter().map(|p| (p.name.clone(), p.param_type.clone())).collect(),
            is_terminal: s.is_terminal,
        })
        .collect();

    let mut edges: Vec<TransitionEdge> = Vec::new();
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    let mut morph_states: HashMap<String, HashSet<String>> = HashMap::new();

    for st in &view.states {
        let mut bound_effects: HashSet<String> = HashSet::new();
        if let Some(a11y) = &st.a11y {
            if let Some(esc) = &a11y.escape {
                bound_effects.insert(esc.clone());
            }
        }
        collect_render_refs(&st.render, &st.name, &mut bound_effects, &mut morph_states);

        // Orphan effects (W203)
        let state_off = find_decl_offset_from(src, view_off, "state", &st.name);
        for eff in &st.effects {
            if !bound_effects.contains(&eff.name) {
                let off = find_decl_offset_from(src, state_off, "effect", &eff.name);
                diags.push(
                    Diagnostic::warning(
                        src,
                        off,
                        eff.name.len(),
                        "W203",
                        format!("effect '{}' in state '{}.{}' is never bound in render", eff.name, view.name, st.name),
                    )
                    .with_hint("wire it with `-> on_<event>(...)` or remove the unused effect"),
                );
            }
            for tr in &eff.transitions {
                if !tr.target.contains('.') {
                    edges.push(TransitionEdge {
                        from: st.name.clone(),
                        to: tr.target.clone(),
                        label: eff.name.clone(),
                        is_async: tr.is_async,
                    });
                    adj.entry(st.name.clone()).or_default().push(tr.target.clone());
                }
            }
        }

        // Lifecycle hooks, hotkeys, and subscriptions transitions
        let hook_sources: Vec<(&str, &Vec<crate::ast::Transition>)> = [
            st.on_enter.as_ref().map(|b| ("on_enter", &b.transitions)),
            st.on_exit.as_ref().map(|b| ("on_exit", &b.transitions)),
            st.on_error.as_ref().map(|b| ("on_error", &b.transitions)),
            st.on_unmount.as_ref().map(|b| ("on_unmount", &b.transitions)),
        ]
        .into_iter()
        .flatten()
        .collect();

        for (lbl, trs) in hook_sources {
            for tr in trs {
                if !tr.target.contains('.') {
                    edges.push(TransitionEdge {
                        from: st.name.clone(),
                        to: tr.target.clone(),
                        label: lbl.to_string(),
                        is_async: tr.is_async,
                    });
                    adj.entry(st.name.clone()).or_default().push(tr.target.clone());
                }
            }
        }
        for kh in &st.key_handlers {
            for tr in &kh.body.transitions {
                if !tr.target.contains('.') {
                    edges.push(TransitionEdge {
                        from: st.name.clone(),
                        to: tr.target.clone(),
                        label: format!("key({})", kh.combo),
                        is_async: tr.is_async,
                    });
                    adj.entry(st.name.clone()).or_default().push(tr.target.clone());
                }
            }
        }
        for sub in &st.subscriptions {
            for tr in &sub.body.transitions {
                if !tr.target.contains('.') {
                    edges.push(TransitionEdge {
                        from: st.name.clone(),
                        to: tr.target.clone(),
                        label: sub.kind.clone(),
                        is_async: tr.is_async,
                    });
                    adj.entry(st.name.clone()).or_default().push(tr.target.clone());
                }
            }
        }
    }

    // BFS reachability from initial_state (W201)
    let mut visited: HashSet<String> = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(initial_state.clone());
    queue.push_back(initial_state.clone());
    while let Some(cur) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&cur) {
            for nxt in neighbors {
                if visited.insert(nxt.clone()) {
                    queue.push_back(nxt.clone());
                }
            }
        }
    }

    for st in &view.states {
        if !visited.contains(&st.name) {
            let off = find_decl_offset_from(src, view_off, "state", &st.name);
            diags.push(
                Diagnostic::warning(
                    src,
                    off,
                    st.name.len(),
                    "W201",
                    format!("unreachable state '{}' in view '{}'", st.name, view.name),
                )
                .with_hint(format!(
                    "no transition path reaches '{}' from initial state '{}'",
                    st.name, initial_state
                )),
            );
        }
    }

    // Trap / dead-end states (W202) in multi-state views
    if view.states.len() > 1 {
        for st in &view.states {
            if st.is_terminal {
                continue;
            }
            let has_outgoing = edges.iter().any(|e| e.from == st.name && e.to != st.name);
            if !has_outgoing {
                let off = find_decl_offset_from(src, view_off, "state", &st.name);
                diags.push(
                    Diagnostic::warning(
                        src,
                        off,
                        st.name.len(),
                        "W202",
                        format!("dead-end trap state '{}' in view '{}' has no outgoing transitions", st.name, view.name),
                    )
                    .with_hint(format!("add a `transition` out of '{}' or mark it `terminal state {}`", st.name, st.name)),
                );
            }
        }
    }

    // Dead `animate From -> To` edges (W306)
    for anim in &view.animations {
        if anim.from != "*" && anim.to != "*" {
            let edge_exists = edges.iter().any(|e| e.from == anim.from && e.to == anim.to);
            if !edge_exists {
                let off = find_decl_offset_from(src, view_off, "animate", &anim.from);
                diags.push(
                    Diagnostic::warning(
                        src,
                        off,
                        anim.from.len(),
                        "W306",
                        format!("animate rule `{} -> {}` in view '{}' matches no transition edge", anim.from, anim.to, view.name),
                    )
                    .with_hint("add a transition between these states or remove the unused animate rule"),
                );
            }
        }
    }

    // Orphan `.morph(id)` appearing in only one state of a multi-state view (W306)
    if view.states.len() > 1 {
        for (mid, states_set) in &morph_states {
            if states_set.len() == 1 {
                let st_name = states_set.iter().next().unwrap();
                let off = src.find(mid).unwrap_or(view_off);
                diags.push(
                    Diagnostic::warning(
                        src,
                        off,
                        mid.len(),
                        "W306",
                        format!("orphan `.morph({})` in '{}.{}' appears in only one state", mid, view.name, st_name),
                    )
                    .with_hint("tag a matching element with the same morph ID in another state to animate between them"),
                );
            }
        }
    }

    // Verify parallel regions
    let mut region_graphs = Vec::new();
    for reg in &view.regions {
        region_graphs.push(verify_region(src, &view.name, reg, diags));
    }

    ViewFsmGraph {
        view_name: view.name.clone(),
        initial_state: Some(initial_state),
        states: state_infos,
        edges,
        regions: region_graphs,
    }
}

fn verify_region(src: &str, owner: &str, reg: &RegionDecl, diags: &mut Vec<Diagnostic>) -> ViewFsmGraph {
    let qualified = format!("{}.{}", owner, reg.name);
    let mut edges = Vec::new();
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    let state_infos: Vec<StateNodeInfo> = reg
        .states
        .iter()
        .map(|s| StateNodeInfo {
            name: s.name.clone(),
            params: s.params.iter().map(|p| (p.name.clone(), p.param_type.clone())).collect(),
            is_terminal: s.is_terminal,
        })
        .collect();

    for st in &reg.states {
        for eff in &st.effects {
            for tr in &eff.transitions {
                let to = tr.target.strip_prefix(&format!("{}.", reg.name)).unwrap_or(&tr.target).to_string();
                edges.push(TransitionEdge {
                    from: st.name.clone(),
                    to: to.clone(),
                    label: eff.name.clone(),
                    is_async: tr.is_async,
                });
                adj.entry(st.name.clone()).or_default().push(to);
            }
        }
    }

    // Reachability check on region states
    let mut visited = HashSet::new();
    let mut q = VecDeque::new();
    visited.insert(reg.initial_state.clone());
    q.push_back(reg.initial_state.clone());
    while let Some(cur) = q.pop_front() {
        if let Some(ns) = adj.get(&cur) {
            for n in ns {
                if visited.insert(n.clone()) {
                    q.push_back(n.clone());
                }
            }
        }
    }
    for st in &reg.states {
        if !visited.contains(&st.name) && !edges.is_empty() {
            let off = find_decl_offset(src, "state", &st.name);
            diags.push(Diagnostic::warning(
                src,
                off,
                st.name.len(),
                "W201",
                format!("unreachable state '{}' in region '{}'", st.name, qualified),
            ));
        }
    }

    ViewFsmGraph {
        view_name: qualified,
        initial_state: Some(reg.initial_state.clone()),
        states: state_infos,
        edges,
        regions: Vec::new(),
    }
}

fn collect_render_refs(
    els: &[UiElement],
    state_name: &str,
    bound: &mut HashSet<String>,
    morphs: &mut HashMap<String, HashSet<String>>,
) {
    for el in els {
        for v in el.events.values() {
            if let Some(h) = v.as_str() {
                if !h.contains('.') {
                    bound.insert(h.to_string());
                }
            } else if let Some(obj) = v.as_object() {
                if let Some(h) = obj.get("handler").and_then(|x| x.as_str()) {
                    if !h.contains('.') {
                        bound.insert(h.to_string());
                    }
                }
            }
        }
        if let Some(m) = &el.morph_id {
            morphs.entry(m.clone()).or_default().insert(state_name.to_string());
        }
        collect_render_refs(&el.children, state_name, bound, morphs);
        if let Some(ec) = &el.else_children {
            collect_render_refs(ec, state_name, bound, morphs);
        }
        if let Some(arms) = &el.arms {
            for arm in arms {
                collect_render_refs(&arm.children, state_name, bound, morphs);
            }
        }
    }
}

/// Export verified view state machines as Mermaid `stateDiagram-v2` diagrams.
pub fn to_mermaid(graphs: &[ViewFsmGraph]) -> String {
    let mut out = String::new();
    for (idx, g) in graphs.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        render_graph_mermaid(g, &mut out);
        for reg in &g.regions {
            out.push('\n');
            render_graph_mermaid(reg, &mut out);
        }
    }
    out
}

fn render_graph_mermaid(g: &ViewFsmGraph, out: &mut String) {
    out.push_str(&format!("%% View: {}\n", g.view_name));
    out.push_str("stateDiagram-v2\n");
    if let Some(init) = &g.initial_state {
        out.push_str(&format!("    [*] --> {}\n", init));
    }
    for st in &g.states {
        if !st.params.is_empty() {
            let sig: Vec<String> = st.params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
            out.push_str(&format!("    state \"{}({})\" as {}\n", st.name, sig.join(", "), st.name));
        }
        if st.is_terminal {
            out.push_str(&format!("    {} --> [*]\n", st.name));
        }
    }
    for edge in &g.edges {
        let lbl = if edge.is_async { format!("{} (async)", edge.label) } else { edge.label.clone() };
        out.push_str(&format!("    {} --> {}: {}\n", edge.from, edge.to, lbl));
    }
}
