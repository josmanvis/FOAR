//! FOAR compiler: .foar source -> JSON program, compact AOT ES module with
//! direct DOM factory codegen + source maps, WebComponent / React wrappers,
//! Canvas 2D renderer, TypeScript `.d.ts` typegen, and Mermaid FSM graphs.
//! Builds natively and for wasm32.
pub mod a11y;
pub mod ast;
pub mod codegen;
pub mod css;
pub mod diagnostics;
pub mod fmt;
pub mod fsm;
pub mod i18n;
pub mod lexer;
#[cfg(not(target_arch = "wasm32"))]
pub mod lsp;
pub mod parser;
pub mod project;
#[cfg(not(target_arch = "wasm32"))]
pub mod test_runner;
pub mod transpile;
pub mod typecheck;
pub mod typegen;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use diagnostics::{Diagnostic, Severity};
pub use parser::CompileError;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn compile(src: &str) -> Result<ast::Program, CompileError> {
    parser::Parser::new(src)?.parse_program()
}

pub fn compile_with_warnings(src: &str) -> Result<(ast::Program, Vec<Diagnostic>), CompileError> {
    parser::Parser::new(src)?.parse_program_with_warnings()
}

/// Program JSON, or `{"error":{"message","line","col"}}`.
pub fn compile_to_json(src: &str, pretty: bool) -> String {
    match compile(src) {
        Ok(p) => {
            if pretty {
                serde_json::to_string_pretty(&p).unwrap()
            } else {
                serde_json::to_string(&p).unwrap()
            }
        }
        Err(e) => serde_json::json!({ "error": e }).to_string(),
    }
}

/// An ES module that mounts, hydrates, or server-renders the program with the runtime.
pub fn compile_to_js_module(src: &str, runtime_path: &str) -> Result<String, CompileError> {
    Ok(program_to_js_module(&compile(src)?, runtime_path))
}

fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn lookup_decl(name: &str, local: &str, vars: &str, globals: &str) -> String {
    let q = json(name);
    format!(
        "const {name} = ({local} != null && {q} in {local}) ? {local}.{name} : (({vars} != null && {q} in {vars}) ? {vars}.{name} : {globals}.{name});",
    )
}

fn expression_fn(expr: &str) -> String {
    let declared = transpile::declared_js_bindings(expr);
    let decls = transpile::free_js_identifiers(expr)
        .into_iter()
        .filter(|n| !declared.contains(n))
        .map(|n| lookup_decl(&n, "$l", "$v", "$g"))
        .collect::<Vec<_>>()
        .join("\n");
    if decls.is_empty() {
        format!("($v, $l, $g) => ({expr})")
    } else {
        format!("($v, $l, $g) => {{\n{decls}\nreturn ({expr});\n}}")
    }
}

fn effect_key(js_body: &str, params: &[ast::Param], stores: &[String], props: &[String]) -> String {
    format!(
        "{}|{}|{}|{}",
        stores.join(","),
        props.join(","),
        params.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(","),
        js_body
    )
}

fn effect_fn(js_body: &str, params: &[ast::Param], stores: &[String], props: &[String]) -> String {
    let declared = transpile::declared_js_bindings(js_body);
    let mut outer = std::collections::BTreeSet::new();
    let mut setup = Vec::new();
    for name in stores {
        outer.insert(name.clone());
        setup.push(format!("let {name} = $scope.{name};"));
    }
    for name in props {
        if outer.insert(name.clone()) {
            setup.push(format!("const {name} = $scope.{name};"));
        }
    }
    for (i, p) in params.iter().enumerate() {
        if outer.insert(p.name.clone()) {
            setup.push(format!("const {} = $args[{}];", p.name, i));
        }
    }
    for (i, name) in ["__transition", "__emit", "__asyncTransition"].iter().enumerate() {
        outer.insert((*name).to_string());
        setup.push(format!("const {name} = $helpers[{i}];"));
    }
    outer.insert("__spawn".to_string());
    let ret_stores = stores.join(",");
    setup.push(format!(
        "const __spawn = (p, ok, err) => $helpers[3](p, ok ? (v) => {{ ok(v); return [{ret_stores}]; }} : null, err ? (e) => {{ err(e); return [{ret_stores}]; }} : null);"
    ));
    for name in transpile::free_js_identifiers(js_body) {
        if !outer.contains(&name) && !declared.contains(&name) {
            setup.push(format!("const {name} = $g.{name};"));
        }
    }
    format!(
        "($scope, $args, $helpers, $g) => {{\n{}\n(() => {{\n{}\n}})();\nreturn [{}];\n}}",
        setup.join("\n"),
        js_body,
        stores.join(",")
    )
}

