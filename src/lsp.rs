//! Language Server Protocol (LSP) server for FOAR (`foar lsp`).
//!
//! Speaks JSON-RPC 2.0 over stdio (`Content-Length` framing) with zero extra
//! dependencies beyond `serde_json`. Provides:
//! - Multi-diagnostics (`textDocument/publishDiagnostics`): compiler errors + FSM & WCAG warnings
//! - Context-aware completions (`textDocument/completion`) across multi-file imports
//! - Hover documentation (`textDocument/hover`)
//! - Cross-file go-to-definition (`textDocument/definition`)
//! - Document outline symbols (`textDocument/documentSymbol`)
//! - Cross-file references (`textDocument/references`) and rename (`textDocument/rename`)
//! - Document formatting (`textDocument/formatting`) via `crate::fmt::format_source`
//! - Quick-fix code actions (`textDocument/codeAction`)
//! - Signature help (`textDocument/signatureHelp`)
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

struct Server {
    docs: HashMap<String, String>,
    shutdown: bool,
}

#[derive(Debug, Clone)]
struct SymbolInfo {
    kind: &'static str,
    lsp_kind: u32,
    name: String,
    detail: String,
    line: usize,
    col: usize,
    uri: String,
}

const KEYWORDS: &[(&str, &str)] = &[
    ("view", "Declare a state-machine UI view (`view Name(prop: Type) { ... }`)."),
    ("lazy", "Mark a view for lazy code-splitting (`lazy view Modal { ... }`)."),
    ("state", "Declare an explicit topological UI state inside a view (`state Loading { ... }`)."),
    ("initial", "Explicitly mark the entry state of a view or parallel region (`initial state Idle { ... }`)."),
    ("terminal", "Mark an intentional terminal state (suppresses trap-state warnings)."),
    ("region", "Declare a parallel/orthogonal sub-state machine inside a view or context (`region Audio { ... }`)."),
    ("render", "Declare the retained UI tree for a state."),
    ("effect", "Declare a state-scoped event handler that mutates stores, spawns async work, emits, or transitions."),
    ("spawn", "Structured async concurrency tied to the active state (`spawn api(x) { Ok(v) => ..., Err(e) => ... }`)."),
    ("on_interval", "State- or context-scoped reactive interval timer (`on_interval(1000) { ... }`), auto-cleaned on exit."),
    ("subscribe", "State- or context-scoped reactive stream subscription (`subscribe src { msg => ... }`), auto-cleaned on exit."),
    ("a11y", "Declarative state-level accessibility block (`a11y { role: dialog; modal: true; focus: #id; escape: Close; }`)."),
    ("animate", "Declarative state-transition animation (`animate Closed -> Open { enter: scale; reduced: fade; }`)."),
    ("on_enter", "Lifecycle hook executed when entering a state."),
    ("on_exit", "Lifecycle hook executed when an async transition resolves (`on_exit(res: Type) { … }`)."),
    ("on_error", "Error hook executed when an async transition rejects (`on_error(err: String) { … }`)."),
    ("on_unmount", "Lifecycle hook executed when leaving a state or disposing a view."),
    ("on_key", "State-scoped keyboard shortcut (`on_key(\"Escape\") { … }`, `on_key(\"Mod+K\") { … }`)."),
    ("context", "Declare a shared reactive singleton context (`context Auth { store ...; let ...; effect ... }`)."),
    ("use", "Subscribe a view to a shared reactive context (`use Auth;`)."),
    ("fn", "Declare a typed pure FOAR function (`fn format_price(cents: i32) -> String { … }`)."),
    ("store", "Declare reactive view state (`store name: Type = init;`)."),
    ("let", "Declare a derived reactive value (`let total = items.len();`)."),
    ("computed", "Alias for `let` derived reactive value."),
    ("data", "Declare a typed record struct (`data User<T> { ... }`)."),
    ("enum", "Declare a sum type / tagged union (`enum LoadState<T> { Idle, Ready(T) }`)."),
    ("extern", "Declare a typed JS host function (`extern fn` or `extern async fn`)."),
    ("async", "Marks an async host binding (`extern async fn fetch_user(id: String) -> User;`)."),
    ("transition", "Transition to another explicit state, optionally with payload (`transition Ready(user);`) or region (`transition Audio.Muted;`)."),
    ("emit", "Emit an event to the parent view (`emit save(value);`)."),
    ("theme", "Declare CSS custom properties on `:root` (supports `@dark` / `@light`)."),
    ("style", "Declare a scoped view style block or reusable named style."),
    ("keyframes", "Declare CSS `@keyframes` animation."),
    ("css", "Include verbatim global CSS rules."),
    ("import", "Import another `.foar` file (`import \"./x\"` or `import { A, B } from \"./x\"`) or `@package` via `foar.toml`."),
    ("match", "Exhaustive pattern matching expression or statement."),
    ("test", "Declare an inline test block run by `foar test` (`test \"increments\" { let app = mount(); ... }`)."),
];

