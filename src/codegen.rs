//! Multi-target FOAR code generation:
//! - Compact AOT ES module (`--format js`) with direct compiled DOM factories & VLQ v3 Source Maps
//! - Standards-compliant Custom Element / Web Component wrapper (`--format webcomponent`)
//! - Zero-overhead React component wrapper (`--format react`)
//! - Self-contained Canvas 2D backend (`--target canvas`)
use crate::ast::{Program, UiElement};
use serde_json::{Map, Value as J};
use std::collections::BTreeSet;

/// Strip empty/null redundant fields from serialized `Program` JSON so `--format js`
/// bundles drop raw JSON size drastically while remaining 100% compatible with
/// `foar-runtime.js` (mount, hydrate, SSR, getSnapshot, devtools).
pub fn compact_program_json(p: &Program) -> String {
    let mut v = serde_json::to_value(p).unwrap();
    strip_empty_ast(&mut v);
    serde_json::to_string(&v).unwrap()
}

fn strip_empty_ast(v: &mut J) {
    match v {
        J::Object(map) => {
            // Remove redundant AST tag markers and empty optional fields that runtime defaults gracefully
            let is_ui = map.get("type").and_then(|t| t.as_str()) == Some("UIElement");
            if is_ui {
                map.remove("type");
                if map.get("args").and_then(|a| a.as_array()).is_some_and(|a| a.is_empty()) {
                    map.remove("args");
                }
                if map.get("namedArgs").and_then(|o| o.as_object()).is_some_and(|o| o.is_empty()) {
                    map.remove("namedArgs");
                }
                if map.get("children").and_then(|a| a.as_array()).is_some_and(|a| a.is_empty()) {
                    map.remove("children");
                }
                if map.get("events").and_then(|o| o.as_object()).is_some_and(|o| o.is_empty()) {
                    map.remove("events");
                }
                if map.get("style").is_some_and(|s| s.is_null()) {
                    map.remove("style");
                }
                if map.get("listBinding").is_some_and(|s| s.is_null()) {
                    map.remove("listBinding");
                }
            }
            if map.get("onExit").is_some_and(|s| s.is_null()) {
                map.remove("onExit");
            }
            if map.get("style").is_some_and(|s| s.is_null()) {
                map.remove("style");
            }
            if let Some(J::Object(st)) = map.get_mut("style") {
                if st.get("dynamic").and_then(|a| a.as_array()).is_some_and(|a| a.is_empty()) {
                    st.remove("dynamic");
                }
                if st.get("cls").is_some_and(|c| c.is_null()) {
                    st.remove("cls");
                }
            }
            if map.get("transitions").and_then(|a| a.as_array()).is_some_and(|a| a.is_empty()) {
                map.remove("transitions");
            }
            if map.get("emissions").and_then(|a| a.as_array()).is_some_and(|a| a.is_empty()) {
                map.remove("emissions");
            }
            for val in map.values_mut() {
                strip_empty_ast(val);
            }
        }
        J::Array(arr) => {
            for item in arr {
                strip_empty_ast(item);
            }
        }
        _ => {}
    }
}

/// Emit direct compiled DOM factories for hot render elements so `--format js`
/// avoids walking JSON AST nodes for common static & reactive element trees.
pub fn emit_direct_factories(p: &Program) -> String {
    let mut entries = Vec::new();
    for view in &p.views {
        let mut state_entries = Vec::new();
        for st in &view.states {
            if st.render.iter().all(can_direct_compile) {
                let mut body = String::new();
                body.push_str("(h, inst) => {\n  const out = [];\n");
                for (i, el) in st.render.iter().enumerate() {
                    emit_direct_el(el, &format!("n{}", i), "out", &mut body);
                }
                body.push_str("  return out;\n}");
                state_entries.push(format!("{}: {}", serde_json::to_string(&st.name).unwrap(), body));
            }
        }
        if !state_entries.is_empty() {
            entries.push(format!(
                "{}: {{\n{}\n}}",
                serde_json::to_string(&view.name).unwrap(),
                state_entries.join(",\n")
            ));
        }
    }
    entries.join(",\n")
}