fn function_fn(f: &ast::FnDecl) -> String {
    let declared = transpile::declared_js_bindings(&f.js_body);
    let params: std::collections::BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let mut setup = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| format!("const {} = $args[{}];", p.name, i))
        .collect::<Vec<_>>();
    for name in transpile::free_js_identifiers(&f.js_body) {
        if !params.contains(&name) && !declared.contains(&name) {
            setup.push(format!("const {name} = $f.{name} !== undefined ? $f.{name} : $g.{name};"));
        }
    }
    format!("($args, $g, $f) => {{\n{}\n{}\n}}", setup.join("\n"), f.js_body)
}

fn collect_element_expressions(el: &ast::UiElement, out: &mut std::collections::BTreeSet<String>) {
    out.extend(el.args.iter().cloned());
    out.extend(el.named_args.values().filter_map(|v| v.as_str().map(str::to_string)));
    if let Some(expr) = &el.list_expr {
        out.insert(expr.clone());
    }
    if let Some(m) = &el.morph_id {
        out.insert(m.clone());
    }
    if let Some(style) = &el.style {
        out.extend(style.dynamic.iter().map(|d| d.expr.clone()));
    }
    for v in el.events.values() {
        if let Some(obj) = v.as_object() {
            if let Some(args) = obj.get("args").and_then(|a| a.as_array()) {
                for a in args {
                    if let Some(s) = a.as_str() {
                        out.insert(s.to_string());
                    }
                }
            }
            if let Some(inline) = obj.get("inline").and_then(|s| s.as_str()) {
                out.insert(inline.to_string());
            }
        }
    }
    for child in &el.children {
        collect_element_expressions(child, out);
    }
    if let Some(children) = &el.else_children {
        for child in children {
            collect_element_expressions(child, out);
        }
    }
    if let Some(arms) = &el.arms {
        for arm in arms {
            out.insert(arm.test.clone());
            for child in &arm.children {
                collect_element_expressions(child, out);
            }
        }
    }
}

fn add_effect(
    map: &mut std::collections::BTreeMap<String, String>,
    js_body: &str,
    params: &[ast::Param],
    stores: &[String],
    props: &[String],
) {
    map.entry(effect_key(js_body, params, stores, props))
        .or_insert_with(|| effect_fn(js_body, params, stores, props));
}

