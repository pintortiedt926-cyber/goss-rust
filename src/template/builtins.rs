use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;

use regex::Regex;

use crate::error::SafetyLimits;
use crate::template::printf::go_sprintf;
use crate::template::value::TmplValue;

/// Dispatches Goss custom functions (which take precedence over Sprig in `template.go:28`)
/// and Go `text/template` builtin functions.
///
/// Returns `Ok(Some(val))` if handled, `Ok(None)` if not a builtin/Goss function.
pub fn call_goss_or_builtin(
    name: &str,
    args: &[TmplValue],
    limits: &SafetyLimits,
) -> Result<Option<TmplValue>, String> {
    // 1. Goss custom funcMap (overrides Sprig when names overlap)
    match name {
        "mkSlice" => return Ok(Some(TmplValue::Slice(args.to_vec()))),
        "readFile" => {
            expect_argc(name, args, 1)?;
            let path = expect_str(name, &args[0])?;
            let mut file = File::open(&path).map_err(|e| format!("open {path}: {e}"))?;
            let mut buf = Vec::new();
            let mut limited = file
                .by_ref()
                .take((limits.max_config_file_bytes + 1) as u64);
            limited
                .read_to_end(&mut buf)
                .map_err(|e| format!("read {path}: {e}"))?;
            if buf.len() > limits.max_config_file_bytes {
                return Err(format!(
                    "readFile: {path} exceeds limit of {} bytes",
                    limits.max_config_file_bytes
                ));
            }
            let s = String::from_utf8_lossy(&buf).trim().to_string();
            return Ok(Some(TmplValue::String(s)));
        }
        "getEnv" => {
            if args.is_empty() {
                return Err("wrong number of args for getEnv: want at least 1 got 0".into());
            }
            let key = expect_str(name, &args[0])?;
            let val = std::env::var(&key).unwrap_or_default();
            if val.is_empty() && args.len() > 1 {
                let def = expect_str(name, &args[1])?;
                return Ok(Some(TmplValue::String(def)));
            }
            return Ok(Some(TmplValue::String(val)));
        }
        "regexMatch" => {
            expect_argc(name, args, 2)?;
            let pat = expect_str(name, &args[0])?;
            let s = expect_str(name, &args[1])?;
            let re = Regex::new(&pat).map_err(|e| format!("error parsing regexp: {e}"))?;
            return Ok(Some(TmplValue::Bool(re.is_match(&s))));
        }
        "toUpper" => {
            expect_argc(name, args, 1)?;
            return Ok(Some(TmplValue::String(
                expect_str(name, &args[0])?.to_uppercase(),
            )));
        }
        "toLower" => {
            expect_argc(name, args, 1)?;
            return Ok(Some(TmplValue::String(
                expect_str(name, &args[0])?.to_lowercase(),
            )));
        }
        "findStringSubmatch" => {
            expect_argc(name, args, 2)?;
            let pat = expect_str(name, &args[0])?;
            let input = expect_str(name, &args[1])?;
            let re = Regex::new(&pat).map_err(|e| format!("error parsing regexp: {e}"))?;
            let mut by_index = BTreeMap::new();
            let mut by_name = BTreeMap::new();
            if let Some(caps) = re.captures(&input) {
                let names: Vec<Option<&str>> = re.capture_names().collect();
                for i in 0..caps.len() {
                    let val = caps.get(i).map(|m| m.as_str()).unwrap_or("").to_string();
                    by_index.insert(i.to_string(), TmplValue::String(val.clone()));
                    if let Some(Some(gname)) = names.get(i)
                        && !gname.is_empty()
                    {
                        by_name.insert((*gname).to_string(), TmplValue::String(val));
                    }
                }
            }
            if !by_name.is_empty() {
                return Ok(Some(TmplValue::Map(by_name)));
            }
            return Ok(Some(TmplValue::Map(by_index)));
        }
        _ => {}
    }

    // 2. Standard Go text/template builtins
    match name {
        "not" => {
            expect_argc(name, args, 1)?;
            Ok(Some(TmplValue::Bool(!args[0].is_truthy())))
        }
        "len" => {
            expect_argc(name, args, 1)?;
            let n = match &args[0] {
                TmplValue::String(s) => s.len(),
                TmplValue::Slice(s) => s.len(),
                TmplValue::Map(m) => m.len(),
                TmplValue::Nil => 0,
                other => return Err(format!("len of type {}", other.type_of())),
            };
            Ok(Some(TmplValue::Int(n as i64)))
        }
        "index" => {
            if args.is_empty() {
                return Err("wrong number of args for index: want at least 1 got 0".into());
            }
            let mut cur = args[0].clone();
            for key in &args[1..] {
                match cur {
                    TmplValue::Map(ref map) => {
                        let k = key.go_sprint_inner();
                        // Go text/template `index` returns zero value (Nil) on missing map key even with missingkey=error.
                        cur = map.get(&k).cloned().unwrap_or(TmplValue::Nil);
                    }
                    TmplValue::Slice(ref items) => {
                        let idx = key
                            .as_i64()
                            .ok_or_else(|| format!("cannot index slice with {}", key.type_of()))?;
                        if idx < 0 || (idx as usize) >= items.len() {
                            return Err(format!("index out of range: {idx}"));
                        }
                        cur = items[idx as usize].clone();
                    }
                    TmplValue::String(ref s) => {
                        let idx = key
                            .as_i64()
                            .ok_or_else(|| format!("cannot index string with {}", key.type_of()))?;
                        let bytes = s.as_bytes();
                        if idx < 0 || (idx as usize) >= bytes.len() {
                            return Err(format!("index out of range: {idx}"));
                        }
                        cur = TmplValue::Int(i64::from(bytes[idx as usize]));
                    }
                    TmplValue::Nil => {
                        return Err("error calling index: index of untyped nil".into());
                    }
                    other => {
                        return Err(format!("can't index item of type {}", other.type_of()));
                    }
                }
            }
            Ok(Some(cur))
        }
        "slice" => {
            if args.is_empty() || args.len() > 4 {
                return Err(format!(
                    "wrong number of args for slice: got {}",
                    args.len()
                ));
            }
            match &args[0] {
                TmplValue::Slice(items) => {
                    let len = items.len();
                    let lo = if args.len() >= 2 {
                        parse_slice_idx(&args[1], len)?
                    } else {
                        0
                    };
                    let hi = if args.len() >= 3 {
                        parse_slice_idx(&args[2], len)?
                    } else {
                        len
                    };
                    if lo > hi {
                        return Err(format!("invalid slice index: {lo} > {hi}"));
                    }
                    Ok(Some(TmplValue::Slice(items[lo..hi].to_vec())))
                }
                TmplValue::String(s) => {
                    let bytes = s.as_bytes();
                    let len = bytes.len();
                    let lo = if args.len() >= 2 {
                        parse_slice_idx(&args[1], len)?
                    } else {
                        0
                    };
                    let hi = if args.len() >= 3 {
                        parse_slice_idx(&args[2], len)?
                    } else {
                        len
                    };
                    if lo > hi {
                        return Err(format!("invalid slice index: {lo} > {hi}"));
                    }
                    Ok(Some(TmplValue::String(
                        String::from_utf8_lossy(&bytes[lo..hi]).into_owned(),
                    )))
                }
                other => Err(format!("can't slice item of type {}", other.type_of())),
            }
        }
        "eq" => {
            if args.len() < 2 {
                return Err(format!(
                    "wrong number of args for eq: want at least 2 got {}",
                    args.len()
                ));
            }
            let first = &args[0];
            Ok(Some(TmplValue::Bool(
                args[1..].iter().any(|other| first.go_equal(other)),
            )))
        }
        "ne" => {
            expect_argc(name, args, 2)?;
            Ok(Some(TmplValue::Bool(!args[0].go_equal(&args[1]))))
        }
        "lt" => {
            expect_argc(name, args, 2)?;
            Ok(Some(TmplValue::Bool(
                args[0].go_cmp(&args[1])? == std::cmp::Ordering::Less,
            )))
        }
        "le" => {
            expect_argc(name, args, 2)?;
            Ok(Some(TmplValue::Bool(
                args[0].go_cmp(&args[1])? != std::cmp::Ordering::Greater,
            )))
        }
        "gt" => {
            expect_argc(name, args, 2)?;
            Ok(Some(TmplValue::Bool(
                args[0].go_cmp(&args[1])? == std::cmp::Ordering::Greater,
            )))
        }
        "ge" => {
            expect_argc(name, args, 2)?;
            Ok(Some(TmplValue::Bool(
                args[0].go_cmp(&args[1])? != std::cmp::Ordering::Less,
            )))
        }
        "print" => Ok(Some(TmplValue::String(go_sprint(args)))),
        "println" => {
            let parts: Vec<String> = args.iter().map(TmplValue::go_sprint_inner).collect();
            Ok(Some(TmplValue::String(format!("{}\n", parts.join(" ")))))
        }
        "printf" => {
            if args.is_empty() {
                return Err("wrong number of args for printf: want at least 1 got 0".into());
            }
            let fmt_str = expect_str(name, &args[0])?;
            Ok(Some(TmplValue::String(go_sprintf(&fmt_str, &args[1..]))))
        }
        "html" => {
            let s = go_sprint(args);
            Ok(Some(TmplValue::String(html_escape(&s))))
        }
        "js" => {
            let s = go_sprint(args);
            Ok(Some(TmplValue::String(js_escape(&s))))
        }
        "urlquery" => {
            let s = go_sprint(args);
            Ok(Some(TmplValue::String(url_query_escape(&s))))
        }
        _ => Ok(None),
    }
}

