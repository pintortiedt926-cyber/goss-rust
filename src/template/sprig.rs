use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use md5::Digest as _;
use regex::Regex;

use crate::matcher::semver::{Version, VersionRange};
use crate::template::builtins::expect_argc;
use crate::template::value::TmplValue;

/// Dispatches Sprig v3 (`sprig.TxtFuncMap()`) template functions.
pub fn call_sprig(name: &str, args: &[TmplValue]) -> Result<Option<TmplValue>, String> {
    let val = match name {
        // --- Strings ---
        "trim" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_s(&args[0]).trim().to_string())
        }
        "trimAll" => {
            expect_argc(name, args, 2)?;
            let cut: Vec<char> = to_s(&args[0]).chars().collect();
            let s = to_s(&args[1]);
            TmplValue::String(s.trim_matches(cut.as_slice()).to_string())
        }
        "trimPrefix" => {
            expect_argc(name, args, 2)?;
            let p = to_s(&args[0]);
            let s = to_s(&args[1]);
            TmplValue::String(s.strip_prefix(&p).unwrap_or(&s).to_string())
        }
        "trimSuffix" => {
            expect_argc(name, args, 2)?;
            let suf = to_s(&args[0]);
            let s = to_s(&args[1]);
            TmplValue::String(s.strip_suffix(&suf).unwrap_or(&s).to_string())
        }
        "upper" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_s(&args[0]).to_uppercase())
        }
        "lower" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_s(&args[0]).to_lowercase())
        }
        "title" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(title_case(&to_s(&args[0])))
        }
        "untitle" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(untitle_case(&to_s(&args[0])))
        }
        "repeat" => {
            expect_argc(name, args, 2)?;
            let n = to_i(&args[0])?.clamp(0, 1_000_000) as usize;
            let s = to_s(&args[1]);
            if s.len().saturating_mul(n) > 16 * 1024 * 1024 {
                return Err("repeat output exceeds size limit".into());
            }
            TmplValue::String(s.repeat(n))
        }
        "substr" => {
            expect_argc(name, args, 3)?;
            let start = to_i(&args[0])?;
            let end = to_i(&args[1])?;
            let s = to_s(&args[2]);
            let chars: Vec<char> = s.chars().collect();
            let len = chars.len() as i64;
            let st = if start < 0 { 0 } else { start.min(len) } as usize;
            let en = if end < 0 || end > len { len } else { end } as usize;
            if st >= en {
                TmplValue::String(String::new())
            } else {
                TmplValue::String(chars[st..en].iter().collect())
            }
        }
        "nospace" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(
                to_s(&args[0])
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect(),
            )
        }
        "trunc" => {
            expect_argc(name, args, 2)?;
            let c = to_i(&args[0])?;
            let s = to_s(&args[1]);
            let chars: Vec<char> = s.chars().collect();
            if c < 0 {
                let keep = c.unsigned_abs() as usize;
                let start = chars.len().saturating_sub(keep);
                TmplValue::String(chars[start..].iter().collect())
            } else {
                TmplValue::String(chars.into_iter().take(c as usize).collect())
            }
        }
        "abbrev" => {
            expect_argc(name, args, 2)?;
            let width = to_i(&args[0])?;
            let s = to_s(&args[1]);
            let chars: Vec<char> = s.chars().collect();
            if width < 4 || chars.len() <= width as usize {
                TmplValue::String(s)
            } else {
                let mut out: String = chars[..(width as usize - 3)].iter().collect();
                out.push_str("...");
                TmplValue::String(out)
            }
        }
        "initials" => {
            expect_argc(name, args, 1)?;
            let out: String = to_s(&args[0])
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .collect();
            TmplValue::String(out)
        }
        "contains" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(to_s(&args[1]).contains(&to_s(&args[0])))
        }
        "hasPrefix" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(to_s(&args[1]).starts_with(&to_s(&args[0])))
        }
        "hasSuffix" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(to_s(&args[1]).ends_with(&to_s(&args[0])))
        }
        "quote" => {
            let parts: Vec<String> = args
                .iter()
                .filter(|v| !matches!(v, TmplValue::Nil))
                .map(|v| format!("{:?}", to_s(v)))
                .collect();
            TmplValue::String(parts.join(" "))
        }
        "squote" => {
            let parts: Vec<String> = args
                .iter()
                .filter(|v| !matches!(v, TmplValue::Nil))
                .map(|v| format!("'{}'", to_s(v)))
                .collect();
            TmplValue::String(parts.join(" "))
        }
        "cat" => {
            let parts: Vec<String> = args
                .iter()
                .filter(|v| !matches!(v, TmplValue::Nil))
                .map(to_s)
                .collect();
            TmplValue::String(parts.join(" ").trim().to_string())
        }
        "indent" => {
            expect_argc(name, args, 2)?;
            let n = to_i(&args[0])?.clamp(0, 1024) as usize;
            let pad = " ".repeat(n);
            let s = to_s(&args[1]);
            let out = format!("{pad}{}", s.replace('\n', &format!("\n{pad}")));
            TmplValue::String(out)
        }
        "nindent" => {
            expect_argc(name, args, 2)?;
            let n = to_i(&args[0])?.clamp(0, 1024) as usize;
            let pad = " ".repeat(n);
            let s = to_s(&args[1]);
            let out = format!("\n{pad}{}", s.replace('\n', &format!("\n{pad}")));
            TmplValue::String(out)
        }
        "replace" => {
            expect_argc(name, args, 3)?;
            TmplValue::String(to_s(&args[2]).replace(&to_s(&args[0]), &to_s(&args[1])))
        }
        "plural" => {
            expect_argc(name, args, 3)?;
            let count = to_i(&args[2])?;
            TmplValue::String(if count == 1 {
                to_s(&args[0])
            } else {
                to_s(&args[1])
            })
        }
        "snakecase" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_delim_case(&to_s(&args[0]), '_'))
        }
        "kebabcase" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_delim_case(&to_s(&args[0]), '-'))
        }
        "camelcase" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_camel_case(&to_s(&args[0])))
        }
        "swapcase" => {
            expect_argc(name, args, 1)?;
            let out: String = to_s(&args[0])
                .chars()
                .flat_map(|c| {
                    if c.is_uppercase() {
                        c.to_lowercase().collect::<Vec<_>>()
                    } else {
                        c.to_uppercase().collect::<Vec<_>>()
                    }
                })
                .collect();
            TmplValue::String(out)
        }
        "wrap" => {
            expect_argc(name, args, 2)?;
            let len = to_i(&args[0])?.max(1) as usize;
            TmplValue::String(word_wrap(&to_s(&args[1]), len, "\n"))
        }
        "wrapWith" => {
            expect_argc(name, args, 3)?;
            let len = to_i(&args[0])?.max(1) as usize;
            let sep = to_s(&args[1]);
            TmplValue::String(word_wrap(&to_s(&args[2]), len, &sep))
        }
        "split" => {
            expect_argc(name, args, 2)?;
            let sep = to_s(&args[0]);
            let s = to_s(&args[1]);
            let mut m = BTreeMap::new();
            for (i, part) in s.split(&sep).enumerate() {
                m.insert(format!("_{i}"), TmplValue::String(part.to_string()));
            }
            TmplValue::Map(m)
        }
        "splitn" => {
            expect_argc(name, args, 3)?;
            let sep = to_s(&args[0]);
            let n = to_i(&args[1])?;
            let s = to_s(&args[2]);
            let mut m = BTreeMap::new();
            if n > 0 {
                for (i, part) in s.splitn(n as usize, &sep).enumerate() {
                    m.insert(format!("_{i}"), TmplValue::String(part.to_string()));
                }
            } else if n < 0 {
                for (i, part) in s.split(&sep).enumerate() {
                    m.insert(format!("_{i}"), TmplValue::String(part.to_string()));
                }
            }
            TmplValue::Map(m)
        }
        "splitList" => {
            expect_argc(name, args, 2)?;
            let sep = to_s(&args[0]);
            let s = to_s(&args[1]);
            TmplValue::Slice(
                s.split(&sep)
                    .map(|p| TmplValue::String(p.to_string()))
                    .collect(),
            )
        }
        "toStrings" => {
            expect_argc(name, args, 1)?;
            TmplValue::Slice(
                to_slice(&args[0])
                    .into_iter()
                    .map(|v| TmplValue::String(to_s(&v)))
                    .collect(),
            )
        }
        "join" => {
            expect_argc(name, args, 2)?;
            let sep = to_s(&args[0]);
            let parts: Vec<String> = to_slice(&args[1])
                .into_iter()
                .filter(|v| !matches!(v, TmplValue::Nil))
                .map(|v| to_s(&v))
                .collect();
            TmplValue::String(parts.join(&sep))
        }
        "sortAlpha" => {
            expect_argc(name, args, 1)?;
            let mut items: Vec<String> = to_slice(&args[0]).iter().map(to_s).collect();
            items.sort();
            TmplValue::Slice(items.into_iter().map(TmplValue::String).collect())
        }
        "randAlphaNum" => {
            expect_argc(name, args, 1)?;
            const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
            TmplValue::String(random_chars(to_i(&args[0])?, CHARS))
        }
        "randAlpha" => {
            expect_argc(name, args, 1)?;
            const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
            TmplValue::String(random_chars(to_i(&args[0])?, CHARS))
        }
        "randNumeric" => {
            expect_argc(name, args, 1)?;
            const CHARS: &[u8] = b"0123456789";
            TmplValue::String(random_chars(to_i(&args[0])?, CHARS))
        }
        "randAscii" => {
            expect_argc(name, args, 1)?;
            let chars: Vec<u8> = (32u8..=126u8).collect();
            TmplValue::String(random_chars(to_i(&args[0])?, &chars))
        }

        // --- Integer Math ---
        "add" => {
            let mut sum = 0i64;
            for a in args {
                sum = sum.wrapping_add(to_i(a)?);
            }
            TmplValue::Int(sum)
        }
        "add1" => {
            expect_argc(name, args, 1)?;
            TmplValue::Int(to_i(&args[0])?.wrapping_add(1))
        }
        "sub" => {
            expect_argc(name, args, 2)?;
            TmplValue::Int(to_i(&args[0])?.wrapping_sub(to_i(&args[1])?))
        }
        "div" => {
            expect_argc(name, args, 2)?;
            let b = to_i(&args[1])?;
            if b == 0 {
                return Err("integer divide by zero".into());
            }
            TmplValue::Int(to_i(&args[0])?.wrapping_div(b))
        }
        "mod" => {
            expect_argc(name, args, 2)?;
            let b = to_i(&args[1])?;
            if b == 0 {
                return Err("integer divide by zero".into());
            }
            TmplValue::Int(to_i(&args[0])?.wrapping_rem(b))
        }
        "mul" => {
            if args.is_empty() {
                return Err("mul requires at least 1 argument".into());
            }
            let mut prod = to_i(&args[0])?;
            for a in &args[1..] {
                prod = prod.wrapping_mul(to_i(a)?);
            }
            TmplValue::Int(prod)
        }
        "max" => {
            if args.is_empty() {
                return Err("max requires at least 1 argument".into());
            }
            let mut best = to_i(&args[0])?;
            for a in &args[1..] {
                best = best.max(to_i(a)?);
            }
            TmplValue::Int(best)
        }
        "min" => {
            if args.is_empty() {
                return Err("min requires at least 1 argument".into());
            }
            let mut best = to_i(&args[0])?;
            for a in &args[1..] {
                best = best.min(to_i(a)?);
            }
            TmplValue::Int(best)
        }
        "floor" => {
            expect_argc(name, args, 1)?;
            TmplValue::Float(to_f(&args[0])?.floor())
        }
        "ceil" => {
            expect_argc(name, args, 1)?;
            TmplValue::Float(to_f(&args[0])?.ceil())
        }
        "round" => {
            if args.len() < 2 || args.len() > 3 {
                return Err(format!(
                    "round expects 2 or 3 arguments, got {}",
                    args.len()
                ));
            }
            let val = to_f(&args[0])?;
            let places = to_i(&args[1])?.clamp(0, 15) as i32;
            let mult = 10f64.powi(places);
            TmplValue::Float((val * mult).round() / mult)
        }
        "until" => {
            expect_argc(name, args, 1)?;
            let count = to_i(&args[0])?;
            let items = if count >= 0 {
                (0..count.min(100_000)).map(TmplValue::Int).collect()
            } else {
                let mut v = Vec::new();
                let mut i = 0;
                while i > count && v.len() < 100_000 {
                    v.push(TmplValue::Int(i));
                    i -= 1;
                }
                v
            };
            TmplValue::Slice(items)
        }
        "untilStep" => {
            expect_argc(name, args, 3)?;
            let start = to_i(&args[0])?;
            let stop = to_i(&args[1])?;
            let step = to_i(&args[2])?;
            let mut v = Vec::new();
            if step != 0 && ((stop >= start && step > 0) || (stop < start && step < 0)) {
                let mut cur = start;
                while ((step > 0 && cur < stop) || (step < 0 && cur > stop)) && v.len() < 100_000 {
                    v.push(TmplValue::Int(cur));
                    cur = cur.saturating_add(step);
                }
            }
            TmplValue::Slice(v)
        }
        "seq" => {
            let (start, step, end) = match args.len() {
                1 => (1, 1, to_i(&args[0])?),
                2 => {
                    let s = to_i(&args[0])?;
                    let e = to_i(&args[1])?;
                    (s, if e < s { -1 } else { 1 }, e)
                }
                3 => (to_i(&args[0])?, to_i(&args[1])?, to_i(&args[2])?),
                _ => return Err("seq expects 1 to 3 arguments".into()),
            };
            if step == 0 {
                return Ok(Some(TmplValue::String(String::new())));
            }
            let mut parts = Vec::new();
            let mut cur = start;
            while ((step > 0 && cur <= end) || (step < 0 && cur >= end)) && parts.len() < 100_000 {
                parts.push(cur.to_string());
                cur = cur.saturating_add(step);
            }
            TmplValue::String(parts.join(" "))
        }

        // --- Float Math ---
        "addf" => {
            let mut sum = 0.0;
            for a in args {
                sum += to_f(a)?;
            }
            TmplValue::Float(sum)
        }
        "add1f" => {
            expect_argc(name, args, 1)?;
            TmplValue::Float(to_f(&args[0])? + 1.0)
        }
        "subf" => {
            expect_argc(name, args, 2)?;
            TmplValue::Float(to_f(&args[0])? - to_f(&args[1])?)
        }
        "divf" => {
            if args.len() < 2 {
                return Err("divf expects at least 2 arguments".into());
            }
            let mut acc = to_f(&args[0])?;
            for a in &args[1..] {
                acc /= to_f(a)?;
            }
            TmplValue::Float(acc)
        }
        "mulf" => {
            if args.is_empty() {
                return Err("mulf expects at least 1 argument".into());
            }
            let mut acc = to_f(&args[0])?;
            for a in &args[1..] {
                acc *= to_f(a)?;
            }
            TmplValue::Float(acc)
        }
        "maxf" => {
            if args.is_empty() {
                return Err("maxf expects at least 1 argument".into());
            }
            let mut best = to_f(&args[0])?;
            for a in &args[1..] {
                best = best.max(to_f(a)?);
            }
            TmplValue::Float(best)
        }
        "minf" => {
            if args.is_empty() {
                return Err("minf expects at least 1 argument".into());
            }
            let mut best = to_f(&args[0])?;
            for a in &args[1..] {
                best = best.min(to_f(a)?);
            }
            TmplValue::Float(best)
        }

        // --- Type Conversion ---
        "atoi" => {
            expect_argc(name, args, 1)?;
            TmplValue::Int(to_s(&args[0]).trim().parse::<i64>().unwrap_or(0))
        }
        "int" | "int64" => {
            expect_argc(name, args, 1)?;
            TmplValue::Int(args[0].as_i64().unwrap_or(0))
        }
        "float64" => {
            expect_argc(name, args, 1)?;
            TmplValue::Float(args[0].as_f64().unwrap_or(0.0))
        }
        "toString" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(to_s(&args[0]))
        }
        "toDecimal" => {
            expect_argc(name, args, 1)?;
            let s = to_s(&args[0]);
            let v = i64::from_str_radix(s.trim(), 8).unwrap_or(0);
            TmplValue::Int(v)
        }

        // --- Defaults & Flow ---
        "default" => {
            if args.is_empty() {
                return Err("default requires at least 1 argument".into());
            }
            if args.len() == 1 || args[1].is_empty_sprig() {
                args[0].clone()
            } else {
                args[1].clone()
            }
        }
        "empty" => {
            expect_argc(name, args, 1)?;
            TmplValue::Bool(args[0].is_empty_sprig())
        }
        "coalesce" => args
            .iter()
            .find(|v| !v.is_empty_sprig())
            .cloned()
            .unwrap_or(TmplValue::Nil),
        "all" => TmplValue::Bool(args.iter().all(|v| !v.is_empty_sprig())),
        "any" => TmplValue::Bool(args.iter().any(|v| !v.is_empty_sprig())),
        "compact" | "mustCompact" => {
            expect_argc(name, args, 1)?;
            TmplValue::Slice(
                to_slice(&args[0])
                    .into_iter()
                    .filter(|v| !v.is_empty_sprig())
                    .collect(),
            )
        }
        "ternary" => {
            expect_argc(name, args, 3)?;
            if args[2].is_truthy() {
                args[0].clone()
            } else {
                args[1].clone()
            }
        }
        "fail" => {
            expect_argc(name, args, 1)?;
            return Err(to_s(&args[0]));
        }
        "kindOf" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(args[0].kind_of().into())
        }
        "kindIs" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(args[1].kind_of() == to_s(&args[0]))
        }
        "typeOf" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(args[0].type_of().into())
        }
        "typeIs" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(args[1].type_of() == to_s(&args[0]))
        }
        "typeIsLike" => {
            expect_argc(name, args, 2)?;
            let target = to_s(&args[0]);
            let t = args[1].type_of();
            TmplValue::Bool(t == target || format!("*{t}") == target || t == format!("*{target}"))
        }
        "deepEqual" => {
            expect_argc(name, args, 2)?;
            TmplValue::Bool(args[0].go_equal(&args[1]))
        }
        "deepCopy" | "mustDeepCopy" => {
            expect_argc(name, args, 1)?;
            args[0].clone()
        }

        // --- Encoding & JSON ---
        "b64enc" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(base64::engine::general_purpose::STANDARD.encode(to_s(&args[0])))
        }
        "b64dec" => {
            expect_argc(name, args, 1)?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(to_s(&args[0]).as_bytes())
                .unwrap_or_default();
            TmplValue::String(String::from_utf8_lossy(&bytes).into_owned())
        }
        "toJson" | "toRawJson" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(serde_json::to_string(&args[0].to_json()).unwrap_or_default())
        }
        "mustToJson" | "mustToRawJson" => {
            expect_argc(name, args, 1)?;
            let s = serde_json::to_string(&args[0].to_json()).map_err(|e| e.to_string())?;
            TmplValue::String(s)
        }
        "toPrettyJson" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(serde_json::to_string_pretty(&args[0].to_json()).unwrap_or_default())
        }
        "mustToPrettyJson" => {
            expect_argc(name, args, 1)?;
            let s = serde_json::to_string_pretty(&args[0].to_json()).map_err(|e| e.to_string())?;
            TmplValue::String(s)
        }
        "fromJson" => {
            expect_argc(name, args, 1)?;
            match serde_json::from_str::<serde_json::Value>(&to_s(&args[0])) {
                Ok(v) => TmplValue::from_json(v),
                Err(_) => TmplValue::Map(BTreeMap::new()),
            }
        }
        "mustFromJson" => {
            expect_argc(name, args, 1)?;
            let v = serde_json::from_str::<serde_json::Value>(&to_s(&args[0]))
                .map_err(|e| e.to_string())?;
            TmplValue::from_json(v)
        }

        // --- Lists ---
        "list" | "tuple" => TmplValue::Slice(args.to_vec()),
        "first" | "mustFirst" => {
            expect_argc(name, args, 1)?;
            to_slice(&args[0])
                .into_iter()
                .next()
                .unwrap_or(TmplValue::Nil)
        }
        "last" | "mustLast" => {
            expect_argc(name, args, 1)?;
            to_slice(&args[0])
                .into_iter()
                .last()
                .unwrap_or(TmplValue::Nil)
        }
        "rest" | "mustRest" => {
            expect_argc(name, args, 1)?;
            let s = to_slice(&args[0]);
            TmplValue::Slice(if s.len() > 1 { s[1..].to_vec() } else { vec![] })
        }
        "initial" | "mustInitial" => {
            expect_argc(name, args, 1)?;
            let s = to_slice(&args[0]);
            TmplValue::Slice(if s.len() > 1 {
                s[..s.len() - 1].to_vec()
            } else {
                vec![]
            })
        }
        "append" | "mustAppend" => {
            expect_argc(name, args, 2)?;
            let mut s = to_slice(&args[0]);
            s.push(args[1].clone());
            TmplValue::Slice(s)
        }
        "prepend" | "mustPrepend" => {
            expect_argc(name, args, 2)?;
            let mut s = vec![args[1].clone()];
            s.extend(to_slice(&args[0]));
            TmplValue::Slice(s)
        }
        "concat" => {
            let mut out = Vec::new();
            for a in args {
                out.extend(to_slice(a));
            }
            TmplValue::Slice(out)
        }
        "reverse" | "mustReverse" => {
            expect_argc(name, args, 1)?;
            let mut s = to_slice(&args[0]);
            s.reverse();
            TmplValue::Slice(s)
        }
        "uniq" | "mustUniq" => {
            expect_argc(name, args, 1)?;
            let mut out: Vec<TmplValue> = Vec::new();
            for item in to_slice(&args[0]) {
                if !out.iter().any(|x| x.go_equal(&item)) {
                    out.push(item);
                }
            }
            TmplValue::Slice(out)
        }
        "without" | "mustWithout" => {
            if args.is_empty() {
                return Err("without requires at least 1 argument".into());
            }
            let omit = &args[1..];
            TmplValue::Slice(
                to_slice(&args[0])
                    .into_iter()
                    .filter(|item| !omit.iter().any(|o| item.go_equal(o)))
                    .collect(),
            )
        }
        "has" | "mustHas" => {
            expect_argc(name, args, 2)?;
            let needle = &args[0];
            TmplValue::Bool(to_slice(&args[1]).iter().any(|x| x.go_equal(needle)))
        }
        "chunk" => {
            expect_argc(name, args, 2)?;
            let size = to_i(&args[0])?.max(1) as usize;
            let items = to_slice(&args[1]);
            TmplValue::Slice(
                items
                    .chunks(size)
                    .map(|c| TmplValue::Slice(c.to_vec()))
                    .collect(),
            )
        }
        "mustSlice" => {
            if args.is_empty() || args.len() > 3 {
                return Err("mustSlice expects 1 to 3 arguments".into());
            }
            let items = to_slice(&args[0]);
            let lo = if args.len() >= 2 {
                to_i(&args[1])?.max(0) as usize
            } else {
                0
            };
            let hi = if args.len() == 3 {
                to_i(&args[2])?.max(0) as usize
            } else {
                items.len()
            };
            if lo > hi || hi > items.len() {
                return Err("slice bounds out of range".into());
            }
            TmplValue::Slice(items[lo..hi].to_vec())
        }

        // --- Dicts ---
        "dict" => {
            let mut m = BTreeMap::new();
            let mut i = 0;
            while i < args.len() {
                let k = to_s(&args[i]);
                let v = if i + 1 < args.len() {
                    args[i + 1].clone()
                } else {
                    TmplValue::String(String::new())
                };
                m.insert(k, v);
                i += 2;
            }
            TmplValue::Map(m)
        }
        "get" => {
            expect_argc(name, args, 2)?;
            let key = to_s(&args[1]);
            match &args[0] {
                TmplValue::Map(m) => m
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| TmplValue::String(String::new())),
                _ => TmplValue::String(String::new()),
            }
        }
        "set" => {
            expect_argc(name, args, 3)?;
            let mut m = to_map(&args[0])?;
            m.insert(to_s(&args[1]), args[2].clone());
            TmplValue::Map(m)
        }
        "unset" => {
            expect_argc(name, args, 2)?;
            let mut m = to_map(&args[0])?;
            m.remove(&to_s(&args[1]));
            TmplValue::Map(m)
        }
        "hasKey" => {
            expect_argc(name, args, 2)?;
            match &args[0] {
                TmplValue::Map(m) => TmplValue::Bool(m.contains_key(&to_s(&args[1]))),
                _ => TmplValue::Bool(false),
            }
        }
        "keys" => {
            let mut out = Vec::new();
            for a in args {
                if let TmplValue::Map(m) = a {
                    for k in m.keys() {
                        out.push(TmplValue::String(k.clone()));
                    }
                }
            }
            TmplValue::Slice(out)
        }
        "values" => {
            expect_argc(name, args, 1)?;
            let m = to_map(&args[0])?;
            TmplValue::Slice(m.into_values().collect())
        }
        "pick" => {
            if args.is_empty() {
                return Err("pick requires at least 1 argument".into());
            }
            let src = to_map(&args[0])?;
            let mut out = BTreeMap::new();
            for k in &args[1..] {
                let ks = to_s(k);
                if let Some(v) = src.get(&ks) {
                    out.insert(ks, v.clone());
                }
            }
            TmplValue::Map(out)
        }
        "omit" => {
            if args.is_empty() {
                return Err("omit requires at least 1 argument".into());
            }
            let mut out = to_map(&args[0])?;
            for k in &args[1..] {
                out.remove(&to_s(k));
            }
            TmplValue::Map(out)
        }
        "pluck" => {
            if args.is_empty() {
                return Err("pluck requires at least 1 argument".into());
            }
            let key = to_s(&args[0]);
            let mut out = Vec::new();
            for a in &args[1..] {
                if let TmplValue::Map(m) = a
                    && let Some(v) = m.get(&key)
                {
                    out.push(v.clone());
                }
            }
            TmplValue::Slice(out)
        }
        "dig" => {
            if args.len() < 3 {
                return Err("dig requires at least 3 arguments".into());
            }
            let default_val = &args[args.len() - 2];
            let mut cur = &args[args.len() - 1];
            let mut found = true;
            for k in &args[..args.len() - 2] {
                if let TmplValue::Map(m) = cur
                    && let Some(next) = m.get(&to_s(k))
                {
                    cur = next;
                } else {
                    found = false;
                    break;
                }
            }
            if found && !matches!(cur, TmplValue::Nil) {
                cur.clone()
            } else {
                default_val.clone()
            }
        }
        "merge" | "mustMerge" => {
            if args.is_empty() {
                return Err("merge requires at least 1 argument".into());
            }
            let mut dst = to_map(&args[0])?;
            for src_val in &args[1..] {
                let src = to_map(src_val)?;
                merge_maps(&mut dst, src, false);
            }
            TmplValue::Map(dst)
        }
        "mergeOverwrite" | "mustMergeOverwrite" => {
            if args.is_empty() {
                return Err("mergeOverwrite requires at least 1 argument".into());
            }
            let mut dst = to_map(&args[0])?;
            for src_val in &args[1..] {
                let src = to_map(src_val)?;
                merge_maps(&mut dst, src, true);
            }
            TmplValue::Map(dst)
        }

        // --- Regex ---
        "mustRegexMatch" => {
            expect_argc(name, args, 2)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            TmplValue::Bool(re.is_match(&to_s(&args[1])))
        }
        "regexFind" => {
            expect_argc(name, args, 2)?;
            let pat = to_s(&args[0]);
            let s = to_s(&args[1]);
            let res = Regex::new(&pat)
                .ok()
                .and_then(|re| re.find(&s).map(|m| m.as_str().to_string()))
                .unwrap_or_default();
            TmplValue::String(res)
        }
        "mustRegexFind" => {
            expect_argc(name, args, 2)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            let s = to_s(&args[1]);
            TmplValue::String(
                re.find(&s)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default(),
            )
        }
        "regexFindAll" => {
            expect_argc(name, args, 3)?;
            let pat = to_s(&args[0]);
            let s = to_s(&args[1]);
            let n = to_i(&args[2])?;
            let items = Regex::new(&pat)
                .map(|re| {
                    let iter = re
                        .find_iter(&s)
                        .map(|m| TmplValue::String(m.as_str().into()));
                    if n < 0 {
                        iter.collect()
                    } else {
                        iter.take(n as usize).collect()
                    }
                })
                .unwrap_or_default();
            TmplValue::Slice(items)
        }
        "mustRegexFindAll" => {
            expect_argc(name, args, 3)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            let s = to_s(&args[1]);
            let n = to_i(&args[2])?;
            let iter = re
                .find_iter(&s)
                .map(|m| TmplValue::String(m.as_str().into()));
            TmplValue::Slice(if n < 0 {
                iter.collect()
            } else {
                iter.take(n as usize).collect()
            })
        }
        "regexReplaceAll" => {
            expect_argc(name, args, 3)?;
            let pat = to_s(&args[0]);
            let s = to_s(&args[1]);
            let repl = to_s(&args[2]);
            let out = Regex::new(&pat)
                .map(|re| re.replace_all(&s, repl.as_str()).into_owned())
                .unwrap_or(s);
            TmplValue::String(out)
        }
        "mustRegexReplaceAll" => {
            expect_argc(name, args, 3)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            TmplValue::String(
                re.replace_all(&to_s(&args[1]), to_s(&args[2]).as_str())
                    .into_owned(),
            )
        }
        "regexReplaceAllLiteral" => {
            expect_argc(name, args, 3)?;
            let pat = to_s(&args[0]);
            let s = to_s(&args[1]);
            let repl = to_s(&args[2]);
            let out = Regex::new(&pat)
                .map(|re| re.replace_all(&s, regex::NoExpand(&repl)).into_owned())
                .unwrap_or(s);
            TmplValue::String(out)
        }
        "mustRegexReplaceAllLiteral" => {
            expect_argc(name, args, 3)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            let repl = to_s(&args[2]);
            TmplValue::String(
                re.replace_all(&to_s(&args[1]), regex::NoExpand(&repl))
                    .into_owned(),
            )
        }
        "regexSplit" => {
            expect_argc(name, args, 3)?;
            let pat = to_s(&args[0]);
            let s = to_s(&args[1]);
            let n = to_i(&args[2])?;
            let items = Regex::new(&pat)
                .map(|re| {
                    if n < 0 {
                        re.split(&s).map(|p| TmplValue::String(p.into())).collect()
                    } else {
                        re.splitn(&s, n as usize)
                            .map(|p| TmplValue::String(p.into()))
                            .collect()
                    }
                })
                .unwrap_or_default();
            TmplValue::Slice(items)
        }
        "mustRegexSplit" => {
            expect_argc(name, args, 3)?;
            let re = Regex::new(&to_s(&args[0])).map_err(|e| e.to_string())?;
            let s = to_s(&args[1]);
            let n = to_i(&args[2])?;
            TmplValue::Slice(if n < 0 {
                re.split(&s).map(|p| TmplValue::String(p.into())).collect()
            } else {
                re.splitn(&s, n as usize)
                    .map(|p| TmplValue::String(p.into()))
                    .collect()
            })
        }
        "regexQuoteMeta" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(regex::escape(&to_s(&args[0])))
        }

        // --- Paths (POSIX & OS) ---
        "base" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(posix_base(&to_s(&args[0])))
        }
        "dir" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(posix_dir(&to_s(&args[0])))
        }
        "ext" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(posix_ext(&to_s(&args[0])))
        }
        "clean" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(posix_clean(&to_s(&args[0])))
        }
        "isAbs" => {
            expect_argc(name, args, 1)?;
            TmplValue::Bool(to_s(&args[0]).starts_with('/'))
        }
        "osBase" => {
            expect_argc(name, args, 1)?;
            let s = to_s(&args[0]);
            let p = Path::new(&s);
            TmplValue::String(
                p.file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_else(|| if s.is_empty() { ".".into() } else { s }),
            )
        }
        "osDir" => {
            expect_argc(name, args, 1)?;
            let s = to_s(&args[0]);
            TmplValue::String(
                Path::new(&s)
                    .parent()
                    .map(|p| {
                        let ps = p.to_string_lossy().into_owned();
                        if ps.is_empty() { ".".into() } else { ps }
                    })
                    .unwrap_or_else(|| ".".into()),
            )
        }
        "osExt" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(
                Path::new(&to_s(&args[0]))
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default(),
            )
        }
        "osClean" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(posix_clean(&to_s(&args[0])))
        }
        "osIsAbs" => {
            expect_argc(name, args, 1)?;
            TmplValue::Bool(Path::new(&to_s(&args[0])).is_absolute())
        }

        // --- Crypto / Digests ---
        "sha256sum" => {
            expect_argc(name, args, 1)?;
            let digest = sha2::Sha256::digest(to_s(&args[0]).as_bytes());
            TmplValue::String(hex_lower(&digest))
        }
        "sha512sum" => {
            expect_argc(name, args, 1)?;
            let digest = sha2::Sha512::digest(to_s(&args[0]).as_bytes());
            TmplValue::String(hex_lower(&digest))
        }
        "md5sum" => {
            expect_argc(name, args, 1)?;
            let digest = md5::Md5::digest(to_s(&args[0]).as_bytes());
            TmplValue::String(hex_lower(&digest))
        }
        "adler32sum" => {
            expect_argc(name, args, 1)?;
            let mut a = 1u32;
            let mut b = 0u32;
            for &byte in to_s(&args[0]).as_bytes() {
                a = (a + u32::from(byte)) % 65521;
                b = (b + a) % 65521;
            }
            TmplValue::String(((b << 16) | a).to_string())
        }

        // --- OS / Env ---
        "env" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(std::env::var(to_s(&args[0])).unwrap_or_default())
        }
        "expandenv" => {
            expect_argc(name, args, 1)?;
            TmplValue::String(expand_env(&to_s(&args[0])))
        }

        // --- Semver ---
        "semver" => {
            expect_argc(name, args, 1)?;
            let s = to_s(&args[0]);
            let v = Version::parse_tolerant(&s)?;
            let mut m = BTreeMap::new();
            m.insert("Major".into(), TmplValue::Int(v.major as i64));
            m.insert("Minor".into(), TmplValue::Int(v.minor as i64));
            m.insert("Patch".into(), TmplValue::Int(v.patch as i64));
            m.insert("Original".into(), TmplValue::String(s));
            TmplValue::Map(m)
        }
        "semverCompare" => {
            expect_argc(name, args, 2)?;
            let constraint = VersionRange::parse(&to_s(&args[0]))?;
            let version = Version::parse_tolerant(&to_s(&args[1]))?;
            TmplValue::Bool(constraint.matches(&version))
        }

        // --- Date ---
        "now" => TmplValue::String(Local::now().to_rfc3339()),
        "date" => {
            expect_argc(name, args, 2)?;
            let fmt = go_time_layout_to_strftime(&to_s(&args[0]));
            let dt = parse_any_datetime(&args[1])?;
            TmplValue::String(dt.with_timezone(&Local).format(&fmt).to_string())
        }
        "dateInZone" => {
            expect_argc(name, args, 3)?;
            let fmt = go_time_layout_to_strftime(&to_s(&args[0]));
            let dt = parse_any_datetime(&args[1])?;
            let tz = to_s(&args[2]);
            let out = if tz.eq_ignore_ascii_case("UTC") {
                dt.with_timezone(&Utc).format(&fmt).to_string()
            } else {
                dt.with_timezone(&Local).format(&fmt).to_string()
            };
            TmplValue::String(out)
        }
        "htmlDate" => {
            expect_argc(name, args, 1)?;
            let dt = parse_any_datetime(&args[0])?;
            TmplValue::String(dt.with_timezone(&Local).format("%Y-%m-%d").to_string())
        }
        "unixEpoch" => {
            expect_argc(name, args, 1)?;
            let dt = parse_any_datetime(&args[0])?;
            TmplValue::String(dt.timestamp().to_string())
        }
        "toDate" | "mustToDate" => {
            expect_argc(name, args, 2)?;
            let fmt = go_time_layout_to_strftime(&to_s(&args[0]));
            let s = to_s(&args[1]);
            let parsed = DateTime::parse_from_str(&s, &fmt)
                .map(|d| d.with_timezone(&Utc))
                .or_else(|_| {
                    NaiveDateTime::parse_from_str(&s, &fmt).map(|n| Utc.from_utc_datetime(&n))
                })
                .or_else(|_| {
                    NaiveDate::parse_from_str(&s, &fmt)
                        .and_then(|d| {
                            d.and_hms_opt(0, 0, 0)
                                .ok_or_else(|| NaiveDate::parse_from_str("", "%Y").unwrap_err())
                        })
                        .map(|n| Utc.from_utc_datetime(&n))
                });
            match parsed {
                Ok(dt) => TmplValue::String(dt.to_rfc3339()),
                Err(e) if name == "mustToDate" => return Err(e.to_string()),
                Err(_) => TmplValue::String("0001-01-01T00:00:00Z".into()),
            }
        }
        "duration" => {
            expect_argc(name, args, 1)?;
            let secs = to_i(&args[0])?.max(0) as u64;
            TmplValue::String(crate::duration::format_go_duration(
                std::time::Duration::from_secs(secs),
            ))
        }

        // --- URL ---
        "urlParse" => {
            expect_argc(name, args, 1)?;
            let u = url::Url::parse(&to_s(&args[0])).map_err(|e| e.to_string())?;
            let mut m = BTreeMap::new();
            m.insert("scheme".into(), TmplValue::String(u.scheme().into()));
            let host = match (u.host_str(), u.port()) {
                (Some(h), Some(p)) => format!("{h}:{p}"),
                (Some(h), None) => h.into(),
                _ => String::new(),
            };
            m.insert("host".into(), TmplValue::String(host));
            m.insert(
                "hostname".into(),
                TmplValue::String(u.host_str().unwrap_or("").into()),
            );
            m.insert("path".into(), TmplValue::String(u.path().into()));
            m.insert(
                "query".into(),
                TmplValue::String(u.query().unwrap_or("").into()),
            );
            m.insert(
                "fragment".into(),
                TmplValue::String(u.fragment().unwrap_or("").into()),
            );
            m.insert("userinfo".into(), TmplValue::String(u.username().into()));
            TmplValue::Map(m)
        }
        "hello" => TmplValue::String("Hello!".into()),

        _ => return Ok(None),
    };
    Ok(Some(val))
}