fn precompiled_module_parts(p: &ast::Program) -> (String, String, String) {
    let mut expressions = std::collections::BTreeSet::new();
    let mut effects = std::collections::BTreeMap::new();
    for ctx in &p.contexts {
        expressions.extend(ctx.stores.iter().map(|s| s.init_expr.clone()));
        expressions.extend(ctx.derived.iter().map(|d| d.expr.clone()));
        let stores = ctx.stores.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let props = ctx.derived.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
        for eff in &ctx.effects {
            add_effect(&mut effects, &eff.js_body, &eff.params, &stores, &props);
        }
        for sub in &ctx.subscriptions {
            expressions.insert(sub.source_expr.clone());
            add_effect(&mut effects, &sub.body.js_body, &sub.body.params, &stores, &props);
        }
        for reg in &ctx.regions {
            for rs in &reg.states {
                for eff in &rs.effects {
                    add_effect(&mut effects, &eff.js_body, &eff.params, &stores, &props);
                }
                for b in [rs.on_enter.as_ref(), rs.on_exit.as_ref()].into_iter().flatten() {
                    add_effect(&mut effects, &b.js_body, &b.params, &stores, &props);
                }
            }
        }
    }
    for view in &p.views {
        expressions.extend(view.params.iter().filter_map(|p| p.default.clone()));
        expressions.extend(view.stores.iter().map(|s| s.init_expr.clone()));
        expressions.extend(view.derived.iter().map(|d| d.expr.clone()));
        if let Some(style) = &view.style {
            expressions.extend(style.dynamic.iter().map(|d| d.expr.clone()));
        }
        let stores = view.stores.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let base_props: Vec<String> = view
            .params
            .iter()
            .map(|p| p.name.clone())
            .chain(view.derived.iter().map(|d| d.name.clone()))
            .chain(view.regions.iter().map(|r| r.name.clone()))
            .collect();
        for state in &view.states {
            for el in &state.render {
                collect_element_expressions(el, &mut expressions);
            }
            if let Some(a11y) = &state.a11y {
                if let Some(lbl) = &a11y.label {
                    expressions.insert(lbl.clone());
                }
                if let Some(ann) = &a11y.announce {
                    expressions.insert(ann.clone());
                }
            }
            let mut props = base_props.clone();
            for sp in &state.params {
                if !props.contains(&sp.name) {
                    props.push(sp.name.clone());
                }
            }
            for eff in &state.effects {
                add_effect(&mut effects, &eff.js_body, &eff.params, &stores, &props);
            }
            for body in [state.on_enter.as_ref(), state.on_exit.as_ref(), state.on_error.as_ref(), state.on_unmount.as_ref()]
                .into_iter()
                .flatten()
            {
                add_effect(&mut effects, &body.js_body, &body.params, &stores, &props);
            }
            for kh in &state.key_handlers {
                add_effect(&mut effects, &kh.body.js_body, &kh.body.params, &stores, &props);
            }
            for sub in &state.subscriptions {
                expressions.insert(sub.source_expr.clone());
                add_effect(&mut effects, &sub.body.js_body, &sub.body.params, &stores, &props);
            }
        }
        for reg in &view.regions {
            for rs in &reg.states {
                for eff in &rs.effects {
                    add_effect(&mut effects, &eff.js_body, &eff.params, &stores, &base_props);
                }
                for b in [rs.on_enter.as_ref(), rs.on_exit.as_ref()].into_iter().flatten() {
                    add_effect(&mut effects, &b.js_body, &b.params, &stores, &base_props);
                }
            }
        }
        if let Some(body) = &view.on_unmount {
            add_effect(&mut effects, &body.js_body, &body.params, &stores, &base_props);
        }
    }
    let expr_src = expressions
        .into_iter()
        .map(|e| format!("{}: {}", json(&e), expression_fn(&e)))
        .collect::<Vec<_>>()
        .join(",\n");
    let effect_src = effects
        .into_iter()
        .map(|(k, v)| format!("{}: {}", json(&k), v))
        .collect::<Vec<_>>()
        .join(",\n");
    let fn_src = p
        .functions
        .iter()
        .map(|f| format!("{}: {}", json(&f.name), function_fn(f)))
        .collect::<Vec<_>>()
        .join(",\n");
    (expr_src, effect_src, fn_src)
}

