use serde_json::{Map, Value};

/// Validates whether `input` is syntactically valid JSON (`tidwall/gjson.Valid`).
pub fn is_valid_json(input: &str) -> bool {
    serde_json::from_str::<Value>(input).is_ok()
}

/// Evaluates a `tidwall/gjson` path against a JSON document string.
/// Returns `Ok(Some(value))` when found, `Ok(None)` when the path does not exist,
/// or `Err("Invalid json")` when `input` is not valid JSON.
pub fn get(input: &str, path: &str) -> Result<Option<Value>, &'static str> {
    let root: Value = serde_json::from_str(input).map_err(|_| "Invalid json")?;
    Ok(eval_pipeline(&root, path))
}

fn eval_pipeline(val: &Value, path: &str) -> Option<Value> {
    if path.is_empty() {
        return None;
    }
    let stages = split_top_level(path, '|');
    let mut current = val.clone();
    for stage in stages {
        let stage = stage.trim();
        if stage.is_empty() {
            continue;
        }
        current = eval_expr(&current, stage)?;
    }
    Some(current)
}

fn eval_expr(val: &Value, path: &str) -> Option<Value> {
    if let Some(lit) = path.strip_prefix('!') {
        return serde_json::from_str::<Value>(lit)
            .ok()
            .or_else(|| Some(Value::String(lit.to_string())));
    }
    if path.starts_with('[') && path.ends_with(']') {
        let inner = &path[1..path.len() - 1];
        let mut out = Vec::new();
        for part in split_top_level(inner, ',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some(v) = eval_pipeline(val, p) {
                out.push(v);
            }
        }
        return Some(Value::Array(out));
    }
    if path.starts_with('{') && path.ends_with('}') {
        let inner = &path[1..path.len() - 1];
        let mut out = Map::new();
        for part in split_top_level(inner, ',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((k, expr)) = split_key_expr(p) {
                if let Some(v) = eval_pipeline(val, expr.trim()) {
                    out.insert(k, v);
                }
            } else if let Some(v) = eval_pipeline(val, p) {
                let key = p.rsplit('.').next().unwrap_or(p).to_string();
                out.insert(key, v);
            }
        }
        return Some(Value::Object(out));
    }

    let segments = split_dots(path);
    eval_segments(val, &segments)
}

fn eval_segments(val: &Value, segments: &[String]) -> Option<Value> {
    let Some((first, rest)) = segments.split_first() else {
        return Some(val.clone());
    };

    if first.starts_with('@') {
        let next = apply_modifier(val, first)?;
        return eval_segments(&next, rest);
    }

    if first == "#" {
        let Value::Array(arr) = val else {
            return None;
        };
        if rest.is_empty() {
            return Some(Value::from(arr.len() as u64));
        }
        let mut projected = Vec::new();
        for item in arr {
            if let Some(v) = eval_segments(item, rest) {
                projected.push(v);
            }
        }
        return Some(Value::Array(projected));
    }

    if let Some(query_body) = first.strip_prefix("#(") {
        let (cond, all) = if let Some(c) = query_body.strip_suffix(")#") {
            (c, true)
        } else {
            let c = query_body.strip_suffix(')')?;
            (c, false)
        };
        let Value::Array(arr) = val else {
            return None;
        };
        if all {
            let mut matched = Vec::new();
            for item in arr {
                if eval_query_cond(item, cond) {
                    if rest.is_empty() {
                        matched.push(item.clone());
                    } else if let Some(v) = eval_segments(item, rest) {
                        matched.push(v);
                    }
                }
            }
            return Some(Value::Array(matched));
        } else {
            for item in arr {
                if eval_query_cond(item, cond) {
                    return eval_segments(item, rest);
                }
            }
            return None;
        }
    }

    match val {
        Value::Object(map) => {
            if let Some(unescaped) = unescape_exact(first)
                && let Some(child) = map.get(&unescaped)
            {
                return eval_segments(child, rest);
            }
            if has_unescaped_wildcard(first) {
                let pat = unescape_wildcard(first);
                for (k, child) in map {
                    if wildcard_match(&pat, k)
                        && let Some(found) = eval_segments(child, rest)
                    {
                        return Some(found);
                    }
                }
            }
            None
        }
        Value::Array(arr) => {
            let idx = first.parse::<usize>().ok()?;
            let child = arr.get(idx)?;
            eval_segments(child, rest)
        }
        _ => None,
    }
}