/// Eligible for ultra-fast direct DOM factory compilation: plain semantic containers & leaf nodes
/// without special lifecycle/hydration-complex constructs (`Dialog`, `Portal`, `Slot`, `Catch`, `Router`, `List`, `If`, `Match`).
fn can_direct_compile(el: &UiElement) -> bool {
    let simple_tag = matches!(
        el.tag.as_str(),
        "Text" | "Span" | "P" | "Code" | "Pre" | "Button" | "Row" | "Column" | "Header" | "Nav" | "Main" | "Aside" | "Footer" | "Section" | "Article" | "Ul" | "Ol" | "Li"
    );
    if !simple_tag {
        return false;
    }
    if el.ref_name.is_some() || el.morph_id.is_some() {
        return false;
    }
    if el.style.as_ref().is_some_and(|s| !s.dynamic.is_empty()) {
        return false;
    }
    if !el.named_args.is_empty() || !el.events.is_empty() {
        return false;
    }
    el.children.iter().all(can_direct_compile)
}

fn direct_html_tag(tag: &str) -> (&'static str, &'static str) {
    match tag {
        "Text" => ("div", "f4-text"),
        "Span" => ("span", "f4-span"),
        "P" => ("p", "f4-p"),
        "Code" => ("code", "f4-code"),
        "Pre" => ("pre", "f4-pre"),
        "Button" => ("button", "f4-button"),
        "Row" => ("div", "f4-row"),
        "Column" => ("div", "f4-column"),
        "Header" => ("header", "f4-header"),
        "Nav" => ("nav", "f4-nav"),
        "Main" => ("main", "f4-main"),
        "Aside" => ("aside", "f4-aside"),
        "Footer" => ("footer", "f4-footer"),
        "Section" => ("section", "f4-section"),
        "Article" => ("article", "f4-article"),
        "Ul" => ("ul", "f4-ul"),
        "Ol" => ("ol", "f4-ol"),
        "Li" => ("li", "f4-li"),
        _ => ("div", "f4-el"),
    }
}

fn emit_direct_el(el: &UiElement, var: &str, parent_arr: &str, out: &mut String) {
    let (html_tag, base_cls) = direct_html_tag(&el.tag);
    let cls = match el.style.as_ref().and_then(|s| s.cls.as_deref()) {
        Some(extra) if !extra.is_empty() => format!("{} {}", base_cls, extra),
        _ => base_cls.to_string(),
    };
    let text_expr = el.args.first().map(|s| s.as_str());
    let has_kids = !el.children.is_empty();
    let is_btn = el.tag == "Button";
    if !has_kids {
        out.push_str(&format!(
            "  const {var} = h.leaf(inst, {tag}, {cls}, {txt}, {is_btn});\n",
            var = var,
            tag = serde_json::to_string(html_tag).unwrap(),
            cls = serde_json::to_string(&cls).unwrap(),
            txt = text_expr.map(|t| serde_json::to_string(t).unwrap()).unwrap_or_else(|| "null".to_string()),
            is_btn = is_btn,
        ));
    } else {
        let kids_arr = format!("{}_c", var);
        out.push_str(&format!("  const {} = [];\n", kids_arr));
        for (i, ch) in el.children.iter().enumerate() {
            emit_direct_el(ch, &format!("{}_{}", var, i), &kids_arr, out);
        }
        out.push_str(&format!(
            "  const {var} = h.box(inst, {tag}, {cls}, {kids}, {is_btn});\n",
            var = var,
            tag = serde_json::to_string(html_tag).unwrap(),
            cls = serde_json::to_string(&cls).unwrap(),
            kids = kids_arr,
            is_btn = is_btn,
        ));
    }
    out.push_str(&format!("  {}.push({});\n", parent_arr, var));
}