pub fn program_to_js_module(p: &ast::Program, runtime_path: &str) -> String {
    let (expressions, effects, functions) = precompiled_module_parts(p);
    let factories = codegen::emit_direct_factories(p);
    let compact_json = codegen::compact_program_json(p);
    format!(
        "// Generated by foar {} — do not edit.\nimport {{ attachPrecompiled, createFoarRuntime, hydrate as hydrateRuntime, hydrateIslands as hydrateIslandsRuntime, renderToString as renderRuntimeToString, renderToStringAsync as renderRuntimeToStringAsync, renderToStream as renderRuntimeToStream, createI18n }} from {};\n\nexport {{ createI18n }};\n\nexport const program = {};\n\nattachPrecompiled(program, {{\n  expressions: {{\n{}\n  }},\n  effects: {{\n{}\n  }},\n  functions: {{\n{}\n  }},\n  factories: {{\n{}\n  }},\n}});\n\nexport function mount(container, callbacks = {{}}) {{\n  return createFoarRuntime(program, container, callbacks);\n}}\n\nexport function hydrate(container, callbacks = {{}}) {{\n  return hydrateRuntime(program, container, callbacks);\n}}\n\nexport function hydrateIslands(root, callbacks = {{}}) {{\n  return hydrateIslandsRuntime(root, program, callbacks);\n}}\n\nexport function renderToString(options = {{}}) {{\n  return renderRuntimeToString(program, options);\n}}\n\nexport function renderToStringAsync(options = {{}}) {{\n  return renderRuntimeToStringAsync(program, options);\n}}\n\nexport function renderToStream(options = {{}}) {{\n  return renderRuntimeToStream(program, options);\n}}\n",
        version(),
        serde_json::to_string(runtime_path).unwrap(),
        compact_json,
        expressions,
        effects,
        functions,
        factories,
    )
}

/// Emit compiled ES module AND its VLQ Source Map v3 JSON.
pub fn program_to_js_module_with_map(
    p: &ast::Program,
    runtime_path: &str,
    source_name: &str,
    foar_src: Option<&str>,
) -> (String, String) {
    let js = program_to_js_module(p, runtime_path);
    let map = codegen::generate_sourcemap(&js, source_name, foar_src);
    (js, map)
}

#[cfg(test)]
mod module_tests {
    use super::*;

    /// Strings full of reserved words must still give a module that parses.
    #[test]
    fn reserved_words_in_strings_are_never_declared() {
        let words = "enum implements interface package private protected public arguments eval static yield await let";
        let src = format!(
            "view App {{ state S {{ render {{ Text(\"{0}\") Button(\"b\") -> on_click(Go) }} effect Go() {{ let m = \"{0}\"; }} }} }}",
            words
        );
        let js = compile_to_js_module(&src, "./foar-runtime.js").unwrap();
        for w in words.split(' ') {
            assert!(!js.contains(&format!("const {} =", w)), "declared `{}`", w);
            assert!(!js.contains(&format!("let {} =", w)), "declared `{}`", w);
        }
    }

