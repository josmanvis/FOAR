//! Recursive-descent parser for .foar sources.
use crate::ast::*;
use crate::css::{self, Ctx, Hoisted, NestedKind, StyleBlock, Value};
use crate::diagnostics::Diagnostic;
use crate::lexer::{lex, Kind, Token};
use crate::transpile::{is_js_reserved_word, rust_idioms_to_js};
use serde_json::{Map, Value as J};

#[path = "matching.rs"]
mod matching;

#[derive(Debug, Clone, serde::Serialize)]
pub struct CompileError {
    pub message: String,
    pub line: usize,
    pub col: usize,
    /// Project-relative path of the file the error is in (multi-file builds).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Byte offset into the compiled source (remapped to `file`/`line`/`col`).
    #[serde(skip)]
    pub offset: usize,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{}:{}:{}: {}", file, self.line, self.col, self.message),
            None => write!(f, "{}:{}: {}", self.line, self.col, self.message),
        }
    }
}

fn err_at(src: &str, at: usize, message: String) -> CompileError {
    let at = at.min(src.len());
    let line = src[..at].matches('\n').count() + 1;
    let col = at - src[..at].rfind('\n').map(|i| i + 1).unwrap_or(0) + 1;
    CompileError { message, line, col, file: None, offset: at }
}

type PResult<T> = Result<T, CompileError>;

pub struct Parser<'s> {
    src: &'s str,
    toks: Vec<Token>,
    pos: usize,
    hoisted: Hoisted,
    cur_view: Option<String>,
    cls_counter: usize,
    /// named style -> the styles it `@use`s (expanded onto elements after parsing)
    style_uses: std::collections::HashMap<String, Vec<String>>,
    /// declared view / data names (duplicates are errors: views are global by name)
    declared: std::collections::HashSet<String>,
    /// every element tag used, with its position (checked against views + built-ins)
    tag_refs: Vec<(String, usize)>,
    /// all enums of the program (pre-scanned, so code can use them before their declaration)
    enums: matching::Enums,
    /// first error found while joining expressions (join_js can't return one)
    deferred: std::cell::RefCell<Option<CompileError>>,
    match_id: std::cell::Cell<usize>,
    /// declared types of the current view's params / stores / lets (+ effect params)
    var_types: std::collections::HashMap<String, String>,
    /// captured expressions/statements/view-calls to typecheck once all decls are parsed
    check_items: Vec<crate::typecheck::CheckItem>,
    /// the state whose render/effects are being parsed
    cur_state: Option<String>,
    /// `-> on_x(Handler)` in render blocks: (view, state, handler, offset)
    handler_refs: Vec<(String, String, String, usize)>,
    /// `-> on_x(Cart.Add)`: (view, "Cart", "Add", offset)
    ctx_handler_refs: Vec<(String, String, String, usize)>,
    /// `-> on_x(...)` on a sub-view element: (target view, event, offset)
    view_event_refs: Vec<(String, String, usize)>,
    /// events each view emits (`emit name(...)` in any of its effects)
    emits: std::cell::RefCell<std::collections::HashMap<String, std::collections::HashSet<String>>>,
    /// active lexical locals in the current render tree (List / Route bindings)
    render_locals: Vec<(String, Option<String>)>,
    /// non-fatal warnings collected during parsing (e.g. static WCAG CSS lints W302/W303/W304)
    warnings: Vec<Diagnostic>,
    /// current view uses `@state` rules (requires a host element wrapper)
    view_uses_state_style: bool,
    /// nesting depth inside `Svg { ... }` so bare SVG child primitives (`Path`, `Line`, ...) don't collide with user views
    in_svg_depth: usize,
    /// active region name while parsing `region Name { ... }`
    cur_region: Option<String>,
    /// top-level `view Name` declarations pre-scanned so user views can cleanly shadow HTML5 semantic tags (e.g. `view Header`)
    declared_views: std::collections::HashSet<String>,
}

/// Elements the runtime provides (web/foar-runtime.js mountNode/mountElement).
/// Every DOM event an element can handle: React's DOM events in snake_case, plus
/// FOAR's `on_enter` and `on_resize`. Each also has an `_capture` variant.
/// Keep in sync with DOM_EVENTS in web/foar-runtime.js (test/tooling.test.js checks).
pub const DOM_EVENTS: &[&str] = &[
    "on_click", "on_double_click", "on_context_menu", "on_mouse_down", "on_mouse_up", "on_mouse_move",
    "on_mouse_over", "on_mouse_out", "on_mouse_enter", "on_mouse_leave", "on_aux_click", "on_pointer_down",
    "on_pointer_up", "on_pointer_move", "on_pointer_cancel", "on_pointer_over", "on_pointer_out", "on_pointer_enter",
    "on_pointer_leave", "on_got_pointer_capture", "on_lost_pointer_capture", "on_touch_start", "on_touch_move", "on_touch_end",
    "on_touch_cancel", "on_wheel", "on_scroll", "on_scroll_end", "on_key_down", "on_key_up",
    "on_key_press", "on_enter", "on_focus", "on_blur", "on_input", "on_before_input",
    "on_change", "on_submit", "on_reset", "on_invalid", "on_select", "on_copy",
    "on_cut", "on_paste", "on_composition_start", "on_composition_update", "on_composition_end", "on_drag_start",
    "on_drag_end", "on_drop", "on_drag", "on_drag_enter", "on_drag_leave", "on_drag_over",
    "on_load", "on_error", "on_abort", "on_can_play", "on_can_play_through", "on_duration_change",
    "on_emptied", "on_encrypted", "on_ended", "on_loaded_data", "on_loaded_metadata", "on_load_start",
    "on_pause", "on_play", "on_playing", "on_progress", "on_rate_change", "on_seeked",
    "on_seeking", "on_stalled", "on_suspend", "on_time_update", "on_volume_change", "on_waiting",
    "on_animation_start", "on_animation_end", "on_animation_iteration", "on_animation_cancel", "on_transition_start", "on_transition_end",
    "on_transition_run", "on_transition_cancel", "on_toggle", "on_before_toggle", "on_cancel", "on_close",
    "on_resize",
];

/// `on_click`, or a capture-phase `on_click_capture`.
pub fn is_dom_event(name: &str) -> bool {
    DOM_EVENTS.contains(&name) || name.strip_suffix("_capture").is_some_and(|b| DOM_EVENTS.contains(&b))
}

const CORE_BUILTIN_ELEMENTS: &[&str] = &[
    // Core UI & layout (reserved: views cannot reuse these names)
    "Text", "Heading", "Button", "Input", "TextArea", "Checkbox", "RichText", "Image", "Spinner",
    "Row", "Column", "List", "VirtualList", "If", "Match", "Router", "Route", "Link", "Slot", "Portal", "Catch",
    "Form", "Select", "Option", "Slider", "Progress", "Island", "Dialog",
    "Host", "Video", "Audio", "Canvas", "Svg", "Iframe", "El",
    // Prefixed inline SVG primitives
    "SvgPath", "SvgCircle", "SvgRect", "SvgLine", "SvgPolyline", "SvgPolygon", "SvgGroup", "SvgDefs", "SvgUse", "SvgText",
];

/// Semantic HTML5 & Table built-ins. Automatically available unless the program declares a custom `view` with the same name (e.g. `view Header`).
const HTML_SEMANTIC_ELEMENTS: &[&str] = &[
    "Span", "P", "Ul", "Ol", "Li", "Label", "Code", "Pre",
    "Header", "Nav", "Main", "Aside", "Footer", "Section", "Article", "Details", "Summary",
    "Table", "Thead", "Tbody", "Tfoot", "Tr", "Th", "Td",
];

/// Bare SVG child primitives allowed lexically inside `Svg { ... }` without colliding with top-level user view names like `view Line`.
const SVG_CHILD_ELEMENTS: &[&str] = &[
    "Path", "Circle", "Rect", "Line", "Polyline", "Polygon", "G", "Defs", "Use",
];

const UNIVERSAL_ATTRS: &[&str] = &[
    "key", "label", "role", "aria", "data", "attrs", "title", "tab_index",
    "drag", "drag_text", "class", "id", "slot", "disabled", "autofocus",
    "enter", "exit", "ref", "morph", "interactive",
];

fn allowed_named_args(tag: &str) -> &'static [&'static str] {
    match tag {
        "Heading" => &["level", "text"],
        "Button" => &["type", "text"],
        "Link" => &["to", "href", "replace", "target", "rel"],
        "Input" => &["value", "placeholder", "secure", "type", "name", "readonly", "required", "maxlength", "minlength", "pattern", "autocomplete", "accept", "multiple", "min", "max", "step"],
        "TextArea" => &["value", "placeholder", "name", "rows", "cols", "readonly", "required", "maxlength"],
        "Checkbox" => &["checked", "name", "required", "indeterminate"],
        "RichText" => &["value", "placeholder", "editable"],
        "Image" => &["src", "alt", "width", "height", "loading", "decoding", "referrer_policy", "crossorigin"],
        "Host" => &["name", "props"],
        "Video" => &["src", "src_object", "poster", "preload", "controls", "autoplay", "loop", "muted", "playsinline", "width", "height"],
        "Audio" => &["src", "src_object", "preload", "controls", "autoplay", "loop", "muted"],
        "Canvas" => &["width", "height"],
        "Svg" => &["view_box", "width", "height", "preserve_aspect_ratio", "fill", "stroke", "stroke_width"],
        "Path" | "SvgPath" => &["d", "fill", "stroke", "stroke_width", "stroke_linecap", "stroke_linejoin", "opacity", "transform", "fill_rule", "clip_rule"],
        "Circle" | "SvgCircle" => &["cx", "cy", "r", "fill", "stroke", "stroke_width", "opacity", "transform"],
        "Rect" | "SvgRect" => &["x", "y", "width", "height", "rx", "ry", "fill", "stroke", "stroke_width", "opacity", "transform"],
        "Line" | "SvgLine" => &["x1", "y1", "x2", "y2", "stroke", "stroke_width", "stroke_linecap", "opacity", "transform"],
        "Polyline" | "Polygon" | "SvgPolyline" | "SvgPolygon" => &["points", "fill", "stroke", "stroke_width", "stroke_linecap", "stroke_linejoin", "opacity", "transform"],
        "G" | "SvgGroup" => &["fill", "stroke", "stroke_width", "opacity", "transform", "clip_path"],
        "Defs" | "SvgDefs" => &[],
        "Use" | "SvgUse" => &["href", "x", "y", "width", "height", "fill", "transform"],
        "SvgText" => &["x", "y", "dx", "dy", "fill", "font_size", "text_anchor", "dominant_baseline"],
        "Iframe" => &["src", "srcdoc", "sandbox", "allow", "loading", "width", "height"],
        "Dialog" => &["open"],
        "Form" => &["action", "method", "novalidate"],
        "Select" => &["value", "name", "multiple", "required"],
        "Option" => &["value", "selected"],
        "Slider" => &["value", "min", "max", "step", "name"],
        "Progress" => &["value", "max"],
        "Portal" => &["target"],
        "Slot" => &["name"],
        "Route" => &["path"],
        "Island" => &["client"],
        "List" => &["empty", "key"],
        "VirtualList" => &["empty", "key", "item_height", "height", "overscan"],
        "El" => &["tag"],
        "Label" => &["for", "html_for"],
        "Details" => &["open"],
        "Th" | "Td" => &["colspan", "rowspan", "scope"],
        _ => &[],
    }
}

impl<'s> Parser<'s> {
    pub fn new(src: &'s str) -> PResult<Self> {
        let toks = lex(src).map_err(|at| err_at(src, at, "Unexpected character".to_string()))?;
        let enums = matching::prescan_enums(src, &toks);
        let mut declared_views = std::collections::HashSet::new();
        let mut depth = 0i32;
        for i in 0..toks.len() {
            let t = &src[toks[i].start..toks[i].end];
            if toks[i].kind != Kind::Str && toks[i].kind != Kind::Eof {
                if t == "{" { depth += 1; }
                else if t == "}" { depth -= 1; }
                else if depth == 0 && t == "view" {
                    if let Some(next) = toks.get(i + 1) {
                        if next.kind == Kind::Ident {
                            declared_views.insert(src[next.start..next.end].to_string());
                        }
                    }
                }
            }
        }
        Ok(Self {
            src,
            toks,
            pos: 0,
            hoisted: Hoisted::default(),
            cur_view: None,
            cls_counter: 0,
            style_uses: Default::default(),
            declared: Default::default(),
            tag_refs: Vec::new(),
            enums,
            deferred: Default::default(),
            match_id: Default::default(),
            var_types: Default::default(),
            check_items: Vec::new(),
            cur_state: None,
            handler_refs: Vec::new(),
            ctx_handler_refs: Vec::new(),
            view_event_refs: Vec::new(),
            emits: Default::default(),
            render_locals: Vec::new(),
            warnings: Vec::new(),
            view_uses_state_style: false,
            in_svg_depth: 0,
            cur_region: None,
            declared_views,
        })
    }