/// Generate a standard Source Map v3 JSON string mapping generated JS lines back to `.foar` source.
pub fn generate_sourcemap(js_code: &str, source_name: &str, foar_src: Option<&str>) -> String {
    let mut mappings = String::new();
    let src_lines: Vec<&str> = foar_src.map(|s| s.lines().collect()).unwrap_or_default();
    let mut prev_src_line: isize = 0;

    for (gen_idx, line) in js_code.lines().enumerate() {
        if gen_idx > 0 {
            mappings.push(';');
        }
        // Try to match compiled line back to its `.foar` source line
        if !src_lines.is_empty() {
            let trimmed = line.trim();
            if let Some(target_line) = find_source_line(trimmed, &src_lines) {
                let d_line = (target_line as isize) - prev_src_line;
                prev_src_line = target_line as isize;
                // VLQ tuple: [genCol=0, srcIdx=0, srcLineDelta, srcCol=0]
                encode_vlq(0, &mut mappings);
                encode_vlq(0, &mut mappings);
                encode_vlq(d_line, &mut mappings);
                encode_vlq(0, &mut mappings);
            }
        }
    }

    let mut map = Map::new();
    map.insert("version".into(), J::from(3));
    map.insert("sources".into(), J::Array(vec![J::String(source_name.to_string())]));
    if let Some(s) = foar_src {
        map.insert("sourcesContent".into(), J::Array(vec![J::String(s.to_string())]));
    }
    map.insert("names".into(), J::Array(Vec::new()));
    map.insert("mappings".into(), J::String(mappings));
    serde_json::to_string(&J::Object(map)).unwrap()
}

fn find_source_line(gen_trimmed: &str, src_lines: &[&str]) -> Option<usize> {
    if gen_trimmed.is_empty() || gen_trimmed.starts_with("//") || gen_trimmed.starts_with("const ") {
        return None;
    }
    let probe = gen_trimmed.strip_prefix("return (").and_then(|s| s.strip_suffix(");")).unwrap_or(gen_trimmed);
    if probe.len() < 4 || probe.len() > 80 {
        return None;
    }
    src_lines.iter().position(|l| l.contains(probe))
}

fn encode_vlq(value: isize, out: &mut String) {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut v: usize = if value < 0 { ((-value) as usize) << 1 | 1 } else { (value as usize) << 1 };
    loop {
        let mut digit = v & 0b11111;
        v >>= 5;
        if v > 0 {
            digit |= 0b100000;
        }
        out.push(B64[digit] as char);
        if v == 0 {
            break;
        }
    }
}

/// Emit a standards-compliant Custom Element / Web Component wrapper (`--format webcomponent`).
pub fn program_to_webcomponent_module(p: &Program, runtime_path: &str, custom_tag: Option<&str>) -> String {
    let base_js = crate::program_to_js_module(p, runtime_path);
    let root = p.views.first();
    let view_name = root.map(|v| v.name.as_str()).unwrap_or("FoarApp");
    let kebab = custom_tag.map(str::to_string).unwrap_or_else(|| {
        let mut k = String::from("foar-");
        for (i, ch) in view_name.chars().enumerate() {
            if ch.is_ascii_uppercase() && i > 0 {
                k.push('-');
            }
            k.push(ch.to_ascii_lowercase());
        }
        k
    });
    let attr_list: Vec<String> = root
        .map(|v| v.params.iter().map(|pm| serde_json::to_string(&pm.name).unwrap()).collect())
        .unwrap_or_default();

    format!(
        "{base}\n// Web Component wrapper for `{view}` (<{tag}>)\nexport class {view}Element extends HTMLElement {{\n  static get observedAttributes() {{ return [{attrs}]; }}\n  constructor() {{\n    super();\n    this._rt = null;\n    this._props = {{}};\n    this._bindings = {{}};\n  }}\n  set bindings(b) {{ this._bindings = b || {{}}; if (this._rt) this._remount(); }}\n  get bindings() {{ return this._bindings; }}\n  set props(p) {{ this._props = Object.assign({{}}, p); if (this._rt) this._remount(); }}\n  get props() {{ return this._props; }}\n  get runtime() {{ return this._rt; }}\n  attributeChangedCallback(name, _oldVal, newVal) {{\n    try {{ this._props[name] = JSON.parse(newVal); }} catch {{ this._props[name] = newVal; }}\n    if (this._rt) this._remount();\n  }}\n  connectedCallback() {{ this._remount(); }}\n  disconnectedCallback() {{ if (this._rt) {{ this._rt.destroy(); this._rt = null; }} }}\n  _remount() {{\n    if (this._rt) {{ this._rt.destroy(); this._rt = null; }}\n    for (const a of this.constructor.observedAttributes) {{\n      if (this.hasAttribute(a) && !(a in this._props)) {{\n        const raw = this.getAttribute(a);\n        try {{ this._props[a] = JSON.parse(raw); }} catch {{ this._props[a] = raw; }}\n      }}\n    }}\n    this._rt = mount(this, {{\n      props: this._props,\n      bindings: this._bindings,\n      onEmit: (info) => {{\n        this.dispatchEvent(new CustomEvent(info.event, {{ detail: info.payload, bubbles: true, composed: true }}));\n      }},\n    }});\n  }}\n}}\nif (typeof customElements !== 'undefined' && !customElements.get({tag_q})) {{\n  customElements.define({tag_q}, {view}Element);\n}}\n",
        base = base_js,
        view = view_name,
        tag = kebab,
        tag_q = serde_json::to_string(&kebab).unwrap(),
        attrs = attr_list.join(", "),
    )
}