fn apply_modifier(val: &Value, modifier: &str) -> Option<Value> {
    let name = modifier.split(':').next().unwrap_or(modifier);
    match name {
        "@this" => Some(val.clone()),
        "@keys" => match val {
            Value::Object(map) => Some(Value::Array(
                map.keys().cloned().map(Value::String).collect(),
            )),
            _ => None,
        },
        "@values" => match val {
            Value::Object(map) => Some(Value::Array(map.values().cloned().collect())),
            _ => None,
        },
        "@reverse" => match val {
            Value::Array(arr) => {
                let mut rev = arr.clone();
                rev.reverse();
                Some(Value::Array(rev))
            }
            _ => Some(val.clone()),
        },
        "@flatten" => match val {
            Value::Array(arr) => {
                let mut out = Vec::new();
                for item in arr {
                    if let Value::Array(inner) = item {
                        out.extend(inner.iter().cloned());
                    } else {
                        out.push(item.clone());
                    }
                }
                Some(Value::Array(out))
            }
            _ => Some(val.clone()),
        },
        "@join" => match val {
            Value::Array(arr) => {
                let mut out = Map::new();
                for item in arr {
                    if let Value::Object(obj) = item {
                        for (k, v) in obj {
                            out.insert(k.clone(), v.clone());
                        }
                    }
                }
                Some(Value::Object(out))
            }
            _ => Some(val.clone()),
        },
        "@pretty" => serde_json::to_string_pretty(val)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok()),
        "@ugly" => Some(val.clone()),
        _ => None,
    }
}

fn eval_query_cond(item: &Value, cond: &str) -> bool {
    let ops = ["==", "!=", "<=", ">=", "!%", "<", ">", "%", "="];
    for op in ops {
        if let Some((lhs_raw, rhs_raw)) = split_outside_quotes(cond, op) {
            let lhs_raw = lhs_raw.trim();
            let rhs_raw = rhs_raw.trim();
            let lhs = if lhs_raw.is_empty() {
                Some(item.clone())
            } else {
                eval_pipeline(item, lhs_raw)
            };
            let Some(lhs) = lhs else {
                return op == "!=" || op == "!%";
            };
            return compare_query_values(&lhs, op, rhs_raw);
        }
    }
    let cond = cond.trim();
    if let Some(rest) = cond.strip_prefix('~') {
        return eval_pipeline(item, rest.trim())
            .map(|v| is_truthy(&v))
            .unwrap_or(false);
    }
    eval_pipeline(item, cond)
        .map(|v| is_truthy(&v))
        .unwrap_or(false)
}

fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn compare_query_values(lhs: &Value, op: &str, rhs_raw: &str) -> bool {
    let rhs_unquoted = unquote_str(rhs_raw);
    match op {
        "%" => value_as_string(lhs)
            .map(|s| wildcard_match_str(&rhs_unquoted, &s))
            .unwrap_or(false),
        "!%" => value_as_string(lhs)
            .map(|s| !wildcard_match_str(&rhs_unquoted, &s))
            .unwrap_or(true),
        "==" | "=" | "!=" => {
            let eq = match lhs {
                Value::String(s) => *s == rhs_unquoted,
                Value::Bool(b) => rhs_raw.parse::<bool>().map(|rb| *b == rb).unwrap_or(false),
                Value::Null => rhs_raw == "null",
                Value::Number(n) => match (n.as_f64(), rhs_raw.parse::<f64>()) {
                    (Some(a), Ok(b)) => a == b,
                    _ => false,
                },
                _ => serde_json::from_str::<Value>(rhs_raw)
                    .map(|rv| lhs == &rv)
                    .unwrap_or(false),
            };
            if op == "!=" { !eq } else { eq }
        }
        "<" | "<=" | ">" | ">=" => {
            if let (Some(a), Ok(b)) = (lhs.as_f64(), rhs_raw.parse::<f64>()) {
                return match op {
                    "<" => a < b,
                    "<=" => a <= b,
                    ">" => a > b,
                    ">=" => a >= b,
                    _ => false,
                };
            }
            if let Value::String(a) = lhs {
                let b = rhs_unquoted.as_str();
                return match op {
                    "<" => a.as_str() < b,
                    "<=" => a.as_str() <= b,
                    ">" => a.as_str() > b,
                    ">=" => a.as_str() >= b,
                    _ => false,
                };
            }
            false
        }
        _ => false,
    }
}

fn value_as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn unquote_str(s: &str) -> String {
    if s.len() >= 2
        && s.starts_with('"')
        && s.ends_with('"')
        && let Ok(parsed) = serde_json::from_str::<String>(s)
    {
        return parsed;
    }
    s.to_string()
}