    fn is_builtin_element(&self, tag: &str) -> bool {
        CORE_BUILTIN_ELEMENTS.contains(&tag)
            || (HTML_SEMANTIC_ELEMENTS.contains(&tag) && !self.declared_views.contains(tag))
            || (self.in_svg_depth > 0 && SVG_CHILD_ELEMENTS.contains(&tag))
    }

    pub fn take_warnings(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.warnings)
    }

    // ---- token helpers ----------------------------------------------------
    fn tok(&self, i: usize) -> &Token {
        &self.toks[i.min(self.toks.len() - 1)]
    }
    fn peek(&self) -> &Token {
        self.tok(self.pos)
    }
    fn peek_at(&self, off: usize) -> &Token {
        self.tok(self.pos + off)
    }
    fn text(&self, t: &Token) -> &str {
        &self.src[t.start..t.end]
    }
    fn at_end(&self) -> bool {
        self.peek().kind == Kind::Eof
    }
    fn tok_is(&self, t: &Token, s: &str) -> bool {
        t.kind != Kind::Str && t.kind != Kind::Eof && self.text(t) == s
    }
    fn is(&self, s: &str) -> bool {
        self.tok_is(self.peek(), s)
    }
    fn is_at(&self, off: usize, s: &str) -> bool {
        self.tok_is(self.peek_at(off), s)
    }
    fn advance(&mut self) -> Token {
        let t = self.peek().clone();
        if t.kind != Kind::Eof {
            self.pos += 1;
        }
        t
    }
    fn describe(&self) -> String {
        let t = self.peek();
        if t.kind == Kind::Eof { "end of file".to_string() } else { self.text(t).to_string() }
    }
    fn err<T>(&self, msg: impl Into<String>) -> PResult<T> {
        Err(err_at(self.src, self.peek().start, msg.into()))
    }
    fn expect(&mut self, s: &str) -> PResult<Token> {
        if self.is(s) { Ok(self.advance()) } else { self.err(format!("Expected '{}', got '{}'", s, self.describe())) }
    }
    fn expect_ident(&mut self) -> PResult<String> {
        if self.peek().kind == Kind::Ident {
            let t = self.advance();
            Ok(self.text(&t).to_string())
        } else {
            self.err(format!("Expected identifier, got '{}'", self.describe()))
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.is(s) {
            self.advance();
            true
        } else {
            false
        }
    }

    // ---- reconstruction ---------------------------------------------------
    /// Tokens -> JS, keeping the author's spacing; strings become JS literals
    /// (template literals when they interpolate), then Rust idioms are rewritten.
    /// (`Enum.Variant` and `match` are lowered first, see matching.rs.)
    fn join_js(&self, toks: &[Token]) -> String {
        if toks.is_empty() {
            return "undefined".to_string();
        }
        rust_idioms_to_js(&self.raw_join(toks, false))
    }
    /// Tokens -> CSS text, keeping the author's spacing.
    fn join_css(&self, toks: &[Token]) -> String {
        let mut out = String::new();
        for (i, t) in toks.iter().enumerate() {
            if i > 0 && t.start > toks[i - 1].end {
                out.push(' ');
            }
            out.push_str(self.text(t));
        }
        out.trim().to_string()
    }

    // ---- program ----------------------------------------------------------
    pub fn parse_program(self) -> PResult<Program> {
        self.parse_program_with_warnings().map(|(p, _)| p)
    }

    pub fn parse_program_with_warnings(mut self) -> PResult<(Program, Vec<Diagnostic>)> {
        let mut data_decls = Vec::new();
        let mut views = Vec::new();
        // CSS is emitted by kind, not in file order, so splitting a program into
        // files never changes the cascade: theme, named styles, keyframes,
        // `css { }` blocks, then view/element styles (which use doubled classes).
        let mut chunks: Vec<(u8, std::ops::Range<usize>)> = Vec::new();
        let mut enums = Vec::new();
        let mut externs = Vec::new();
        let mut functions = Vec::new();
        let mut contexts = Vec::new();
        let mut tests = Vec::new();
        while !self.at_end() {
            let first = self.hoisted.rules.len();
            let kind = match self.text(self.peek()) {
                "theme" => 0,
                "style" => 1,
                "@keyframes" | "keyframes" => 2,
                "css" => 3,
                _ => 4,
            };
            self.parse_top_level(&mut data_decls, &mut views, &mut enums, &mut externs, &mut functions, &mut contexts, &mut tests)?;
            if let Some(e) = self.deferred.borrow_mut().take() {
                return Err(e);
            }
            chunks.push((kind, first..self.hoisted.rules.len()));
        }
        let mut css_rules = Vec::with_capacity(self.hoisted.rules.len());
        for k in 0..=4 {
            for (_, r) in chunks.iter().filter(|(c, _)| *c == k) {
                css_rules.extend_from_slice(&self.hoisted.rules[r.clone()]);
            }
        }
        self.hoisted.rules = css_rules;
        // A tag that is neither a built-in element nor a declared view: usually a
        // missing import or a renamed view.
        let view_names: std::collections::HashSet<&str> = views.iter().map(|v| v.name.as_str()).collect();
        if let Some((tag, at)) = self.tag_refs.iter().find(|(t, _)| {
            !view_names.contains(t.as_str())
                && !CORE_BUILTIN_ELEMENTS.contains(&t.as_str())
                && !HTML_SEMANTIC_ELEMENTS.contains(&t.as_str())
        }) {
            let hint = if tag.starts_with(|c: char| c.is_ascii_uppercase()) { " (is the file that declares it imported?)" } else { "" };
            return Err(err_at(self.src, *at, format!("Unknown view or element '{}'{}", tag, hint)));
        }
        // Static type check across the whole program (stores, lets, data literals,
        // field accesses, view props, effects, transitions, contexts, fns, and extern fns).
        self.check_view_events(&views)?;
        self.check_context_handlers(&views, &contexts)?;
        crate::typecheck::check_program(self.src, &data_decls, &enums, &externs, &functions, &contexts, &views, &self.check_items)?;
        // `style A { @use B; }` then `.style(A)`: the element needs B's class too.
        // Done after parsing because named styles may be declared after their use.
        let mut views = views;
        for v in &mut views {
            if let Some(st) = &mut v.style {
                expand_uses(st, &self.style_uses);
            }
            for s in &mut v.states {
                for el in &mut s.render {
                    expand_element(el, &self.style_uses);
                }
            }
        }
        if let Some(e) = self.deferred.borrow_mut().take() {
            return Err(e);
        }
        let full_css = self.hoisted.css();
        let legacy_view_hosts = css_uses_class(&full_css, "f4-view-host");
        for v in &mut views {
            if legacy_view_hosts || css_uses_class(&full_css, &format!("f4-view-{}", v.name)) {
                v.wrapperless = false;
                continue;
            }
            // Also collapse views whose only style is the legacy `style { display: contents; }` workaround
            if !v.wrapperless && v.states.iter().all(|s| s.a11y.is_none()) {
                if let Some(st) = &v.style {
                    if st.dynamic.is_empty() && st.cls.as_deref() == Some(&format!("f4-{}", v.name)) {
                        let own_sel = format!(".f4-{0}.f4-{0}", v.name);
                        let matching_rules: Vec<&String> = self.hoisted.rules.iter().filter(|r| r.contains(&own_sel)).collect();
                        if matching_rules.len() == 1 && matching_rules[0].as_str() == format!("{}{{display:contents}}", own_sel) {
                            v.wrapperless = true;
                            v.style = None;
                        }
                    }
                }
            }
        }
        let lw = LegacyWrappers {
            list: css_uses_class(&full_css, "f4-list"),
            if_block: css_uses_class(&full_css, "f4-if"),
            match_block: css_uses_class(&full_css, "f4-match"),
            slot: css_uses_class(&full_css, "f4-slot"),
            catch_block: css_uses_class(&full_css, "f4-catch"),
            router: css_uses_class(&full_css, "f4-router"),
        };
        let wrappers = if lw.is_empty() { None } else { Some(lw) };
        let program = Program { kind: "Program", data_decls, enums, externs, functions, contexts, views, css: full_css, tests, wrappers };
        let mut warnings = self.warnings;
        let (_graphs, fsm_diags) = crate::fsm::verify_program(self.src, &program);
        for d in fsm_diags {
            if d.severity == crate::diagnostics::Severity::Error {
                return Err(d.to_compile_error());
            }
            warnings.push(d);
        }
        for d in crate::a11y::check_program_a11y(self.src, &program) {
            if d.severity == crate::diagnostics::Severity::Error {
                return Err(d.to_compile_error());
            }
            warnings.push(d);
        }
        Ok((program, warnings))
    }

    fn parse_top_level(
        &mut self,
        data_decls: &mut Vec<DataDecl>,
        views: &mut Vec<ViewDecl>,
        enums: &mut Vec<EnumDecl>,
        externs: &mut Vec<ExternDecl>,
        functions: &mut Vec<FnDecl>,
        contexts: &mut Vec<ContextDecl>,
        tests: &mut Vec<TestDecl>,
    ) -> PResult<()> {
        {
            if self.is("import") && self.peek_at(1).kind == Kind::Str {
                // `import "./components/Row.foar"`
                self.advance();
                self.advance();
                self.eat(";");
            } else if self.is("import") && self.is_at(1, "{") {
                // Scoped named import: `import { TaskRow, Status as S } from "./task_row.foar";`
                self.advance(); // import
                self.expect("{")?;
                while !self.at_end() && !self.is("}") {
                    self.expect_ident()?;
                    if self.eat("as") {
                        self.expect_ident()?;
                    }
                    self.eat(",");
                }
                self.expect("}")?;
                self.expect("from")?;
                if self.peek().kind != Kind::Str {
                    return self.err("Expected module path string after `from`");
                }
                self.advance();
                self.eat(";");
            } else if self.is("extern") {
                externs.push(self.parse_extern()?);
            } else if self.is("fn") {
                functions.push(self.parse_fn()?);
            } else if self.is("context") {
                contexts.push(self.parse_context()?);
            } else if self.is("data") {
                data_decls.push(self.parse_data()?);
            } else if self.is("enum") {
                enums.push(self.parse_enum()?);
            } else if self.is("lazy") && self.is_at(1, "view") {
                self.advance();
                let mut v = self.parse_view()?;
                v.is_lazy = true;
                views.push(v);
            } else if self.is("view") {
                views.push(self.parse_view()?);
            } else if self.is("test") && self.peek_at(1).kind == Kind::Str {
                tests.push(self.parse_test()?);
            } else if self.is("theme") {
                self.parse_theme()?;
            } else if self.is("style") && self.peek_at(1).kind == Kind::Ident && self.is_at(2, "{") {
                self.parse_named_style()?;
            } else if self.is("css") && self.is_at(1, "{") {
                self.parse_raw_css()?;
            } else if self.is("@keyframes") || self.is("keyframes") {
                self.advance();
                self.parse_keyframes_body()?;
            } else {
                return self.err(format!("Unexpected top-level token '{}'", self.describe()));
            }
        }
        Ok(())
    }

    fn parse_test(&mut self) -> PResult<TestDecl> {
        self.expect("test")?;
        let tok = self.advance();
        let name = crate::lexer::unescape(self.text(&tok));
        let body = self.parse_balanced_braces()?;
        let js_body = if body.is_empty() { String::new() } else { rust_idioms_to_js(&self.raw_join(&body, true)) };
        Ok(TestDecl { name, js_body })
    }

    fn parse_fn(&mut self) -> PResult<FnDecl> {
        self.expect("fn")?;
        let name = self.declare("Function")?;
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.at_end() && !self.is(")") {
            let pname = self.expect_ident()?;
            self.expect(":")?;
            let param_type = self.parse_type()?;
            self.eat(",");
            params.push(Param { name: pname, param_type, default: None });
        }
        self.expect(")")?;
        let return_type = if self.eat("->") { self.parse_type()? } else { "any".to_string() };
        let body = self.parse_balanced_braces()?;
        self.check_items.push(crate::typecheck::CheckItem::FnBody {
            name: name.clone(),
            params: params.clone(),
            return_type: return_type.clone(),
            tokens: body.clone(),
        });
        let saved = self.var_types.clone();
        self.var_types.clear();
        for p in &params {
            self.var_types.insert(p.name.clone(), p.param_type.clone());
        }
        let js_body = if body.is_empty() { String::new() } else { rust_idioms_to_js(&self.raw_join(&body, true)) };
        self.var_types = saved;
        Ok(FnDecl { name, params, return_type, js_body })
    }

    fn parse_context(&mut self) -> PResult<ContextDecl> {
        self.expect("context")?;
        let name = self.declare("Context")?;
        self.cur_view = Some(format!("@ctx:{}", name));
        self.var_types.clear();
        self.expect("{")?;
        let mut stores = Vec::new();
        let mut derived = Vec::new();
        let mut effects = Vec::new();
        let mut subscriptions = Vec::new();
        let mut regions = Vec::new();
        while !self.at_end() && !self.is("}") {
            if self.is("store") {
                self.advance();
                let sat = self.peek().start;
                let sname = self.expect_ident()?;
                self.check_binding_ident(&sname, sat, false)?;
                let store_type = if self.eat(":") { self.parse_type()? } else { "any".to_string() };
                self.expect("=")?;
                let mut init = Vec::new();
                while !self.at_end() && !self.is(";") {
                    init.push(self.advance());
                }
                if init.is_empty() {
                    return self.err(format!("Expected an initial value for store {}", sname));
                }
                self.expect(";")?;
                self.var_types.insert(sname.clone(), store_type.clone());
                self.check_items.push(crate::typecheck::CheckItem::StoreInit {
                    view: format!("@ctx:{}", name),
                    name: sname.clone(),
                    declared: store_type.clone(),
                    tokens: init.clone(),
                    at: init.first().map(|t| t.start).unwrap_or(sat),
                });
                stores.push(Store { name: sname, store_type, init_expr: self.join_js(&init) });
            } else if self.is("let") {
                self.advance();
                let dat = self.peek().start;
                let dname = self.expect_ident()?;
                self.check_binding_ident(&dname, dat, false)?;
                let derived_type = if self.eat(":") { self.parse_type()? } else { "any".to_string() };
                self.expect("=")?;
                let mut expr = Vec::new();
                while !self.at_end() && !self.is(";") {
                    expr.push(self.advance());
                }
                if expr.is_empty() {
                    return self.err(format!("Expected a value for let {}", dname));
                }
                self.expect(";")?;
                self.var_types.insert(dname.clone(), derived_type.clone());
                self.check_items.push(crate::typecheck::CheckItem::DerivedInit {
                    view: format!("@ctx:{}", name),
                    name: dname.clone(),
                    declared: derived_type.clone(),
                    tokens: expr.clone(),
                    at: expr.first().map(|t| t.start).unwrap_or(dat),
                });
                derived.push(Derived { name: dname, derived_type, expr: self.join_js(&expr) });
            } else if self.is("effect") {
                effects.push(self.parse_effect()?);
            } else if self.is("on_interval") || self.is("subscribe") {
                subscriptions.push(self.parse_subscription()?);
            } else if self.is("region") {
                regions.push(self.parse_region()?);
            } else {
                return self.err(format!("Unexpected token '{}' inside context {}", self.describe(), name));
            }
        }
        self.expect("}")?;
        self.cur_view = None;
        Ok(ContextDecl { name, stores, derived, effects, subscriptions, regions })
    }

    fn parse_extern(&mut self) -> PResult<ExternDecl> {
        self.expect("extern")?;
        let is_async = self.eat("async");
        self.expect("fn")?;
        let name = self.declare("Extern function")?;
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.at_end() && !self.is(")") {
            let pname = self.expect_ident()?;
            self.expect(":")?;
            let param_type = self.parse_type()?;
            self.eat(",");
            params.push(Param { name: pname, param_type, default: None });
        }
        self.expect(")")?;
        let return_type = if self.eat("->") { self.parse_type()? } else { "Void".to_string() };
        self.eat(";");
        Ok(ExternDecl { name, params, return_type, is_async })
    }

    fn parse_type_params(&mut self) -> PResult<Vec<String>> {
        let mut params = Vec::new();
        if self.eat("<") {
            while !self.at_end() && !self.is(">") {
                params.push(self.expect_ident()?);
                self.eat(",");
            }
            self.expect(">")?;
        }
        Ok(params)
    }

    fn parse_type(&mut self) -> PResult<String> {
        // Function type `(A, B) -> R` or unit type `()`
        if self.eat("(") {
            let mut arg_types = Vec::new();
            while !self.at_end() && !self.is(")") {
                arg_types.push(self.parse_type()?);
                self.eat(",");
            }
            self.expect(")")?;
            if self.eat("->") {
                let ret = self.parse_type()?;
                return Ok(format!("Fn({}) -> {}", arg_types.join(", "), ret));
            }
            if arg_types.is_empty() {
                return Ok("()".to_string());
            }
            return Ok(arg_types.join(", "));
        }
        let base = self.expect_ident()?;
        if base == "Fn" && self.eat("(") {
            let mut arg_types = Vec::new();
            while !self.at_end() && !self.is(")") {
                arg_types.push(self.parse_type()?);
                self.eat(",");
            }
            self.expect(")")?;
            let ret = if self.eat("->") { self.parse_type()? } else { "Void".to_string() };
            return Ok(format!("Fn({}) -> {}", arg_types.join(", "), ret));
        }
        if self.eat("<") {
            let mut inner = vec![self.parse_type()?];
            while self.eat(",") {
                inner.push(self.parse_type()?);
            }
            self.expect(">")?;
            return Ok(format!("{}<{}>", base, inner.join(", ")));
        }
        Ok(base)
    }

    fn check_binding_ident(&self, name: &str, at: usize, is_view_param: bool) -> PResult<()> {
        if is_js_reserved_word(name) {
            return Err(err_at(
                self.src,
                at,
                format!("'{}' is a JavaScript reserved word and cannot be used as an identifier (use '{}_name' or rename it)", name, name),
            ));
        }
        if is_view_param && name == "slot" {
            return Err(err_at(
                self.src,
                at,
                "'slot' is reserved for named Slot projection (`slot: \"header\"`) and cannot be a view prop name: rename the prop (e.g. `at` or `slot_name`)".to_string(),
            ));
        }
        Ok(())
    }

    /// A top-level name (view or data type); each may be declared once per program.
    fn declare(&mut self, what: &str) -> PResult<String> {
        let at = self.peek().start;
        let name = self.expect_ident()?;
        if !self.declared.insert(format!("{}:{}", what, name)) {
            return Err(err_at(self.src, at, format!("{} '{}' is already declared (views and data types are shared by every file of a program)", what, name)));
        }
        Ok(name)
    }

    fn parse_data(&mut self) -> PResult<DataDecl> {
        self.expect("data")?;
        let name = self.declare("Data type")?;
        let type_params = self.parse_type_params()?;
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.at_end() && !self.is("}") {
            let fname = self.expect_ident()?;
            self.expect(":")?;
            let field_type = self.parse_type()?;
            self.eat(",");
            fields.push(Field { name: fname, field_type });
        }
        self.expect("}")?;
        Ok(DataDecl { kind: "DataDecl", name, type_params, fields })
    }

    // ---- views ------------------------------------------------------------
    fn parse_view(&mut self) -> PResult<ViewDecl> {
        self.expect("view")?;
        let name_at = self.peek().start;
        let name = self.declare("View")?;
        if CORE_BUILTIN_ELEMENTS.contains(&name.as_str()) || name == "Else" || name == "Fallback" {
            return Err(err_at(self.src, name_at, format!("'{}' is a built-in element: give the view another name", name)));
        }
        let type_params = self.parse_type_params()?;
        self.cur_view = Some(name.clone());
        self.cls_counter = 0;
        self.view_uses_state_style = false;
        self.var_types.clear();
        let mut params = Vec::new();
        if self.eat("(") {
            while !self.at_end() && !self.is(")") {
                let pat = self.peek().start;
                let pname = self.expect_ident()?;
                self.check_binding_ident(&pname, pat, true)?;
                self.expect(":")?;
                let param_type = self.parse_type()?;
                // `check: bool = false`: the prop becomes optional
                let mut default = None;
                if self.eat("=") {
                    let at = self.peek().start;
                    let toks = self.collect_arg_tokens();
                    if toks.is_empty() {
                        return self.err(format!("Expected a default value for prop {}", pname));
                    }
                    default = Some(self.join_js(&toks));
                    self.check_items.push(crate::typecheck::CheckItem::ParamDefault { view: name.clone(), name: pname.clone(), declared: param_type.clone(), tokens: toks, at });
                }
                self.eat(",");
                self.var_types.insert(pname.clone(), param_type.clone());
                params.push(Param { name: pname, param_type, default });
            }
            self.expect(")")?;
        }
        self.expect("{")?;
        let mut uses = Vec::new();
        let mut derived = Vec::new();
        let mut stores = Vec::new();
        let mut style = None;
        let mut on_unmount = None;
        let mut animations: Vec<(StateAnim, usize, usize)> = Vec::new();
        let mut states = Vec::new();
        let mut regions = Vec::new();
        while !self.at_end() && !self.is("}") {
            if self.is("use") {
                self.advance();
                let ctx_name = self.expect_ident()?;
                uses.push(ctx_name);
                while self.eat(",") {
                    uses.push(self.expect_ident()?);
                }
                self.eat(";");
            } else if self.is("store") {
                self.advance();
                let sat = self.peek().start;
                let sname = self.expect_ident()?;
                self.check_binding_ident(&sname, sat, false)?;
                let store_type = if self.eat(":") { self.parse_type()? } else { "any".to_string() };
                self.expect("=")?;
                let mut init = Vec::new();
                while !self.at_end() && !self.is(";") {
                    init.push(self.advance());
                }
                if init.is_empty() {
                    return self.err(format!("Expected an initial value for store {}", sname));
                }
                self.expect(";")?;
                self.var_types.insert(sname.clone(), store_type.clone());
                self.check_items.push(crate::typecheck::CheckItem::StoreInit {
                    view: name.clone(),
                    name: sname.clone(),
                    declared: store_type.clone(),
                    tokens: init.clone(),
                    at: init.first().map(|t| t.start).unwrap_or(sat),
                });
                stores.push(Store { name: sname, store_type, init_expr: self.join_js(&init) });
            } else if self.is("let") || self.is("computed") {
                // `let total = items.len();` (or `computed total = ...;`) — derived reactive value
                self.advance();
                let dat = self.peek().start;
                let dname = self.expect_ident()?;
                self.check_binding_ident(&dname, dat, false)?;
                let derived_type = if self.eat(":") { self.parse_type()? } else { "any".to_string() };
                self.expect("=")?;
                let mut expr = Vec::new();
                while !self.at_end() && !self.is(";") {
                    expr.push(self.advance());
                }
                if expr.is_empty() {
                    return self.err(format!("Expected a value for let {}", dname));
                }
                self.expect(";")?;
                self.var_types.insert(dname.clone(), derived_type.clone());
                self.check_items.push(crate::typecheck::CheckItem::DerivedInit {
                    view: name.clone(),
                    name: dname.clone(),
                    declared: derived_type.clone(),
                    tokens: expr.clone(),
                    at: expr.first().map(|t| t.start).unwrap_or(dat),
                });
                derived.push(Derived { name: dname, derived_type, expr: self.join_js(&expr) });
            } else if self.is("style") {
                let st_at = self.peek().start;
                self.advance();
                self.expect("{")?;
                let block = self.parse_style_block()?;
                self.expect("}")?;
                self.record_style_a11y(&block, st_at, false);
                let ctx = Ctx { view: Some(&name), is_host: true, allow_dynamic: true };
                style = Some(self.compile_style(&block, &format!("f4-{}", name), &ctx, false)?);
            } else if self.is("animate") {
                animations.push(self.parse_animate()?);
            } else if self.is("keyframes") || self.is("@keyframes") {
                self.advance();
                self.parse_keyframes_body()?;
            } else if self.is("on_unmount") {
                self.advance();
                let body = self.parse_balanced_braces()?;
                self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                    view: name.clone(),
                    params: Vec::new(),
                    tokens: body.clone(),
                });
                on_unmount = Some(self.effect_body(&body));
            } else if self.is("region") {
                regions.push(self.parse_region()?);
            } else if self.is("state") || (self.is("initial") && self.is_at(1, "state")) || (self.is("terminal") && self.is_at(1, "state")) {
                states.push(self.parse_state()?);
            } else {
                return self.err(format!("Unexpected token '{}' inside view {}", self.describe(), name));
            }
        }
        self.expect("}")?;
        self.check_handlers(&name, &states)?;
        // Verify state-edge animation targets refer to real states of this view (or `*`).
        let state_names: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
        let mut verified_anims = Vec::with_capacity(animations.len());
        for (anim, from_at, to_at) in animations {
            if anim.from != "*" && !state_names.contains(&anim.from.as_str()) {
                let hint = crate::typecheck::did_you_mean(&anim.from, state_names.iter().copied());
                return Err(err_at(self.src, from_at, format!("View {} has no state '{}' in animate rule{}", name, anim.from, hint)));
            }
            if anim.to != "*" && !state_names.contains(&anim.to.as_str()) {
                let hint = crate::typecheck::did_you_mean(&anim.to, state_names.iter().copied());
                return Err(err_at(self.src, to_at, format!("View {} has no state '{}' in animate rule{}", name, anim.to, hint)));
            }
            verified_anims.push(anim);
        }
        let initial_state = states.iter().find(|s| s.is_initial).map(|s| s.name.clone());
        // A view with no host style, no @state rules, and no state-level a11y wrapper
        // can mount wrapperless (comment-anchor fragment) when used as a sub-view.
        let has_state_a11y = states.iter().any(|s| s.a11y.is_some());
        let wrapperless = style.is_none() && !self.view_uses_state_style && !has_state_a11y;
        self.cur_view = None;
        Ok(ViewDecl {
            kind: "ViewDecl",
            name,
            type_params,
            params,
            uses,
            stores,
            derived,
            style,
            animations: verified_anims,
            on_unmount,
            states,
            is_lazy: false,
            wrapperless,
            initial_state,
            regions,
        })
    }

    fn record_style_a11y(&mut self, block: &StyleBlock, at: usize, is_spinner: bool) {
        for issue in css::check_style_a11y(block, is_spinner) {
            self.warnings.push(
                Diagnostic::warning(self.src, at, 1, issue.code, issue.message).with_hint(issue.hint),
            );
        }
    }

    /// Orthogonal / parallel state machine region inside a view or context:
    /// `region Mic { initial state Unmuted { effect Toggle() { transition Muted; } } state Muted { ... } }`
    fn parse_region(&mut self) -> PResult<RegionDecl> {
        self.expect("region")?;
        let rname = self.expect_ident()?;
        let prev_region = self.cur_region.replace(rname.clone());
        self.expect("{")?;
        let mut rstates = Vec::new();
        while !self.at_end() && !self.is("}") {
            let is_initial = self.eat("initial");
            let is_terminal = self.eat("terminal");
            self.expect("state")?;
            let sname = self.expect_ident()?;
            let mut params = Vec::new();
            if self.eat("(") {
                while !self.at_end() && !self.is(")") {
                    let pname = self.expect_ident()?;
                    self.expect(":")?;
                    let pty = self.parse_type()?;
                    self.eat(",");
                    params.push(Param { name: pname, param_type: pty, default: None });
                }
                self.expect(")")?;
            }
            let mut effects = Vec::new();
            let mut on_enter = None;
            let mut on_exit = None;
            if self.eat("{") {
                while !self.at_end() && !self.is("}") {
                    if self.is("effect") {
                        effects.push(self.parse_effect()?);
                    } else if self.is("on_enter") {
                        self.advance();
                        let body = self.parse_balanced_braces()?;
                        if let Some(view) = &self.cur_view {
                            self.check_items.push(crate::typecheck::CheckItem::RegionEffectBody {
                                view: view.clone(),
                                region: rname.clone(),
                                params: params.clone(),
                                tokens: body.clone(),
                            });
                        }
                        on_enter = Some(self.effect_body(&body));
                    } else if self.is("on_exit") {
                        self.advance();
                        let body = self.parse_balanced_braces()?;
                        if let Some(view) = &self.cur_view {
                            self.check_items.push(crate::typecheck::CheckItem::RegionEffectBody {
                                view: view.clone(),
                                region: rname.clone(),
                                params: params.clone(),
                                tokens: body.clone(),
                            });
                        }
                        on_exit = Some(self.effect_body(&body));
                    } else {
                        self.cur_region = prev_region;
                        return self.err(format!("Unexpected token '{}' in region state {}.{}", self.describe(), rname, sname));
                    }
                }
                self.expect("}")?;
            } else {
                self.eat(";");
            }
            rstates.push(RegionStateDecl { name: sname, is_initial, is_terminal, params, effects, on_enter, on_exit });
        }
        self.cur_region = prev_region;
        self.expect("}")?;
        if rstates.is_empty() {
            return self.err(format!("Region '{}' must declare at least one state", rname));
        }
        let initial_state = rstates
            .iter()
            .find(|s| s.is_initial)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| rstates[0].name.clone());
        Ok(RegionDecl { name: rname, initial_state, states: rstates })
    }

    /// First-class reactive subscription:
    /// - `on_interval(3000) { ... }`
    /// - `subscribe stream_expr { msg => { ... } }`
    fn parse_subscription(&mut self) -> PResult<SubscriptionDecl> {
        if self.eat("on_interval") {
            self.expect("(")?;
            let mut ms_toks = Vec::new();
            let mut depth = 0i32;
            while !self.at_end() {
                if depth == 0 && self.is(")") {
                    break;
                }
                if self.is("(") || self.is("[") || self.is("{") { depth += 1; }
                else if self.is(")") || self.is("]") || self.is("}") { depth -= 1; }
                ms_toks.push(self.advance());
            }
            self.expect(")")?;
            let source_expr = self.join_js(&ms_toks);
            let body_toks = self.parse_balanced_braces()?;
            if let Some(view) = &self.cur_view {
                self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                    view: view.clone(),
                    params: Vec::new(),
                    tokens: body_toks.clone(),
                });
            }
            let body = self.effect_body(&body_toks);
            return Ok(SubscriptionDecl { kind: "interval".to_string(), source_expr, binding: None, body });
        }
        self.expect("subscribe")?;
        let mut src_toks = Vec::new();
        let mut depth = 0i32;
        while !self.at_end() {
            if depth == 0 && self.is("{") {
                break;
            }
            if self.is("(") || self.is("[") { depth += 1; }
            else if self.is(")") || self.is("]") { depth -= 1; }
            src_toks.push(self.advance());
        }
        let source_expr = self.join_js(&src_toks);
        self.expect("{")?;
        let mut binding = None;
        let mut params = Vec::new();
        if self.peek().kind == Kind::Ident && self.is_at(1, "=>") {
            let b = self.expect_ident()?;
            self.expect("=>")?;
            binding = Some(b.clone());
            params.push(Param { name: b, param_type: "any".to_string(), default: None });
        }
        let body_toks = if self.is("{") {
            let inner = self.parse_balanced_braces()?;
            self.expect("}")?;
            inner
        } else {
            let mut inner = Vec::new();
            let mut d = 1i32;
            while !self.at_end() && d > 0 {
                if self.is("{") { d += 1; }
                else if self.is("}") {
                    d -= 1;
                    if d == 0 { break; }
                }
                inner.push(self.advance());
            }
            self.expect("}")?;
            inner
        };
        if let Some(view) = &self.cur_view {
            self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                view: view.clone(),
                params: params.clone(),
                tokens: body_toks.clone(),
            });
        }
        let mut body = self.effect_body(&body_toks);
        body.params = params;
        Ok(SubscriptionDecl { kind: "stream".to_string(), source_expr, binding, body })
    }

    /// `animate From -> To { enter: fade-up; exit: fade; duration: 180ms; easing: spring; }`
    /// Supports `*` wildcards on either side (`animate * -> * { crossfade; }`).
    fn parse_animate(&mut self) -> PResult<(StateAnim, usize, usize)> {
        self.expect("animate")?;
        let from_at = self.peek().start;
        let from = if self.eat("*") { "*".to_string() } else { self.expect_ident()? };
        self.expect("->")?;
        let to_at = self.peek().start;
        let to = if self.eat("*") { "*".to_string() } else { self.expect_ident()? };
        self.expect("{")?;
        let mut enter = None;
        let mut exit = None;
        let mut duration = None;
        let mut easing = None;
        let mut reduced = None;
        while !self.at_end() && !self.is("}") {
            let key_at = self.peek().start;
            let key = self.expect_ident()?;
            if key == "crossfade" {
                self.eat(";");
                enter = Some("fade".to_string());
                exit = Some("fade".to_string());
                continue;
            }
            self.expect(":")?;
            let mut val_toks = Vec::new();
            while !self.at_end() && !self.is(";") && !self.is("}") {
                val_toks.push(self.advance());
            }
            self.eat(";");
            let raw = self.join_css(&val_toks).trim().trim_matches('"').to_string();
            match key.as_str() {
                "enter" => enter = Some(raw.replace(' ', "")),
                "exit" => exit = Some(raw.replace(' ', "")),
                "duration" => {
                    let s = raw.replace(' ', "");
                    let ms = if let Some(n) = s.strip_suffix("ms") {
                        n.parse::<f64>().ok().map(|v| v.max(0.0).round() as u32)
                    } else if let Some(n) = s.strip_suffix('s') {
                        n.parse::<f64>().ok().map(|v| (v.max(0.0) * 1000.0).round() as u32)
                    } else {
                        s.parse::<f64>().ok().map(|v| v.max(0.0).round() as u32)
                    };
                    let Some(ms) = ms else {
                        return Err(err_at(self.src, key_at, format!("Invalid animation duration '{}': use e.g. `180ms` or `0.2s`", raw)));
                    };
                    duration = Some(ms);
                }
                "easing" => easing = Some(raw),
                "reduced" => reduced = Some(raw),
                _ => {
                    return Err(err_at(
                        self.src,
                        key_at,
                        format!("Unknown animate property '{}': use enter, exit, duration, easing, reduced, or crossfade", key),
                    ));
                }
            }
        }
        self.expect("}")?;
        Ok((StateAnim { from, to, enter, exit, duration, easing, reduced }, from_at, to_at))
    }

    fn compile_style(&mut self, block: &StyleBlock, cls: &str, ctx: &Ctx, dedup: bool) -> PResult<Style> {
        css::compile_block_opts(block, cls, ctx, &mut self.hoisted, dedup).map_err(|m| err_at(self.src, self.peek().start, m))
    }

    fn parse_opt_hook_params(&mut self, default_type: &str) -> PResult<Vec<Param>> {
        let mut params = Vec::new();
        if self.eat("(") {
            while !self.at_end() && !self.is(")") {
                let pname = self.expect_ident()?;
                let param_type = if self.eat(":") { self.parse_type()? } else { default_type.to_string() };
                self.eat(",");
                params.push(Param { name: pname, param_type, default: None });
            }
            self.expect(")")?;
        }
        Ok(params)
    }

    fn parse_state(&mut self) -> PResult<StateDecl> {
        let is_initial = self.eat("initial");
        let is_terminal = self.eat("terminal");
        self.expect("state")?;
        let name = self.expect_ident()?;
        // Optional typed state payload parameters: `state SaveError(message: String)`
        let mut params = Vec::new();
        if self.eat("(") {
            while !self.at_end() && !self.is(")") {
                let pat = self.peek().start;
                let pname = self.expect_ident()?;
                self.check_binding_ident(&pname, pat, false)?;
                self.expect(":")?;
                let param_type = self.parse_type()?;
                self.eat(",");
                params.push(Param { name: pname, param_type, default: None });
            }
            self.expect(")")?;
        }
        let saved_vars = self.var_types.clone();
        for p in &params {
            self.var_types.insert(p.name.clone(), p.param_type.clone());
            self.render_locals.push((p.name.clone(), Some(format!("Type:{}", p.param_type))));
        }
        self.cur_state = Some(name.clone());
        self.expect("{")?;
        let mut render = Vec::new();
        let mut effects = Vec::new();
        let mut on_enter = None;
        let mut on_exit = None;
        let mut on_error = None;
        let mut on_unmount = None;
        let mut key_handlers = Vec::new();
        let mut a11y = None;
        let mut subscriptions = Vec::new();
        while !self.at_end() && !self.is("}") {
            if self.is("render") {
                self.advance();
                self.expect("{")?;
                render = self.parse_render_block()?;
                self.expect("}")?;
            } else if self.is("a11y") {
                a11y = Some(self.parse_state_a11y()?);
            } else if self.is("on_interval") || self.is("subscribe") {
                subscriptions.push(self.parse_subscription()?);
            } else if self.is("effect") {
                let eff = self.parse_effect()?;
                // Note: state payload params are also in scope for effects in this state
                if let Some(crate::typecheck::CheckItem::EffectBody { params: ep, .. }) = self.check_items.last_mut() {
                    for sp in &params {
                        if !ep.iter().any(|p| p.name == sp.name) {
                            ep.push(sp.clone());
                        }
                    }
                }
                effects.push(eff);
            } else if self.is("on_enter") {
                self.advance();
                let body = self.parse_balanced_braces()?;
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                        view: view.clone(),
                        params: params.clone(),
                        tokens: body.clone(),
                    });
                }
                on_enter = Some(self.effect_body(&body));
            } else if self.is("on_exit") {
                self.advance();
                let mut hparams = self.parse_opt_hook_params("any")?;
                let body = self.parse_balanced_braces()?;
                let mut check_params = params.clone();
                check_params.extend(hparams.clone());
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                        view: view.clone(),
                        params: check_params,
                        tokens: body.clone(),
                    });
                }
                let saved = self.var_types.clone();
                for p in &hparams {
                    self.var_types.insert(p.name.clone(), p.param_type.clone());
                }
                let mut eb = self.effect_body(&body);
                eb.params = std::mem::take(&mut hparams);
                self.var_types = saved;
                on_exit = Some(eb);
            } else if self.is("on_error") {
                self.advance();
                let mut hparams = self.parse_opt_hook_params("String")?;
                let body = self.parse_balanced_braces()?;
                let mut check_params = params.clone();
                check_params.extend(hparams.clone());
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                        view: view.clone(),
                        params: check_params,
                        tokens: body.clone(),
                    });
                }
                let saved = self.var_types.clone();
                for p in &hparams {
                    self.var_types.insert(p.name.clone(), p.param_type.clone());
                }
                let mut eb = self.effect_body(&body);
                eb.params = std::mem::take(&mut hparams);
                self.var_types = saved;
                on_error = Some(eb);
            } else if self.is("on_unmount") {
                self.advance();
                let body = self.parse_balanced_braces()?;
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                        view: view.clone(),
                        params: params.clone(),
                        tokens: body.clone(),
                    });
                }
                on_unmount = Some(self.effect_body(&body));
            } else if self.is("on_key") {
                self.advance();
                self.expect("(")?;
                if self.peek().kind != Kind::Str {
                    return self.err("on_key expects a key shortcut string, e.g. `on_key(\"Escape\") { … }`");
                }
                let tok = self.advance();
                let combo = crate::lexer::unescape(self.text(&tok));
                self.expect(")")?;
                let body = self.parse_balanced_braces()?;
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                        view: view.clone(),
                        params: params.clone(),
                        tokens: body.clone(),
                    });
                }
                key_handlers.push(KeyHandler { combo, body: self.effect_body(&body) });
            } else {
                return self.err(format!("Unexpected token '{}' in state {}", self.describe(), name));
            }
        }
        self.expect("}")?;
        for _ in &params {
            self.render_locals.pop();
        }
        self.var_types = saved_vars;
        self.cur_state = None;
        Ok(StateDecl {
            kind: "StateDecl",
            name,
            is_initial,
            is_terminal,
            params,
            render,
            effects,
            on_enter,
            on_exit,
            on_error,
            on_unmount,
            key_handlers,
            a11y,
            subscriptions,
        })
    }

    fn parse_state_a11y(&mut self) -> PResult<StateA11y> {
        self.expect("a11y")?;
        self.expect("{")?;
        let mut out = StateA11y::default();
        while !self.at_end() && !self.is("}") {
            let key_at = self.peek().start;
            let key = self.expect_ident()?;
            self.expect(":")?;
            let mut val_toks = Vec::new();
            while !self.at_end() && !self.is(";") && !self.is(",") && !self.is("}") {
                val_toks.push(self.advance());
            }
            self.eat(";");
            self.eat(",");
            let raw = self.join_css(&val_toks).trim().to_string();
            let unquoted = raw.trim_matches('"').to_string();
            match key.as_str() {
                "role" => out.role = Some(unquoted),
                "modal" => out.modal = Some(raw == "true"),
                "label" => out.label = Some(self.join_js(&val_toks)),
                "announce" => out.announce = Some(self.join_js(&val_toks)),
                "live" => out.live = Some(unquoted),
                "busy" => out.busy = Some(raw == "true"),
                "focus" => out.focus = Some(unquoted),
                "restore_focus" => out.restore_focus = Some(raw == "true"),
                "escape" => {
                    if let (Some(v), Some(st)) = (&self.cur_view, &self.cur_state) {
                        self.handler_refs.push((v.clone(), st.clone(), unquoted.clone(), key_at));
                    }
                    out.escape = Some(unquoted);
                }
                _ => {
                    return Err(err_at(
                        self.src,
                        key_at,
                        format!("Unknown a11y property '{}': use role, modal, label, announce, live, busy, focus, restore_focus, or escape", key),
                    ));
                }
            }
        }
        self.expect("}")?;
        Ok(out)
    }

    fn parse_render_block(&mut self) -> PResult<Vec<UiElement>> {
        let mut out = Vec::new();
        while !self.at_end() && !self.is("}") {
            out.push(self.parse_element()?);
        }
        Ok(out)
    }

    fn collect_arg_tokens(&mut self) -> Vec<Token> {
        let mut toks = Vec::new();
        let mut depth = 0i32;
        while !self.at_end() {
            if depth == 0 && (self.is(",") || self.is(")")) {
                break;
            }
            if self.is("(") || self.is("{") || self.is("[") {
                depth += 1;
            } else if self.is(")") || self.is("}") || self.is("]") {
                depth -= 1;
            }
            toks.push(self.advance());
        }
        toks
    }

    fn parse_element(&mut self) -> PResult<UiElement> {
        let at = self.peek().start;
        let tag = self.expect_ident()?;
        let is_builtin = self.is_builtin_element(&tag);
        if !is_builtin {
            self.tag_refs.push((tag.clone(), at));
        }
        let mut el = UiElement {
            kind: "UIElement",
            tag: tag.clone(),
            args: Vec::new(),
            named_args: Map::new(),
            list_binding: None,
            list_expr: None,
            children: Vec::new(),
            events: Map::new(),
            style: None,
            arms: None,
            else_children: None,
            fallback_binding: None,
            ref_name: None,
            morph_id: None,
        };
        if tag == "Else" {
            return Err(err_at(self.src, at, "Else must follow an If block: `If(cond) { … } Else { … }`".to_string()));
        }
        if tag == "Fallback" {
            return Err(err_at(self.src, at, "Fallback must follow a Catch block: `Catch { … } Fallback { err => … }`".to_string()));
        }
        let mut raw_pos_args: Vec<(Vec<Token>, usize)> = Vec::new();
        let mut raw_named_args: Vec<(String, Vec<Token>, usize)> = Vec::new();
        let mut list_src_hint: Option<String> = None;
        if self.eat("(") {
            if tag == "List" || tag == "VirtualList" {
                let mut depth = 1;
                let mut toks = Vec::new();
                while !self.at_end() && depth > 0 {
                    if self.is("(") {
                        depth += 1;
                    } else if self.is(")") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    toks.push(self.advance());
                }
                self.expect(")")?;
                // `List(items, empty: "No notes")` / `VirtualList(items, item_height: 36, height: 400)`:
                // split top-level commas; first segment is items expression, rest are named args.
                let mut segs: Vec<Vec<Token>> = vec![Vec::new()];
                let mut d = 0i32;
                for t in toks {
                    if self.tok_is(&t, "(") || self.tok_is(&t, "[") || self.tok_is(&t, "{") {
                        d += 1;
                    } else if self.tok_is(&t, ")") || self.tok_is(&t, "]") || self.tok_is(&t, "}") {
                        d -= 1;
                    }
                    if d == 0 && self.tok_is(&t, ",") {
                        segs.push(Vec::new());
                    } else {
                        segs.last_mut().unwrap().push(t);
                    }
                }
                let mut segs = segs.into_iter();
                let items_toks = segs.next().unwrap_or_default();
                let items_js = self.join_js(&items_toks);
                list_src_hint = Some(items_js.clone());
                if let Some(view) = &self.cur_view {
                    self.check_items.push(crate::typecheck::CheckItem::RenderExpr {
                        view: view.clone(),
                        locals: self.render_locals.clone(),
                        tokens: items_toks,
                    });
                }
                el.list_expr = Some(items_js);
                for seg in segs {
                    if seg.len() >= 3 && seg[0].kind == Kind::Ident && self.tok_is(&seg[1], ":") {
                        let name = self.text(&seg[0]).to_string();
                        let name_at = seg[0].start;
                        let val_toks = seg[2..].to_vec();
                        self.check_builtin_named_arg(&tag, &name, name_at)?;
                        el.named_args.insert(name.clone(), J::String(self.join_js(&val_toks)));
                        raw_named_args.push((name, val_toks, name_at));
                    } else if !seg.is_empty() {
                        return Err(err_at(self.src, seg[0].start, format!("Expected `name: value` after the {} items expression", tag)));
                    }
                }
            } else {
                while !self.at_end() && !self.is(")") {
                    if self.peek().kind == Kind::Ident && self.is_at(1, ":") {
                        let name_at = self.peek().start;
                        let name = self.expect_ident()?;
                        self.expect(":")?;
                        let arg_at = self.peek().start;
                        let toks = self.collect_arg_tokens();
                        if toks.is_empty() {
                            return Err(err_at(self.src, arg_at, format!("Expected a value after `{}:`", name)));
                        }
                        // `danger: hint: true`: a value went missing between two labels
                        if toks.len() >= 2 && toks[0].kind == Kind::Ident && self.tok_is(&toks[1], ":") {
                            let next = self.text(&toks[0]).to_string();
                            return Err(err_at(self.src, arg_at, format!("Two labels in a row: `{}:` has no value before `{}:`", name, next)));
                        }
                        if el.named_args.contains_key(&name) {
                            return Err(err_at(self.src, name_at, format!("`{}:` is given twice in {}(…)", name, tag)));
                        }
                        if is_builtin {
                            self.check_builtin_named_arg(&tag, &name, name_at)?;
                        }
                        let js_val = self.join_js(&toks);
                        if name == "ref" {
                            el.ref_name = Some(js_val.trim_matches('"').to_string());
                        } else if name == "morph" {
                            el.morph_id = Some(js_val.clone());
                        }
                        el.named_args.insert(name.clone(), J::String(js_val));
                        raw_named_args.push((name, toks, arg_at));
                    } else {
                        let arg_at = self.peek().start;
                        let toks = self.collect_arg_tokens();
                        el.args.push(self.join_js(&toks));
                        raw_pos_args.push((toks, arg_at));
                    }
                    self.eat(",");
                }
                self.expect(")")?;
            }
        }
        // Optional `#ref_name` right after element args (e.g. `Input(...) #search_box`)
        if self.peek().kind == Kind::Special && self.text(self.peek()).starts_with('#') {
            let rtok = self.advance();
            el.ref_name = Some(self.text(&rtok)[1..].to_string());
        }
        // Allow `.style(...)`, `.morph(...)`, and `-> on_*(...)` BEFORE `{ children }` as well as after!
        self.parse_element_modifiers(&tag, is_builtin, &mut el)?;
        if let Some(view) = &self.cur_view {
            if !is_builtin {
                self.check_items.push(crate::typecheck::CheckItem::ViewCall {
                    view: view.clone(),
                    locals: self.render_locals.clone(),
                    target: tag.clone(),
                    pos_args: raw_pos_args.clone(),
                    named_args: raw_named_args.clone(),
                    at,
                });
            } else {
                for (toks, _) in &raw_pos_args {
                    self.check_items.push(crate::typecheck::CheckItem::RenderExpr {
                        view: view.clone(),
                        locals: self.render_locals.clone(),
                        tokens: toks.clone(),
                    });
                }
                for (_, toks, _) in &raw_named_args {
                    self.check_items.push(crate::typecheck::CheckItem::RenderExpr {
                        view: view.clone(),
                        locals: self.render_locals.clone(),
                        tokens: toks.clone(),
                    });
                }
            }
        }
        if tag == "Route" && el.args.is_empty() && !el.named_args.contains_key("path") {
            return Err(err_at(self.src, at, "Route requires a path pattern: `Route(\"/orders/:id\") { … }`".to_string()));
        }
        if tag == "Match" {
            if el.args.len() != 1 {
                return Err(err_at(self.src, at, "Match takes one value: `Match(layout) { … }`".to_string()));
            }
            self.expect("{")?;
            let scrut = el.args[0].clone();
            el.arms = Some(self.parse_render_arms(&scrut, at)?);
            self.expect("}")?;
        } else if self.eat("{") {
            let mut pushed_local = false;
            if (tag == "List" || tag == "VirtualList" || tag == "Route") && self.peek().kind == Kind::Ident && self.is_at(1, "=>") {
                let bname = self.expect_ident()?;
                el.list_binding = Some(bname.clone());
                self.expect("=>")?;
                let hint = if tag == "Route" { Some("RouteParams".to_string()) } else { list_src_hint };
                self.render_locals.push((bname, hint));
                pushed_local = true;
            }
            if tag == "Svg" {
                self.in_svg_depth += 1;
            }
            let children_res = self.parse_render_block();
            if tag == "Svg" {
                self.in_svg_depth -= 1;
            }
            el.children = children_res?;
            if pushed_local {
                self.render_locals.pop();
            }
            self.expect("}")?;
        }
        if tag == "If" && self.is("Else") {
            self.advance();
            if self.is("If") {
                el.else_children = Some(vec![self.parse_element()?]);
            } else {
                self.expect("{")?;
                el.else_children = Some(self.parse_render_block()?);
                self.expect("}")?;
            }
        }
        if tag == "Catch" && self.is("Fallback") {
            self.advance();
            self.expect("{")?;
            let mut pushed_err = false;
            if self.peek().kind == Kind::Ident && self.is_at(1, "=>") {
                let bname = self.expect_ident()?;
                el.fallback_binding = Some(bname.clone());
                self.expect("=>")?;
                self.render_locals.push((bname, Some("CatchError".to_string())));
                pushed_err = true;
            }
            el.else_children = Some(self.parse_render_block()?);
            if pushed_err {
                self.render_locals.pop();
            }
            self.expect("}")?;
        }
        // Modifiers after `{ children }` (standard order)
        self.parse_element_modifiers(&tag, is_builtin, &mut el)?;
        if is_builtin {
            self.check_a11y(&tag, at, &raw_pos_args, &raw_named_args, !el.children.is_empty())?;
        }
        // WCAG 2.1.2 (no keyboard trap): Escape must be able to close a modal
        if tag == "Dialog" && !el.events.contains_key("on_close") {
            return Err(err_at(self.src, at, "Dialog needs `-> on_close(Effect)`: Escape asks to close it, and the effect sets `open:` to false (WCAG 2.1.2)".to_string()));
        }
        Ok(el)
    }

    fn check_builtin_named_arg(&self, tag: &str, name: &str, at: usize) -> PResult<()> {
        if UNIVERSAL_ATTRS.contains(&name) || name.starts_with("data_") {
            return Ok(());
        }
        let allowed = allowed_named_args(tag);
        if allowed.contains(&name) {
            return Ok(());
        }
        let all: Vec<&str> = UNIVERSAL_ATTRS.iter().chain(allowed.iter()).copied().collect();
        let hint = crate::typecheck::did_you_mean(name, all.into_iter());
        Err(err_at(self.src, at, format!("Unknown attribute '{}' on {}{}", name, tag, hint)))
    }

    fn parse_element_modifiers(&mut self, tag: &str, is_builtin: bool, el: &mut UiElement) -> PResult<()> {
        loop {
            if self.eat("->") {
                let ev_at = self.peek().start;
                let ev = self.expect_ident()?;
                if is_builtin && !is_dom_event(&ev) {
                    let alias = match ev.as_str() {
                        "on_hover" => Some(" (use on_mouse_enter / on_mouse_leave, or `@hover { … }` in a style)"),
                        "on_tap" | "on_press" => Some(" (did you mean 'on_click'? It also fires for touch and the keyboard)"),
                        "on_focus_in" => Some(" (did you mean 'on_focus'? It bubbles, like focusin)"),
                        "on_focus_out" => Some(" (did you mean 'on_blur'? It bubbles, like focusout)"),
                        "on_dblclick" => Some(" (did you mean 'on_double_click'?)"),
                        "on_mount" | "on_unmount" => Some(" (use `on_enter { … }` / `on_unmount { … }` in a state, or `Host` callbacks)"),
                        _ => None,
                    };
                    let hint = alias.map(str::to_string).unwrap_or_else(|| crate::typecheck::did_you_mean(&ev, DOM_EVENTS.iter().copied()));
                    return Err(err_at(self.src, ev_at, format!("{} has no event '{}'{}", tag, ev, hint)));
                }
                self.expect("(")?;
                // Inline closure handler: `-> on_click(|e| ...)` or `-> on_click(|| ...)`
                if self.is("|") || self.is("||") {
                    let toks = self.collect_balanced_until_rparen();
                    self.expect(")")?;
                    if let Some(view) = &self.cur_view {
                        self.check_items.push(crate::typecheck::CheckItem::RenderExpr {
                            view: view.clone(),
                            locals: self.render_locals.clone(),
                            tokens: toks.clone(),
                        });
                    }
                    let mut m = Map::new();
                    m.insert("inline".to_string(), J::String(self.join_js(&toks)));
                    el.events.insert(ev, J::Object(m));
                    continue;
                }
                let handler_at = self.peek().start;
                let mut handler = self.expect_ident()?;
                let is_ctx = self.is(".");
                if let (Some(v), Some(st)) = (&self.cur_view, &self.cur_state) {
                    if !is_ctx {
                        self.handler_refs.push((v.clone(), st.clone(), handler.clone(), handler_at));
                    }
                }
                if !is_builtin {
                    self.view_event_refs.push((tag.to_string(), ev.clone(), ev_at));
                }
                if self.eat(".") {
                    let effect = self.expect_ident()?;
                    if let Some(v) = &self.cur_view {
                        self.ctx_handler_refs.push((v.clone(), handler.clone(), effect.clone(), handler_at));
                    }
                    handler.push('.');
                    handler.push_str(&effect);
                }
                // Optional effect arguments: `-> on_click(Pick(item.id, true))` or `-> on_click(Cart.Add(item.id))`
                if self.eat("(") {
                    let mut arg_exprs: Vec<J> = Vec::new();
                    while !self.at_end() && !self.is(")") {
                        let toks = self.collect_arg_tokens();
                        if !toks.is_empty() {
                            if let Some(view) = &self.cur_view {
                                self.check_items.push(crate::typecheck::CheckItem::RenderExpr {
                                    view: view.clone(),
                                    locals: self.render_locals.clone(),
                                    tokens: toks.clone(),
                                });
                            }
                            arg_exprs.push(J::String(self.join_js(&toks)));
                        }
                        self.eat(",");
                    }
                    self.expect(")")?;
                    self.expect(")")?;
                    let mut m = Map::new();
                    m.insert("handler".to_string(), J::String(handler));
                    m.insert("args".to_string(), J::Array(arg_exprs));
                    el.events.insert(ev, J::Object(m));
                } else {
                    self.expect(")")?;
                    el.events.insert(ev, J::String(handler));
                }
            } else if self.is(".") && self.is_at(1, "style") {
                if matches!(tag, "If" | "Match" | "Router" | "Route" | "Slot" | "Portal" | "Catch" | "Island") {
                    return self.err(format!("{} has no box of its own to style: style the elements inside it, or wrap it in a Row/Column", tag));
                }
                let st_at = self.peek().start;
                self.advance();
                self.advance();
                self.expect("(")?;
                el.style = Some(self.parse_style_ref(tag == "Spinner", st_at)?);
                self.expect(")")?;
            } else if self.is(".") && self.is_at(1, "morph") {
                self.advance();
                self.advance();
                self.expect("(")?;
                let toks = self.collect_balanced_until_rparen();
                self.expect(")")?;
                el.morph_id = Some(self.join_js(&toks));
            } else if self.peek().kind == Kind::Special && self.text(self.peek()).starts_with('#') {
                let rtok = self.advance();
                el.ref_name = Some(self.text(&rtok)[1..].to_string());
            } else {
                break;
            }
        }
        Ok(())
    }

    fn collect_balanced_until_rparen(&mut self) -> Vec<Token> {
        let mut toks = Vec::new();
        let mut depth = 0i32;
        while !self.at_end() {
            if depth == 0 && self.is(")") {
                break;
            }
            if self.is("(") || self.is("[") || self.is("{") {
                depth += 1;
            } else if self.is(")") || self.is("]") || self.is("}") {
                depth -= 1;
            }
            toks.push(self.advance());
        }
        toks
    }

    /// `.style({ ... })`, `.style(Name)`, or `.style(Name, { ... })`
    fn parse_style_ref(&mut self, is_spinner: bool, at: usize) -> PResult<Style> {
        let mut block = StyleBlock::default();
        if self.peek().kind == Kind::Ident {
            block.uses.push(self.expect_ident()?);
            if self.eat(",") {
                self.expect("{")?;
                let inner = self.parse_style_block()?;
                self.expect("}")?;
                block.decls = inner.decls;
                block.nested = inner.nested;
                block.uses.extend(inner.uses);
            }
        } else {
            self.expect("{")?;
            block = self.parse_style_block()?;
            self.expect("}")?;
        }
        self.record_style_a11y(&block, at, is_spinner);
        let view = self.cur_view.clone().unwrap_or_default();
        self.cls_counter += 1;
        let cls = format!("f4-{}-{}", view, self.cls_counter);
        let ctx = Ctx { view: Some(&view), is_host: false, allow_dynamic: true };
        self.compile_style(&block, &cls, &ctx, true)
    }

    fn parse_balanced_braces(&mut self) -> PResult<Vec<Token>> {
        self.expect("{")?;
        let mut toks = Vec::new();
        let mut depth = 1;
        while !self.at_end() && depth > 0 {
            if self.is("{") {
                depth += 1;
            } else if self.is("}") {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            toks.push(self.advance());
        }
        self.expect("}")?;
        Ok(toks)
    }

    fn parse_effect(&mut self) -> PResult<EffectDecl> {
        self.expect("effect")?;
        let name = self.expect_ident()?;
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.at_end() && !self.is(")") {
            let pname = self.expect_ident()?;
            let param_type = if self.eat(":") { self.parse_type()? } else { "any".to_string() };
            self.eat(",");
            params.push(Param { name: pname, param_type, default: None });
        }
        self.expect(")")?;
        let body = self.parse_balanced_braces()?;
        if let Some(view) = &self.cur_view {
            if let Some(reg) = &self.cur_region {
                self.check_items.push(crate::typecheck::CheckItem::RegionEffectBody {
                    view: view.clone(),
                    region: reg.clone(),
                    params: params.clone(),
                    tokens: body.clone(),
                });
            } else {
                self.check_items.push(crate::typecheck::CheckItem::EffectBody {
                    view: view.clone(),
                    params: params.clone(),
                    tokens: body.clone(),
                });
            }
        }
        let saved = self.var_types.clone();
        for p in &params {
            self.var_types.insert(p.name.clone(), p.param_type.clone());
        }
        let b = self.effect_body(&body);
        self.var_types = saved;
        Ok(EffectDecl { kind: "EffectDecl", name, params, transitions: b.transitions, emissions: b.emissions, js_body: b.js_body })
    }

    /// `-> on_click(Save)` must name an effect of the state it appears in: the
    /// runtime looks effects up in the current state, so anything else would
    /// silently do nothing.
    fn check_handlers(&mut self, view: &str, states: &[StateDecl]) -> PResult<()> {
        let refs: Vec<_> = self.handler_refs.iter().filter(|r| r.0 == view).cloned().collect();
        self.handler_refs.retain(|r| r.0 != view);
        for (_, state, handler, at) in refs {
            let here = states.iter().find(|s| s.name == state).is_some_and(|s| s.effects.iter().any(|e| e.name == handler));
            if here {
                continue;
            }
            if let Some(other) = states.iter().find(|s| s.effects.iter().any(|e| e.name == handler)) {
                return Err(err_at(
                    self.src,
                    at,
                    format!("'{}' is an effect of state {}, not {}: in {} this event would do nothing. Declare it in {} too, or move the element.", handler, other.name, state, state, state),
                ));
            }
            let all: Vec<&str> = states.iter().flat_map(|s| s.effects.iter().map(|e| e.name.as_str())).collect();
            let hint = crate::typecheck::did_you_mean(&handler, all.iter().copied());
            return Err(err_at(self.src, at, format!("State {} of {} has no effect '{}'{}", state, view, handler, hint)));
        }
        Ok(())
    }

    /// A plain string literal's contents (no `{interpolation}`), for literal-only checks.
    fn string_literal(&self, toks: &[Token]) -> Option<String> {
        if toks.len() != 1 || toks[0].kind != Kind::Str {
            return None;
        }
        let raw = self.text(&toks[0]);
        let inner = raw.get(1..raw.len().saturating_sub(1))?;
        (!inner.contains('{')).then(|| inner.to_string())
    }

    /// WCAG / WAI-ARIA checks on a built-in element (src/a11y.rs).
    fn check_a11y(&self, tag: &str, at: usize, pos: &[(Vec<Token>, usize)], named: &[(String, Vec<Token>, usize)], has_children: bool) -> PResult<()> {
        let mut aria = None;
        let mut aria_dynamic = false;
        let mut aria_at = std::collections::HashMap::new();
        let mut tab_index = None;
        let mut arg_at = std::collections::HashMap::new();
        for (name, toks, a) in named {
            arg_at.insert(name.clone(), *a);
            if name == "aria" {
                // `{ key: value, … }` written out: check each key and literal value
                let literal = toks.len() >= 2 && self.tok_is(&toks[0], "{") && self.tok_is(&toks[toks.len() - 1], "}");
                if !literal {
                    aria_dynamic = true;
                    continue;
                }
                let mut entries = Vec::new();
                let inner = &toks[1..toks.len() - 1];
                let mut depth = 0i32;
                let mut start = 0;
                for i in 0..=inner.len() {
                    let end = i == inner.len();
                    if !end {
                        let t = &inner[i];
                        if self.tok_is(t, "(") || self.tok_is(t, "[") || self.tok_is(t, "{") {
                            depth += 1;
                        } else if self.tok_is(t, ")") || self.tok_is(t, "]") || self.tok_is(t, "}") {
                            depth -= 1;
                        }
                    }
                    if end || (depth == 0 && self.tok_is(&inner[i], ",")) {
                        let e = &inner[start..i];
                        start = i + 1;
                        if e.len() >= 3 && self.tok_is(&e[1], ":") {
                            let key = self.text(&e[0]).trim_matches('"').to_string();
                            let val = &e[2..];
                            let lit = self.string_literal(val).or_else(|| {
                                (val.len() == 1 && (val[0].kind == Kind::Num || matches!(self.text(&val[0]), "true" | "false"))).then(|| self.text(&val[0]).to_string())
                            });
                            aria_at.insert(key.clone(), e[0].start);
                            entries.push((key, e[0].start, lit));
                        } else if e.len() == 1 && e[0].kind == Kind::Ident {
                            // `{ expanded }` shorthand
                            let key = self.text(&e[0]).to_string();
                            aria_at.insert(key.clone(), e[0].start);
                            entries.push((key, e[0].start, None));
                        } else if e.iter().any(|t| self.tok_is(t, "...")) {
                            aria_dynamic = true;
                        }
                    }
                }
                aria = Some(entries);
            } else if name == "tab_index" {
                let txt: String = toks.iter().map(|t| self.text(t)).collect();
                tab_index = txt.parse::<i64>().ok();
            }
        }
        let mut named_vals: Vec<(String, Option<String>)> = named
            .iter()
            .map(|(n, t, _)| (n.clone(), self.string_literal(t).or_else(|| (t.len() == 1 && t[0].kind == Kind::Num).then(|| self.text(&t[0]).to_string()))))
            .collect();
        // Heading(2, "Title"): first positional integer is the heading level
        if tag == "Heading" && !named_vals.iter().any(|(n, _)| n == "level") {
            if let Some((toks, _)) = pos.first() {
                if toks.len() == 1 && toks[0].kind == Kind::Num {
                    named_vals.push(("level".to_string(), Some(self.text(&toks[0]).to_string())));
                }
            }
        }
        let el = crate::a11y::Element {
            tag,
            // Link("/path", "Text"): the text is the second argument
            text: pos.get(if tag == "Link" { 1 } else { 0 }).and_then(|(t, _)| self.string_literal(t)),
            named: named_vals,
            aria,
            aria_dynamic,
            tab_index,
            has_children,
        };
        if let Some((key, msg)) = crate::a11y::check(&el).into_iter().next() {
            let pos = if let Some(k) = key.strip_prefix("aria:") {
                aria_at.get(k).copied().unwrap_or(at)
            } else if key.is_empty() {
                at
            } else {
                arg_at.get(&key).copied().unwrap_or(at)
            };
            return Err(err_at(self.src, pos, msg));
        }
        Ok(())
    }

    /// `-> on_click(Cart.Add)` or `-> on_click(Audio.Toggle)`:
    /// either a parallel `region` on the current view or a `context` the view `use`s.
    fn check_context_handlers(&self, views: &[ViewDecl], contexts: &[ContextDecl]) -> PResult<()> {
        for (view, ctx, effect, at) in &self.ctx_handler_refs {
            // Check parallel region on the current view first
            if let Some(v) = views.iter().find(|v| &v.name == view) {
                if let Some(reg) = v.regions.iter().find(|r| &r.name == ctx) {
                    let has_eff = reg.states.iter().any(|s| s.effects.iter().any(|e| &e.name == effect));
                    if !has_eff {
                        let names: Vec<&str> = reg.states.iter().flat_map(|s| s.effects.iter().map(|e| e.name.as_str())).collect();
                        let hint = crate::typecheck::did_you_mean(effect, names.into_iter());
                        return Err(err_at(self.src, *at, format!("Region {} has no effect '{}'{}", ctx, effect, hint)));
                    }
                    continue;
                }
            }
            let Some(c) = contexts.iter().find(|c| &c.name == ctx) else {
                let hint = crate::typecheck::did_you_mean(ctx, contexts.iter().map(|c| c.name.as_str()));
                return Err(err_at(self.src, *at, format!("There is no context '{}' (or region){}", ctx, hint)));
            };
            if let Some(v) = views.iter().find(|v| &v.name == view) {
                if !v.uses.iter().any(|u| u == ctx) {
                    return Err(err_at(self.src, *at, format!("{} uses context {} without declaring it: add `use {};` to the view", view, ctx, ctx)));
                }
            }
            if !c.effects.iter().any(|e| &e.name == effect) {
                let hint = crate::typecheck::did_you_mean(effect, c.effects.iter().map(|e| e.name.as_str()));
                return Err(err_at(self.src, *at, format!("Context {} has no effect '{}'{}", ctx, effect, hint)));
            }
        }
        Ok(())
    }

    /// `-> on_pick(...)` on a component must be an event it emits (or a DOM event).
    fn check_view_events(&self, views: &[ViewDecl]) -> PResult<()> {
        let emits = self.emits.borrow();
        for (target, ev, at) in &self.view_event_refs {
            if !views.iter().any(|v| &v.name == target) || is_dom_event(ev) {
                continue;
            }
            let name = ev.strip_prefix("on_").unwrap_or(ev);
            let set = emits.get(target);
            if set.is_some_and(|s| s.contains(name)) {
                continue;
            }
            let mut list: Vec<String> = set.map(|s| s.iter().map(|e| format!("on_{}", e)).collect()).unwrap_or_default();
            list.sort();
            let msg = if list.is_empty() {
                format!("{} never emits '{}' (it doesn't emit any events)", target, name)
            } else {
                format!("{} never emits '{}'{}. It emits: {}", target, name, crate::typecheck::did_you_mean(ev, list.iter().map(|s| s.as_str())), list.join(", "))
            };
            return Err(err_at(self.src, *at, msg));
        }
        Ok(())
    }

    fn effect_body(&self, toks: &[Token]) -> EffectBody {
        let mut transitions = Vec::new();
        let mut emissions = Vec::new();
        for i in 0..toks.len() {
            if self.tok_is(&toks[i], "transition") {
                if let Some(n) = toks.get(i + 1) {
                    if self.tok_is(n, "(") {
                        if let Some(t) = toks.get(i + 2) {
                            transitions.push(Transition { target: self.text(t).to_string(), is_async: true, arg_count: 0 });
                        }
                    } else if n.kind == Kind::Ident {
                        let mut target = self.text(n).to_string();
                        let mut next_i = i + 2;
                        if toks.get(next_i).is_some_and(|t| self.tok_is(t, "."))
                            && toks.get(next_i + 1).is_some_and(|t| t.kind == Kind::Ident)
                        {
                            target.push('.');
                            target.push_str(self.text(&toks[next_i + 1]));
                            next_i += 2;
                        }
                        let mut arg_count = 0usize;
                        if toks.get(next_i).is_some_and(|t| self.tok_is(t, "(")) {
                            let mut d = 1i32;
                            let mut k = next_i + 1;
                            let mut any = false;
                            let mut commas = 0usize;
                            while k < toks.len() && d > 0 {
                                if self.tok_is(&toks[k], "(") || self.tok_is(&toks[k], "[") || self.tok_is(&toks[k], "{") {
                                    d += 1;
                                    any = true;
                                } else if self.tok_is(&toks[k], ")") || self.tok_is(&toks[k], "]") || self.tok_is(&toks[k], "}") {
                                    d -= 1;
                                    if d == 0 {
                                        break;
                                    }
                                } else if d == 1 && self.tok_is(&toks[k], ",") {
                                    commas += 1;
                                } else {
                                    any = true;
                                }
                                k += 1;
                            }
                            if any {
                                arg_count = commas + 1;
                            }
                        }
                        transitions.push(Transition { target, is_async: false, arg_count });
                    }
                }
            } else if self.tok_is(&toks[i], "emit") {
                if let Some(n) = toks.get(i + 1) {
                    if n.kind == Kind::Ident {
                        emissions.push(self.text(n).to_string());
                    }
                }
            }
        }
        if let Some(view) = &self.cur_view {
            self.emits.borrow_mut().entry(view.clone()).or_default().extend(emissions.iter().cloned());
        }
        let js_body = if toks.is_empty() { "undefined".to_string() } else { rust_idioms_to_js(&self.raw_join(toks, true)) };
        EffectBody { params: Vec::new(), transitions, emissions, js_body }
    }

    // ---- styles -----------------------------------------------------------
    fn parse_style_block(&mut self) -> PResult<StyleBlock> {
        let mut block = StyleBlock::default();
        while !self.at_end() && !self.is("}") {
            if self.peek().kind == Kind::Special && self.text(self.peek()).starts_with('@') {
                let t = self.advance();
                let name = self.text(&t).to_string();
                match name.as_str() {
                    "@use" => {
                        block.uses.push(self.expect_ident()?);
                        self.eat(";");
                    }
                    "@keyframes" => self.parse_keyframes_body()?,
                    _ => {
                        let mut arg_toks = Vec::new();
                        while !self.at_end() && !self.is("{") {
                            arg_toks.push(self.advance());
                        }
                        let args = self.join_css(&arg_toks);
                        self.expect("{")?;
                        let sub = self.parse_style_block()?;
                        self.expect("}")?;
                        self.eat(";");
                        let kind = match name.as_str() {
                            "@media" => NestedKind::Media(args),
                            "@state" => {
                                self.view_uses_state_style = true;
                                NestedKind::State(args.trim_matches(|c| c == '(' || c == ')').trim().to_string())
                            }
                            "@dark" => NestedKind::Media("(prefers-color-scheme: dark)".to_string()),
                            "@light" => NestedKind::Media("(prefers-color-scheme: light)".to_string()),
                            "@reduced-motion" => NestedKind::Media("(prefers-reduced-motion: reduce)".to_string()),
                            "@high-contrast" => NestedKind::Media("(prefers-contrast: more)".to_string()),
                            _ => NestedKind::Pseudo(format!("{}{}", &name[1..], args)),
                        };
                        block.nested.push((kind, sub));
                    }
                }
                continue;
            }
            let mut name_toks = Vec::new();
            while !self.at_end() && !self.is(":") && !self.is("}") && !self.is(";") {
                name_toks.push(self.advance());
            }
            if name_toks.is_empty() {
                return self.err(format!("Expected a style property, got '{}'", self.describe()));
            }
            self.expect(":")?;
            let mut val_toks = Vec::new();
            let mut depth = 0i32;
            while !self.at_end() {
                if depth == 0 && (self.is(";") || self.is("}")) {
                    break;
                }
                if self.is("(") || self.is("{") || self.is("[") {
                    depth += 1;
                } else if self.is(")") || self.is("}") || self.is("]") {
                    depth -= 1;
                }
                val_toks.push(self.advance());
            }
            self.eat(";");
            let key = self.join_css(&name_toks).replace(' ', "");
            let value = self.parse_value(&val_toks)?;
            block.decls.push((key, value));
        }
        Ok(block)
    }

    fn parse_value(&self, toks: &[Token]) -> PResult<Value> {
        let has_interp = toks.iter().any(|t| self.tok_is(t, "{"));
        if has_interp {
            let mut tpl = String::from("`");
            let mut i = 0;
            let mut prev_end: Option<usize> = None;
            while i < toks.len() {
                let t = &toks[i];
                if self.tok_is(t, "{") {
                    let mut depth = 1;
                    let mut j = i + 1;
                    while j < toks.len() {
                        if self.tok_is(&toks[j], "{") {
                            depth += 1;
                        } else if self.tok_is(&toks[j], "}") {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        j += 1;
                    }
                    if j >= toks.len() {
                        return Err(err_at(self.src, t.start, "Unclosed '{' in style value".to_string()));
                    }
                    if let Some(pe) = prev_end {
                        if t.start > pe {
                            tpl.push(' ');
                        }
                    }
                    tpl.push_str("${");
                    tpl.push_str(&self.join_js(&toks[i + 1..j]));
                    tpl.push('}');
                    prev_end = Some(toks[j].end);
                    i = j + 1;
                    continue;
                }
                if let Some(pe) = prev_end {
                    if t.start > pe {
                        tpl.push(' ');
                    }
                }
                tpl.push_str(&self.text(t).replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${"));
                prev_end = Some(t.end);
                i += 1;
            }
            tpl.push('`');
            return Ok(Value::Dynamic(tpl));
        }
        let mut depth = 0i32;
        let mut q = None;
        for (i, t) in toks.iter().enumerate() {
            if self.tok_is(t, "(") || self.tok_is(t, "[") {
                depth += 1;
            } else if self.tok_is(t, ")") || self.tok_is(t, "]") {
                depth -= 1;
            } else if depth == 0 && self.tok_is(t, "?") {
                q = Some(i);
                break;
            }
        }
        if let Some(q) = q {
            let mut depth = 0i32;
            let mut colon = None;
            for (i, t) in toks.iter().enumerate().skip(q + 1) {
                if self.tok_is(t, "(") || self.tok_is(t, "[") {
                    depth += 1;
                } else if self.tok_is(t, ")") || self.tok_is(t, "]") {
                    depth -= 1;
                } else if depth == 0 && self.tok_is(t, ":") {
                    colon = Some(i);
                    break;
                }
            }
            let colon = match colon {
                Some(c) => c,
                None => return Err(err_at(self.src, toks[q].start, "Expected ':' in conditional style value".to_string())),
            };
            let cond = self.join_js(&toks[..q]);
            let a = self.join_css(&toks[q + 1..colon]);
            let b = self.join_css(&toks[colon + 1..]);
            return Ok(Value::Dynamic(format!(
                "({}) ? {} : {}",
                cond,
                serde_json::to_string(&a).unwrap(),
                serde_json::to_string(&b).unwrap()
            )));
        }
        Ok(Value::Static(self.join_css(toks)))
    }

    /// After the `@keyframes` token: `name { from { } 50% { } to { } }`
    fn parse_keyframes_body(&mut self) -> PResult<()> {
        let mut name_toks = Vec::new();
        while !self.at_end() && !self.is("{") {
            name_toks.push(self.advance());
        }
        let name = self.join_css(&name_toks).replace(' ', "");
        if name.is_empty() {
            return self.err("Expected a @keyframes name");
        }
        self.expect("{")?;
        let mut frames = Vec::new();
        while !self.at_end() && !self.is("}") {
            let mut sel_toks = Vec::new();
            while !self.at_end() && !self.is("{") {
                sel_toks.push(self.advance());
            }
            let sel = self.join_css(&sel_toks);
            self.expect("{")?;
            let block = self.parse_style_block()?;
            self.expect("}")?;
            self.eat(";");
            let mut lines = Vec::new();
            for (k, v) in &block.decls {
                match v {
                    Value::Static(s) => lines.extend(css::css_decls(k, s)),
                    Value::Dynamic(_) => return self.err("dynamic values are not allowed inside @keyframes"),
                }
            }
            frames.push(format!("{}{{{}}}", sel, lines.join(";")));
        }
        self.expect("}")?;
        self.hoisted.rules.push(format!("@keyframes {}{{{}}}", name, frames.join("")));
        Ok(())
    }

    fn parse_theme(&mut self) -> PResult<()> {
        self.expect("theme")?;
        self.expect("{")?;
        let block = self.parse_style_block()?;
        self.expect("}")?;
        css::compile_root(&block, &mut self.hoisted).map_err(|m| err_at(self.src, self.peek().start, m))
    }

    fn parse_named_style(&mut self) -> PResult<()> {
        let st_at = self.peek().start;
        self.expect("style")?;
        let name = self.expect_ident()?;
        self.expect("{")?;
        let block = self.parse_style_block()?;
        self.expect("}")?;
        self.record_style_a11y(&block, st_at, false);
        let ctx = Ctx { view: None, is_host: false, allow_dynamic: false };
        self.compile_style(&block, &format!("f4-{}", name), &ctx, false)?;
        self.style_uses.insert(name, block.uses.clone());
        Ok(())
    }

    /// `css { ...verbatim... }`
    fn parse_raw_css(&mut self) -> PResult<()> {
        self.expect("css")?;
        let open = self.expect("{")?;
        let mut depth = 1;
        let mut i = self.pos;
        while i < self.toks.len() - 1 {
            if self.tok_is(&self.toks[i], "{") {
                depth += 1;
            } else if self.tok_is(&self.toks[i], "}") {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            i += 1;
        }
        if depth != 0 {
            return Err(err_at(self.src, open.start, "Unclosed css { } block".to_string()));
        }
        let close = self.toks[i].clone();
        self.hoisted.rules.push(self.src[open.end..close.start].trim().to_string());
        self.pos = i + 1;
        Ok(())
    }
}

fn expand_uses(st: &mut Style, uses: &std::collections::HashMap<String, Vec<String>>) {
    let Some(cls) = &st.cls else { return };
    let mut out: Vec<String> = cls.split(' ').map(str::to_string).collect();
    let mut i = 0;
    while i < out.len() {
        if let Some(name) = out[i].strip_prefix("f4-") {
            for u in uses.get(name).into_iter().flatten() {
                let c = format!("f4-{}", u);
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    st.cls = Some(out.join(" "));
}

fn expand_element(el: &mut UiElement, uses: &std::collections::HashMap<String, Vec<String>>) {
    if let Some(st) = &mut el.style {
        expand_uses(st, uses);
    }
    for c in &mut el.children {
        expand_element(c, uses);
    }
    if let Some(ec) = &mut el.else_children {
        for c in ec {
            expand_element(c, uses);
        }
    }
    if let Some(arms) = &mut el.arms {
        for a in arms {
            for c in &mut a.children {
                expand_element(c, uses);
            }
        }
    }
}

fn css_uses_class(css: &str, class_name: &str) -> bool {
    let needle = format!(".{}", class_name);
    let bytes = css.as_bytes();
    let mut start = 0;
    while let Some(pos) = css[start..].find(&needle) {
        let abs = start + pos;
        let after = abs + needle.len();
        let next_is_ident = bytes
            .get(after)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !next_is_ident {
            return true;
        }
        start = after;
    }
    false
}

#[cfg(test)]
mod tests {
    use crate::compile;

    #[test]
    fn examples_parse() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/todo");
        let files = crate::project::load("app.foar", &mut |p| std::fs::read_to_string(root.join(p)).ok()).unwrap();
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["app.foar", "models.foar", "styles/theme.foar", "components/TodoItem.foar"]);
        let p = crate::project::compile_files(&files).unwrap();
        assert_eq!(p.views.len(), 2);
        assert_eq!(p.views[0].stores[0].init_expr.starts_with("[ {"), true, "{}", p.views[0].stores[0].init_expr);
        assert!(p.css.contains(".f4-TodoItem.f4-TodoItem:hover{background:var(--row-hover)}"));
        let item_text = &p.views[1].states[0].render[1];
        assert_eq!(item_text.tag, "Text");
        let st = item_text.style.as_ref().unwrap();
        assert_eq!(st.dynamic[0].key, "text-decoration");
        assert_eq!(st.dynamic[0].expr, "(item.completed) ? \"line-through\" : \"none\"");
        let c = compile(include_str!("../examples/counter/app.foar")).unwrap();
        let fin = &c.views[0].states[1].effects[2];
        assert_eq!(fin.name, "FinishAndSave");
        assert_eq!(fin.js_body, "__asyncTransition(\"api_save\", [count], \"Saving\");");
        assert!(fin.transitions[0].is_async);
    }

    #[test]
    fn css_features() {
        let src = r#"
            theme { --accent: #07f; --radius: 6px; @dark { --accent: #4da3ff; } }
            style Card { padding: 12px; border-radius: var(--radius); @hover { box-shadow: 0 2px 8px rgba(0,0,0,.2); } }
            style Drop { @drop-over { outline: 2px solid red; } @drag-source { opacity: .5; } @reduced-motion { animation: none; } }
            @keyframes pulse { from { transform: scale(1); } to { transform: scale(1.05); } }
            @keyframes fade-in-up { from { opacity: 0; } to { opacity: 1; } }
            css { .legacy > b { font-weight: 700 } }
            view V {
                store hue: i32 = 200;
                store big: bool = false;
                style {
                    --hue: {hue};
                    background: hsl(var(--hue) 80% 50%);
                    animation: pulse 1s ease-in-out infinite alternate;
                    width: calc(100% - 20px);
                    @state Open { outline: 2px solid var(--accent); }
                    @media (max-width: 600px) { padding: 4px; }
                    @hover { color: {big ? "red" : "blue"}; }
                }
                state Open {
                    render {
                        Text("x").style(Card, { font-size: big ? 24px : 14px; @focus-within { color: red; } })
                        Button("y").style(Card)
                    }
                }
            }"#;
        let p = compile(src).unwrap();
        let css = &p.css;
        assert!(css.contains(":root{--accent:#07f;--radius:6px}"), "{}", css);
        assert!(css.contains("@media (prefers-color-scheme: dark){:root{--accent:#4da3ff}}"));
        assert!(css.contains(".f4-Card.f4-Card{padding:12px;border-radius:var(--radius)}"));
        assert!(css.contains(".f4-Card.f4-Card:hover{box-shadow:0 2px 8px rgba(0,0,0,.2)}"));
        assert!(css.contains("@keyframes pulse{from{transform:scale(1)}to{transform:scale(1.05)}}"));
        assert!(css.contains(".legacy > b { font-weight: 700 }"));
        assert!(css.contains(".f4-Drop.f4-Drop.f4-drop-over{outline:2px solid red}"), "{}", css);
        // @use inside a named style reaches elements that use it, even when declared later.
        let p2 = compile("view W { state S { render { Text(\"x\").style(Late) } } } style Base { color: red; } style Late { @use Base; padding: 1px; }").unwrap();
        let cls = p2.views[0].states[0].render[0].style.as_ref().unwrap().cls.clone().unwrap();
        assert!(cls.contains("f4-Late") && cls.contains("f4-Base"), "{}", cls);
        assert!(css.contains(".f4-Drop.f4-Drop.f4-drag-source{opacity:.5}"), "{}", css);
        assert!(css.contains("@media (prefers-reduced-motion: reduce){.f4-Drop.f4-Drop{animation:none}}"), "{}", css);
        assert!(css.contains("@keyframes fade-in-up{from{opacity:0}to{opacity:1}}"), "{}", css);
        assert!(css.contains(".f4-V.f4-V{background:hsl(var(--hue) 80% 50%);animation:pulse 1s ease-in-out infinite alternate;width:calc(100% - 20px)}"), "{}", css);
        assert!(css.contains(".f4-V.f4-V[data-state-name=\"Open\"]{outline:2px solid var(--accent)}"));
        assert!(css.contains("@media (max-width: 600px){.f4-V.f4-V{padding:4px}}"));
        assert!(css.contains(".f4-V.f4-V:hover{color:var(--f4-d1)}"));
        let host = p.views[0].style.as_ref().unwrap();
        assert_eq!(host.cls.as_deref(), Some("f4-V"));
        assert_eq!(host.dynamic[0].key, "--hue");
        assert_eq!(host.dynamic[0].expr, "`${hue}`");
        assert_eq!(host.dynamic[1].key, "--f4-d1");
        assert_eq!(host.dynamic[1].expr, "`${big ? \"red\" : \"blue\"}`");
        let text = p.views[0].states[0].render[0].style.as_ref().unwrap();
        assert_eq!(text.cls.as_deref(), Some("f4-V-1 f4-Card"));
        assert_eq!(text.dynamic[0].expr, "(big) ? \"24px\" : \"14px\"");
        assert!(css.contains(".f4-V-1.f4-V-1:focus-within{color:red}"));
        let btn = p.views[0].states[0].render[1].style.as_ref().unwrap();
        assert_eq!(btn.cls.as_deref(), Some("f4-Card"));
    }

    #[test]
    fn list_named_args() {
        let p = compile(r#"view V { store xs: any = []; state S { render { List(xs.filter(|x| x > 1), empty: "None yet") { x => Text("{x}") } } } }"#).unwrap();
        let l = &p.views[0].states[0].render[0];
        assert_eq!(l.list_expr.as_deref(), Some("xs.filter((x) => x > 1)"));
        assert_eq!(l.named_args["empty"], "\"None yet\"");
    }

    #[test]
    fn errors_have_positions() {
        let e = compile("view X {\n  store a = ;\n").unwrap_err();
        assert_eq!(e.line, 2);
        let e = compile("theme { --x: {y}; }").unwrap_err();
        assert!(e.message.contains("not allowed"));
    }

    #[test]
    fn motion_pseudo_elements_and_builtins() {
        let src = r##"
            view Modal {
                store open: bool = false;
                animate Closed -> Open {
                    enter: scale;
                    exit: fade;
                    duration: 180ms;
                    easing: spring;
                }
                animate * -> Closed { crossfade; duration: 0.12s; }
                state Closed {
                    render {
                        Heading(1, "Hello")
                        Input(value: "", label: "Search").style({
                            @placeholder { color: #888; }
                        })
                        Button("Open") -> on_click(OpenIt)
                    }
                    effect OpenIt() {
                        transition Open;
                        focus("#dlg-input");
                        announce("Opened");
                    }
                }
                state Open {
                    render {
                        Dialog(open: true, label: "Modal") {
                            Heading(level: 2, "Inside")
                            Input(id: "dlg-input", value: "", label: "Name", autofocus: true)
                        } -> on_close(CloseIt).style({
                            @backdrop { background: rgba(0, 0, 0, 0.6); }
                        })
                    }
                    effect CloseIt() { transition Closed; }
                }
            }
        "##;
        let p = compile(src).unwrap();
        assert_eq!(p.views[0].animations.len(), 2);
        assert_eq!(p.views[0].animations[0].from, "Closed");
        assert_eq!(p.views[0].animations[0].to, "Open");
        assert_eq!(p.views[0].animations[0].enter.as_deref(), Some("scale"));
        assert_eq!(p.views[0].animations[0].duration, Some(180));
        assert_eq!(p.views[0].animations[1].duration, Some(120));
        assert!(p.css.contains("::placeholder{color:#888}"), "{}", p.css);
        assert!(p.css.contains("::backdrop{background:rgba(0, 0, 0, 0.6)}"), "{}", p.css);

        let bad_state = compile("view V { animate Idle -> Missing { crossfade; } state Idle { render { Text(\"x\") } } }").unwrap_err();
        assert!(bad_state.message.contains("no state 'Missing'"), "{}", bad_state.message);

        let bad_focus = compile("view V { state S { render { Button(\"x\") -> on_click(Go) } effect Go() { focus(123); } } }").unwrap_err();
        assert!(bad_focus.message.contains("'focus' expects String"), "{}", bad_focus.message);
    }
}
