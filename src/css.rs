//! Style blocks -> CSS with automatic static rule deduplication and WCAG 2.1 AA
//! static lint extraction (color contrast, focus outline removal, infinite animation).
//!
//! Static declarations become class rules emitted once into Program.css; dynamic
//! values (`{expr}` interpolation or `cond ? a : b`) become runtime bindings.
//! Identical anonymous element style blocks share a single generated class so
//! large apps don't bloat Program.css with duplicate doubled-class rules.
use crate::ast::{DynBinding, Style};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum Value {
    Static(String),
    /// JS expression (over props/stores/locals) that yields the CSS value.
    Dynamic(String),
}

#[derive(Debug, Clone)]
pub enum NestedKind {
    /// `@hover`, `@focus-within`, `@nth-child(2n)` ... -> `:hover` etc.
    /// `@drop-over` / `@drag-source` -> the runtime's drag-and-drop classes.
    Pseudo(String),
    /// `@state Editing` -> matches while the view is in that state.
    State(String),
    /// `@media (query)` (also `@dark` / `@light` / `@reduced-motion` / `@high-contrast`).
    Media(String),
}

#[derive(Debug, Clone, Default)]
pub struct StyleBlock {
    pub decls: Vec<(String, Value)>,
    pub nested: Vec<(NestedKind, StyleBlock)>,
    /// `@use Name;` -> also apply the named style's class.
    pub uses: Vec<String>,
}

#[derive(Default)]
pub struct Hoisted {
    pub rules: Vec<String>,
    dyn_counter: usize,
    /// Canonical rule-body fingerprint -> already-emitted class name (deduplication)
    dedup: HashMap<String, String>,
}

impl Hoisted {
    pub fn next_dyn(&mut self) -> String {
        self.dyn_counter += 1;
        format!("--f4-d{}", self.dyn_counter)
    }
    pub fn css(&self) -> String {
        self.rules.join("\n")
    }
}

pub struct Ctx<'a> {
    pub view: Option<&'a str>,
    pub is_host: bool,
    pub allow_dynamic: bool,
}

/// FOAR layout shorthands -> CSS declarations.
pub fn css_decls(key: &str, val: &str) -> Vec<String> {
    match key {
        "layout" => vec![
            "display:flex".to_string(),
            format!("flex-direction:{}", if val == "horizontal" { "row" } else { "column" }),
        ],
        "align" => vec![format!("align-items:{}", val)],
        _ => vec![format!("{}:{}", key, val)],
    }
}

/// Compile a style block. When `dedup` is true (anonymous inline element styles),
/// identical static rule sets reuse the previously emitted class name instead of
/// emitting duplicate CSS rules.
pub fn compile_block_opts(block: &StyleBlock, cls: &str, ctx: &Ctx, h: &mut Hoisted, dedup: bool) -> Result<Style, String> {
    let mut dynamic = Vec::new();
    let mut local_rules = Vec::new();
    // Doubled class => specificity (0,2,0): wins over base `:where(.f4-button):hover` rules.
    let placeholder = "__F4CLS__";
    let sel = if dedup {
        format!(".{0}.{0}", placeholder)
    } else {
        format!(".{0}.{0}", cls)
    };
    emit_into(block, &sel, &mut Vec::new(), false, ctx, h, &mut dynamic, &mut local_rules)?;

    let has_local_rules = !local_rules.is_empty();
    let chosen_cls = if dedup && has_local_rules && dynamic.is_empty() {
        let fingerprint = local_rules.join("\n");
        if let Some(existing) = h.dedup.get(&fingerprint) {
            existing.clone()
        } else {
            for r in &local_rules {
                h.rules.push(r.replace(placeholder, cls));
            }
            h.dedup.insert(fingerprint, cls.to_string());
            cls.to_string()
        }
    } else {
        if dedup {
            for r in &local_rules {
                h.rules.push(r.replace(placeholder, cls));
            }
        } else {
            h.rules.extend(local_rules);
        }
        cls.to_string()
    };

    let mut classes = Vec::new();
    if !dedup || has_local_rules || block.uses.is_empty() {
        classes.push(chosen_cls);
    }
    for u in &block.uses {
        classes.push(format!("f4-{}", u));
    }
    Ok(Style {
        cls: if classes.is_empty() { None } else { Some(classes.join(" ")) },
        dynamic,
    })
}