/// Emit a zero-overhead React component wrapper (`--format react`) so FOAR views
/// can be imported and rendered seamlessly inside React apps.
pub fn program_to_react_module(p: &Program, runtime_path: &str) -> String {
    let base_js = crate::program_to_js_module(p, runtime_path);
    let view_name = p.views.first().map(|v| v.name.as_str()).unwrap_or("FoarApp");
    let mut emits = BTreeSet::new();
    if let Some(root) = p.views.first() {
        for st in &root.states {
            for eff in &st.effects {
                emits.extend(eff.emissions.iter().cloned());
            }
        }
    }
    let emit_list: Vec<String> = emits.into_iter().map(|e| serde_json::to_string(&e).unwrap()).collect();

    format!(
        "import React, {{ useEffect, useRef }} from 'react';\n{base}\n// React wrapper for FOAR view `{view}`\nconst __f4RootEmits = new Set([{emits}]);\nexport default function {view}(allProps = {{}}) {{\n  const hostRef = useRef(null);\n  const rtRef = useRef(null);\n  const propsRef = useRef(allProps);\n  propsRef.current = allProps;\n\n  const {{ bindings, i18n, router, onRender, onTransition, onError, className, style, ...rest }} = allProps;\n  const foarProps = {{}};\n  for (const [k, v] of Object.entries(rest)) {{\n    if (!(k.startsWith('on') && typeof v === 'function')) foarProps[k] = v;\n  }}\n\n  useEffect(() => {{\n    const el = hostRef.current;\n    if (!el) return;\n    const rt = mount(el, {{\n      props: foarProps,\n      bindings: propsRef.current.bindings,\n      i18n: propsRef.current.i18n,\n      router: propsRef.current.router,\n      onRender: propsRef.current.onRender,\n      onTransition: propsRef.current.onTransition,\n      onError: propsRef.current.onError,\n      onEmit(info) {{\n        const cur = propsRef.current;\n        const camel = 'on' + info.event.replace(/(^|_)([a-z])/g, (_, __, c) => c.toUpperCase());\n        const snake = 'on_' + info.event;\n        const fn = cur[camel] || cur[snake];\n        if (typeof fn === 'function') fn(info.payload, info);\n      }},\n    }});\n    rtRef.current = rt;\n    return () => {{ rt.destroy(); rtRef.current = null; }};\n  }}, [JSON.stringify(foarProps)]);\n\n  return React.createElement('div', {{ ref: hostRef, className, style, 'data-foar-react-host': {view_q} }});\n}}\n",
        base = base_js,
        view = view_name,
        view_q = serde_json::to_string(view_name).unwrap(),
        emits = emit_list.join(", "),
    )
}