pub fn go_sprint(args: &[TmplValue]) -> String {
    let mut out = String::new();
    let mut prev_non_string = false;
    for (i, arg) in args.iter().enumerate() {
        let is_str = matches!(arg, TmplValue::String(_));
        if i > 0 && prev_non_string && !is_str {
            out.push(' ');
        }
        out.push_str(&arg.go_sprint_inner());
        prev_non_string = !is_str;
    }
    out
}

pub fn expect_argc(name: &str, args: &[TmplValue], want: usize) -> Result<(), String> {
    if args.len() != want {
        return Err(format!(
            "wrong number of args for {name}: want {want} got {}",
            args.len()
        ));
    }
    Ok(())
}

pub fn expect_str(name: &str, val: &TmplValue) -> Result<String, String> {
    match val {
        TmplValue::String(s) => Ok(s.clone()),
        TmplValue::Nil => Ok(String::new()),
        other => Err(format!(
            "wrong type for value in {name}; expected string; got {}",
            other.type_of()
        )),
    }
}

fn parse_slice_idx(val: &TmplValue, len: usize) -> Result<usize, String> {
    let n = val
        .as_i64()
        .ok_or_else(|| format!("cannot slice with index of type {}", val.type_of()))?;
    if n < 0 || (n as usize) > len {
        return Err(format!("slice index out of range: {n}"));
    }
    Ok(n as usize)
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\0' => out.push('\u{FFFD}'),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn js_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\\""),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '=' => out.push_str("\\u003D"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn url_query_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