const BUILTIN_ELEMENTS: &[(&str, &str)] = &[
    ("Text", "Display reactive text (`Text(\"Hello {name}\")`)."),
    ("Heading", "Semantic `<h1>`–`<h6>` heading (`Heading(1, \"Title\")`)."),
    ("Button", "Interactive `<button>` supporting text, `type:`, and nested children (`Button(type: \"submit\") { Svg(...) Span(\"Go\") }`)."),
    ("Input", "Single-line input (`Input(value: q, type: \"email\", placeholder: \"...\")`)."),
    ("TextArea", "Multi-line `<textarea>` input."),
    ("Checkbox", "Boolean checkbox (`Checkbox(checked: done) -> on_change(Toggle)`)."),
    ("RichText", "Sanitized content-editable rich HTML editor."),
    ("Image", "Lazy-loaded `<img>` (`Image(src: url, alt: \"...\")`)."),
    ("Spinner", "Accessible loading indicator (`role=\"status\"`)."),
    ("Row", "Horizontal flex container."),
    ("Column", "Vertical flex container."),
    ("List", "Keyed list reconciliation (wrapperless unless styled/attributed)."),
    ("VirtualList", "Windowed virtualized list for 10,000+ rows (`VirtualList(items, item_height: 40, height: 400)`)."),
    ("If", "Wrapperless conditional render branch (`If(cond) { ... } Else { ... }`)."),
    ("Else", "Alternative branch following `If`."),
    ("Match", "Wrapperless exhaustive render-tree pattern match."),
    ("Router", "Wrapperless built-in client & SSR URL router."),
    ("Route", "Route branch inside `Router` (`Route(\"/orders/:id\") { params => ... }`)."),
    ("Link", "SPA navigation link with automatic `aria-current=\"page\"`."),
    ("Slot", "Wrapperless slot outlet for caller children (`Slot()` or `Slot(name: \"header\")`)."),
    ("Portal", "Reactive DOM portal (`Portal(target: \"#modal-root\") { ... }`)."),
    ("Catch", "Wrapperless error boundary isolating runtime & SSR errors."),
    ("Fallback", "Fallback UI rendered when a `Catch` boundary catches an error."),
    ("Dialog", "Native accessible modal `<dialog>` (`Dialog(open: show, label: \"...\") { ... } -> on_close(Close)`)."),
    ("Form", "Native `<form>` container with automatic `preventDefault()`."),
    ("Select", "Native `<select>` dropdown (`Select(value: x) { List(opts) { o => Option(...) } }`)."),
    ("Option", "Option inside a `Select`."),
    ("Slider", "Native range slider (`Slider(value: v, min: 0, max: 100, step: 1)`)."),
    ("Progress", "Native `<progress>` bar."),
    ("Island", "Partial hydration boundary (`Island(client: \"visible\" | \"idle\" | \"load\") { ... }`)."),
    ("Host", "Typed DOM host handle (`Host(name: \"chart\", props: cfg) { ... }` with `onMount` / `onUpdate` / `onUnmount`)."),
    ("Video", "Native `<video>` with `src:` and WebRTC `src_object:` support."),
    ("Audio", "Native `<audio>` with `src:` and WebRTC `src_object:` support."),
    ("Canvas", "Native `<canvas>` surface."),
    ("Svg", "Declarative inline `<svg>` supporting `Path`, `Circle`, `Rect`, `Line`, `Polyline`, `Polygon`, `G`, `Defs`, `Use`, `SvgText`."),
    ("Iframe", "Sandboxed `<iframe>` requiring accessible `title:` or `label:`."),
    ("El", "Generic HTML element escape hatch (`El(tag: \"kbd\", attrs: { ... }) { ... }`)."),
    ("Span", "Inline `<span>` element."),
    ("P", "Paragraph `<p>` element."),
    ("Ul", "Unordered `<ul>` list."),
    ("Ol", "Ordered `<ol>` list."),
    ("Li", "List item `<li>`."),
    ("Label", "Form `<label>` (`for:` / `html_for:`)."),
    ("Code", "Inline `<code>` element."),
    ("Pre", "Preformatted `<pre>` block."),
    ("Header", "Semantic `<header>` landmark."),
    ("Nav", "Semantic `<nav>` landmark."),
    ("Main", "Semantic `<main>` landmark."),
    ("Aside", "Semantic `<aside>` landmark."),
    ("Footer", "Semantic `<footer>` landmark."),
    ("Section", "Semantic `<section>` landmark."),
    ("Article", "Semantic `<article>` landmark."),
    ("Details", "Native `<details>` disclosure widget."),
    ("Summary", "Native `<summary>` header inside `Details`."),
    ("Table", "Semantic `<table>` container."),
    ("Thead", "Table header group `<thead>`."),
    ("Tbody", "Table body group `<tbody>`."),
    ("Tfoot", "Table footer group `<tfoot>`."),
    ("Tr", "Table row `<tr>`."),
    ("Th", "Table header cell `<th>`."),
    ("Td", "Table data cell `<td>`."),
];