/// Self-contained Canvas 2D renderer backend (`--target canvas`), unified from PERSONAL/FOAR.
pub fn program_to_canvas_module(p: &Program) -> String {
    let prog_json = compact_program_json(p);
    format!(
        r#"// Generated by foar {ver} (--target canvas) — self-contained Canvas 2D backend.
export const program = {prog};

export function mountCanvas(canvas, options = {{}}) {{
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('FOAR Canvas: could not acquire 2D context');
  const rootView = program.views[0];
  if (!rootView) throw new Error('FOAR Canvas: program has no views');

  const vars = Object.assign({{}}, options.props || {{}});
  for (const st of rootView.stores || []) {{
    try {{ vars[st.name] = new Function(...Object.keys(vars), 'return (' + st.initExpr + ')')(...Object.values(vars)); }}
    catch {{ vars[st.name] = undefined; }}
  }}
  let currentState = rootView.initialState || rootView.states[0]?.name || 'Initial';
  let hitBoxes = [];
  let hoveredIdx = -1;
  const theme = Object.assign({{
    bg: '#101417', fg: '#f1f5f4', muted: '#94a3a0', accent: '#e69d2c',
    surface: '#1a2227', border: '#2e3a41', font: '14px system-ui, -apple-system, sans-serif',
    headingFont: '700 20px system-ui, -apple-system, sans-serif',
  }}, options.theme || {{}});

  function evalExpr(expr) {{
    if (expr == null) return '';
    try {{
      const keys = Object.keys(vars);
      return new Function(...keys, 'return (' + expr + ')')(...keys.map((k) => vars[k]));
    }} catch {{ return String(expr); }}
  }}

  function invoke(handlerName) {{
    const st = rootView.states.find((s) => s.name === currentState);
    const eff = st?.effects?.find((e) => e.name === handlerName);
    if (!eff) return;
    const storeNames = (rootView.stores || []).map((s) => s.name);
    const __transition = (next) => {{ currentState = next; }};
    const __emit = (ev, payload) => options.onEmit?.({{ event: ev, payload }});
    const __asyncTransition = (api, args, next) => {{
      currentState = next;
      draw();
      const fn = options.bindings?.[api];
      Promise.resolve(fn ? fn(...args) : undefined).then((res) => {{
        if (currentState !== next) return;
        const nst = rootView.states.find((s) => s.name === next);
        if (nst?.onExit) {{
          const exitEff = {{ name: 'on_exit', params: nst.onExit.params || [], jsBody: nst.onExit.jsBody }};
          runEff(exitEff, res !== undefined ? [res] : []);
          draw();
        }}
      }});
    }};
    const runEff = (ef, args = []) => {{
      const setup = storeNames.map((n) => `let ${{n}} = $v.${{n}};`).join('\n');
      const fn = new Function('$v', '$args', '__transition', '__emit', '__asyncTransition',
        `${{setup}}\n${{ef.jsBody}}\nreturn [${{storeNames.join(',')}}];`);
      const out = fn(vars, args, __transition, __emit, __asyncTransition);
      storeNames.forEach((n, idx) => {{ vars[n] = out[idx]; }});
    }};
    runEff(eff);
    for (const d of rootView.derived || []) vars[d.name] = evalExpr(d.expr);
    draw();
  }}

  function drawNodes(nodes, x, y, maxW, dir = 'column') {{
    let cx = x, cy = y;
    const gap = 10;
    for (const n of nodes || []) {{
      const tag = n.tag;
      if (tag === 'Row' || tag === 'Column') {{
        const sub = drawNodes(n.children || [], cx, cy, maxW, tag === 'Row' ? 'row' : 'column');
        if (dir === 'row') cx = sub.x + gap; else cy = sub.y + gap;
      }} else if (tag === 'Heading' || tag === 'Text' || tag === 'Span' || tag === 'P') {{
        const txt = String(evalExpr(tag === 'Heading' ? (n.args?.[1] ?? n.args?.[0]) : n.args?.[0]) ?? '');
        ctx.font = tag === 'Heading' ? theme.headingFont : theme.font;
        ctx.fillStyle = theme.fg;
        ctx.fillText(txt, cx, cy + 18);
        const w = ctx.measureText(txt).width + 8;
        if (dir === 'row') cx += w + gap; else cy += (tag === 'Heading' ? 30 : 24);
      }} else if (tag === 'Button') {{
        const label = String(evalExpr(n.args?.[0]) ?? 'Button');
        ctx.font = theme.font;
        const w = Math.max(76, ctx.measureText(label).width + 24);
        const h = 34;
        const idx = hitBoxes.length;
        const handler = typeof n.events?.on_click === 'string' ? n.events.on_click : n.events?.on_click?.handler;
        if (handler) hitBoxes.push({{ x: cx, y: cy, w, h, handler }});
        ctx.fillStyle = hoveredIdx === idx ? theme.accent : theme.surface;
        ctx.strokeStyle = theme.border;
        ctx.beginPath();
        ctx.roundRect ? ctx.roundRect(cx, cy, w, h, 6) : ctx.rect(cx, cy, w, h);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = hoveredIdx === idx ? '#101417' : theme.fg;
        ctx.fillText(label, cx + 12, cy + 22);
        if (dir === 'row') cx += w + gap; else cy += h + gap;
      }} else if (tag === 'Progress') {{
        const val = Number(evalExpr(n.namedArgs?.value ?? n.args?.[0]) || 0);
        const max = Number(evalExpr(n.namedArgs?.max) || 100);
        const w = Math.min(260, maxW - 32), h = 10;
        ctx.fillStyle = theme.surface;
        ctx.fillRect(cx, cy + 6, w, h);
        ctx.fillStyle = theme.accent;
        ctx.fillRect(cx, cy + 6, w * Math.max(0, Math.min(1, val / (max || 1))), h);
        if (dir === 'row') cx += w + gap; else cy += 26;
      }} else if (tag === 'If') {{
        const cond = Boolean(evalExpr(n.args?.[0]));
        const branch = cond ? n.children : n.elseChildren;
        const sub = drawNodes(branch || [], cx, cy, maxW, dir);
        cx = sub.x; cy = sub.y;
      }} else if (tag === 'List') {{
        const items = evalExpr(n.listExpr) || [];
        for (const it of items) {{
          if (n.listBinding) vars[n.listBinding] = it;
          const sub = drawNodes(n.children || [], cx, cy, maxW, 'column');
          cy = sub.y + 4;
        }}
      }}
    }}
    return {{ x: cx, y: cy }};
  }}

  function draw() {{
    const dpr = (typeof window !== 'undefined' && window.devicePixelRatio) || 1;
    const w = canvas.clientWidth || canvas.width || 640;
    const h = canvas.clientHeight || canvas.height || 400;
    if (canvas.width !== w * dpr || canvas.height !== h * dpr) {{
      canvas.width = w * dpr;
      canvas.height = h * dpr;
    }}
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = theme.bg;
    ctx.fillRect(0, 0, w, h);
    hitBoxes = [];
    const st = rootView.states.find((s) => s.name === currentState) || rootView.states[0];
    if (st) drawNodes(st.render, 20, 20, w - 40, 'column');
  }}

  const onClick = (e) => {{
    const r = canvas.getBoundingClientRect();
    const px = e.clientX - r.left, py = e.clientY - r.top;
    for (const box of hitBoxes) {{
      if (px >= box.x && px <= box.x + box.w && py >= box.y && py <= box.y + box.h) {{
        invoke(box.handler);
        return;
      }}
    }}
  }};
  const onMove = (e) => {{
    const r = canvas.getBoundingClientRect();
    const px = e.clientX - r.left, py = e.clientY - r.top;
    const next = hitBoxes.findIndex((b) => px >= b.x && px <= b.x + b.w && py >= b.y && py <= b.y + b.h);
    if (next !== hoveredIdx) {{
      hoveredIdx = next;
      canvas.style.cursor = next >= 0 ? 'pointer' : 'default';
      draw();
    }}
  }};
  canvas.addEventListener('click', onClick);
  canvas.addEventListener('mousemove', onMove);
  draw();
  return {{
    redraw: draw,
    getState: () => currentState,
    destroy() {{
      canvas.removeEventListener('click', onClick);
      canvas.removeEventListener('mousemove', onMove);
    }},
  }};
}}
"#,
        ver = crate::version(),
        prog = prog_json,
    )
}
