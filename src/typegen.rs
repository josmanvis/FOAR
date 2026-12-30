//! TypeScript `.d.ts` declaration generator (`foar typegen`).
//!
//! Generates typed TypeScript interfaces for every FOAR `data<T>`, `enum<T>`
//! (unit enums and discriminated tagged unions), `extern fn` (`FoarBindings`),
//! `context` snapshots/effects (`FoarContexts`), root view props (`RootProps`),
//! and `mount` / `hydrate` / `renderToString` exports.
use crate::ast::{DataDecl, EnumDecl, Program};

fn foar_type_to_ts(raw: &str) -> String {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("Fn(") {
        if let Some(arrow) = rest.rfind(")->").or_else(|| rest.rfind(") ->")) {
            let params_str = &rest[..arrow];
            let ret_start = rest[arrow..].find("->").map(|p| arrow + p + 2).unwrap_or(rest.len());
            let ps: Vec<String> = split_top_commas(params_str)
                .into_iter()
                .enumerate()
                .filter(|(_, p)| !p.trim().is_empty())
                .map(|(i, p)| format!("arg{}: {}", i, foar_type_to_ts(p)))
                .collect();
            let ret = foar_type_to_ts(&rest[ret_start..]);
            return format!("({}) => {}", ps.join(", "), ret);
        }
    }
    if let Some(lt) = s.find('<') {
        if let Some(inner) = s[lt + 1..].strip_suffix('>') {
            let base = s[..lt].trim();
            let args: Vec<String> = split_top_commas(inner).into_iter().map(foar_type_to_ts).collect();
            return match base {
                "Vec" => format!("Array<{}>", args.first().map(|x| x.as_str()).unwrap_or("unknown")),
                "Option" => format!("{} | null | undefined", args.first().map(|x| x.as_str()).unwrap_or("unknown")),
                "Promise" => format!("Promise<{}>", args.first().map(|x| x.as_str()).unwrap_or("void")),
                "Result" => {
                    let ok = args.first().map(|x| x.as_str()).unwrap_or("unknown");
                    let err = args.get(1).map(|x| x.as_str()).unwrap_or("string");
                    format!("{{ ok: true; value: {} }} | {{ ok: false; error: {} }}", ok, err)
                }
                "Record" | "Map" => {
                    if args.len() == 2 {
                        format!("Record<{}, {}>", args[0], args[1])
                    } else {
                        format!("Record<string, {}>", args.first().map(|x| x.as_str()).unwrap_or("unknown"))
                    }
                }
                other => format!("{}<{}>", other, args.join(", ")),
            };
        }
    }
    match s {
        "" | "any" | "Any" => "any".to_string(),
        "Object" | "object" => "Record<string, unknown>".to_string(),
        "void" | "Void" | "()" => "void".to_string(),
        "null" => "null".to_string(),
        "bool" | "boolean" => "boolean".to_string(),
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" | "f32" | "f64" | "number" | "Number" => {
            "number".to_string()
        }
        "String" | "string" | "str" => "string".to_string(),
        "Route" | "RouteInfo" => "FoarRoute".to_string(),
        "CatchError" => "{ message: string; view: string }".to_string(),
        other => other.to_string(),
    }
}

fn split_top_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '<' | '(' => depth += 1,
            '>' | ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn emit_data(d: &DataDecl, out: &mut String) {
    let tparams = if d.type_params.is_empty() {
        String::new()
    } else {
        format!("<{}>", d.type_params.join(", "))
    };
    out.push_str(&format!("export interface {}{} {{\n", d.name, tparams));
    for f in &d.fields {
        let opt = if f.field_type.trim().starts_with("Option<") { "?" } else { "" };
        out.push_str(&format!("  {}{}: {};\n", f.name, opt, foar_type_to_ts(&f.field_type)));
    }
    out.push_str("}\n\n");
}

fn emit_enum(e: &EnumDecl, out: &mut String) {
    let tparams = if e.type_params.is_empty() {
        String::new()
    } else {
        format!("<{}>", e.type_params.join(", "))
    };
    let is_tagged = e.variants.iter().any(|v| v.payload_type.is_some());
    let members: Vec<String> = e
        .variants
        .iter()
        .map(|v| {
            if is_tagged {
                match &v.payload_type {
                    Some(pt) => format!("{{ tag: {}; value: {} }}", v.value, foar_type_to_ts(pt)),
                    None => format!("{{ tag: {} }}", v.value),
                }
            } else {
                v.value.clone()
            }
        })
        .collect();
    out.push_str(&format!("export type {}{} = {};\n\n", e.name, tparams, members.join(" | ")));
}