fn to_s(v: &TmplValue) -> String {
    match v {
        TmplValue::Nil => String::new(),
        TmplValue::String(s) => s.clone(),
        other => other.go_print(),
    }
}

fn to_i(v: &TmplValue) -> Result<i64, String> {
    v.as_i64()
        .ok_or_else(|| format!("cannot convert {} to int64", v.type_of()))
}

fn to_f(v: &TmplValue) -> Result<f64, String> {
    v.as_f64()
        .ok_or_else(|| format!("cannot convert {} to float64", v.type_of()))
}

fn to_slice(v: &TmplValue) -> Vec<TmplValue> {
    match v {
        TmplValue::Slice(s) => s.clone(),
        TmplValue::Nil => Vec::new(),
        other => vec![other.clone()],
    }
}

fn to_map(v: &TmplValue) -> Result<BTreeMap<String, TmplValue>, String> {
    match v {
        TmplValue::Map(m) => Ok(m.clone()),
        TmplValue::Nil => Ok(BTreeMap::new()),
        other => Err(format!("expected map, got {}", other.type_of())),
    }
}

fn merge_maps(
    dst: &mut BTreeMap<String, TmplValue>,
    src: BTreeMap<String, TmplValue>,
    overwrite: bool,
) {
    for (k, sv) in src {
        match dst.get_mut(&k) {
            Some(TmplValue::Map(dm)) if matches!(sv, TmplValue::Map(_)) => {
                if let TmplValue::Map(sm) = sv {
                    merge_maps(dm, sm, overwrite);
                }
            }
            Some(dv) => {
                if overwrite || dv.is_empty_sprig() {
                    *dv = sv;
                }
            }
            None => {
                dst.insert(k, sv);
            }
        }
    }
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut new_word = true;
    for ch in s.chars() {
        if ch.is_whitespace() || ch == '-' || ch == '_' {
            new_word = true;
            out.push(ch);
        } else if new_word {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
            new_word = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn untitle_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut new_word = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            new_word = true;
            out.push(ch);
        } else if new_word {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            new_word = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn to_delim_case(s: &str, delim: char) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev_lower = false;
    for ch in s.chars() {
        if ch == ' ' || ch == '-' || ch == '_' {
            if !out.ends_with(delim) && !out.is_empty() {
                out.push(delim);
            }
            prev_lower = false;
        } else if ch.is_uppercase() {
            if prev_lower && !out.ends_with(delim) {
                out.push(delim);
            }
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_lower = false;
        } else {
            out.push(ch);
            prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        }
    }
    out
}

fn to_camel_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cap_next = true;
    for ch in s.chars() {
        if ch == '_' || ch == '-' || ch == ' ' {
            cap_next = true;
        } else if cap_next {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn word_wrap(s: &str, width: usize, sep: &str) -> String {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        if cur.is_empty() {
            cur.push_str(word);
        } else if cur.chars().count() + 1 + word.chars().count() <= width {
            cur.push(' ');
            cur.push_str(word);
        } else {
            lines.push(cur);
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines.join(sep)
}

fn posix_clean(s: &str) -> String {
    if s.is_empty() {
        return ".".into();
    }
    let rooted = s.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for part in s.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if let Some(&last) = stack.last() {
                    if last != ".." {
                        stack.pop();
                    } else if !rooted {
                        stack.push("..");
                    }
                } else if !rooted {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }
    if rooted {
        format!("/{}", stack.join("/"))
    } else if stack.is_empty() {
        ".".into()
    } else {
        stack.join("/")
    }
}

fn posix_base(s: &str) -> String {
    if s.is_empty() {
        return ".".into();
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".into();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

fn posix_dir(s: &str) -> String {
    if s.is_empty() {
        return ".".into();
    }
    match s.rfind('/') {
        None => ".".into(),
        Some(0) => "/".into(),
        Some(i) => posix_clean(&s[..i]),
    }
}

fn posix_ext(s: &str) -> String {
    let base = posix_base(s);
    match base.rfind('.') {
        Some(i) if i > 0 => base[i..].to_string(),
        _ => String::new(),
    }
}

pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn expand_env(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'$' {
                out.push('$');
                i += 2;
                continue;
            }
            if i + 1 < bytes.len()
                && bytes[i + 1] == b'{'
                && let Some(end) = s[i + 2..].find('}')
            {
                let name = &s[i + 2..i + 2 + end];
                out.push_str(&std::env::var(name).unwrap_or_default());
                i = i + 2 + end + 1;
                continue;
            }
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end > start {
                out.push_str(&std::env::var(&s[start..end]).unwrap_or_default());
                i = end;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn random_chars(count: i64, alphabet: &[u8]) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = count.clamp(0, 65_536) as usize;
    let seed_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    let mut state = seed_time
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let mut out = String::with_capacity(n);
    for _ in 0..n {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        let idx = (z as usize) % alphabet.len();
        out.push(alphabet[idx] as char);
    }
    out
}

fn parse_any_datetime(v: &TmplValue) -> Result<DateTime<Utc>, String> {
    match v {
        TmplValue::Int(secs) => Utc
            .timestamp_opt(*secs, 0)
            .single()
            .ok_or_else(|| format!("invalid unix timestamp: {secs}")),
        TmplValue::String(s) => DateTime::parse_from_rfc3339(s)
            .map(|d| d.with_timezone(&Utc))
            .or_else(|_| {
                s.parse::<i64>()
                    .ok()
                    .and_then(|ts| Utc.timestamp_opt(ts, 0).single())
                    .ok_or_else(|| format!("cannot parse timestamp: {s:?}"))
            }),
        _ => Ok(Utc::now()),
    }
}

fn go_time_layout_to_strftime(layout: &str) -> String {
    // Ordered longest-first replacement for Go's reference time: Mon Jan 2 15:04:05 MST 2006
    let replacements = [
        ("January", "%B"),
        ("Monday", "%A"),
        ("2006", "%Y"),
        ("Jan", "%b"),
        ("Mon", "%a"),
        ("MST", "%Z"),
        ("-07:00", "%:z"),
        ("-0700", "%z"),
        ("Z07:00", "%:z"),
        ("15", "%H"),
        ("03", "%I"),
        ("04", "%M"),
        ("05", "%S"),
        ("01", "%m"),
        ("02", "%d"),
        ("_2", "%e"),
        ("06", "%y"),
        ("PM", "%p"),
        ("pm", "%P"),
    ];
    let mut out = String::with_capacity(layout.len() + 8);
    let mut i = 0;
    while i < layout.len() {
        let rest = &layout[i..];
        let mut matched = false;
        for (pat, rep) in replacements {
            if rest.starts_with(pat) {
                out.push_str(rep);
                i += pat.len();
                matched = true;
                break;
            }
        }
        if !matched {
            let ch = rest.chars().next().unwrap();
            if ch == '%' {
                out.push_str("%%");
            } else {
                out.push(ch);
            }
            i += ch.len_utf8();
        }
    }
    out
}