pub fn run_stdio() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = Server { docs: HashMap::new(), shutdown: false };

    while let Some(msg) = read_message(&mut reader) {
        if let Some(responses) = server.handle_message(msg) {
            for resp in responses {
                if write_message(&mut writer, &resp).is_err() {
                    return;
                }
            }
        }
    }
}

fn read_message<R: BufRead>(reader: &mut R) -> Option<Value> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            if k.eq_ignore_ascii_case("Content-Length") {
                content_length = v.trim().parse::<usize>().ok();
            }
        }
    }
    let len = content_length?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn write_message<W: Write>(writer: &mut W, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_string(msg).unwrap();
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let stripped = uri.strip_prefix("file://")?;
    let decoded = stripped.replace("%20", " ");
    Some(PathBuf::from(decoded))
}

fn path_to_uri(p: &Path) -> String {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    format!("file://{}", abs.to_string_lossy())
}

impl Server {
    fn handle_message(&mut self, msg: Value) -> Option<Vec<Value>> {
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => Some(vec![json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "capabilities": {
                        "textDocumentSync": 1,
                        "completionProvider": {
                            "triggerCharacters": [".", "@", ":", "#"]
                        },
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "documentSymbolProvider": true,
                        "referencesProvider": true,
                        "renameProvider": true,
                        "documentFormattingProvider": true,
                        "codeActionProvider": true,
                        "signatureHelpProvider": {
                            "triggerCharacters": ["(", ","]
                        }
                    },
                    "serverInfo": {
                        "name": "foar-lsp",
                        "version": crate::version()
                    }
                }
            })]),
            "initialized" => None,
            "shutdown" => {
                self.shutdown = true;
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null })])
            }
            "exit" => {
                std::process::exit(if self.shutdown { 0 } else { 1 });
            }
            "textDocument/didOpen" => {
                let uri = params["textDocument"]["uri"].as_str()?.to_string();
                let text = params["textDocument"]["text"].as_str()?.to_string();
                self.docs.insert(uri.clone(), text);
                Some(vec![self.diagnostics_notification(&uri)])
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"].as_str()?.to_string();
                if let Some(changes) = params["contentChanges"].as_array() {
                    if let Some(last) = changes.last().and_then(|c| c["text"].as_str()) {
                        self.docs.insert(uri.clone(), last.to_string());
                    }
                }
                Some(vec![self.diagnostics_notification(&uri)])
            }
            "textDocument/didSave" => {
                let uri = params["textDocument"]["uri"].as_str()?.to_string();
                if let Some(text) = params["text"].as_str() {
                    self.docs.insert(uri.clone(), text.to_string());
                }
                Some(vec![self.diagnostics_notification(&uri)])
            }
            "textDocument/didClose" => {
                if let Some(uri) = params["textDocument"]["uri"].as_str() {
                    self.docs.remove(uri);
                    return Some(vec![json!({
                        "jsonrpc": "2.0",
                        "method": "textDocument/publishDiagnostics",
                        "params": { "uri": uri, "diagnostics": [] }
                    })]);
                }
                None
            }
            "textDocument/completion" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let items = self.completions(uri, line, col);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": items })])
            }
            "textDocument/hover" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let hover = self.hover(uri, line, col);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": hover })])
            }
            "textDocument/definition" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let loc = self.definition(uri, line, col);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": loc })])
            }
            "textDocument/documentSymbol" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let syms = self.document_symbols(uri);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": syms })])
            }
            "textDocument/references" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let locs = self.references(uri, line, col);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": locs })])
            }
            "textDocument/rename" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let new_name = params["newName"].as_str().unwrap_or("");
                let edit = self.rename(uri, line, col, new_name);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": edit })])
            }
            "textDocument/formatting" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let edits = self.formatting(uri);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": edits })])
            }
            "textDocument/codeAction" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let diags = params["context"]["diagnostics"].as_array().cloned().unwrap_or_default();
                let actions = self.code_actions(uri, &diags);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": actions })])
            }
            "textDocument/signatureHelp" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let line = params["position"]["line"].as_u64().unwrap_or(0) as usize;
                let col = params["position"]["character"].as_u64().unwrap_or(0) as usize;
                let sig = self.signature_help(uri, line, col);
                Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": sig })])
            }
            _ => {
                if id.is_some() {
                    Some(vec![json!({ "jsonrpc": "2.0", "id": id, "result": Value::Null })])
                } else {
                    None
                }
            }
        }
    }

    fn load_project_files(&self, uri: &str) -> Vec<(String, String)> {
        let src = self.docs.get(uri).cloned().unwrap_or_default();
        if let Some(path) = uri_to_path(uri) {
            if let (Some(root), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
                let entry_norm = name.to_string();
                if let Ok(files) = crate::project::load(&entry_norm, &mut |rel| {
                    if rel == entry_norm {
                        return Some(src.clone());
                    }
                    let full = root.join(rel);
                    let f_uri = path_to_uri(&full);
                    if let Some(open) = self.docs.get(&f_uri) {
                        return Some(open.clone());
                    }
                    std::fs::read_to_string(full).ok()
                }) {
                    return files
                        .into_iter()
                        .map(|f| {
                            let u = if f.path == entry_norm { uri.to_string() } else { path_to_uri(&root.join(&f.path)) };
                            (u, f.src)
                        })
                        .collect();
                }
            }
        }
        vec![(uri.to_string(), src)]
    }

    fn compile_uri_with_warnings(&self, uri: &str) -> Result<(crate::ast::Program, Vec<crate::Diagnostic>), crate::CompileError> {
        let src = self.docs.get(uri).cloned().unwrap_or_default();
        if let Some(path) = uri_to_path(uri) {
            if let (Some(root), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
                let entry_norm = name.to_string();
                return crate::project::load(&entry_norm, &mut |rel| {
                    if rel == entry_norm {
                        return Some(src.clone());
                    }
                    let full = root.join(rel);
                    let f_uri = path_to_uri(&full);
                    if let Some(open) = self.docs.get(&f_uri) {
                        return Some(open.clone());
                    }
                    std::fs::read_to_string(full).ok()
                })
                .and_then(|files| crate::project::compile_files_with_warnings(&files));
            }
        }
        crate::compile_with_warnings(&src)
    }

    fn diagnostics_notification(&self, uri: &str) -> Value {
        let mut diagnostics = Vec::new();
        let entry_name = uri_to_path(uri)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
        match self.compile_uri_with_warnings(uri) {
            Ok((_prog, warnings)) => {
                for w in warnings {
                    // Only publish warnings belonging to the requested file (or single-file buffer)
                    if let (Some(wf), Some(en)) = (&w.file, &entry_name) {
                        if wf != en {
                            continue;
                        }
                    }
                    let line = w.line.saturating_sub(1);
                    let col = w.col.saturating_sub(1);
                    let end_col = w.end_col.saturating_sub(1).max(col + 1);
                    let msg = match &w.hint {
                        Some(h) => format!("{} ({})", w.message, h),
                        None => w.message,
                    };
                    diagnostics.push(json!({
                        "range": {
                            "start": { "line": line, "character": col },
                            "end": { "line": line, "character": end_col }
                        },
                        "severity": if w.severity == crate::Severity::Error { 1 } else { 2 },
                        "code": w.code,
                        "source": "foar",
                        "message": msg
                    }));
                }
            }
            Err(err) => {
                let line = err.line.saturating_sub(1);
                let col = err.col.saturating_sub(1);
                diagnostics.push(json!({
                    "range": {
                        "start": { "line": line, "character": col },
                        "end": { "line": line, "character": col + 1 }
                    },
                    "severity": 1,
                    "source": "foar",
                    "message": err.message
                }));
            }
        }
        json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": diagnostics
            }
        })
    }

    fn scan_symbols_in(uri: &str, src: &str) -> Vec<SymbolInfo> {
        let mut out = Vec::new();
        for (line_idx, raw) in src.lines().enumerate() {
            let trimmed = raw.trim_start();
            let indent = raw.len() - trimmed.len();
            let rest_ident = |prefix: &str| -> Option<(String, usize)> {
                let after = trimmed.strip_prefix(prefix)?.trim_start();
                let ident: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if ident.is_empty() {
                    None
                } else {
                    let col = raw.find(&ident).unwrap_or(indent);
                    Some((ident, col))
                }
            };
            let specs: &[(&str, &str, u32)] = &[
                ("lazy view ", "view", 5),
                ("view ", "view", 5),
                ("data ", "data", 23),
                ("enum ", "enum", 10),
                ("extern async fn ", "extern fn", 12),
                ("extern fn ", "extern fn", 12),
                ("fn ", "fn", 12),
                ("context ", "context", 2),
                ("region ", "region", 2),
                ("initial state ", "state", 10),
                ("terminal state ", "state", 10),
                ("state ", "state", 10),
                ("effect ", "effect", 6),
            ];
            for &(prefix, kind, lsp_kind) in specs {
                if let Some((name, col)) = rest_ident(prefix) {
                    out.push(SymbolInfo {
                        kind,
                        lsp_kind,
                        name,
                        detail: trimmed.to_string(),
                        line: line_idx,
                        col,
                        uri: uri.to_string(),
                    });
                    break;
                }
            }
        }
        out
    }

    fn collect_project_symbols(&self, uri: &str) -> Vec<SymbolInfo> {
        let mut out = Vec::new();
        for (f_uri, content) in self.load_project_files(uri) {
            out.extend(Self::scan_symbols_in(&f_uri, &content));
        }
        out
    }

    fn word_at(&self, uri: &str, line: usize, col: usize) -> Option<String> {
        let src = self.docs.get(uri)?;
        let text = src.lines().nth(line)?;
        let bytes = text.as_bytes();
        let mut idx = col.min(bytes.len());
        if idx == bytes.len() && idx > 0 {
            idx -= 1;
        }
        let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if !bytes.get(idx).is_some_and(|&b| is_word(b)) {
            if idx > 0 && bytes.get(idx - 1).is_some_and(|&b| is_word(b)) {
                idx -= 1;
            } else {
                return None;
            }
        }
        let mut start = idx;
        while start > 0 && is_word(bytes[start - 1]) {
            start -= 1;
        }
        let mut end = idx;
        while end < bytes.len() && is_word(bytes[end]) {
            end += 1;
        }
        Some(text[start..end].to_string())
    }

    fn completions(&self, uri: &str, line: usize, col: usize) -> Vec<Value> {
        let mut items = Vec::new();
        // Member completions after `Name.` (enums, contexts, regions!)
        if let Some(src) = self.docs.get(uri) {
            if let Some(l) = src.lines().nth(line) {
                let prefix = &l[..col.min(l.len())];
                if let Some(before_dot) = prefix.strip_suffix('.') {
                    let target: String = before_dot
                        .chars()
                        .rev()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    if let Ok((prog, _)) = self.compile_uri_with_warnings(uri) {
                        if let Some(en) = prog.enums.iter().find(|e| e.name == target) {
                            for v in &en.variants {
                                let detail = match &v.payload_type {
                                    Some(pt) => format!("{}.{}({})", en.name, v.name, pt),
                                    None => format!("{}.{}", en.name, v.name),
                                };
                                items.push(json!({ "label": v.name, "kind": 20, "detail": detail }));
                            }
                            return items;
                        }
                        if let Some(ctx) = prog.contexts.iter().find(|c| c.name == target) {
                            for s in &ctx.stores {
                                items.push(json!({ "label": s.name, "kind": 5, "detail": format!("store {}: {}", s.name, s.store_type) }));
                            }
                            for d in &ctx.derived {
                                items.push(json!({ "label": d.name, "kind": 12, "detail": format!("let {}: {}", d.name, d.derived_type) }));
                            }
                            for ef in &ctx.effects {
                                items.push(json!({ "label": ef.name, "kind": 2, "detail": format!("effect {}()", ef.name) }));
                            }
                            return items;
                        }
                    }
                }
            }
        }

        for &(kw, doc) in KEYWORDS {
            items.push(json!({ "label": kw, "kind": 14, "detail": "keyword", "documentation": doc }));
        }
        for &(el, doc) in BUILTIN_ELEMENTS {
            items.push(json!({ "label": el, "kind": 7, "detail": "FOAR built-in element", "documentation": doc }));
        }
        let mut seen = std::collections::HashSet::new();
        for sym in self.collect_project_symbols(uri) {
            if !seen.insert(sym.name.clone()) {
                continue;
            }
            let kind = match sym.kind {
                "view" => 7,
                "data" => 22,
                "enum" => 13,
                "extern fn" | "fn" => 3,
                "context" | "region" => 9,
                _ => 6,
            };
            items.push(json!({ "label": sym.name, "kind": kind, "detail": sym.detail }));
        }
        items
    }

    fn hover(&self, uri: &str, line: usize, col: usize) -> Value {
        let Some(word) = self.word_at(uri, line, col) else { return Value::Null };
        if let Some(sym) = self.collect_project_symbols(uri).into_iter().find(|s| s.name == word) {
            return json!({ "contents": { "kind": "markdown", "value": format!("```foar\n{}\n```", sym.detail) } });
        }
        if let Some((_, doc)) = BUILTIN_ELEMENTS.iter().find(|(k, _)| *k == word) {
            return json!({ "contents": { "kind": "markdown", "value": format!("**`{}`** (FOAR built-in)\n\n{}", word, doc) } });
        }
        if let Some((_, doc)) = KEYWORDS.iter().find(|(k, _)| *k == word) {
            return json!({ "contents": { "kind": "markdown", "value": format!("**`{}`** (keyword)\n\n{}", word, doc) } });
        }
        Value::Null
    }

    fn definition(&self, uri: &str, line: usize, col: usize) -> Value {
        let Some(word) = self.word_at(uri, line, col) else { return Value::Null };
        if let Some(sym) = self.collect_project_symbols(uri).into_iter().find(|s| s.name == word) {
            return json!({
                "uri": sym.uri,
                "range": {
                    "start": { "line": sym.line, "character": sym.col },
                    "end": { "line": sym.line, "character": sym.col + sym.name.len() }
                }
            });
        }
        Value::Null
    }

    fn document_symbols(&self, uri: &str) -> Vec<Value> {
        let Some(src) = self.docs.get(uri) else { return Vec::new() };
        Self::scan_symbols_in(uri, src)
            .into_iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "kind": s.lsp_kind,
                    "location": {
                        "uri": s.uri,
                        "range": {
                            "start": { "line": s.line, "character": s.col },
                            "end": { "line": s.line, "character": s.col + s.name.len() }
                        }
                    }
                })
            })
            .collect()
    }

    fn find_word_occurrences(src: &str, word: &str) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        let wb = word.as_bytes();
        let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        for (line_idx, line) in src.lines().enumerate() {
            let b = line.as_bytes();
            let mut i = 0;
            while i + wb.len() <= b.len() {
                // Skip line comments
                if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
                    break;
                }
                // Skip string literals
                if b[i] == b'"' {
                    i += 1;
                    while i < b.len() {
                        if b[i] == b'\\' { i += 2; continue; }
                        if b[i] == b'"' { i += 1; break; }
                        i += 1;
                    }
                    continue;
                }
                if &b[i..i + wb.len()] == wb {
                    let left_ok = i == 0 || !is_word(b[i - 1]);
                    let right_ok = i + wb.len() == b.len() || !is_word(b[i + wb.len()]);
                    if left_ok && right_ok {
                        out.push((line_idx, i, i + wb.len()));
                        i += wb.len();
                        continue;
                    }
                }
                i += 1;
            }
        }
        out
    }

    fn references(&self, uri: &str, line: usize, col: usize) -> Vec<Value> {
        let Some(word) = self.word_at(uri, line, col) else { return Vec::new() };
        let mut out = Vec::new();
        for (f_uri, content) in self.load_project_files(uri) {
            for (l, start, end) in Self::find_word_occurrences(&content, &word) {
                out.push(json!({
                    "uri": f_uri,
                    "range": {
                        "start": { "line": l, "character": start },
                        "end": { "line": l, "character": end }
                    }
                }));
            }
        }
        out
    }

    fn rename(&self, uri: &str, line: usize, col: usize, new_name: &str) -> Value {
        if new_name.is_empty() || !new_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Value::Null;
        }
        let Some(word) = self.word_at(uri, line, col) else { return Value::Null };
        let mut changes = serde_json::Map::new();
        for (f_uri, content) in self.load_project_files(uri) {
            let edits: Vec<Value> = Self::find_word_occurrences(&content, &word)
                .into_iter()
                .map(|(l, start, end)| {
                    json!({
                        "range": {
                            "start": { "line": l, "character": start },
                            "end": { "line": l, "character": end }
                        },
                        "newText": new_name
                    })
                })
                .collect();
            if !edits.is_empty() {
                changes.insert(f_uri, Value::Array(edits));
            }
        }
        json!({ "changes": changes })
    }

    fn formatting(&self, uri: &str) -> Vec<Value> {
        let Some(src) = self.docs.get(uri) else { return Vec::new() };
        let formatted = crate::fmt::format_source(src);
        if formatted == *src {
            return Vec::new();
        }
        let line_count = src.lines().count();
        let last_len = src.lines().last().map(|l| l.len()).unwrap_or(0);
        vec![json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": line_count, "character": last_len }
            },
            "newText": formatted
        })]
    }

    fn code_actions(&self, uri: &str, diagnostics: &[Value]) -> Vec<Value> {
        let Some(src) = self.docs.get(uri) else { return Vec::new() };
        let lines: Vec<&str> = src.lines().collect();
        let mut actions = Vec::new();
        for diag in diagnostics {
            let msg = diag["message"].as_str().unwrap_or("");
            let line = diag["range"]["start"]["line"].as_u64().unwrap_or(0) as usize;
            let raw_line = lines.get(line).copied().unwrap_or("");
            // Quick fix 1: missing `alt:` on Image
            if msg.contains("Image needs `alt:`") {
                if let Some(rp) = raw_line.rfind(')') {
                    actions.push(json!({
                        "title": "Add `alt: \"\"` to Image",
                        "kind": "quickfix",
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": { "start": { "line": line, "character": rp }, "end": { "line": line, "character": rp } },
                                    "newText": ", alt: \"\""
                                }]
                            }
                        }
                    }));
                }
            }
            // Quick fix 2: missing `label:` on Input / Button / Svg / Iframe
            if msg.contains("needs `label:`") {
                if let Some(rp) = raw_line.rfind(')') {
                    actions.push(json!({
                        "title": "Add `label: \"\"`",
                        "kind": "quickfix",
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": { "start": { "line": line, "character": rp }, "end": { "line": line, "character": rp } },
                                    "newText": ", label: \"\""
                                }]
                            }
                        }
                    }));
                }
            }
            // Quick fix 3: non-exhaustive match arm
            if let Some(idx) = msg.find("doesn't handle ") {
                let missing = msg[idx + "doesn't handle ".len()..]
                    .split(&[':', '\n'][..])
                    .next()
                    .unwrap_or("")
                    .trim();
                if !missing.is_empty() && !missing.contains("every value") {
                    let stub: String = missing
                        .split(',')
                        .map(|v| format!("    {} => {{}},\n", v.trim()))
                        .collect();
                    actions.push(json!({
                        "title": format!("Insert missing match arm(s): {}", missing),
                        "kind": "quickfix",
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": { "start": { "line": line + 1, "character": 0 }, "end": { "line": line + 1, "character": 0 } },
                                    "newText": stub
                                }]
                            }
                        }
                    }));
                }
            }
        }
        actions
    }

    fn signature_help(&self, uri: &str, line: usize, col: usize) -> Value {
        let Some(src) = self.docs.get(uri) else { return Value::Null };
        let Some(text) = src.lines().nth(line) else { return Value::Null };
        let prefix = &text[..col.min(text.len())];
        // Walk back to the enclosing `Name(` call
        let bytes = prefix.as_bytes();
        let mut depth = 0i32;
        let mut open_pos = None;
        let mut commas = 0usize;
        for i in (0..bytes.len()).rev() {
            match bytes[i] {
                b')' => depth += 1,
                b'(' => {
                    if depth == 0 {
                        open_pos = Some(i);
                        break;
                    }
                    depth -= 1;
                }
                b',' if depth == 0 => commas += 1,
                _ => {}
            }
        }
        let Some(op) = open_pos else { return Value::Null };
        let before = prefix[..op].trim_end();
        let callee: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if callee.is_empty() {
            return Value::Null;
        }
        let Ok((prog, _)) = self.compile_uri_with_warnings(uri) else { return Value::Null };
        let (label, params): (String, Vec<String>) = if let Some(v) = prog.views.iter().find(|v| v.name == callee) {
            let ps: Vec<String> = v.params.iter().map(|p| format!("{}: {}", p.name, p.param_type)).collect();
            (format!("view {}({})", v.name, ps.join(", ")), ps)
        } else if let Some(f) = prog.functions.iter().find(|f| f.name == callee) {
            let ps: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.param_type)).collect();
            (format!("fn {}({}) -> {}", f.name, ps.join(", "), f.return_type), ps)
        } else if let Some(ex) = prog.externs.iter().find(|e| e.name == callee) {
            let ps: Vec<String> = ex.params.iter().map(|p| format!("{}: {}", p.name, p.param_type)).collect();
            (format!("extern fn {}({}) -> {}", ex.name, ps.join(", "), ex.return_type), ps)
        } else {
            return Value::Null;
        };
        let param_infos: Vec<Value> = params.iter().map(|p| json!({ "label": p })).collect();
        json!({
            "signatures": [{
                "label": label,
                "parameters": param_infos
            }],
            "activeSignature": 0,
            "activeParameter": commas.min(params.len().saturating_sub(1))
        })
    }
}