fn split_outside_quotes<'a>(s: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let bytes = s.as_bytes();
    let op_bytes = op.as_bytes();
    let mut in_quote = false;
    let mut escape = false;
    let mut depth = 0usize;
    let mut i = 0;
    while i + op_bytes.len() <= bytes.len() {
        let b = bytes[i];
        if escape {
            escape = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escape = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            in_quote = !in_quote;
            i += 1;
            continue;
        }
        if !in_quote {
            if matches!(b, b'(' | b'[' | b'{') {
                depth += 1;
            } else if matches!(b, b')' | b']' | b'}') {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && &bytes[i..i + op_bytes.len()] == op_bytes {
                return Some((&s[..i], &s[i + op_bytes.len()..]));
            }
        }
        i += 1;
    }
    None
}

fn split_top_level(s: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth_paren = 0usize;
    let mut depth_brack = 0usize;
    let mut depth_brace = 0usize;
    let mut in_quote = false;
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' {
            cur.push(ch);
            escape = true;
            continue;
        }
        if ch == '"' {
            in_quote = !in_quote;
            cur.push(ch);
            continue;
        }
        if !in_quote {
            match ch {
                '(' => depth_paren += 1,
                ')' => depth_paren = depth_paren.saturating_sub(1),
                '[' => depth_brack += 1,
                ']' => depth_brack = depth_brack.saturating_sub(1),
                '{' => depth_brace += 1,
                '}' => depth_brace = depth_brace.saturating_sub(1),
                c if c == delim && depth_paren == 0 && depth_brack == 0 && depth_brace == 0 => {
                    out.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
        }
        cur.push(ch);
    }
    out.push(cur);
    out
}

fn split_dots(s: &str) -> Vec<String> {
    split_top_level(s, '.')
}

fn split_key_expr(s: &str) -> Option<(String, &str)> {
    let (k, v) = split_outside_quotes(s, ":")?;
    let k = k.trim();
    if k.is_empty() {
        return None;
    }
    Some((unquote_str(k), v))
}

fn unescape_exact(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            out.push(ch);
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else {
            out.push(ch);
        }
    }
    if escape {
        out.push('\\');
    }
    Some(out)
}

fn has_unescaped_wildcard(s: &str) -> bool {
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '*' || ch == '?' {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy)]
enum WildTok {
    Star,
    Any,
    Lit(char),
}

fn unescape_wildcard(s: &str) -> Vec<WildTok> {
    let mut out = Vec::new();
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            out.push(WildTok::Lit(ch));
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '*' {
            out.push(WildTok::Star);
        } else if ch == '?' {
            out.push(WildTok::Any);
        } else {
            out.push(WildTok::Lit(ch));
        }
    }
    out
}

fn wildcard_match(pat: &[WildTok], text: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;
    while ti < t.len() {
        if pi < pat.len() {
            match pat[pi] {
                WildTok::Any => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                WildTok::Lit(c) if c == t[ti] => {
                    pi += 1;
                    ti += 1;
                    continue;
                }
                WildTok::Star => {
                    star_pi = Some(pi);
                    pi += 1;
                    star_ti = ti;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat.len() && matches!(pat[pi], WildTok::Star) {
        pi += 1;
    }
    pi == pat.len()
}

fn wildcard_match_str(pat: &str, text: &str) -> bool {
    let toks = unescape_wildcard(pat);
    wildcard_match(&toks, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_common_gjson_paths() {
        let doc = r#"{"foo":"bar","moo":{"nested":"cow"},"arr":[{"name":"a","n":1},{"name":"b","n":2}],"a.b":42}"#;
        assert_eq!(get(doc, "foo").unwrap(), Some(Value::String("bar".into())));
        assert_eq!(
            get(doc, "moo.nested").unwrap(),
            Some(Value::String("cow".into()))
        );
        assert_eq!(get(doc, "arr.#").unwrap(), Some(Value::from(2)));
        assert_eq!(
            get(doc, "arr.#.name").unwrap(),
            Some(serde_json::json!(["a", "b"]))
        );
        assert_eq!(
            get(doc, "arr.#(n>1).name").unwrap(),
            Some(Value::String("b".into()))
        );
        assert_eq!(get(doc, r"a\.b").unwrap(), Some(Value::from(42)));
        assert_eq!(get(doc, "missing").unwrap(), None);
        assert!(get("{bad", "@this").is_err());
        assert!(wildcard_match_str("f*o?ar", "foobar"));
        assert!(!wildcard_match_str("f*o?r", "foobar"));
    }
}