pub fn compile_block(block: &StyleBlock, cls: &str, ctx: &Ctx, h: &mut Hoisted) -> Result<Style, String> {
    compile_block_opts(block, cls, ctx, h, false)
}

/// `theme { }` -> `:root { }` (static only).
pub fn compile_root(block: &StyleBlock, h: &mut Hoisted) -> Result<(), String> {
    let ctx = Ctx { view: None, is_host: false, allow_dynamic: false };
    let mut d = Vec::new();
    let mut rules = Vec::new();
    emit_into(block, ":root", &mut Vec::new(), false, &ctx, h, &mut d, &mut rules)?;
    h.rules.extend(rules);
    Ok(())
}

fn emit_into(
    block: &StyleBlock,
    sel: &str,
    media: &mut Vec<String>,
    nested: bool,
    ctx: &Ctx,
    h: &mut Hoisted,
    dynamic: &mut Vec<DynBinding>,
    out_rules: &mut Vec<String>,
) -> Result<(), String> {
    let mut lines = Vec::new();
    for (key, val) in &block.decls {
        match val {
            Value::Static(s) => lines.extend(css_decls(key, s)),
            Value::Dynamic(expr) => {
                if !ctx.allow_dynamic {
                    return Err(format!("dynamic value for `{}` is not allowed here (theme and named styles are static)", key));
                }
                if !nested {
                    dynamic.push(DynBinding { key: key.clone(), expr: expr.clone() });
                } else {
                    if key == "layout" {
                        return Err("dynamic `layout` inside @hover/@state/@media is not supported".to_string());
                    }
                    let var = h.next_dyn();
                    lines.extend(css_decls(key, &format!("var({})", var)));
                    dynamic.push(DynBinding { key: var, expr: expr.clone() });
                }
            }
        }
    }
    if !lines.is_empty() {
        let mut rule = format!("{}{{{}}}", sel, lines.join(";"));
        for q in media.iter().rev() {
            rule = format!("@media {}{{{}}}", q, rule);
        }
        out_rules.push(rule);
    }
    for (kind, sub) in &block.nested {
        match kind {
            NestedKind::Pseudo(p) => {
                // Runtime states that are classes, plus standard CSS pseudo-elements.
                let suffix = match p.as_str() {
                    "drop-over" => ".f4-drop-over".to_string(),
                    "drag-source" => ".f4-drag-source".to_string(),
                    "before" | "after" | "placeholder" | "backdrop" | "selection" | "marker" | "first-line" | "first-letter" => format!("::{}", p),
                    _ => format!(":{}", p),
                };
                emit_into(sub, &format!("{}{}", sel, suffix), media, true, ctx, h, dynamic, out_rules)?
            }
            NestedKind::State(s) => {
                let s2 = if ctx.is_host {
                    format!("{}[data-state-name=\"{}\"]", sel, s)
                } else {
                    match ctx.view {
                        Some(v) => format!(".f4-view-{}[data-state-name=\"{}\"] {}", v, s, sel),
                        None => return Err("@state is only valid inside a view".to_string()),
                    }
                };
                emit_into(sub, &s2, media, true, ctx, h, dynamic, out_rules)?
            }
            NestedKind::Media(q) => {
                media.push(q.clone());
                emit_into(sub, sel, media, true, ctx, h, dynamic, out_rules)?;
                media.pop();
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Static WCAG 2.1 AA Style Lints (W302 contrast, W303 focus outline, W304 infinite anim)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct StyleA11yIssue {
    pub code: &'static str,
    pub message: String,
    pub hint: String,
}

pub fn check_style_a11y(block: &StyleBlock, is_spinner: bool) -> Vec<StyleA11yIssue> {
    let mut issues = Vec::new();
    let mut fg: Option<(u8, u8, u8)> = None;
    let mut bg: Option<(u8, u8, u8)> = None;
    let mut font_size_px: f64 = 14.0;
    let mut bold = false;
    let mut removes_outline = false;
    let mut has_infinite_anim = false;

    for (k, v) in &block.decls {
        let Value::Static(s) = v else { continue };
        let val = s.trim();
        match k.as_str() {
            "color" => fg = parse_hex_color(val),
            "background" | "background-color" => bg = parse_hex_color(val),
            "font-size" => {
                if let Some(px) = val.strip_suffix("px").and_then(|n| n.trim().parse::<f64>().ok()) {
                    font_size_px = px;
                }
            }
            "font-weight" => {
                if val == "bold" || val.parse::<u32>().is_ok_and(|w| w >= 700) {
                    bold = true;
                }
            }
            "outline" if val == "none" || val == "0" || val == "0px" => {
                removes_outline = true;
            }
            "animation" if val.contains("infinite") => {
                has_infinite_anim = true;
            }
            "animation-iteration-count" if val == "infinite" => {
                has_infinite_anim = true;
            }
            _ => {}
        }
    }

    // W302: Static color contrast ratio when both `color` and `background` are static hex colors
    if let (Some(c_fg), Some(c_bg)) = (fg, bg) {
        let ratio = contrast_ratio(c_fg, c_bg);
        let large = font_size_px >= 24.0 || (bold && font_size_px >= 18.66);
        let min_ratio = if large { 3.0 } else { 4.5 };
        if ratio < min_ratio {
            issues.push(StyleA11yIssue {
                code: "W302",
                message: format!(
                    "static color contrast {:.2}:1 is below WCAG 2.1 AA minimum ({:.1}:1 for {} text)",
                    ratio,
                    min_ratio,
                    if large { "large" } else { "normal" }
                ),
                hint: "increase contrast between `color` and `background` (WCAG 1.4.3 AA)".to_string(),
            });
        }
    }

    // W303: `outline: none` without `@focus` or `@focus-visible` replacement
    if removes_outline {
        let has_focus = block.nested.iter().any(|(kind, _)| {
            matches!(kind, NestedKind::Pseudo(p) if p == "focus" || p == "focus-visible")
        });
        if !has_focus {
            issues.push(StyleA11yIssue {
                code: "W303",
                message: "`outline: none` removes the keyboard focus indicator without a `@focus-visible` replacement (WCAG 2.4.7 AA)".to_string(),
                hint: "add `@focus-visible { outline: 2px solid Highlight; outline-offset: 2px; }` or remove `outline: none`".to_string(),
            });
        }
    }

    // W304: Uncontrolled `infinite` animation on non-Spinner content without `@reduced-motion`
    if has_infinite_anim && !is_spinner {
        let has_reduced = block.nested.iter().any(|(kind, _)| {
            matches!(kind, NestedKind::Media(q) if q.contains("prefers-reduced-motion"))
        });
        if !has_reduced {
            issues.push(StyleA11yIssue {
                code: "W304",
                message: "infinite CSS animation without an explicit `@reduced-motion` fallback (WCAG 2.2.2 / 2.3.3)".to_string(),
                hint: "add `@reduced-motion { animation: none; }` inside this style block".to_string(),
            });
        }
    }

    issues
}

pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.trim().strip_prefix('#')?;
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some((r * 17, g * 17, b * 17))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

fn rel_luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let chan = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * chan(r) + 0.7152 * chan(g) + 0.0722 * chan(b)
}

pub fn contrast_ratio(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let la = rel_luminance(a);
    let lb = rel_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}
