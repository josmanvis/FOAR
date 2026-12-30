//! String-, comment-, and delimiter-aware FOAR -> JavaScript transpiler and
//! scope-accurate JS identifier analyzer.
//!
//! Replaces the legacy regex rewriter: strings, template literals, comments,
//! and regex literals are never corrupted; nested parentheses work in every
//! construct (`emit`, `retain`, `find_index`, `-> transition`, `spawn`);
//! closures work in every expression position (including `|| expr`, object
//! literals, `let`, and object-literal returns); and full expressions work
//! inside `"{...}"` string interpolations.
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Low-level lexical navigation helpers (always skip strings & comments)
// ---------------------------------------------------------------------------

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// Skip a quoted string (`"..."`, `'...'`, `` `...` ``) starting at `i`.
/// Returns the byte index immediately after the closing quote (or `b.len()`).
fn skip_string(b: &[u8], i: usize) -> usize {
    let q = b[i];
    let mut k = i + 1;
    if q == b'`' {
        while k < b.len() {
            if b[k] == b'\\' && k + 1 < b.len() {
                k += 2;
                continue;
            }
            if b[k] == b'$' && k + 1 < b.len() && b[k + 1] == b'{' {
                k = skip_balanced(b, k + 1, b'{', b'}');
                continue;
            }
            if b[k] == b'`' {
                return k + 1;
            }
            k += 1;
        }
        return b.len();
    }
    while k < b.len() {
        if b[k] == b'\\' && k + 1 < b.len() {
            k += 2;
            continue;
        }
        if b[k] == q {
            return k + 1;
        }
        k += 1;
    }
    b.len()
}

/// Skip a line (`//`) or block (`/* ... */`) comment starting at `i`.
fn skip_comment(b: &[u8], i: usize) -> Option<usize> {
    if i + 1 >= b.len() || b[i] != b'/' {
        return None;
    }
    if b[i + 1] == b'/' {
        let mut k = i + 2;
        while k < b.len() && b[k] != b'\n' {
            k += 1;
        }
        return Some(k);
    }
    if b[i + 1] == b'*' {
        let mut k = i + 2;
        while k + 1 < b.len() {
            if b[k] == b'*' && b[k + 1] == b'/' {
                return Some(k + 2);
            }
            k += 1;
        }
        return Some(b.len());
    }
    None
}

/// Given `b[open] == open_ch`, return index immediately AFTER matching `close_ch`.
fn skip_balanced(b: &[u8], open: usize, open_ch: u8, close_ch: u8) -> usize {
    match find_matching_delim(b, open, open_ch, close_ch) {
        Some(c) => c + 1,
        None => b.len(),
    }
}

