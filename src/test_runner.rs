//! Built-in `foar test` runner: compiles `.foar` files with `test "name" { ... }`
//! blocks into an isolated Node test script backed by the embedded FOAR runtime
//! and a lightweight zero-dependency DOM shim, then executes it and reports results.
use crate::ast::Program;

/// Generate a standalone ES module Node test harness for all `test "..." { ... }` blocks
/// in `program`. Runs with zero external dependencies (Node 18+ built-in ESM).
pub fn build_test_harness(program: &Program, runtime_spec: &str) -> String {
    let base_js = crate::program_to_js_module(program, runtime_spec);
    let mut test_entries = Vec::new();
    for t in &program.tests {
        test_entries.push(format!(
            "{{ name: {}, fn: async ({{ mount, assert_eq, assert_ne, assert_ok, assert_state, assert_text, tick }}) => {{\n{}\n}} }}",
            serde_json::to_string(&t.name).unwrap(),
            t.js_body
        ));
    }

    format!(
        r#"{base}

// ---- Minimal zero-dependency DOM shim for `foar test` ----
class MiniClassList {{
  constructor(el) {{ this.el = el; }}
  _list() {{ return (this.el.className || '').split(/\s+/).filter(Boolean); }}
  add(...cs) {{ const s = new Set(this._list()); for (const c of cs) if (c) s.add(c); this.el.className = [...s].join(' '); }}
  remove(...cs) {{ const s = new Set(this._list()); for (const c of cs) s.delete(c); this.el.className = [...s].join(' '); }}
  contains(c) {{ return this._list().includes(c); }}
}}
class MiniStyle {{
  constructor() {{ this._m = new Map(); }}
  setProperty(k, v) {{ this._m.set(k, String(v)); }}
  removeProperty(k) {{ this._m.delete(k); }}
  get display() {{ return this._m.get('display') || ''; }}
  set display(v) {{ this._m.set('display', v); }}
}}
class MiniNode {{
  constructor(nodeType, nodeName) {{
    this.nodeType = nodeType;
    this.nodeName = nodeName;
    this.parentNode = null;
    this.childNodes = [];
    this.ownerDocument = null;
  }}
  get firstChild() {{ return this.childNodes[0] || null; }}
  get lastChild() {{ return this.childNodes[this.childNodes.length - 1] || null; }}
  get nextSibling() {{
    if (!this.parentNode) return null;
    const i = this.parentNode.childNodes.indexOf(this);
    return i >= 0 ? this.parentNode.childNodes[i + 1] || null : null;
  }}
  get isConnected() {{ let p = this; while (p) {{ if (p === p.ownerDocument?.body || p === p.ownerDocument?.documentElement) return true; p = p.parentNode; }} return false; }}
  appendChild(c) {{
    if (c.nodeType === 11) {{ for (const ch of [...c.childNodes]) this.appendChild(ch); return c; }}
    if (c.parentNode) c.remove();
    c.parentNode = this;
    this.childNodes.push(c);
    return c;
  }}
  insertBefore(c, ref) {{
    if (!ref) return this.appendChild(c);
    if (c.nodeType === 11) {{ for (const ch of [...c.childNodes]) this.insertBefore(ch, ref); return c; }}
    if (c.parentNode) c.remove();
    const idx = this.childNodes.indexOf(ref);
    c.parentNode = this;
    if (idx < 0) this.childNodes.push(c); else this.childNodes.splice(idx, 0, c);
    return c;
  }}
  append(...ns) {{ for (const n of ns) this.appendChild(typeof n === 'string' ? this.ownerDocument.createTextNode(n) : n); }}
  remove() {{
    if (!this.parentNode) return;
    const i = this.parentNode.childNodes.indexOf(this);
    if (i >= 0) this.parentNode.childNodes.splice(i, 1);
    this.parentNode = null;
  }}
  replaceChildren(...ns) {{ while (this.childNodes.length) this.childNodes[0].remove(); this.append(...ns); }}
  contains(other) {{ let p = other; while (p) {{ if (p === this) return true; p = p.parentNode; }} return false; }}
  get textContent() {{
    if (this.nodeType === 3 || this.nodeType === 8) return this._text || '';
    return this.childNodes.map((c) => c.nodeType === 8 ? '' : c.textContent).join('');
  }}
  set textContent(v) {{
    if (this.nodeType === 3 || this.nodeType === 8) {{ this._text = String(v ?? ''); return; }}
    this.childNodes = [];
    if (v !== '' && v != null) {{
      const t = new MiniNode(3, '#text');
      t.ownerDocument = this.ownerDocument;
      t._text = String(v);
      this.appendChild(t);
    }}
  }}
}}
class MiniElement extends MiniNode {{
  constructor(tag, doc) {{
    super(1, tag.toUpperCase());
    this.tagName = tag.toUpperCase();
    this.ownerDocument = doc;
    this._attrs = new Map();
    this.dataset = new Proxy({{}}, {{
      set: (_, k, v) => {{ this.setAttribute('data-' + String(k).replace(/[A-Z]/g, (m) => '-' + m.toLowerCase()), String(v)); return true; }},
      get: (_, k) => this.getAttribute('data-' + String(k).replace(/[A-Z]/g, (m) => '-' + m.toLowerCase())),
      deleteProperty: (_, k) => {{ this.removeAttribute('data-' + String(k).replace(/[A-Z]/g, (m) => '-' + m.toLowerCase())); return true; }},
    }});
    this.classList = new MiniClassList(this);
    this.style = new MiniStyle();
    this._listeners = new Map();
    this.value = '';
    this.checked = false;
    this.disabled = false;
    this.hidden = false;
    this.open = false;
  }}
  get className() {{ return this._attrs.get('class') || ''; }}
  set className(v) {{ this._attrs.set('class', String(v || '')); }}
  get id() {{ return this._attrs.get('id') || ''; }}
  set id(v) {{ this._attrs.set('id', String(v || '')); }}
  setAttribute(k, v) {{ this._attrs.set(k.toLowerCase(), String(v)); }}
  getAttribute(k) {{ const v = this._attrs.get(k.toLowerCase()); return v === undefined ? null : v; }}
  hasAttribute(k) {{ return this._attrs.has(k.toLowerCase()); }}
  removeAttribute(k) {{ this._attrs.delete(k.toLowerCase()); }}
  addEventListener(type, fn, opts) {{
    const cap = typeof opts === 'boolean' ? opts : Boolean(opts?.capture);
    const key = type + (cap ? ':c' : '');
    if (!this._listeners.has(key)) this._listeners.set(key, new Set());
    this._listeners.get(key).add(fn);
  }}
  removeEventListener(type, fn, opts) {{
    const cap = typeof opts === 'boolean' ? opts : Boolean(opts?.capture);
    this._listeners.get(type + (cap ? ':c' : ''))?.delete(fn);
  }}
  dispatchEvent(ev) {{
    ev.target = this;
    const chain = [];
    for (let p = this; p; p = p.parentNode) chain.push(p);
    for (let i = chain.length - 1; i >= 0; i--) {{
      ev.currentTarget = chain[i];
      for (const fn of chain[i]._listeners?.get(ev.type + ':c') || []) fn(ev);
    }}
    for (let i = 0; i < chain.length; i++) {{
      ev.currentTarget = chain[i];
      for (const fn of chain[i]._listeners?.get(ev.type) || []) fn(ev);
      if (ev.cancelBubble) break;
    }}
  }}
  focus() {{ if (this.ownerDocument) this.ownerDocument.activeElement = this; }}
  click() {{ this.dispatchEvent({{ type: 'click', target: this, preventDefault() {{ this.defaultPrevented = true; }}, stopPropagation() {{ this.cancelBubble = true; }} }}); }}
  showModal() {{ this.open = true; this.setAttribute('open', ''); }}
  close() {{ this.open = false; this.removeAttribute('open'); }}
  querySelectorAll(sel) {{
    const out = [];
    const match = (el) => {{
      if (sel.startsWith('#')) return el.id === sel.slice(1);
      if (sel.startsWith('.')) return el.classList.contains(sel.slice(1));
      return el.tagName.toLowerCase() === sel.toLowerCase();
    }};
    const walk = (n) => {{
      for (const c of n.childNodes) {{
        if (c.nodeType === 1) {{
          if (match(c)) out.push(c);
          walk(c);
        }}
      }}
    }};
    walk(this);
    return out;
  }}
  querySelector(sel) {{ return this.querySelectorAll(sel)[0] || null; }}
}}
function createMiniDoc() {{
  const doc = {{
    defaultView: null,
    activeElement: null,
    createElement(tag) {{ return new MiniElement(tag, doc); }},
    createElementNS(_ns, tag) {{ return new MiniElement(tag, doc); }},
    createTextNode(t) {{ const n = new MiniNode(3, '#text'); n.ownerDocument = doc; n._text = String(t ?? ''); return n; }},
    createComment(t) {{ const n = new MiniNode(8, '#comment'); n.ownerDocument = doc; n._text = String(t ?? ''); return n; }},
    createDocumentFragment() {{ const n = new MiniNode(11, '#fragment'); n.ownerDocument = doc; return n; }},
    addEventListener(type, fn, opts) {{ doc.documentElement.addEventListener(type, fn, opts); }},
    removeEventListener(type, fn, opts) {{ doc.documentElement.removeEventListener(type, fn, opts); }},
    querySelector(sel) {{ return doc.documentElement.querySelector(sel); }},
    querySelectorAll(sel) {{ return doc.documentElement.querySelectorAll(sel); }},
    getElementById(id) {{ return doc.documentElement.querySelector('#' + id); }},
  }};
  doc.documentElement = new MiniElement('html', doc);
  doc.head = new MiniElement('head', doc);
  doc.body = new MiniElement('body', doc);
  doc.documentElement.append(doc.head, doc.body);
  return doc;
}}

const __tests = [
  {tests}
];

const tick = () => new Promise((r) => setTimeout(r, 0));
function assert_eq(a, b, msg) {{
  if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error((msg ? msg + ': ' : '') + `expected ${{JSON.stringify(b)}}, got ${{JSON.stringify(a)}}`);
}}
function assert_ne(a, b, msg) {{
  if (JSON.stringify(a) === JSON.stringify(b)) throw new Error((msg ? msg + ': ' : '') + `expected values to differ, both were ${{JSON.stringify(a)}}`);
}}
function assert_ok(cond, msg) {{
  if (!cond) throw new Error(msg || 'assertion failed');
}}
function assert_state(app, expected) {{
  const actual = app.state();
  if (actual !== expected) throw new Error(`expected state "${{expected}}", got "${{actual}}"`);
}}
function assert_text(app, expected) {{
  const actual = app.text();
  if (!actual.includes(expected)) throw new Error(`expected text to include "${{expected}}", got "${{actual}}"`);
}}

function testMount(viewOrOpts = {{}}, maybeOpts = {{}}) {{
  const doc = createMiniDoc();
  const root = doc.createElement('div');
  doc.body.appendChild(root);
  const opts = typeof viewOrOpts === 'string' ? maybeOpts : viewOrOpts;
  let prog = program;
  if (typeof viewOrOpts === 'string') {{
    const idx = program.views.findIndex((v) => v.name === viewOrOpts);
    if (idx < 0) throw new Error(`Unknown view "${{viewOrOpts}}" in mount()`);
    prog = {{ ...program, views: [program.views[idx], ...program.views.filter((_, i) => i !== idx)] }};
  }}
  const rt = createFoarRuntime(prog, root, opts || {{}});
  return {{
    rt,
    root,
    state: () => rt.getSnapshot()[0]?.state,
    stores: () => rt.getSnapshot()[0]?.stores || {{}},
    text: () => root.textContent,
    send: (eff, arg) => {{ rt.invokeEffect('root', eff, arg); rt.flush(); }},
    click: (selOrText) => {{
      const el = root.querySelector(selOrText) || root.querySelectorAll('button').find((b) => b.textContent.includes(selOrText));
      if (!el) throw new Error(`click: no element matching "${{selOrText}}"`);
      el.click();
      rt.flush();
    }},
    flush: () => rt.flush(),
    destroy: () => rt.destroy(),
  }};
}}

let passed = 0;
let failed = 0;
for (const t of __tests) {{
  try {{
    await t.fn({{ mount: testMount, assert_eq, assert_ne, assert_ok, assert_state, assert_text, tick }});
    console.log(`  ✓ ${{t.name}}`);
    passed++;
  }} catch (err) {{
    console.error(`  ✗ ${{t.name}}\n      ${{err?.message || err}}`);
    failed++;
  }}
}}
console.log(`\n${{passed}} passed, ${{failed}} failed (${{__tests.length}} total)`);
if (failed > 0) process.exit(1);
"#,
        base = base_js,
        tests = test_entries.join(",\n  "),
    )
}
