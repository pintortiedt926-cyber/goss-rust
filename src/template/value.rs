use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map as JsonMap, Number as JsonNumber, Value as JsonValue};

/// Dynamic value used inside Go `text/template` execution.
#[derive(Debug, Clone, PartialEq)]
pub enum TmplValue {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Slice(Vec<TmplValue>),
    Map(BTreeMap<String, TmplValue>),
    /// Special root struct mimicking upstream `type TmplVars struct { Vars map[string]any }`
    /// with method `func (t *TmplVars) Env() map[string]string`.
    RootVars {
        vars: BTreeMap<String, TmplValue>,
    },
}

impl TmplValue {
    pub fn from_json(v: JsonValue) -> Self {
        match v {
            JsonValue::Null => Self::Nil,
            JsonValue::Bool(b) => Self::Bool(b),
            JsonValue::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(u) = n.as_u64() {
                    if u <= i64::MAX as u64 {
                        Self::Int(u as i64)
                    } else {
                        Self::Float(u as f64)
                    }
                } else if let Some(f) = n.as_f64() {
                    Self::Float(f)
                } else {
                    Self::Nil
                }
            }
            JsonValue::String(s) => Self::String(s),
            JsonValue::Array(arr) => Self::Slice(arr.into_iter().map(Self::from_json).collect()),
            JsonValue::Object(map) => Self::Map(
                map.into_iter()
                    .map(|(k, v)| (k, Self::from_json(v)))
                    .collect(),
            ),
        }
    }

    pub fn to_json(&self) -> JsonValue {
        match self {
            Self::Nil => JsonValue::Null,
            Self::Bool(b) => JsonValue::Bool(*b),
            Self::Int(i) => JsonValue::Number(JsonNumber::from(*i)),
            Self::Float(f) => crate::matcher::float_to_json_number(*f),
            Self::String(s) => JsonValue::String(s.clone()),
            Self::Slice(items) => JsonValue::Array(items.iter().map(Self::to_json).collect()),
            Self::Map(map) => {
                let mut out = JsonMap::new();
                for (k, v) in map {
                    out.insert(k.clone(), v.to_json());
                }
                JsonValue::Object(out)
            }
            Self::RootVars { vars } => {
                let mut out = JsonMap::new();
                let mut vmap = JsonMap::new();
                for (k, v) in vars {
                    vmap.insert(k.clone(), v.to_json());
                }
                out.insert("Vars".into(), JsonValue::Object(vmap));
                JsonValue::Object(out)
            }
        }
    }

    /// Go `text/template.IsTrue` truthiness semantics.
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Nil => false,
            Self::Bool(b) => *b,
            Self::Int(i) => *i != 0,
            Self::Float(f) => *f != 0.0,
            Self::String(s) => !s.is_empty(),
            Self::Slice(s) => !s.is_empty(),
            Self::Map(m) => !m.is_empty(),
            Self::RootVars { .. } => true,
        }
    }

    pub fn is_empty_sprig(&self) -> bool {
        match self {
            Self::Float(f) => *f == 0.0 || f.is_nan(),
            other => !other.is_truthy(),
        }
    }

    pub fn as_str_lossy(&self) -> String {
        self.go_print()
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            Self::Float(f) => Some(*f as i64),
            Self::Bool(b) => Some(i64::from(*b)),
            Self::String(s) => s
                .trim()
                .parse::<i64>()
                .ok()
                .or_else(|| s.trim().parse::<f64>().ok().map(|f| f as i64)),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Self::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Self::Int(_) | Self::Float(_))
    }

    pub fn kind_of(&self) -> &'static str {
        match self {
            Self::Nil => "invalid",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float64",
            Self::String(_) => "string",
            Self::Slice(_) => "slice",
            Self::Map(_) => "map",
            Self::RootVars { .. } => "ptr",
        }
    }

    pub fn type_of(&self) -> &'static str {
        match self {
            Self::Nil => "<nil>",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float64",
            Self::String(_) => "string",
            Self::Slice(_) => "[]interface {}",
            Self::Map(_) => "map[string]interface {}",
            Self::RootVars { .. } => "*goss.TmplVars",
        }
    }

    /// Formats value using Go `fmt.Sprint` (`%v`) rules.
    pub fn go_print(&self) -> String {
        match self {
            Self::Nil => "<no value>".into(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => format_go_float(*f),
            Self::String(s) => s.clone(),
            Self::Slice(items) => {
                let parts: Vec<String> = items.iter().map(Self::go_sprint_inner).collect();
                format!("[{}]", parts.join(" "))
            }
            Self::Map(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .map(|(k, v)| format!("{k}:{}", v.go_sprint_inner()))
                    .collect();
                format!("map[{}]", parts.join(" "))
            }
            Self::RootVars { vars } => {
                let inner = Self::Map(vars.clone()).go_sprint_inner();
                format!("&{{{inner}}}")
            }
        }
    }

    pub fn go_sprint_inner(&self) -> String {
        match self {
            Self::Nil => "<nil>".into(),
            other => other.go_print(),
        }
    }

    pub fn go_syntax(&self) -> String {
        match self {
            Self::Nil => "<nil>".into(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => format_go_float(*f),
            Self::String(s) => format!("{s:?}"),
            Self::Slice(items) => {
                let parts: Vec<String> = items.iter().map(Self::go_syntax).collect();
                format!("[]interface {{{}}}", parts.join(", "))
            }
            Self::Map(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .map(|(k, v)| format!("{k:?}:{}", v.go_syntax()))
                    .collect();
                format!("map[string]interface {{{}}}", parts.join(", "))
            }
            Self::RootVars { vars } => {
                format!(
                    "&goss.TmplVars{{Vars:{}}}",
                    Self::Map(vars.clone()).go_syntax()
                )
            }
        }
    }

    pub fn go_equal(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Nil, Self::Nil) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a == b,
            (Self::Int(a), Self::Float(b)) => (*a as f64) == *b,
            (Self::Float(a), Self::Int(b)) => *a == (*b as f64),
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Slice(a), Self::Slice(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.go_equal(y))
            }
            (Self::Map(a), Self::Map(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, av)| b.get(k).is_some_and(|bv| av.go_equal(bv)))
            }
            _ => false,
        }
    }

    pub fn go_cmp(&self, other: &Self) -> Result<std::cmp::Ordering, String> {
        match (self, other) {
            (Self::Int(a), Self::Int(b)) => Ok(a.cmp(b)),
            (Self::Float(a), Self::Float(b)) => a
                .partial_cmp(b)
                .ok_or_else(|| "cannot compare NaN".to_string()),
            (Self::Int(a), Self::Float(b)) => (*a as f64)
                .partial_cmp(b)
                .ok_or_else(|| "cannot compare NaN".to_string()),
            (Self::Float(a), Self::Int(b)) => a
                .partial_cmp(&(*b as f64))
                .ok_or_else(|| "cannot compare NaN".to_string()),
            (Self::String(a), Self::String(b)) => Ok(a.cmp(b)),
            _ => Err(format!(
                "incompatible types for comparison: {} and {}",
                self.type_of(),
                other.type_of()
            )),
        }
    }
}

impl fmt::Display for TmplValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.go_print())
    }
}

pub fn format_go_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f.is_sign_positive() { "+Inf" } else { "-Inf" }.into();
    }
    if f == 0.0 {
        return "0".into();
    }
    let abs = f.abs();
    if !(1e-4..1e6).contains(&abs) {
        let s = format!("{f:e}");
        return normalize_go_exp(&s);
    }
    let s = format!("{f}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn normalize_go_exp(s: &str) -> String {
    if let Some((mant, exp)) = s.split_once('e') {
        let (sign, digits) = if let Some(rest) = exp.strip_prefix('-') {
            ("-", rest)
        } else {
            ("+", exp.strip_prefix('+').unwrap_or(exp))
        };
        if digits.len() == 1 {
            format!("{mant}e{sign}0{digits}")
        } else {
            format!("{mant}e{sign}{digits}")
        }
    } else {
        s.to_string()
    }
}

pub fn env_map() -> TmplValue {
    let mut map = BTreeMap::new();
    for (k, v) in std::env::vars() {
        map.insert(k, TmplValue::String(v));
    }
    TmplValue::Map(map)
}