/// Given `b[open] == open_ch`, return byte index OF matching `close_ch`.
fn find_matching_delim(b: &[u8], open: usize, open_ch: u8, close_ch: u8) -> Option<usize> {
    if open >= b.len() || b[open] != open_ch {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            i = skip_string(b, i);
            continue;
        }
        if let Some(next) = skip_comment(b, i) {
            i = next;
            continue;
        }
        if c == open_ch {
            depth += 1;
        } else if c == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// Word boundary check before `i` (also ensures not preceded by `.`).
fn word_start_ok(b: &[u8], i: usize) -> bool {
    i == 0 || {
        let p = b[i - 1];
        !(is_ident_cont(p) || p == b'.')
    }
}

fn word_end_ok(b: &[u8], end: usize) -> bool {
    end >= b.len() || !is_ident_cont(b[end])
}

fn matches_kw(src: &str, i: usize, kw: &str) -> bool {
    let b = src.as_bytes();
    word_start_ok(b, i) && src[i..].starts_with(kw) && word_end_ok(b, i + kw.len())
}

fn read_ident(src: &str, i: usize) -> Option<(&str, usize)> {
    let b = src.as_bytes();
    if i >= b.len() || !is_ident_start(b[i]) {
        return None;
    }
    let mut k = i + 1;
    while k < b.len() && is_ident_cont(b[k]) {
        k += 1;
    }
    Some((&src[i..k], k))
}

/// Find top-level byte `target` starting from `start` (respecting strings, comments,
/// and `()`, `[]`, `{}`). Stops early if `stop_at_semi` and `;` is seen at depth 0.
fn find_top_level_byte(b: &[u8], start: usize, target: u8, stop_at_semi: bool) -> Option<usize> {
    let mut i = start;
    let mut p = 0usize;
    let mut br = 0usize;
    let mut cb = 0usize;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            i = skip_string(b, i);
            continue;
        }
        if let Some(next) = skip_comment(b, i) {
            i = next;
            continue;
        }
        if p == 0 && br == 0 && cb == 0 {
            if c == target {
                return Some(i);
            }
            if stop_at_semi && c == b';' {
                return None;
            }
        }
        match c {
            b'(' => p += 1,
            b')' => {
                if p == 0 {
                    return None;
                }
                p -= 1;
            }
            b'[' => br += 1,
            b']' => {
                if br == 0 {
                    return None;
                }
                br -= 1;
            }
            b'{' => cb += 1,
            b'}' => {
                if cb == 0 {
                    return None;
                }
                cb -= 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Find top-level `;` (or end of string) for statement terminators.
fn find_stmt_semi(b: &[u8], start: usize) -> Option<usize> {
    find_top_level_byte(b, start, b';', false)
}

/// Scan backward in `out` (already-emitted JS) to find the start byte of the
/// postfix receiver expression ending right before `.method(`.
fn receiver_start(out: &str) -> usize {
    let b = out.as_bytes();
    let mut end = b.len();
    while end > 0 && matches!(b[end - 1], b' ' | b'\t') {
        end -= 1;
    }
    let mut i = end;
    while i > 0 {
        let c = b[i - 1];
        if is_ident_cont(c) {
            while i > 0 && is_ident_cont(b[i - 1]) {
                i -= 1;
            }
        } else if matches!(c, b')' | b']') {
            let (open, close) = if c == b')' { (b'(', b')') } else { (b'[', b']') };
            let mut depth = 0usize;
            let mut k = i;
            let mut matched = None;
            while k > 0 {
                k -= 1;
                if b[k] == close {
                    depth += 1;
                } else if b[k] == open {
                    depth -= 1;
                    if depth == 0 {
                        matched = Some(k);
                        break;
                    }
                }
            }
            match matched {
                Some(m) => {
                    i = m;
                    // Function/method call `foo(...)`, `a.filter(...)`, indexing `arr[0]`, or chained `f()()`
                    if i > 0 && (is_ident_cont(b[i - 1]) || matches!(b[i - 1], b')' | b']')) {
                        continue;
                    }
                }
                None => break,
            }
        } else if c == b'"' || c == b'\'' || c == b'`' {
            let q = c;
            let mut k = i - 1;
            let mut found = None;
            while k > 0 {
                k -= 1;
                if b[k] == q && (k == 0 || b[k - 1] != b'\\') {
                    found = Some(k);
                    break;
                }
            }
            match found {
                Some(m) => i = m,
                None => break,
            }
        } else {
            break;
        }
        // Check if preceded by `.` or `?.` to keep chaining `a.b?.c`
        let mut p = i;
        while p > 0 && matches!(b[p - 1], b' ' | b'\t') {
            p -= 1;
        }
        if p > 0 && b[p - 1] == b'.' {
            i = p - 1;
            if i > 0 && b[i - 1] == b'?' {
                i -= 1;
            }
            continue;
        }
        break;
    }
    i
}

/// True iff the character immediately preceding a potential closure (`|...|` or `||`)
/// is an expression-start position (not a value that could take bitwise `|` or logical `||`).
fn is_closure_start_ctx(out: &str) -> bool {
    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        return true;
    }
    let last = trimmed.as_bytes()[trimmed.len() - 1];
    if matches!(last, b'(' | b',' | b'=' | b'[' | b':' | b'?' | b'{' | b';' | b'!' | b'&') {
        return true;
    }
    if trimmed.ends_with("=>") || trimmed.ends_with("->") || trimmed.ends_with("||") {
        return true;
    }
    // Check trailing keywords like `return`, `yield`, `await`, `throw`
    if is_ident_cont(last) {
        let mut s = trimmed.len();
        while s > 0 && is_ident_cont(trimmed.as_bytes()[s - 1]) {
            s -= 1;
        }
        let kw = &trimmed[s..];
        if matches!(kw, "return" | "yield" | "await" | "throw" | "case" | "of" | "in") {
            return true;
        }
    }
    false
}

/// True iff a capitalized identifier before `{` is in a value position (struct literal `Todo { ... }`).
fn is_struct_lit_ctx(out: &str) -> bool {
    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        return true;
    }
    let last = trimmed.as_bytes()[trimmed.len() - 1];
    if matches!(last, b'=' | b'(' | b',' | b'[' | b':' | b'?' | b'&' | b'|' | b'!') {
        return true;
    }
    if trimmed.ends_with("=>") {
        return true;
    }
    if is_ident_cont(last) {
        let mut s = trimmed.len();
        while s > 0 && is_ident_cont(trimmed.as_bytes()[s - 1]) {
            s -= 1;
        }
        let kw = &trimmed[s..];
        if matches!(kw, "return" | "yield" | "await" | "throw") {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Main transpilation pipeline (multi-pass, all passes string/comment-safe)
// ---------------------------------------------------------------------------

pub fn rust_idioms_to_js(code: &str) -> String {
    let s = pass_statements_and_syntax(code);
    let s = pass_methods(&s);
    let s = pass_closures_and_structs(&s);
    let s = parenthesize_object_bodies(&s);
    let s = parenthesize_kw_cond(&s, "while");
    parenthesize_kw_cond(&s, "if")
}

/// Pass 1: Statement-level FOAR idioms (all string- and comment-safe):
/// - `spawn <expr> { Ok(v) => ..., Err(e) => ... }`
/// - `if let Some(i) = <target>.find_index(|x| <pred>) {`
/// - `if let Some(x) = <expr> {`
/// - `for x in a..=b {` / `for x in a..b {` / `for x in items {`
/// - `loop {`
/// - `let mut x = <expr>;`
/// - `<call>(<args>) -> transition(<State>[(<payloads>)]);`
/// - `transition <State>[(<payloads>)];` / `transition <Region>.<State>;`
/// - `emit <name>(<args>);`
fn pass_statements_and_syntax(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + 32);
    let mut i = 0;

    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            let end = skip_string(b, i);
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }

        // 1. `spawn <expr> { Ok(v) => ..., Err(e) => ... }`
        if matches_kw(src, i, "spawn") {
            if let Some((js, next)) = try_rewrite_spawn(src, i) {
                out.push_str(&js);
                i = next;
                continue;
            }
        }

        // 2. `if let Some(...) = ... {`
        if matches_kw(src, i, "if") {
            if let Some((js, next)) = try_rewrite_if_let(src, i) {
                out.push_str(&js);
                i = next;
                continue;
            }
        }

        // 3. `for <var> in <range-or-iter> {`
        if matches_kw(src, i, "for") {
            if let Some((js, next)) = try_rewrite_for_in(src, i) {
                out.push_str(&js);
                i = next;
                continue;
            }
        }

        // 4. `loop {`
        if matches_kw(src, i, "loop") {
            let j = skip_ws(b, i + 4);
            if j < b.len() && b[j] == b'{' {
                out.push_str("while (true) {");
                i = j + 1;
                continue;
            }
        }

        // 5. `let mut <var> = <expr>;`
        if matches_kw(src, i, "let") {
            let j = skip_ws(b, i + 3);
            if src[j..].starts_with("mut") && word_end_ok(b, j + 3) {
                let k = skip_ws(b, j + 3);
                if let Some((var, after_var)) = read_ident(src, k) {
                    let eq = skip_ws(b, after_var);
                    if eq < b.len() && b[eq] == b'=' && b.get(eq + 1) != Some(&b'=') {
                        if let Some(semi) = find_stmt_semi(b, eq + 1) {
                            let rhs = rust_idioms_to_js(src[eq + 1..semi].trim());
                            out.push_str(&format!("let {} = __f4Clone({});", var, rhs));
                            i = semi + 1;
                            continue;
                        }
                    }
                }
            }
        }

        // 6. `transition Target;` or `transition Target(a, b);` or `transition Region.Target;`
        if matches_kw(src, i, "transition") {
            let j = skip_ws(b, i + 10);
            if let Some((mut target, mut after)) = read_ident(src, j).map(|(s, n)| (s.to_string(), n)) {
                if after < b.len() && b[after] == b'.' {
                    if let Some((sub, after2)) = read_ident(src, after + 1) {
                        target.push('.');
                        target.push_str(sub);
                        after = after2;
                    }
                }
                let k = skip_ws(b, after);
                if k < b.len() && b[k] == b'(' {
                    if let Some(close) = find_matching_delim(b, k, b'(', b')') {
                        let args = rust_idioms_to_js(src[k + 1..close].trim());
                        let m = skip_ws(b, close + 1);
                        let semi = if m < b.len() && b[m] == b';' { m + 1 } else { close + 1 };
                        if args.is_empty() {
                            out.push_str(&format!("__transition(\"{}\");", target));
                        } else {
                            out.push_str(&format!("__transition(\"{}\", [{}]);", target, args));
                        }
                        i = semi;
                        continue;
                    }
                } else if k < b.len() && b[k] == b';' {
                    out.push_str(&format!("__transition(\"{}\");", target));
                    i = k + 1;
                    continue;
                }
            }
        }

        // 7. `emit name(args...);`
        if matches_kw(src, i, "emit") {
            let j = skip_ws(b, i + 4);
            if let Some((ev, after_ev)) = read_ident(src, j) {
                let k = skip_ws(b, after_ev);
                if k < b.len() && b[k] == b'(' {
                    if let Some(close) = find_matching_delim(b, k, b'(', b')') {
                        let args_raw = src[k + 1..close].trim();
                        let args = if args_raw.is_empty() {
                            String::new()
                        } else {
                            rust_idioms_to_js(args_raw)
                        };
                        let m = skip_ws(b, close + 1);
                        let semi = if m < b.len() && b[m] == b';' { m + 1 } else { close + 1 };
                        if args.is_empty() {
                            out.push_str(&format!("__emit(\"{}\");", ev));
                        } else {
                            out.push_str(&format!("__emit(\"{}\", {});", ev, args));
                        }
                        i = semi;
                        continue;
                    }
                }
            }
        }

        // 8. Async transition: `api(args...) -> transition(Target);`
        if c == b'-' && b.get(i + 1) == Some(&b'>') {
            let j = skip_ws(b, i + 2);
            if src[j..].starts_with("transition") && word_end_ok(b, j + 10) {
                let k = skip_ws(b, j + 10);
                if k < b.len() && b[k] == b'(' {
                    if let Some(close) = find_matching_delim(b, k, b'(', b')') {
                        let target = src[k + 1..close].trim();
                        let m = skip_ws(b, close + 1);
                        let semi = if m < b.len() && b[m] == b';' { m + 1 } else { close + 1 };
                        // Extract preceding call `<fn>(<args>)` from `out`
                        let trimmed_end = out.trim_end().len();
                        if trimmed_end > 0 && out.as_bytes()[trimmed_end - 1] == b')' {
                            let call_close = trimmed_end - 1;
                            // Walk backward to matching `(`
                            let ob = out.as_bytes();
                            let mut depth = 0usize;
                            let mut call_open = None;
                            let mut p = call_close + 1;
                            while p > 0 {
                                p -= 1;
                                if ob[p] == b')' {
                                    depth += 1;
                                } else if ob[p] == b'(' {
                                    depth -= 1;
                                    if depth == 0 {
                                        call_open = Some(p);
                                        break;
                                    }
                                }
                            }
                            if let Some(open_p) = call_open {
                                let name_end = out[..open_p].trim_end().len();
                                let mut name_start = name_end;
                                while name_start > 0
                                    && (is_ident_cont(ob[name_start - 1]) || ob[name_start - 1] == b'.')
                                {
                                    name_start -= 1;
                                }
                                let fn_name = out[name_start..name_end].to_string();
                                let call_args = rust_idioms_to_js(out[open_p + 1..call_close].trim());
                                if !fn_name.is_empty() {
                                    out.truncate(name_start);
                                    out.push_str(&format!(
                                        "__asyncTransition(\"{}\", [{}], \"{}\");",
                                        fn_name, call_args, target
                                    ));
                                    i = semi;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }

        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn try_rewrite_spawn(src: &str, i: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    let expr_start = skip_ws(b, i + 5);
    let brace = find_top_level_byte(b, expr_start, b'{', true)?;
    let close = find_matching_delim(b, brace, b'{', b'}')?;
    let call_expr = rust_idioms_to_js(src[expr_start..brace].trim());
    let body = &src[brace + 1..close];
    let mut ok_handler = String::from("() => {}");
    let mut err_handler = String::from("() => {}");

    // Parse `Ok(v) => <arm>` and `Err(e) => <arm>` arms inside `{ ... }`
    let bb = body.as_bytes();
    let mut pos = 0;
    while pos < bb.len() {
        pos = skip_ws(bb, pos);
        if pos >= bb.len() {
            break;
        }
        if bb[pos] == b',' || bb[pos] == b';' {
            pos += 1;
            continue;
        }
        if let Some(next) = skip_comment(bb, pos) {
            pos = next;
            continue;
        }
        let (arm_kind, after_kind) = read_ident(body, pos)?;
        let lp = skip_ws(bb, after_kind);
        let mut param = String::from("_v");
        let after_pat = if lp < bb.len() && bb[lp] == b'(' {
            let rp = find_matching_delim(bb, lp, b'(', b')')?;
            let raw_p = body[lp + 1..rp].trim();
            if !raw_p.is_empty() && raw_p != "_" {
                param = raw_p.to_string();
            }
            rp + 1
        } else {
            after_kind
        };
        let arrow = skip_ws(bb, after_pat);
        if !body[arrow..].starts_with("=>") {
            return None;
        }
        let arm_start = skip_ws(bb, arrow + 2);
        let (arm_js, next_pos) = if arm_start < bb.len() && bb[arm_start] == b'{' {
            let arm_close = find_matching_delim(bb, arm_start, b'{', b'}')?;
            let inner = rust_idioms_to_js(body[arm_start + 1..arm_close].trim());
            (format!("({}) => {{ {} }}", param, inner), arm_close + 1)
        } else {
            let arm_end = find_top_level_byte(bb, arm_start, b',', false)
                .or_else(|| find_top_level_byte(bb, arm_start, b';', false))
                .unwrap_or(bb.len());
            let inner = rust_idioms_to_js(body[arm_start..arm_end].trim());
            (format!("({}) => {{ {}; }}", param, inner.trim_end_matches(';')), (arm_end + 1).min(bb.len()))
        };
        match arm_kind {
            "Ok" => ok_handler = arm_js,
            "Err" => err_handler = arm_js,
            _ => {}
        }
        pos = next_pos;
    }

    let mut next = close + 1;
    let after_ws = skip_ws(b, next);
    if after_ws < b.len() && b[after_ws] == b';' {
        next = after_ws + 1;
    }
    Some((format!("__spawn(() => ({}), {}, {});", call_expr, ok_handler, err_handler), next))
}

fn try_rewrite_if_let(src: &str, i: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    let j = skip_ws(b, i + 2);
    if !matches_kw(src, j, "let") {
        return None;
    }
    let k = skip_ws(b, j + 3);
    if !matches_kw(src, k, "Some") {
        return None;
    }
    let lp = skip_ws(b, k + 4);
    if lp >= b.len() || b[lp] != b'(' {
        return None;
    }
    let rp = find_matching_delim(b, lp, b'(', b')')?;
    let var = src[lp + 1..rp].trim();
    let eq = skip_ws(b, rp + 1);
    if eq >= b.len() || b[eq] != b'=' || b.get(eq + 1) == Some(&b'=') {
        return None;
    }
    let brace = find_top_level_byte(b, eq + 1, b'{', true)?;
    let rhs_raw = src[eq + 1..brace].trim();
    // Special case: `<target>.find_index(|p| pred)` -> `const var = target.findIndex((p) => pred); if (var !== -1) {`
    if let Some(fi_pos) = rhs_raw.rfind(".find_index") {
        let after_fi = skip_ws(rhs_raw.as_bytes(), fi_pos + 11);
        if after_fi < rhs_raw.len() && rhs_raw.as_bytes()[after_fi] == b'(' {
            if let Some(fi_close) = find_matching_delim(rhs_raw.as_bytes(), after_fi, b'(', b')') {
                if rhs_raw[fi_close + 1..].trim().is_empty() {
                    let target = rust_idioms_to_js(rhs_raw[..fi_pos].trim());
                    let pred = rust_idioms_to_js(rhs_raw[after_fi + 1..fi_close].trim());
                    return Some((
                        format!("const {} = {}.findIndex({}); if ({} !== -1) {{", var, target, pred, var),
                        brace + 1,
                    ));
                }
            }
        }
    }
    let rhs = rust_idioms_to_js(rhs_raw);
    Some((format!("let {}; if (({} = ({})) != null) {{", var, var, rhs), brace + 1))
}

fn try_rewrite_for_in(src: &str, i: usize) -> Option<(String, usize)> {
    let b = src.as_bytes();
    let j = skip_ws(b, i + 3);
    let (var, after_var) = read_ident(src, j)?;
    let k = skip_ws(b, after_var);
    if !matches_kw(src, k, "in") {
        return None;
    }
    let expr_start = skip_ws(b, k + 2);
    let brace = find_top_level_byte(b, expr_start, b'{', true)?;
    let iter_raw = src[expr_start..brace].trim();
    // Check for top-level `..` or `..=` range operator
    if let Some(dots) = find_top_level_dots(iter_raw) {
        let a = iter_raw[..dots].trim();
        let rest = &iter_raw[dots + 2..];
        let (op, b_expr) = match rest.strip_prefix('=') {
            Some(r) => ("<=", r.trim()),
            None => ("<", rest.trim()),
        };
        if !a.is_empty() && !b_expr.is_empty() {
            let a_js = rust_idioms_to_js(a);
            let b_js = rust_idioms_to_js(b_expr);
            return Some((
                format!("for (let {v} = {a}; {v} {op} {b}; {v}++) {{", v = var, a = a_js, op = op, b = b_js),
                brace + 1,
            ));
        }
    }
    let iter_js = rust_idioms_to_js(iter_raw);
    Some((format!("for (const {} of {}) {{", var, iter_js), brace + 1))
}

fn find_top_level_dots(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut depth = 0usize;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            i = skip_string(b, i);
            continue;
        }
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'.' if depth == 0 && b.get(i + 1) == Some(&b'.') && b.get(i + 2) != Some(&b'.') => {
                return Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Pass 2: Method-call idioms (all string/comment-safe, nested-paren safe):
/// - `<recv>.retain(<pred>)` -> `<recv> = <recv>.filter(<pred>)`
/// - `<recv>.contains(<arg>)` -> `__f4Contains(<recv>, <arg>)`
/// - `<recv>.is_empty()` -> `__f4IsEmpty(<recv>)`
/// - `<recv>.len()` -> `((<recv>)?.length ?? 0)`
fn pass_methods(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + 32);
    let mut i = 0;

    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            let end = skip_string(b, i);
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if c == b'.' && b.get(i + 1) != Some(&b'.') {
            let mstart = i + 1;
            if let Some((method, after_m)) = read_ident(src, mstart) {
                let lp = skip_ws(b, after_m);
                if lp < b.len() && b[lp] == b'(' {
                    if let Some(close) = find_matching_delim(b, lp, b'(', b')') {
                        let arg_raw = src[lp + 1..close].trim();
                        match method {
                            "retain" => {
                                let rstart = receiver_start(&out);
                                let recv = out[rstart..].trim().to_string();
                                if !recv.is_empty() {
                                    let pred = pass_methods(arg_raw);
                                    out.truncate(rstart);
                                    out.push_str(&format!("{} = {}.filter({})", recv, recv, pred));
                                    i = close + 1;
                                    continue;
                                }
                            }
                            "contains" => {
                                let rstart = receiver_start(&out);
                                let recv = out[rstart..].trim().to_string();
                                if !recv.is_empty() {
                                    let arg = pass_methods(arg_raw);
                                    out.truncate(rstart);
                                    out.push_str(&format!("__f4Contains({}, {})", recv, arg));
                                    i = close + 1;
                                    continue;
                                }
                            }
                            "is_empty" if arg_raw.is_empty() => {
                                let rstart = receiver_start(&out);
                                let recv = out[rstart..].trim().to_string();
                                if !recv.is_empty() {
                                    out.truncate(rstart);
                                    out.push_str(&format!("__f4IsEmpty({})", recv));
                                    i = close + 1;
                                    continue;
                                }
                            }
                            "len" if arg_raw.is_empty() => {
                                let rstart = receiver_start(&out);
                                let recv = out[rstart..].trim().to_string();
                                if !recv.is_empty() {
                                    out.truncate(rstart);
                                    out.push_str(&format!("(({})?.length ?? 0)", recv));
                                    i = close + 1;
                                    continue;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Pass 3: Closures (`|a, b| ...`, `|| ...`) in ANY expression position, and
/// struct literals (`DataName { ... }`) in ANY value position (all string/comment-safe).
fn pass_closures_and_structs(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + 16);
    let mut i = 0;

    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            let end = skip_string(b, i);
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }

        // Logical OR `||` when NOT in closure-start position: emit both pipes together
        if c == b'|' && b.get(i + 1) == Some(&b'|') && !is_closure_start_ctx(&out) {
            out.push_str("||");
            i += 2;
            continue;
        }
        // Closures: `|| expr` (zero-arg) or `|a, b| expr`
        if c == b'|' && is_closure_start_ctx(&out) {
            if b.get(i + 1) == Some(&b'|') {
                out.push_str("() => ");
                i = skip_ws(b, i + 2);
                continue;
            }
            // Scan parameter list until closing `|` (only idents, commas, whitespace, optional `: Type` ignored)
            let mut k = i + 1;
            let mut valid = false;
            let mut params = Vec::new();
            let mut cur = String::new();
            while k < b.len() {
                let ch = b[k];
                if ch == b'|' {
                    if !cur.trim().is_empty() {
                        params.push(cur.trim().to_string());
                    }
                    valid = !params.is_empty();
                    break;
                }
                if ch == b',' {
                    if cur.trim().is_empty() {
                        valid = false;
                        break;
                    }
                    params.push(cur.trim().to_string());
                    cur.clear();
                    k += 1;
                    continue;
                }
                if is_ident_cont(ch) || matches!(ch, b' ' | b'\t' | b'\r' | b'\n') {
                    cur.push(ch as char);
                    k += 1;
                    continue;
                }
                // Not a simple closure parameter list
                break;
            }
            if valid && k < b.len() && b[k] == b'|' {
                out.push('(');
                out.push_str(&params.join(", "));
                out.push_str(") => ");
                i = skip_ws(b, k + 1);
                continue;
            }
        }

        // Struct literal `TypeName { ... }` in value context -> ` { ... }`
        if c.is_ascii_uppercase() && word_start_ok(b, i) && is_struct_lit_ctx(&out) {
            if let Some((_name, after_name)) = read_ident(src, i) {
                let brace = skip_ws(b, after_name);
                if brace < b.len() && b[brace] == b'{' {
                    // Only strip if `{` actually looks like an object/struct literal (not a block)
                    if starts_object_literal(&src[brace + 1..]) {
                        if !out.ends_with(' ') && !out.is_empty() {
                            out.push(' ');
                        }
                        out.push('{');
                        i = brace + 1;
                        continue;
                    }
                }
            }
        }

        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

// ---------------------------------------------------------------------------
// `if` / `while` condition wrapping (string- and comment-safe)
// ---------------------------------------------------------------------------

/// True iff `s` begins with `(` and that opening paren's matching `)` is the final byte.
fn is_single_wrapped_parens(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 2 || b[0] != b'(' || b[b.len() - 1] != b')' {
        return false;
    }
    find_matching_delim(b, 0, b'(', b')') == Some(b.len() - 1)
}

/// Rewrites Rust-style `if cond {` / `while cond {` (including conditions that start with a
/// parenthesized sub-expression like `if (a ?? "") == "x" && ok {`) into valid JS `if (cond) {`,
/// skipping strings, comments, and already-wrapped `if (cond) {`.
fn parenthesize_kw_cond(src: &str, kw: &str) -> String {
    let b = src.as_bytes();
    let kwb = kw.as_bytes();
    let mut out = String::with_capacity(src.len() + 8);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            let end = skip_string(b, i);
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        let prev_ok = word_start_ok(b, i);
        if prev_ok && src[i..].starts_with(kw) {
            let after_kw = i + kwb.len();
            let next_ok = after_kw < b.len() && matches!(b[after_kw], b' ' | b'\t' | b'\r' | b'\n' | b'(');
            if next_ok {
                let j = skip_ws(b, after_kw);
                let is_if_let = kw == "if"
                    && src[j..].starts_with("let")
                    && b.get(j + 3).is_some_and(|x| matches!(x, b' ' | b'\t' | b'\r' | b'\n'));
                if !is_if_let && j < b.len() && b[j] != b'{' {
                    if let Some(bp) = find_top_level_byte(b, j, b'{', true) {
                        let cond = src[j..bp].trim();
                        if !cond.is_empty() {
                            if is_single_wrapped_parens(cond) {
                                out.push_str(&src[i..=bp]);
                            } else {
                                out.push_str(kw);
                                out.push_str(" (");
                                out.push_str(cond);
                                out.push_str(") {");
                            }
                            i = bp + 1;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

// ---------------------------------------------------------------------------
// String interpolation -> JS string / template literal
// ---------------------------------------------------------------------------

/// A string literal -> JS source.
/// Supports full expression interpolation (`"Count: {count}"`, `"{a ? b : c}"`,
/// `"{items.len()}"`), escaped braces (`\{`, `\}`), and Unicode escapes.
pub fn string_literal_to_js(value: &str) -> String {
    if !value.contains('{') {
        return serde_json::to_string(value).unwrap();
    }
    // Parse segments: scan for unescaped `{ ... }` with balanced braces.
    let bytes = value.as_bytes();
    let mut parts: Vec<(bool, String)> = Vec::new(); // (is_expr, text)
    let mut lit = String::new();
    let mut has_expr = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'{' | b'}') {
            lit.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == b'{' {
            // Find matching `}` respecting nested braces and inner strings
            let mut k = i + 1;
            let mut depth = 1usize;
            while k < bytes.len() && depth > 0 {
                if matches!(bytes[k], b'"' | b'\'' | b'`') {
                    k = skip_string(bytes, k);
                    continue;
                }
                if bytes[k] == b'{' {
                    depth += 1;
                } else if bytes[k] == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                k += 1;
            }
            if depth == 0 && k > i + 1 {
                let inner = value[i + 1..k].trim();
                if !inner.is_empty() && looks_like_interp_expr(inner) {
                    if !lit.is_empty() {
                        parts.push((false, std::mem::take(&mut lit)));
                    }
                    parts.push((true, rust_idioms_to_js(inner)));
                    has_expr = true;
                    i = k + 1;
                    continue;
                }
            }
        }
        let ch = value[i..].chars().next().unwrap();
        lit.push(ch);
        i += ch.len_utf8();
    }
    if !has_expr {
        return serde_json::to_string(&lit).unwrap();
    }
    if !lit.is_empty() {
        parts.push((false, lit));
    }
    let mut tpl = String::from("`");
    for (is_expr, text) in parts {
        if is_expr {
            tpl.push_str("${");
            tpl.push_str(&text);
            tpl.push('}');
        } else {
            tpl.push_str(
                &text
                    .replace('\\', "\\\\")
                    .replace('`', "\\`")
                    .replace("${", "\\${"),
            );
        }
    }
    tpl.push('`');
    tpl
}

/// Distinguish interpolation expressions like `{count}`, `{a ? b : c}`, `{items.len()}`
/// from literal JSON/CSS snippets inside strings like `"{ \"a\": 1 }"` or `"{color:red}"`.
fn looks_like_interp_expr(inner: &str) -> bool {
    let b = inner.as_bytes();
    if b.is_empty() {
        return false;
    }
    // Literal JSON object starting with `"key":` is not an interpolation
    if b[0] == b'"' {
        return false;
    }
    // Single-word CSS-like `key: val` without `?` (not ternary)
    if inner.contains(':') && !inner.contains('?') {
        return false;
    }
    // Must start with an identifier, `(`, `!`, `-`, or digit
    is_ident_start(b[0]) || matches!(b[0], b'(' | b'!' | b'-' | b'0'..=b'9')
}

// ---------------------------------------------------------------------------
// Closure object-literal body parenthesizing
// ---------------------------------------------------------------------------

/// `|i| { ...i, done: true }` is an object literal, but JavaScript reads
/// `(i) => { ...i }` as a block: wrap such bodies as `(i) => ({ ... })`.
fn parenthesize_object_bodies(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len() + 8);
    let mut closers: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            let end = skip_string(b, i);
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            out.push_str(&src[i..end]);
            i = end;
            continue;
        }
        if src[i..].starts_with("=>") {
            let brace = skip_ws(b, i + 2);
            if brace < b.len() && b[brace] == b'{' && starts_object_literal(&src[brace + 1..]) {
                if let Some(close) = find_matching_delim(b, brace, b'{', b'}') {
                    closers.push(close);
                    out.push_str("=> ({");
                    i = brace + 1;
                    continue;
                }
            }
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        if closers.last() == Some(&i) {
            closers.pop();
            out.push(')');
        }
        i += ch.len_utf8();
    }
    out
}

/// After `{`: `...x`, `key:`, `"key":` or `}` (an empty object).
fn starts_object_literal(rest: &str) -> bool {
    let t = rest.trim_start();
    if t.starts_with("...") || t.starts_with('}') {
        return true;
    }
    let key_end = if let Some(q) = t.strip_prefix('"') {
        q.find('"').map(|n| n + 2)
    } else {
        let n = t
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
            .count();
        (n > 0 && !t.as_bytes()[0].is_ascii_digit()).then_some(n)
    };
    match key_end {
        Some(n) => {
            let after = t[n..].trim_start();
            after.starts_with(':') && !after.starts_with("::")
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Scope-accurate JS identifier analysis (for AOT codegen in src/lib.rs)
// ---------------------------------------------------------------------------

/// JavaScript keywords, strict-mode reserved words, and standard JS/Web globals
/// that codegen must NEVER shadow with `const name = $g.name`.
pub fn is_js_global(name: &str) -> bool {
    matches!(
        name,
        // JS keywords & strict-mode reserved words
        "as" | "async" | "await" | "break" | "case" | "catch" | "class" | "const" |
        "continue" | "debugger" | "default" | "delete" | "do" | "else" | "enum" |
        "eval" | "export" | "extends" | "false" | "finally" | "for" | "from" |
        "function" | "if" | "implements" | "import" | "in" | "instanceof" |
        "interface" | "let" | "new" | "null" | "of" | "package" | "private" |
        "protected" | "public" | "return" | "static" | "super" | "switch" |
        "this" | "throw" | "true" | "try" | "typeof" | "undefined" | "var" |
        "void" | "while" | "with" | "yield" | "arguments" |
        // Standard ECMAScript & Web Platform globals
        "Array" | "ArrayBuffer" | "BigInt" | "Blob" | "Boolean" | "CustomEvent" |
        "DataView" | "Date" | "DOMException" | "Element" | "Error" | "Event" |
        "EventSource" | "File" | "FileReader" | "Float32Array" | "Float64Array" |
        "FormData" | "Headers" | "HTMLElement" | "Infinity" | "Int32Array" |
        "IntersectionObserver" | "Intl" | "JSON" | "Map" | "Math" | "MediaStream" |
        "MutationObserver" | "NaN" | "Node" | "Number" | "Object" | "Promise" |
        "Proxy" | "RangeError" | "Reflect" | "RegExp" | "Request" | "ResizeObserver" |
        "Response" | "Set" | "String" | "Symbol" | "SyntaxError" | "TextDecoder" |
        "TextEncoder" | "TypeError" | "Uint8Array" | "URL" | "URLSearchParams" |
        "WeakMap" | "WeakRef" | "WeakSet" | "WebSocket" | "AbortController" |
        "atob" | "btoa" | "cancelAnimationFrame" | "clearInterval" | "clearTimeout" |
        "console" | "crypto" | "decodeURI" | "decodeURIComponent" | "document" |
        "encodeURI" | "encodeURIComponent" | "fetch" | "globalThis" | "history" |
        "isFinite" | "isNaN" | "localStorage" | "location" | "navigator" |
        "parseFloat" | "parseInt" | "performance" | "queueMicrotask" |
        "requestAnimationFrame" | "screen" | "sessionStorage" | "setInterval" |
        "setTimeout" | "structuredClone" | "window"
    )
}

/// True for JS reserved words that must NOT be used as view parameter or store names.
pub fn is_js_reserved_word(name: &str) -> bool {
    matches!(
        name,
        "await" | "break" | "case" | "catch" | "class" | "const" | "continue" |
        "debugger" | "default" | "delete" | "do" | "else" | "enum" | "eval" |
        "export" | "extends" | "false" | "finally" | "for" | "function" | "if" |
        "implements" | "import" | "in" | "instanceof" | "interface" | "let" |
        "new" | "null" | "package" | "private" | "protected" | "public" |
        "return" | "static" | "super" | "switch" | "this" | "throw" | "true" |
        "try" | "typeof" | "var" | "void" | "while" | "with" | "yield" | "arguments"
    )
}

/// Extract free variable identifiers referenced in compiler-produced JavaScript.
/// Properly skips:
/// - string literals (`"..."`, `'...'`) and template literal static text (while scanning `${...}`!)
/// - comments (`//`, `/* ... */`) and regex literals (`/.../gi`)
/// - property accesses after `.` or `?.` (`wf.id` does NOT extract `id`!)
/// - object literal property keys (`{ id: x }` does NOT extract `id`!)
/// - label names (`__match1: { ... break __match1; }`)
pub fn free_js_identifiers(src: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    let mut labels = BTreeSet::new();
    scan_js_identifiers(src, &mut names, &mut labels);
    for l in &labels {
        names.remove(l);
    }
    names.into_iter().collect()
}

fn scan_js_identifiers(src: &str, out: &mut BTreeSet<String>, labels: &mut BTreeSet<String>) {
    let b = src.as_bytes();
    let mut i = 0;
    // Track whether `/` can start a regex literal (vs division operator)
    let mut expect_value = true;
    let mut prev_was_dot = false;
    let mut prev_was_break_continue = false;
    // Track brace kinds: true = object literal, false = block
    let mut brace_is_obj: Vec<bool> = Vec::new();
    let mut at_obj_key = false;

    while i < b.len() {
        let c = b[i];
        if matches!(c, b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            i = end;
            continue;
        }
        if c == b'"' || c == b'\'' {
            i = skip_string(b, i);
            expect_value = false;
            prev_was_dot = false;
            prev_was_break_continue = false;
            at_obj_key = false;
            continue;
        }
        if c == b'`' {
            // Scan template literal, recursing into `${...}` expressions
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 2;
                    continue;
                }
                if b[i] == b'$' && i + 1 < b.len() && b[i + 1] == b'{' {
                    let close = find_matching_delim(b, i + 1, b'{', b'}').unwrap_or(b.len());
                    scan_js_identifiers(&src[i + 2..close.min(b.len())], out, labels);
                    i = (close + 1).min(b.len());
                    continue;
                }
                if b[i] == b'`' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            expect_value = false;
            prev_was_dot = false;
            prev_was_break_continue = false;
            at_obj_key = false;
            continue;
        }
        // Regex literal `/pattern/flags` when in value position
        if c == b'/' && expect_value {
            let mut k = i + 1;
            let mut in_class = false;
            let mut closed = false;
            while k < b.len() {
                if b[k] == b'\\' && k + 1 < b.len() {
                    k += 2;
                    continue;
                }
                if b[k] == b'[' {
                    in_class = true;
                } else if b[k] == b']' {
                    in_class = false;
                } else if b[k] == b'/' && !in_class {
                    k += 1;
                    while k < b.len() && b[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    closed = true;
                    break;
                } else if b[k] == b'\n' {
                    break;
                }
                k += 1;
            }
            if closed {
                i = k;
                expect_value = false;
                prev_was_dot = false;
                prev_was_break_continue = false;
                at_obj_key = false;
                continue;
            }
        }
        if is_ident_start(c) {
            let start = i;
            i += 1;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            let word = &src[start..i];
            let next_ws = skip_ws(b, i);
            let followed_by_colon = next_ws < b.len() && b[next_ws] == b':' && b.get(next_ws + 1) != Some(&b':');
            let is_obj_key = at_obj_key && followed_by_colon;
            let is_stmt_label = !brace_is_obj.last().copied().unwrap_or(false)
                && followed_by_colon
                && word.starts_with("__match");
            if is_stmt_label {
                labels.insert(word.to_string());
            } else if prev_was_break_continue {
                labels.insert(word.to_string());
            } else if !prev_was_dot && !is_obj_key && !is_js_global(word) {
                out.insert(word.to_string());
            }
            prev_was_dot = false;
            prev_was_break_continue = matches!(word, "break" | "continue");
            expect_value = matches!(word, "return" | "throw" | "case" | "typeof" | "void" | "delete" | "in" | "of" | "new" | "else");
            at_obj_key = false;
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            expect_value = false;
            prev_was_dot = false;
            prev_was_break_continue = false;
            at_obj_key = false;
            continue;
        }
        match c {
            b'.' => {
                if src[i..].starts_with("...") {
                    i += 3;
                    prev_was_dot = false;
                    expect_value = true;
                    at_obj_key = false;
                } else {
                    i += 1;
                    prev_was_dot = true;
                    expect_value = false;
                    at_obj_key = false;
                }
            }
            b'{' => {
                let is_obj = expect_value || starts_object_literal(&src[i + 1..]);
                brace_is_obj.push(is_obj);
                at_obj_key = is_obj;
                expect_value = true;
                prev_was_dot = false;
                prev_was_break_continue = false;
                i += 1;
            }
            b'}' => {
                let was_obj = brace_is_obj.pop().unwrap_or(false);
                expect_value = !was_obj;
                at_obj_key = false;
                prev_was_dot = false;
                prev_was_break_continue = false;
                i += 1;
            }
            b',' => {
                at_obj_key = brace_is_obj.last().copied().unwrap_or(false);
                expect_value = true;
                prev_was_dot = false;
                prev_was_break_continue = false;
                i += 1;
            }
            b')' | b']' => {
                expect_value = false;
                at_obj_key = false;
                prev_was_dot = false;
                prev_was_break_continue = false;
                i += 1;
            }
            _ => {
                expect_value = true;
                at_obj_key = false;
                prev_was_dot = false;
                prev_was_break_continue = false;
                i += 1;
            }
        }
    }
}

/// Extract locally declared JS bindings in an effect/function body:
/// `let x`, `const { a, b: c } = ...`, `let [x, y] = ...`, `catch (e)`,
/// `for (const item of ...)`, and arrow parameters `(a, b) => ...` / `x => ...`.
pub fn declared_js_bindings(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let b = src.as_bytes();
    let mut i = 0;

    while i < b.len() {
        let c = b[i];
        if matches!(c, b'"' | b'\'' | b'`') {
            i = skip_string(b, i);
            continue;
        }
        if let Some(end) = skip_comment(b, i) {
            i = end;
            continue;
        }
        // `let` / `const` / `var` declarations (including object/array destructuring)
        for kw in ["let", "const", "var"] {
            if matches_kw(src, i, kw) {
                let mut j = skip_ws(b, i + kw.len());
                j = collect_binding_pattern(src, j, &mut out);
                i = j;
                continue;
            }
        }
        // `function name(p1, p2)`
        if matches_kw(src, i, "function") {
            let mut j = skip_ws(b, i + 8);
            if let Some((fname, next)) = read_ident(src, j) {
                out.insert(fname.to_string());
                j = skip_ws(b, next);
            }
            if j < b.len() && b[j] == b'(' {
                if let Some(close) = find_matching_delim(b, j, b'(', b')') {
                    collect_param_list(&src[j + 1..close], &mut out);
                    i = close + 1;
                    continue;
                }
            }
        }
        // `catch (err)`
        if matches_kw(src, i, "catch") {
            let j = skip_ws(b, i + 5);
            if j < b.len() && b[j] == b'(' {
                if let Some(close) = find_matching_delim(b, j, b'(', b')') {
                    collect_param_list(&src[j + 1..close], &mut out);
                    i = close + 1;
                    continue;
                }
            }
        }
        // Arrow parameter list: `(a, b) =>`
        if c == b'(' {
            if let Some(close) = find_matching_delim(b, i, b'(', b')') {
                let after = skip_ws(b, close + 1);
                if src[after..].starts_with("=>") {
                    collect_param_list(&src[i + 1..close], &mut out);
                    i = after + 2;
                    continue;
                }
            }
        }
        // Single-ident arrow param: `x =>`
        if is_ident_start(c) && word_start_ok(b, i) {
            if let Some((w, after)) = read_ident(src, i) {
                let arrow = skip_ws(b, after);
                if src[arrow..].starts_with("=>") && !is_js_global(w) {
                    out.insert(w.to_string());
                    i = arrow + 2;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn collect_param_list(params: &str, out: &mut BTreeSet<String>) {
    let b = params.as_bytes();
    let mut i = 0;
    while i < b.len() {
        i = skip_ws(b, i);
        if i >= b.len() {
            break;
        }
        if params[i..].starts_with("...") {
            i += 3;
        }
        i = collect_binding_pattern(params, i, out);
        // Skip optional default `= expr` up to next top-level `,`
        let next_comma = find_top_level_byte(b, i, b',', false).unwrap_or(b.len());
        i = (next_comma + 1).min(b.len());
    }
}

fn collect_binding_pattern(src: &str, i: usize, out: &mut BTreeSet<String>) -> usize {
    let b = src.as_bytes();
    let i = skip_ws(b, i);
    if i >= b.len() {
        return i;
    }
    if b[i] == b'{' {
        if let Some(close) = find_matching_delim(b, i, b'{', b'}') {
            let inner = &src[i + 1..close];
            let ib = inner.as_bytes();
            let mut p = 0;
            while p < ib.len() {
                p = skip_ws(ib, p);
                if p >= ib.len() {
                    break;
                }
                if inner[p..].starts_with("...") {
                    p += 3;
                    if let Some((rest, next)) = read_ident(inner, p) {
                        out.insert(rest.to_string());
                        p = next;
                    }
                } else if let Some((key, after_key)) = read_ident(inner, p) {
                    let after_ws = skip_ws(ib, after_key);
                    if after_ws < ib.len() && ib[after_ws] == b':' {
                        p = collect_binding_pattern(inner, after_ws + 1, out);
                    } else {
                        out.insert(key.to_string());
                        p = after_key;
                    }
                }
                let next_comma = find_top_level_byte(ib, p, b',', false).unwrap_or(ib.len());
                p = (next_comma + 1).min(ib.len());
            }
            return close + 1;
        }
    }
    if b[i] == b'[' {
        if let Some(close) = find_matching_delim(b, i, b'[', b']') {
            collect_param_list(&src[i + 1..close], out);
            return close + 1;
        }
    }
    if let Some((ident, next)) = read_ident(src, i) {
        if !is_js_global(ident) {
            out.insert(ident.to_string());
        }
        return next;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idioms() {
        assert_eq!(rust_idioms_to_js("transition Active;"), "__transition(\"Active\");");
        assert_eq!(rust_idioms_to_js("transition SaveError(msg, 42);"), "__transition(\"SaveError\", [msg, 42]);");
        assert_eq!(rust_idioms_to_js("transition Mic.Muted;"), "__transition(\"Mic.Muted\");");
        assert_eq!(rust_idioms_to_js("emit update(new_item);"), "__emit(\"update\", new_item);");
        assert_eq!(rust_idioms_to_js("emit save(format(a, b));"), "__emit(\"save\", format(a, b));");
        assert_eq!(rust_idioms_to_js("api_save(count) -> transition(Saving);"), "__asyncTransition(\"api_save\", [count], \"Saving\");");
        assert_eq!(rust_idioms_to_js("api.save(get_id(x)) -> transition(Saving);"), "__asyncTransition(\"api.save\", [get_id(x)], \"Saving\");");
        assert_eq!(rust_idioms_to_js("todos.retain(|t| !blocked.includes(t.id));"), "todos = todos.filter((t) => !blocked.includes(t.id));");
        assert_eq!(rust_idioms_to_js("if draft.is_empty() { return; }"), "if (__f4IsEmpty(draft)) { return; }");
        assert_eq!(rust_idioms_to_js("if !x.is_empty() { a; }"), "if (!__f4IsEmpty(x)) { a; }");
        assert_eq!(rust_idioms_to_js("let mut n = item;"), "let n = __f4Clone(item);");
        assert_eq!(rust_idioms_to_js("x = [Todo { id: 1 }, Todo { id: 2 }];"), "x = [ { id: 1 }, { id: 2 }];");
        assert_eq!(rust_idioms_to_js("return Todo { id: 1 };"), "return { id: 1 };");
        assert_eq!(rust_idioms_to_js("a || b || c"), "a || b || c");
        assert_eq!(rust_idioms_to_js("let f = || 42;"), "let f = () => 42;");
        assert_eq!(rust_idioms_to_js("let obj = { f: |x| x + 1, g: || 0 };"), "let obj = { f: (x) => x + 1, g: () => 0 };");
        assert_eq!(rust_idioms_to_js("xs.sort(|a, b| a.x || b.x)"), "xs.sort((a, b) => a.x || b.x)");
        assert_eq!(rust_idioms_to_js("let f = |n| n + 1;"), "let f = (n) => n + 1;");
        assert_eq!(rust_idioms_to_js("items.map(|i| { ...i, done: true })"), "items.map((i) => ({ ...i, done: true }))");
        assert_eq!(rust_idioms_to_js("xs.map(|x| { id: x.id, n: { a: 1 } })"), "xs.map((x) => ({ id: x.id, n: { a: 1 } }))");
        assert_eq!(rust_idioms_to_js("xs.map(|x| { \"k\": \"}é\" })"), "xs.map((x) => ({ \"k\": \"}é\" }))");
        assert_eq!(rust_idioms_to_js("xs.map(|x| { let y = x; y })"), "xs.map((x) => { let y = x; y })");
        assert_eq!(rust_idioms_to_js("xs.map(|x| {})"), "xs.map((x) => ({}))");
        assert_eq!(rust_idioms_to_js("todos.filter(|t| t.text.contains(q))"), "todos.filter((t) => __f4Contains(t.text, q))");
        assert_eq!(rust_idioms_to_js("xs.len()"), "((xs)?.length ?? 0)");
        assert_eq!(
            rust_idioms_to_js("todos.filter(|t| !t.completed).len()"),
            "((todos.filter((t) => !t.completed))?.length ?? 0)"
        );
        assert_eq!(rust_idioms_to_js("arr[0].is_empty()"), "__f4IsEmpty(arr[0])");
        assert_eq!(rust_idioms_to_js("get_items().contains(x)"), "__f4Contains(get_items(), x)");
        // Conditions beginning with a parenthesized sub-expression must still be wrapped for JS:
        assert_eq!(
            rust_idioms_to_js("if (c.id ?? \"\") == \"research\" && ok { go(); }"),
            "if ((c.id ?? \"\") == \"research\" && ok) { go(); }"
        );
        assert_eq!(
            rust_idioms_to_js("if a > 0 { x(); } else if (b ?? \"\") == \"y\" { y(); }"),
            "if (a > 0) { x(); } else if ((b ?? \"\") == \"y\") { y(); }"
        );
        assert_eq!(
            rust_idioms_to_js("if (a && b) { go(); }"),
            "if (a && b) { go(); }"
        );
        assert_eq!(
            rust_idioms_to_js("while (i + 1) < n { i += 1; }"),
            "while ((i + 1) < n) { i += 1; }"
        );
        // Strings containing FOAR keywords are NEVER corrupted:
        assert_eq!(
            rust_idioms_to_js("let s = \"if x { transition Done; emit y(1); for a in b { a.contains(c) } }\";"),
            "let s = \"if x { transition Done; emit y(1); for a in b { a.contains(c) } }\";"
        );
        assert_eq!(
            rust_idioms_to_js("if ok { label = \"⌘K · open\"; }"),
            "if (ok) { label = \"⌘K · open\"; }"
        );
        // Spawn statement:
        assert_eq!(
            rust_idioms_to_js("spawn api_save(count) { Ok(v) => { count = v; transition Ready; }, Err(e) => transition Error(e); }"),
            "__spawn(() => (api_save(count)), (v) => { count = v; __transition(\"Ready\"); }, (e) => { __transition(\"Error\", [e]); });"
        );
    }

    #[test]
    fn strings() {
        assert_eq!(string_literal_to_js("plain"), "\"plain\"");
        assert_eq!(string_literal_to_js("Count: {count}"), "`Count: ${count}`");
        assert_eq!(string_literal_to_js("Status: {done ? \"yes\" : \"no\"}"), "`Status: ${done ? \"yes\" : \"no\"}`");
        assert_eq!(string_literal_to_js("Len: {items.len()}"), "`Len: ${((items)?.length ?? 0)}`");
        assert_eq!(string_literal_to_js("Literal \\{brace\\}"), "\"Literal {brace}\"");
    }

    #[test]
    fn scope_accurate_identifiers() {
        // Property accesses, object keys, regex flags, and string contents are skipped!
        let ids = free_js_identifiers("wf.id + \"hello world\" + s.replace(/^\\[|\\]$/g, \"\") + ({ key: val }).key");
        assert_eq!(ids, vec!["s", "val", "wf"]);
        // Destructuring, closures, and catch bindings are recognized as local declarations
        let decl = declared_js_bindings("const { a, b: renamed } = obj; let [x, y] = arr; items.map((it) => it.id); try {} catch (err) {}");
        assert!(decl.contains("a") && decl.contains("renamed") && decl.contains("x") && decl.contains("y") && decl.contains("it") && decl.contains("err"));
        assert!(!decl.contains("obj") && !decl.contains("b"));
    }
}