pub fn generate_dts(p: &Program) -> String {
    let mut out = String::new();
    out.push_str(&format!("// Generated by foar {} (`foar typegen`) — do not edit.\n\n", crate::version()));
    out.push_str("export interface FoarRoute {\n  path: string;\n  params: Record<string, string>;\n  query: Record<string, string>;\n  hash: string;\n}\n\n");

    for d in &p.data_decls {
        emit_data(d, &mut out);
    }
    for e in &p.enums {
        emit_enum(e, &mut out);
    }

    // Extern host bindings interface
    out.push_str("export interface FoarBindings {\n");
    for ex in &p.externs {
        let params: Vec<String> = ex
            .params
            .iter()
            .map(|pm| format!("{}: {}", pm.name, foar_type_to_ts(&pm.param_type)))
            .collect();
        let ret = foar_type_to_ts(&ex.return_type);
        let ret = if ex.is_async && !ret.starts_with("Promise<") {
            format!("Promise<{}>", ret)
        } else {
            ret
        };
        out.push_str(&format!("  {}({}): {};\n", ex.name, params.join(", "), ret));
    }
    out.push_str("  [name: string]: (...args: any[]) => any;\n}\n\n");

    // Contexts
    if !p.contexts.is_empty() {
        out.push_str("export interface FoarContexts {\n");
        for ctx in &p.contexts {
            out.push_str(&format!("  {}: {{\n", ctx.name));
            for st in &ctx.stores {
                out.push_str(&format!("    {}: {};\n", st.name, foar_type_to_ts(&st.store_type)));
            }
            for d in &ctx.derived {
                out.push_str(&format!("    readonly {}: {};\n", d.name, foar_type_to_ts(&d.derived_type)));
            }
            out.push_str("  };\n");
        }
        out.push_str("}\n\n");
    }

    // Per-view prop interfaces
    for v in &p.views {
        let tparams = if v.type_params.is_empty() {
            String::new()
        } else {
            format!("<{}>", v.type_params.join(", "))
        };
        out.push_str(&format!("export interface {}Props{} {{\n", v.name, tparams));
        for pm in &v.params {
            let opt = if pm.default.is_some() || pm.param_type.trim().starts_with("Option<") { "?" } else { "" };
            out.push_str(&format!("  {}{}: {};\n", pm.name, opt, foar_type_to_ts(&pm.param_type)));
        }
        out.push_str("}\n\n");
    }

    let root_props = p
        .views
        .first()
        .map(|v| format!("{}Props", v.name))
        .unwrap_or_else(|| "Record<string, unknown>".to_string());

    out.push_str(&format!(
        "export interface FoarMountOptions {{\n  props?: {};\n  bindings?: Partial<FoarBindings>;\n  i18n?: any;\n  router?: {{ mode?: 'history' | 'hash' | 'memory' }};\n  url?: string;\n  badges?: boolean;\n  reducedMotion?: boolean;\n  onMount?: (el: HTMLElement, info: {{ name: string; instanceKey: string; viewName: string; path: string; props?: any }}) => void;\n  onUpdate?: (el: HTMLElement, info: {{ name: string; instanceKey: string; viewName: string; path: string; props?: any }}) => void;\n  onUnmount?: (el: HTMLElement, info: {{ name: string; instanceKey: string; viewName: string; path: string; replaced?: boolean }}) => void;\n  onRender?: (snapshot: any[]) => void;\n  onEffect?: (info: any) => void;\n  onTransition?: (info: any) => void;\n  onEmit?: (info: any) => void;\n  onNavigate?: (info: any) => void;\n  onError?: (err: {{ message: string; view: string }}, raw: unknown) => void;\n}}\n\n",
        root_props
    ));

    out.push_str("export interface FoarRuntimeHandle {\n");
    out.push_str("  flush(): void;\n");
    out.push_str("  getSnapshot(): Array<{ key: string; viewName: string; state: string; stores: Record<string, any>; props: Record<string, any> }>;\n");
    out.push_str("  forceStateTransition(instanceKey: string, nextState: string, payload?: any[]): void;\n");
    out.push_str("  invokeEffect(instanceKey: string, effectName: string, arg?: any): void;\n");
    out.push_str("  call(contextEffect: string, ...args: any[]): void;\n");
    if !p.contexts.is_empty() {
        out.push_str("  getContext<K extends keyof FoarContexts>(name: K): FoarContexts[K];\n");
        out.push_str("  setContext<K extends keyof FoarContexts>(name: K, patch: Partial<FoarContexts[K]> | ((cur: Readonly<FoarContexts[K]>) => Partial<FoarContexts[K]>)): FoarContexts[K];\n");
    } else {
        out.push_str("  getContext(name: string): Record<string, any> | undefined;\n");
        out.push_str("  setContext(name: string, patch: Record<string, any> | ((cur: any) => Record<string, any>)): Record<string, any>;\n");
    }
    out.push_str("  getHost(name: string): HTMLElement | null;\n");
    out.push_str("  getRef(name: string): HTMLElement | null;\n");
    out.push_str("  setLocale(locale: string): void;\n");
    out.push_str("  getLocale(): string;\n");
    out.push_str("  navigate(path: string): void;\n");
    out.push_str("  replace(path: string): void;\n");
    out.push_str("  getRoute(): FoarRoute;\n");
    out.push_str("  destroy(): void;\n");
    out.push_str("}\n\n");

    out.push_str("export declare const program: Record<string, any>;\n");
    out.push_str("export declare function mount(container: Element, options?: FoarMountOptions): FoarRuntimeHandle;\n");
    out.push_str("export declare function hydrate(container: Element, options?: FoarMountOptions): FoarRuntimeHandle;\n");
    out.push_str("export declare function hydrateIslands(root: ParentNode, options?: FoarMountOptions): FoarRuntimeHandle[];\n");
    out.push_str("export declare function renderToString(options?: Record<string, any>): { html: string; css: string; state: any; head: string };\n");
    out.push_str("export declare function renderToStringAsync(options?: Record<string, any>): Promise<{ html: string; css: string; state: any; head: string }>;\n");
    out.push_str("export declare function renderToStream(options?: Record<string, any>): ReadableStream<Uint8Array>;\n");
    out.push_str("export declare function createI18n(config: { locale: string; fallback?: string; messages: Record<string, Record<string, any>> }): any;\n");
    out
}