    #[test]
    fn fsm_verification_warnings_and_mermaid() {
        let src = r#"
            view Flow {
                animate Idle -> Dead { crossfade; }
                initial state Idle {
                    render { Button("Go") -> on_click(Start) }
                    effect Start() { transition Done; }
                    effect Unused() { transition Idle; }
                }
                terminal state Done {
                    render { Text("Finished") }
                }
                state Dead {
                    render { Text("Never reached") }
                }
                state Trap {
                    render { Text("Stuck") }
                }
            }
        "#;
        let (p, warns) = compile_with_warnings(src).unwrap();
        let codes: Vec<&str> = warns.iter().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"W201"), "expected W201 unreachable state, got {:?}", codes);
        assert!(codes.contains(&"W202"), "expected W202 trap state, got {:?}", codes);
        assert!(codes.contains(&"W203"), "expected W203 orphan effect, got {:?}", codes);
        assert!(codes.contains(&"W306"), "expected W306 dead animate, got {:?}", codes);
        let (graphs, _) = fsm::verify_program(src, &p);
        let mmd = fsm::to_mermaid(&graphs);
        assert!(mmd.contains("stateDiagram-v2") && mmd.contains("[*] --> Idle") && mmd.contains("Idle --> Done: Start") && mmd.contains("Done --> [*]"), "{}", mmd);

        // Multiple `initial` states -> compile error E204
        let bad = compile("view V { initial state A { render { Text(\"a\") } } initial state B { render { Text(\"b\") } } }").unwrap_err();
        assert!(bad.message.contains("E204") || bad.message.contains("initial"), "{}", bad.message);
    }

    #[test]
    fn typed_state_payloads_spawn_regions_and_subscriptions() {
        let src = r#"
            extern async fn fetch_user(id: String) -> String;
            view Profile {
                store ticks: i32 = 0;
                region Audio {
                    initial state Muted {
                        effect Toggle() { transition Live; }
                    }
                    state Live {
                        effect Toggle() { transition Muted; }
                    }
                }
                initial state Idle {
                    on_interval(1000) {
                        ticks += 1;
                    }
                    subscribe "events" { msg =>
                        ticks += 1;
                    }
                    render {
                        Button("Load") -> on_click(Load("u1"))
                        Button("Mic") -> on_click(Audio.Toggle)
                        Text("{Audio.state}")
                    }
                    effect Load(id: String) {
                        spawn fetch_user(id) {
                            Ok(name) => transition Ready(name, 42),
                            Err(msg) => transition Failed(msg),
                        }
                    }
                }
                state Ready(user: String, score: i32) {
                    a11y {
                        announce: "Loaded {user}";
                        live: polite;
                    }
                    render {
                        Text("{user}: {score}")
                        Button("Reset") -> on_click(Reset)
                    }
                    effect Reset() {
                        transition Audio.Muted;
                        transition Idle;
                    }
                }
                state Failed(err: String) {
                    render { Text(err) }
                }
            }
        "#;
        let (p, _warns) = compile_with_warnings(src).unwrap();
        assert_eq!(p.views[0].regions.len(), 1);
        assert_eq!(p.views[0].states[1].params.len(), 2);
        assert_eq!(p.views[0].states[0].subscriptions.len(), 2);
        assert!(p.views[0].states[0].effects[0].js_body.contains("__spawn("));
        assert!(p.views[0].states[1].effects[0].js_body.contains("__transition(\"Audio.Muted\""));

        // Wrong payload arity rejected
        let bad_arity = src.replace("transition Ready(name, 42)", "transition Ready(name)");
        let e = compile(&bad_arity).unwrap_err();
        assert!(e.message.contains("expects 2") || e.message.contains("payload"), "{}", e.message);
    }

    #[test]
    fn strict_types_reserved_words_builtins_css_dedup_and_wcag() {
        // Unknown type rejected
        let e = compile("view V { store x: NonExistentType = 1; state S { render { Text(\"x\") } } }").unwrap_err();
        assert!(e.message.contains("Unknown type 'NonExistentType'"), "{}", e.message);

        // Reserved JS keyword prop rejected
        let e = compile("view V(class: String) { state S { render { Text(\"x\") } } }").unwrap_err();
        assert!(e.message.contains("reserved"), "{}", e.message);

        // `slot` prop name rejected
        let e = compile("view V(slot: String) { state S { render { Text(\"x\") } } }").unwrap_err();
        assert!(e.message.contains("slot"), "{}", e.message);

        // Unknown named attr on built-in rejected with suggestion
        let e = compile("view V { state S { render { Input(valu: \"a\", label: \"x\") } } }").unwrap_err();
        assert!(e.message.contains("Unknown attribute 'valu'"), "{}", e.message);

        // Static CSS dedup + WCAG warnings (contrast W302, outline:none W303, infinite anim W304, heading skip W305)
        let wcag_src = r#"
            view Page {
                state S {
                    render {
                        Heading(1, "Title")
                        Heading(3, "Skipped H2")
                        Text("A").style({ color: #cccccc; background: #ffffff; })
                        Text("B").style({ color: #cccccc; background: #ffffff; })
                        Button("Click").style({ outline: none; animation: spin 1s infinite; })
                    }
                }
            }
        "#;
        let (p, warns) = compile_with_warnings(wcag_src).unwrap();
        let codes: Vec<&str> = warns.iter().map(|w| w.code.as_str()).collect();
        assert!(codes.contains(&"W302"), "expected W302 contrast warning, got {:?}", codes);
        assert!(codes.contains(&"W303"), "expected W303 outline warning, got {:?}", codes);
        assert!(codes.contains(&"W304"), "expected W304 reduced-motion warning, got {:?}", codes);
        assert!(codes.contains(&"W305"), "expected W305 heading skip warning, got {:?}", codes);
        // Two identical .style blocks share the exact same deduplicated CSS class!
        let cls_a = p.views[0].states[0].render[2].style.as_ref().unwrap().cls.as_deref();
        let cls_b = p.views[0].states[0].render[3].style.as_ref().unwrap().cls.as_deref();
        assert_eq!(cls_a, cls_b);

        // Modal trap (E301) and unknown #ref focus target (E302)
        let e_trap = compile("view M { state Open { a11y { modal: true; } render { Text(\"x\") } } }").unwrap_err();
        assert!(e_trap.message.contains("E301"), "{}", e_trap.message);
        let e_ref = compile("view M { state Open { a11y { focus: #missing; } render { Text(\"x\") } } }").unwrap_err();
        assert!(e_ref.message.contains("E302"), "{}", e_ref.message);
    }

    #[test]
    fn inline_svg_button_children_multi_target_codegen_and_typegen() {
        let src = r#"
            data User { id: String, name: String }
            enum Status { Idle, Active(String) }
            extern async fn load_user(id: String) -> User;
            view Line(label: String) {
                state S { render { Span(label) } }
            }
            view App(title: String = "Demo") {
                state Ready {
                    render {
                        Header {
                            Button(type: "submit", label: "Send") {
                                Svg(view_box: "0 0 24 24", width: 16, height: 16, aria: { hidden: true }) {
                                    Path(d: "M0 0 L24 24", stroke: "currentColor")
                                    Circle(cx: 12, cy: 12, r: 5)
                                    Line(x1: 0, y1: 0, x2: 24, y2: 24)
                                }
                                Span("Send")
                            } -> on_click(Go)
                            Line(label: title)
                        }
                    }
                    effect Go() { emit submitted(title); }
                }
            }
            test "renders demo" {
                let app = mount();
                assert_text(app, "Send");
            }
        "#;
        let p = compile(src).unwrap();
        assert_eq!(p.tests.len(), 1);
        let dts = typegen::generate_dts(&p);
        assert!(dts.contains("export interface User") && dts.contains("load_user(id: string): Promise<User>") && dts.contains("export type Status"), "{}", dts);

        let wc = codegen::program_to_webcomponent_module(&p, "./foar-runtime.js", Some("x-demo"));
        assert!(wc.contains("customElements.define(\"x-demo\"") && wc.contains("observedAttributes"), "{}", wc);

        let react = codegen::program_to_react_module(&p, "./foar-runtime.js");
        assert!(react.contains("import React") && react.contains("data-foar-react-host"), "{}", react);

        let canvas = codegen::program_to_canvas_module(&p);
        assert!(canvas.contains("mountCanvas") && canvas.contains("getContext('2d')"), "{}", canvas);

        let (js, map) = program_to_js_module_with_map(&p, "./foar-runtime.js", "app.foar", Some(src));
        assert!(js.contains("factories:") && map.contains("\"version\":3") && map.contains("\"sources\":[\"app.foar\"]"));

        let harness = test_runner::build_test_harness(&p, "./foar-runtime.js");
        assert!(harness.contains("renders demo") && harness.contains("createMiniDoc"));
    }
}
