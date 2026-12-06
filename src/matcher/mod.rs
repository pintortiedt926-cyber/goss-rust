pub mod collections;
pub mod diff;
pub mod gjson;
pub mod patterns;
pub mod semver;

use std::io::Read;

use regex::Regex;
use serde::{Serialize, Serializer};
use serde_json::{Map, Number, Value};

use crate::matcher::collections::max_bipartite_match;
use crate::matcher::patterns::{MAX_SCAN_TOKEN_SIZE, match_patterns};
use crate::matcher::semver::{Version, VersionRange};

/// Input passed into matcher evaluation: either a structured value or a streaming reader.
pub enum ActualValue {
    Value(Value),
    Reader {
        reader: Box<dyn Read>,
        type_label: &'static str,
    },
}

impl ActualValue {
    pub fn from_bool(v: bool) -> Self {
        Self::Value(Value::Bool(v))
    }

    pub fn from_i64(v: i64) -> Self {
        Self::Value(Value::Number(Number::from(v)))
    }

    pub fn from_string(v: String) -> Self {
        Self::Value(Value::String(v))
    }

    pub fn from_strings(v: Vec<String>) -> Self {
        Self::Value(Value::Array(v.into_iter().map(Value::String).collect()))
    }

    pub fn from_reader<R: Read + 'static>(reader: R, type_label: &'static str) -> Self {
        Self::Reader {
            reader: Box::new(reader),
            type_label,
        }
    }
}

/// Serializable transformer entry matching upstream `matchers/type_conversion.go`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transformer {
    ToNumeric,
    ToString,
    ToArray,
    Gjson { path: String },
}

impl Transformer {
    fn go_debug(&self) -> String {
        match self {
            Self::ToNumeric => "matchers.ToNumeric{}".into(),
            Self::ToString => "matchers.ToString{}".into(),
            Self::ToArray => "matchers.ToArray{}".into(),
            Self::Gjson { path } => format!("matchers.Gjson{{Path:{path:?}}}"),
        }
    }

    fn apply(&self, input: &Value) -> Result<Value, String> {
        match self {
            Self::ToNumeric => match input {
                Value::Number(n) => Ok(Value::Number(n.clone())),
                Value::String(s) => parse_numeric_str(s),
                Value::Array(arr) => {
                    let s = to_string_value(&Value::Array(arr.clone()));
                    parse_numeric_str(&s)
                }
                other => Err(format!(
                    "Expected numeric, Got:\n{}",
                    format_go_object(other)
                )),
            },
            Self::ToString => Ok(Value::String(to_string_value(input))),
            Self::ToArray => match input {
                Value::String(s) => Ok(Value::Array(
                    s.split('\n')
                        .map(|l| Value::String(l.to_string()))
                        .collect(),
                )),
                other => Ok(other.clone()),
            },
            Self::Gjson { path } => match input {
                Value::String(s) => match gjson::get(s, path) {
                    Ok(Some(v)) => Ok(normalize_json_numbers(v)),
                    Ok(None) => Err(format!("Path not found: {path}")),
                    Err(e) => Err(e.to_string()),
                },
                other => Err(format!(
                    "Expected string, Got:\n{}",
                    format_go_object(other)
                )),
            },
        }
    }
}

impl Serialize for Transformer {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut outer = Map::new();
        match self {
            Self::ToNumeric => {
                outer.insert("to-numeric".into(), Value::Object(Map::new()));
            }
            Self::ToString => {
                outer.insert("to-string".into(), Value::Object(Map::new()));
            }
            Self::ToArray => {
                outer.insert("to-array".into(), Value::Object(Map::new()));
            }
            Self::Gjson { path } => {
                let mut inner = Map::new();
                inner.insert("Path".into(), Value::String(path.clone()));
                outer.insert("gjson".into(), Value::Object(inner));
            }
        }
        outer.serialize(serializer)
    }
}

/// Serializable matcher outcome matching upstream `matchers.MatcherResult`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct MatcherResult {
    pub actual: Value,
    pub message: String,
    pub expected: Value,
    #[serde(rename = "missing-elements")]
    pub missing_elements: Option<Value>,
    #[serde(rename = "found-elements")]
    pub found_elements: Option<Value>,
    #[serde(rename = "extra-elements")]
    pub extra_elements: Option<Value>,
    #[serde(rename = "transform-chain")]
    pub transform_chain: Option<Vec<Transformer>>,
    #[serde(rename = "untransformed-value")]
    pub untransformed_value: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumComparator {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl NumComparator {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Gt => "gt",
            Self::Ge => "ge",
            Self::Lt => "lt",
            Self::Le => "le",
        }
    }

    fn compare(self, a: f64, b: f64) -> bool {
        match self {
            Self::Eq => a == b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
            Self::Lt => a < b,
            Self::Le => a <= b,
        }
    }
}

/// Typed matcher AST covering all upstream Goss `v0.4.10` matchers and transformers.
#[derive(Debug, Clone)]
pub enum Matcher {
    Equal(Value),
    BeNumerically {
        comparator: NumComparator,
        expected: Value,
    },
    HavePrefix(String),
    HaveSuffix(String),
    MatchRegexp(String),
    ContainSubstring(String),
    HaveLen(usize),
    HavePatterns(Vec<Value>),
    HaveKey(Box<Matcher>),
    ContainElement(Box<Matcher>),
    ContainElements(Vec<Matcher>),
    ConsistOf(Vec<Matcher>),
    Not(Box<Matcher>),
    And(Vec<Matcher>),
    Or(Vec<Matcher>),
    SemverConstraint(Value),
    WithSafeTransform {
        transform: Transformer,
        inner: Box<Matcher>,
    },
}

impl Matcher {
    /// Serializes the matcher specification matching upstream `GossMatcher.MarshalJSON`.
    pub fn to_json_spec(&self) -> Value {
        match self {
            Self::Equal(v) => v.clone(),
            Self::BeNumerically {
                comparator,
                expected,
            } => {
                let mut m = Map::new();
                m.insert(comparator.as_str().into(), expected.clone());
                Value::Object(m)
            }
            Self::HavePrefix(s) => single_map("have-prefix", Value::String(s.clone())),
            Self::HaveSuffix(s) => single_map("have-suffix", Value::String(s.clone())),
            Self::MatchRegexp(s) => single_map("match-regexp", Value::String(s.clone())),
            Self::ContainSubstring(s) => single_map("contain-substring", Value::String(s.clone())),
            Self::HaveLen(n) => single_map("have-len", Value::from(*n as u64)),
            Self::HavePatterns(arr) => single_map("have-patterns", Value::Array(arr.clone())),
            Self::HaveKey(sub) => single_map("have-key", sub.to_json_spec()),
            Self::ContainElement(sub) => single_map("contain-element", sub.to_json_spec()),
            Self::ContainElements(subs) => single_map(
                "contain-elements",
                Value::Array(subs.iter().map(Self::to_json_spec).collect()),
            ),
            Self::ConsistOf(subs) => single_map(
                "consist-of",
                Value::Array(subs.iter().map(Self::to_json_spec).collect()),
            ),
            Self::Not(sub) => single_map("not", sub.to_json_spec()),
            Self::And(subs) => {
                if subs.len() == 1 {
                    subs[0].to_json_spec()
                } else {
                    single_map(
                        "and",
                        Value::Array(subs.iter().map(Self::to_json_spec).collect()),
                    )
                }
            }
            Self::Or(subs) => single_map(
                "or",
                Value::Array(subs.iter().map(Self::to_json_spec).collect()),
            ),
            Self::SemverConstraint(v) => single_map("semver-constraint", v.clone()),
            Self::WithSafeTransform { inner, .. } => inner.to_json_spec(),
        }
    }
}

fn single_map(key: &str, val: Value) -> Value {
    let mut m = Map::new();
    m.insert(key.to_string(), val);
    Value::Object(m)
}

/// Parses a YAML/JSON matcher definition into a typed `Matcher` AST (`resource/gomega.go`).
pub fn build_matcher(spec: &Value) -> Result<Matcher, String> {
    match spec {
        Value::String(s) => Ok(Matcher::WithSafeTransform {
            transform: Transformer::ToString,
            inner: Box::new(Matcher::Equal(Value::String(s.clone()))),
        }),
        Value::Number(n) => Ok(Matcher::WithSafeTransform {
            transform: Transformer::ToNumeric,
            inner: Box::new(Matcher::BeNumerically {
                comparator: NumComparator::Eq,
                expected: Value::Number(n.clone()),
            }),
        }),
        Value::Bool(b) => Ok(Matcher::Equal(Value::Bool(*b))),
        Value::Array(items) => {
            let subs = slice_to_matchers(items)?;
            Ok(Matcher::ContainElements(subs))
        }
        Value::Null => Err("Syntax Error: Missing required attribute".into()),
        Value::Object(map) => {
            if map.is_empty() {
                return Err(
                    "Syntax Error: Invalid matcher configuration. Empty matcher map.".into(),
                );
            }
            if map.len() > 1 {
                let keys: Vec<String> = map.keys().cloned().collect();
                return Err(format!(
                    "Syntax Error: Invalid matcher configuration. At a given nesting level, only one matcher is allowed. Found multiple matchers: {keys:?}"
                ));
            }
            let (match_type, value) = map.iter().next().expect("checked len == 1");
            match match_type.as_str() {
                "equal" => Ok(Matcher::Equal(value.clone())),
                "have-prefix" => {
                    let s = expect_string("have-prefix", value)?;
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToString,
                        inner: Box::new(Matcher::HavePrefix(s)),
                    })
                }
                "have-suffix" => {
                    let s = expect_string("have-suffix", value)?;
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToString,
                        inner: Box::new(Matcher::HaveSuffix(s)),
                    })
                }
                "match-regexp" => {
                    let s = expect_string("match-regexp", value)?;
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToString,
                        inner: Box::new(Matcher::MatchRegexp(s)),
                    })
                }
                "contain-substring" => {
                    let s = expect_string("contain-substring", value)?;
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToString,
                        inner: Box::new(Matcher::ContainSubstring(s)),
                    })
                }
                "have-len" => {
                    let n = match value {
                        Value::Number(num) => {
                            if let Some(i) = num.as_i64() {
                                if i < 0 {
                                    return Err(invalid_arg_error("have-len", "numeric", value));
                                }
                                i as usize
                            } else if let Some(u) = num.as_u64() {
                                u as usize
                            } else if let Some(f) = num.as_f64() {
                                if f < 0.0 || !f.is_finite() {
                                    return Err(invalid_arg_error("have-len", "numeric", value));
                                }
                                f as usize
                            } else {
                                return Err(invalid_arg_error("have-len", "numeric", value));
                            }
                        }
                        _ => return Err(invalid_arg_error("have-len", "numeric", value)),
                    };
                    Ok(Matcher::HaveLen(n))
                }
                "have-patterns" => {
                    let Value::Array(arr) = value else {
                        return Err(invalid_arg_error("have-patterns", "array", value));
                    };
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToString,
                        inner: Box::new(Matcher::HavePatterns(arr.clone())),
                    })
                }
                "have-key" => Ok(Matcher::HaveKey(Box::new(build_matcher(value)?))),
                "contain-element" => {
                    match value {
                        Value::Object(_) | Value::String(_) | Value::Number(_) => {}
                        _ => {
                            return Err(invalid_arg_error(
                                "contain-element",
                                "matcher, string or numeric",
                                value,
                            ));
                        }
                    }
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToArray,
                        inner: Box::new(Matcher::ContainElement(Box::new(build_matcher(value)?))),
                    })
                }
                "contain-elements" => {
                    let Value::Array(arr) = value else {
                        return Err(invalid_arg_error("contains-elements", "array", value));
                    };
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToArray,
                        inner: Box::new(Matcher::ContainElements(slice_to_matchers(arr)?)),
                    })
                }
                "not" => Ok(Matcher::Not(Box::new(build_matcher(value)?))),
                "consist-of" => {
                    let Value::Array(arr) = value else {
                        return Err(invalid_arg_error("consist-of", "array", value));
                    };
                    Ok(Matcher::ConsistOf(slice_to_matchers(arr)?))
                }
                "and" => {
                    let Value::Array(arr) = value else {
                        return Err(invalid_arg_error("and", "array", value));
                    };
                    Ok(Matcher::And(slice_to_matchers(arr)?))
                }
                "or" => {
                    let Value::Array(arr) = value else {
                        return Err(invalid_arg_error("or", "array", value));
                    };
                    Ok(Matcher::Or(slice_to_matchers(arr)?))
                }
                "gt" | "ge" | "lt" | "le" => {
                    let comparator = match match_type.as_str() {
                        "gt" => NumComparator::Gt,
                        "ge" => NumComparator::Ge,
                        "lt" => NumComparator::Lt,
                        _ => NumComparator::Le,
                    };
                    Ok(Matcher::WithSafeTransform {
                        transform: Transformer::ToNumeric,
                        inner: Box::new(Matcher::BeNumerically {
                            comparator,
                            expected: value.clone(),
                        }),
                    })
                }
                "semver-constraint" => {
                    let s = expect_string("semver-constraint", value)?;
                    Ok(Matcher::SemverConstraint(Value::String(s)))
                }
                "gjson" => {
                    let Value::Object(paths) = value else {
                        return Err(invalid_arg_error("gjson", "map", value));
                    };
                    let mut subs = Vec::with_capacity(paths.len());
                    for (key, val) in paths {
                        let sub = build_matcher(val)?;
                        subs.push(Matcher::WithSafeTransform {
                            transform: Transformer::Gjson { path: key.clone() },
                            inner: Box::new(sub),
                        });
                    }
                    Ok(Matcher::And(subs))
                }
                other => Err(format!("Syntax Error: Unknown matcher: {other}")),
            }
        }
    }
}

fn slice_to_matchers(items: &[Value]) -> Result<Vec<Matcher>, String> {
    items.iter().map(build_matcher).collect()
}

fn expect_string(name: &str, value: &Value) -> Result<String, String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(invalid_arg_error(name, "string", value)),
    }
}

fn invalid_arg_error(name: &str, expected: &str, value: &Value) -> String {
    let typ = go_type_name(value);
    format!(
        "Syntax Error: Invalid '{name}' argument. Expected {expected} value, but received: {typ}: {value:?}"
    )
}

/// Evaluation outcome produced by `evaluate_expectation`.
#[derive(Debug, Clone)]
pub struct EvalOutcome {
    pub success: bool,
    pub result: MatcherResult,
    pub error: Option<String>,
}

/// Evaluates `expected_spec` against `actual`, matching upstream `ValidateValue` + `ValidateGomegaValue`.
pub fn evaluate_expectation(
    expected_spec: &Value,
    actual: ActualValue,
    max_scan_line_bytes: usize,
) -> EvalOutcome {
    match actual {
        ActualValue::Reader {
            mut reader,
            type_label,
        } => {
            if let Value::Array(arr) = expected_spec {
                let mut pats = Vec::with_capacity(arr.len());
                for item in arr {
                    let Some(s) = item.as_str() else {
                        let err = format!(
                            "HavePatterns matcher expects patterns to be a string. got: \n{}",
                            format_go_object(item)
                        );
                        return EvalOutcome {
                            success: false,
                            result: MatcherResult {
                                actual: Value::String(format!("object: {type_label}")),
                                message: "to have patterns".into(),
                                expected: expected_spec.clone(),
                                ..Default::default()
                            },
                            error: Some(err),
                        };
                    };
                    pats.push(s.to_string());
                }
                match match_patterns(reader, &pats, max_scan_line_bytes) {
                    Ok(outcome) if outcome.matched => EvalOutcome {
                        success: true,
                        result: MatcherResult {
                            actual: Value::Object(Map::new()),
                            message: "matches expectation".into(),
                            expected: expected_spec.clone(),
                            ..Default::default()
                        },
                        error: None,
                    },
                    Ok(outcome) => EvalOutcome {
                        success: false,
                        result: MatcherResult {
                            actual: Value::String(format!("object: {type_label}")),
                            message: "to have patterns".into(),
                            expected: expected_spec.clone(),
                            missing_elements: Some(Value::Array(
                                outcome.missing.into_iter().map(Value::String).collect(),
                            )),
                            found_elements: if outcome.found.is_empty() {
                                None
                            } else {
                                Some(Value::Array(
                                    outcome.found.into_iter().map(Value::String).collect(),
                                ))
                            },
                            ..Default::default()
                        },
                        error: None,
                    },
                    Err(e) => EvalOutcome {
                        success: false,
                        result: MatcherResult {
                            actual: Value::String(format!("object: {type_label}")),
                            message: "to have patterns".into(),
                            expected: expected_spec.clone(),
                            ..Default::default()
                        },
                        error: Some(e),
                    },
                }
            } else {
                let mut buf = Vec::new();
                if let Err(e) = reader.read_to_end(&mut buf) {
                    return EvalOutcome {
                        success: false,
                        result: MatcherResult::default(),
                        error: Some(e.to_string()),
                    };
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                evaluate_value_spec(expected_spec, &Value::String(text), max_scan_line_bytes)
            }
        }
        ActualValue::Value(v) => evaluate_value_spec(expected_spec, &v, max_scan_line_bytes),
    }
}

fn evaluate_value_spec(
    expected_spec: &Value,
    actual: &Value,
    max_scan_line_bytes: usize,
) -> EvalOutcome {
    let matcher = match build_matcher(expected_spec) {
        Ok(m) => m,
        Err(e) => {
            return EvalOutcome {
                success: false,
                result: MatcherResult::default(),
                error: Some(e),
            };
        }
    };
    let eval = eval_matcher(&matcher, actual, max_scan_line_bytes);
    if eval.success && eval.error.is_none() {
        EvalOutcome {
            success: true,
            result: MatcherResult {
                actual: actual.clone(),
                message: "matches expectation".into(),
                expected: expected_spec.clone(),
                ..Default::default()
            },
            error: None,
        }
    } else {
        EvalOutcome {
            success: false,
            result: eval.failure,
            error: eval.error,
        }
    }
}

struct InnerEval {
    success: bool,
    error: Option<String>,
    failure: MatcherResult,
    negated: MatcherResult,
}

fn eval_matcher(matcher: &Matcher, actual: &Value, max_scan_line_bytes: usize) -> InnerEval {
    match matcher {
        Matcher::Equal(expected) => {
            let success = values_deep_equal(actual, expected);
            InnerEval {
                success,
                error: None,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to equal".into(),
                    expected: expected.clone(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to equal".into(),
                    expected: expected.clone(),
                    ..Default::default()
                },
            }
        }
        Matcher::BeNumerically {
            comparator,
            expected,
        } => {
            let err_or_ok = match (value_to_f64(actual), value_to_f64(expected)) {
                (Some(a), Some(b)) => Ok(comparator.compare(a, b)),
                (None, _) => Err(format!(
                    "Expected a number.  Got:\n{}",
                    format_go_object(actual)
                )),
                (_, None) => Err(format!(
                    "Expected a number.  Got:\n{}",
                    format_go_object(expected)
                )),
            };
            let (success, error) = match err_or_ok {
                Ok(b) => (b, None),
                Err(e) => (false, Some(e)),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: format!("to be numerically {}", comparator.as_str()),
                    expected: expected.clone(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: format!("not to be numerically {}", comparator.as_str()),
                    expected: expected.clone(),
                    ..Default::default()
                },
            }
        }
        Matcher::HavePrefix(prefix) => {
            let (success, error) = match actual.as_str() {
                Some(s) => (s.starts_with(prefix.as_str()), None),
                None => (
                    false,
                    Some(format!(
                        "HavePrefix matcher requires a string.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to have prefix".into(),
                    expected: Value::String(prefix.clone()),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to have prefix".into(),
                    expected: Value::String(prefix.clone()),
                    ..Default::default()
                },
            }
        }
        Matcher::HaveSuffix(suffix) => {
            let (success, error) = match actual.as_str() {
                Some(s) => (s.ends_with(suffix.as_str()), None),
                None => (
                    false,
                    Some(format!(
                        "HaveSuffix matcher requires a string.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to have suffix".into(),
                    expected: Value::String(suffix.clone()),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to have suffix".into(),
                    expected: Value::String(suffix.clone()),
                    ..Default::default()
                },
            }
        }
        Matcher::ContainSubstring(substr) => {
            let (success, error) = match actual.as_str() {
                Some(s) => (s.contains(substr.as_str()), None),
                None => (
                    false,
                    Some(format!(
                        "ContainSubstring matcher requires a string.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to contain substring".into(),
                    expected: Value::String(substr.clone()),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to contain substring".into(),
                    expected: Value::String(substr.clone()),
                    ..Default::default()
                },
            }
        }
        Matcher::MatchRegexp(pattern) => {
            let (success, error) = match actual.as_str() {
                Some(s) => match Regex::new(pattern) {
                    Ok(re) => (re.is_match(s), None),
                    Err(e) => (
                        false,
                        Some(format!("Regular expression failed to compile: {e}")),
                    ),
                },
                None => (
                    false,
                    Some(format!(
                        "MatchRegexp matcher requires a string.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to match regular expression".into(),
                    expected: Value::String(pattern.clone()),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to match regular expression".into(),
                    expected: Value::String(pattern.clone()),
                    ..Default::default()
                },
            }
        }
        Matcher::HaveLen(count) => {
            let len_opt = match actual {
                Value::String(s) => Some(s.len()),
                Value::Array(a) => Some(a.len()),
                Value::Object(m) => Some(m.len()),
                _ => None,
            };
            let (success, error) = match len_opt {
                Some(n) => (n == *count, None),
                None => (
                    false,
                    Some(format!(
                        "HaveLen matcher expects a string/array/slice/map/channel.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to have length".into(),
                    expected: Value::from(*count as u64),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to have length".into(),
                    expected: Value::from(*count as u64),
                    ..Default::default()
                },
            }
        }
        Matcher::HavePatterns(elements) => {
            let mut pats = Vec::with_capacity(elements.len());
            for item in elements {
                let Some(s) = item.as_str() else {
                    return InnerEval {
                        success: false,
                        error: Some(format!(
                            "HavePatterns matcher expects patterns to be a string. got: \n{}",
                            format_go_object(item)
                        )),
                        failure: MatcherResult {
                            actual: actual.clone(),
                            message: "to have patterns".into(),
                            expected: Value::Array(elements.clone()),
                            ..Default::default()
                        },
                        negated: MatcherResult {
                            actual: actual.clone(),
                            message: "not to have patterns".into(),
                            expected: Value::Array(elements.clone()),
                            ..Default::default()
                        },
                    };
                };
                pats.push(s.to_string());
            }
            let text_res = match actual {
                Value::String(s) => Ok(s.clone()),
                Value::Array(arr) if arr.iter().all(Value::is_string) => Ok(arr
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")),
                _ => Err(format!("Incorrect type {}", go_type_name(actual))),
            };
            let (success, error, missing, found) = match text_res {
                Ok(text) => match match_patterns(text.as_bytes(), &pats, max_scan_line_bytes) {
                    Ok(o) => (
                        o.matched,
                        None,
                        if o.missing.is_empty() {
                            None
                        } else {
                            Some(Value::Array(
                                o.missing.into_iter().map(Value::String).collect(),
                            ))
                        },
                        if o.found.is_empty() {
                            None
                        } else {
                            Some(Value::Array(
                                o.found.into_iter().map(Value::String).collect(),
                            ))
                        },
                    ),
                    Err(e) => (false, Some(e), None, None),
                },
                Err(e) => (false, Some(e), None, None),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to have patterns".into(),
                    expected: Value::Array(elements.clone()),
                    missing_elements: missing,
                    found_elements: found,
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to have patterns".into(),
                    expected: Value::Array(elements.clone()),
                    ..Default::default()
                },
            }
        }
        Matcher::HaveKey(sub) => {
            let (success, error) = match actual {
                Value::Object(map) => {
                    let mut matched = false;
                    let mut last_err = None;
                    for k in map.keys() {
                        let ev = eval_matcher(sub, &Value::String(k.clone()), max_scan_line_bytes);
                        if ev.error.is_some() {
                            last_err = ev.error;
                            continue;
                        }
                        if ev.success {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        (true, None)
                    } else if map.is_empty() {
                        (false, None)
                    } else {
                        (false, last_err)
                    }
                }
                _ => (
                    false,
                    Some(format!(
                        "HaveKey matcher expects a map.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to have key matching".into(),
                    expected: sub.to_json_spec(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to have key matching".into(),
                    expected: sub.to_json_spec(),
                    ..Default::default()
                },
            }
        }
        Matcher::ContainElement(sub) => {
            let items = collection_values(actual);
            let (success, error) = match items {
                Some(vals) => {
                    let mut matched = false;
                    let mut first_err: Option<String> = None;
                    let mut any_non_err = false;
                    for item in &vals {
                        let ev = eval_matcher(sub, item, max_scan_line_bytes);
                        if let Some(err) = ev.error {
                            if first_err.is_none() {
                                first_err = Some(err);
                            }
                            continue;
                        }
                        any_non_err = true;
                        if ev.success {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        (true, None)
                    } else if any_non_err || vals.is_empty() {
                        (false, None)
                    } else {
                        (false, first_err)
                    }
                }
                None => (
                    false,
                    Some(format!(
                        "ContainElement matcher expects an array/slice/map.  Got:\n{}",
                        format_go_object(actual)
                    )),
                ),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to contain element matching".into(),
                    expected: sub.to_json_spec(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to contain element matching".into(),
                    expected: sub.to_json_spec(),
                    ..Default::default()
                },
            }
        }
        Matcher::ContainElements(subs) => {
            let expected_arr = Value::Array(subs.iter().map(Matcher::to_json_spec).collect());
            let Some(vals) = collection_values(actual) else {
                return InnerEval {
                    success: false,
                    error: Some(format!(
                        "ContainElements matcher expects an array/slice/map.  Got:\n{}",
                        format_go_object(actual)
                    )),
                    failure: MatcherResult {
                        actual: actual.clone(),
                        message: "to contain elements matching".into(),
                        expected: expected_arr.clone(),
                        ..Default::default()
                    },
                    negated: MatcherResult {
                        actual: actual.clone(),
                        message: "not to contain elements matching".into(),
                        expected: expected_arr,
                        ..Default::default()
                    },
                };
            };
            let edges = build_bipartite_edges(subs, &vals, max_scan_line_bytes);
            let bm = max_bipartite_match(subs.len(), vals.len(), &edges);
            let success = bm.missing_expected_indices.is_empty();
            let missing = if success {
                None
            } else {
                Some(Value::Array(
                    bm.missing_expected_indices
                        .iter()
                        .map(|&i| subs[i].to_json_spec())
                        .collect(),
                ))
            };
            let found = if success {
                None
            } else {
                Some(Value::Array(
                    bm.found_expected_indices
                        .iter()
                        .map(|&i| subs[i].to_json_spec())
                        .collect(),
                ))
            };
            InnerEval {
                success,
                error: None,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to contain elements matching".into(),
                    expected: expected_arr.clone(),
                    missing_elements: missing,
                    found_elements: found,
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to contain elements matching".into(),
                    expected: expected_arr,
                    ..Default::default()
                },
            }
        }
        Matcher::ConsistOf(subs) => {
            let expected_arr = Value::Array(subs.iter().map(Matcher::to_json_spec).collect());
            let Some(vals) = collection_values(actual) else {
                return InnerEval {
                    success: false,
                    error: Some(format!(
                        "ConsistOf matcher expects an array/slice/map.  Got:\n{}",
                        format_go_object(actual)
                    )),
                    failure: MatcherResult {
                        actual: actual.clone(),
                        message: "to consist of".into(),
                        expected: expected_arr.clone(),
                        ..Default::default()
                    },
                    negated: MatcherResult {
                        actual: actual.clone(),
                        message: "not to consist of".into(),
                        expected: expected_arr,
                        ..Default::default()
                    },
                };
            };
            let edges = build_bipartite_edges(subs, &vals, max_scan_line_bytes);
            let bm = max_bipartite_match(subs.len(), vals.len(), &edges);
            let success =
                bm.missing_expected_indices.is_empty() && bm.extra_actual_indices.is_empty();
            let missing = if bm.missing_expected_indices.is_empty() {
                None
            } else {
                Some(Value::Array(
                    bm.missing_expected_indices
                        .iter()
                        .map(|&i| subs[i].to_json_spec())
                        .collect(),
                ))
            };
            let extra = if bm.extra_actual_indices.is_empty() {
                None
            } else {
                Some(Value::Array(
                    bm.extra_actual_indices
                        .iter()
                        .map(|&i| vals[i].clone())
                        .collect(),
                ))
            };
            let found = if success {
                None
            } else {
                Some(Value::Array(
                    bm.found_expected_indices
                        .iter()
                        .map(|&i| subs[i].to_json_spec())
                        .collect(),
                ))
            };
            InnerEval {
                success,
                error: None,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to consist of".into(),
                    expected: expected_arr.clone(),
                    missing_elements: missing,
                    found_elements: found,
                    extra_elements: extra,
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to consist of".into(),
                    expected: expected_arr,
                    ..Default::default()
                },
            }
        }
        Matcher::Not(sub) => {
            let inner = eval_matcher(sub, actual, max_scan_line_bytes);
            if inner.error.is_some() {
                return InnerEval {
                    success: false,
                    error: inner.error,
                    failure: inner.negated,
                    negated: inner.failure,
                };
            }
            InnerEval {
                success: !inner.success,
                error: None,
                failure: inner.negated,
                negated: inner.failure,
            }
        }
        Matcher::And(subs) => {
            for sub in subs {
                let ev = eval_matcher(sub, actual, max_scan_line_bytes);
                if !ev.success || ev.error.is_some() {
                    return InnerEval {
                        success: false,
                        error: ev.error,
                        failure: ev.failure,
                        negated: MatcherResult {
                            actual: actual.clone(),
                            message: "not to satisfy all of these matchers".into(),
                            expected: Value::Array(
                                subs.iter().map(Matcher::to_json_spec).collect(),
                            ),
                            ..Default::default()
                        },
                    };
                }
            }
            let expected_arr = Value::Array(subs.iter().map(Matcher::to_json_spec).collect());
            InnerEval {
                success: true,
                error: None,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to satisfy all of these matchers".into(),
                    expected: expected_arr.clone(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to satisfy all of these matchers".into(),
                    expected: expected_arr,
                    ..Default::default()
                },
            }
        }
        Matcher::Or(subs) => {
            let expected_arr = Value::Array(subs.iter().map(Matcher::to_json_spec).collect());
            for sub in subs {
                let ev = eval_matcher(sub, actual, max_scan_line_bytes);
                if ev.error.is_some() {
                    return InnerEval {
                        success: false,
                        error: ev.error,
                        failure: MatcherResult {
                            actual: actual.clone(),
                            message: "to satisfy at least one of these matchers".into(),
                            expected: expected_arr,
                            ..Default::default()
                        },
                        negated: ev.negated,
                    };
                }
                if ev.success {
                    return InnerEval {
                        success: true,
                        error: None,
                        failure: MatcherResult {
                            actual: actual.clone(),
                            message: "to satisfy at least one of these matchers".into(),
                            expected: expected_arr,
                            ..Default::default()
                        },
                        negated: ev.negated,
                    };
                }
            }
            InnerEval {
                success: false,
                error: None,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to satisfy at least one of these matchers".into(),
                    expected: expected_arr.clone(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to satisfy at least one of these matchers".into(),
                    expected: expected_arr,
                    ..Default::default()
                },
            }
        }
        Matcher::SemverConstraint(constraint_val) => {
            let res = (|| -> Result<bool, String> {
                let Some(c_str) = constraint_val.as_str() else {
                    return Err(format!(
                        "Expected a valid semver constraint.  Got:\n{}",
                        format_go_object(constraint_val)
                    ));
                };
                let range = VersionRange::parse(c_str).map_err(|_| {
                    format!(
                        "Expected a valid semver constraint.  Got:\n{}",
                        format_go_object(constraint_val)
                    )
                })?;
                let versions = extract_semver_versions(actual).ok_or_else(|| {
                    format!(
                        "Expected a single or list of semver valid version(s).  Got:\n{}",
                        format_go_object(actual)
                    )
                })?;
                Ok(versions.iter().all(|v| range.matches(v)))
            })();
            let (success, error) = match res {
                Ok(b) => (b, None),
                Err(e) => (false, Some(e)),
            };
            InnerEval {
                success,
                error,
                failure: MatcherResult {
                    actual: actual.clone(),
                    message: "to satisfy semver constraint".into(),
                    expected: constraint_val.clone(),
                    ..Default::default()
                },
                negated: MatcherResult {
                    actual: actual.clone(),
                    message: "not to satisfy semver constraint".into(),
                    expected: constraint_val.clone(),
                    ..Default::default()
                },
            }
        }
        Matcher::WithSafeTransform { transform, inner } => {
            let transformed = match transform.apply(actual) {
                Ok(v) => v,
                Err(e) => {
                    let was_transformed = !actual.is_null();
                    let chain = if was_transformed {
                        Some(vec![transform.clone()])
                    } else {
                        None
                    };
                    let err = format!("{}: {e}", transform.go_debug());
                    let inner_ev = failure_stub(inner, &Value::Null);
                    let mut failure = inner_ev.0;
                    let mut negated = inner_ev.1;
                    failure.transform_chain = chain.clone();
                    failure.untransformed_value = Some(actual.clone());
                    negated.transform_chain = chain;
                    negated.untransformed_value = Some(actual.clone());
                    return InnerEval {
                        success: false,
                        error: Some(err),
                        failure,
                        negated,
                    };
                }
            };
            let was_transformed = !values_strict_type_equal(actual, &transformed);
            let mut ev = eval_matcher(inner, &transformed, max_scan_line_bytes);
            if was_transformed {
                prepend_transform(&mut ev.failure, transform.clone(), actual);
                prepend_transform(&mut ev.negated, transform.clone(), actual);
            } else {
                ev.failure.untransformed_value = Some(actual.clone());
                ev.negated.untransformed_value = Some(actual.clone());
            }
            ev
        }
    }
}

fn failure_stub(matcher: &Matcher, actual: &Value) -> (MatcherResult, MatcherResult) {
    match matcher {
        Matcher::WithSafeTransform { inner, .. } => failure_stub(inner, actual),
        Matcher::ContainElements(subs) => {
            let expected = Value::Array(subs.iter().map(Matcher::to_json_spec).collect());
            (
                MatcherResult {
                    actual: actual.clone(),
                    message: "to contain elements matching".into(),
                    expected: expected.clone(),
                    found_elements: Some(expected.clone()),
                    ..Default::default()
                },
                MatcherResult {
                    actual: actual.clone(),
                    message: "not to contain elements matching".into(),
                    expected,
                    ..Default::default()
                },
            )
        }
        other => {
            let ev = eval_matcher(other, actual, MAX_SCAN_TOKEN_SIZE);
            (ev.failure, ev.negated)
        }
    }
}

fn prepend_transform(res: &mut MatcherResult, transform: Transformer, raw_actual: &Value) {
    let mut chain = res.transform_chain.take().unwrap_or_default();
    chain.insert(0, transform);
    res.transform_chain = Some(chain);
    res.untransformed_value = Some(raw_actual.clone());
}

fn build_bipartite_edges(
    subs: &[Matcher],
    vals: &[Value],
    max_scan_line_bytes: usize,
) -> Vec<Vec<usize>> {
    let mut edges = vec![Vec::new(); subs.len()];
    for (ei, sub) in subs.iter().enumerate() {
        for (ai, val) in vals.iter().enumerate() {
            let ev = eval_matcher(sub, val, max_scan_line_bytes);
            if ev.error.is_none() && ev.success {
                edges[ei].push(ai);
            }
        }
    }
    edges
}

fn collection_values(v: &Value) -> Option<Vec<Value>> {
    match v {
        Value::Array(arr) => Some(arr.clone()),
        Value::Object(map) => Some(map.values().cloned().collect()),
        _ => None,
    }
}

fn extract_semver_versions(v: &Value) -> Option<Vec<Version>> {
    match v {
        Value::String(s) => Version::parse(s).ok().map(|ver| vec![ver]),
        Value::Array(arr) => {
            if arr.is_empty() {
                return None;
            }
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str()?;
                out.push(Version::parse(s).ok()?);
            }
            Some(out)
        }
        _ => None,
    }
}

fn parse_numeric_str(s: &str) -> Result<Value, String> {
    let trimmed = s.trim();
    let f = trimmed
        .parse::<f64>()
        .map_err(|_| format!("strconv.ParseFloat: parsing {trimmed:?}: invalid syntax"))?;
    if !f.is_finite() {
        return Err(format!("non-finite numeric value: {trimmed:?}"));
    }
    Ok(float_to_json_number(f))
}

/// Converts finite `f64` to JSON number formatting whole values like `15` (matching Go's `json.Marshal(float64)`).
pub fn float_to_json_number(f: f64) -> Value {
    if f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
        let i = f as i64;
        if (i as f64) == f {
            return Value::Number(Number::from(i));
        }
    }
    Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn normalize_json_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                Value::Number(n)
            } else if let Some(f) = n.as_f64() {
                float_to_json_number(f)
            } else {
                Value::Number(n)
            }
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(normalize_json_numbers).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, normalize_json_numbers(v)))
                .collect(),
        ),
        other => other,
    }
}

fn value_to_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn to_string_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .map(format_go_scalar)
            .collect::<Vec<_>>()
            .join("\n"),
        other => format_go_scalar(other),
    }
}

fn format_go_scalar(v: &Value) -> String {
    match v {
        Value::Null => "<nil>".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 && f.abs() < 1e15 {
                    format!("{}", f as i64)
                } else {
                    format!("{f}")
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(format_go_scalar).collect();
            format!("[{}]", parts.join(" "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, v)| format!("{k}:{}", format_go_scalar(v)))
                .collect();
            format!("map[{}]", parts.join(" "))
        }
    }
}

fn values_strict_type_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(xi, yi)| values_strict_type_equal(xi, yi))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, xv)| y.get(k).is_some_and(|yv| values_strict_type_equal(xv, yv)))
        }
        _ => false,
    }
}

fn values_deep_equal(a: &Value, b: &Value) -> bool {
    values_strict_type_equal(a, b)
}

fn go_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "<nil>",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_i64() || n.is_u64() => "int",
        Value::Number(_) => "float64",
        Value::String(_) => "string",
        Value::Array(_) => "[]interface {}",
        Value::Object(_) => "map[string]interface {}",
    }
}

/// Formats a value in Gomega's `<type>: value` style with 4-space indentation.
pub fn format_go_object(v: &Value) -> String {
    match v {
        Value::Null => "    <nil>: nil".into(),
        Value::String(s) => s
            .split('\n')
            .enumerate()
            .map(|(i, line)| {
                if i == 0 {
                    format!("    <string>: {line}")
                } else {
                    format!("    {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Array(arr) => {
            let json = serde_json::to_string(arr).unwrap_or_else(|_| "[]".into());
            format!(
                "    <[]interface {{}} | len:{}, cap:{}>: {json}",
                arr.len(),
                arr.len()
            )
        }
        other => format!("    <{}>: {other}", go_type_name(other)),
    }
}

/// Convenience helper for testing against the default 1 MiB scanner line limit.
pub fn evaluate_default(expected_spec: &Value, actual: ActualValue) -> EvalOutcome {
    evaluate_expectation(expected_spec, actual, MAX_SCAN_TOKEN_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn evaluates_scalars_and_transforms() {
        let ok = evaluate_default(&json!("128"), ActualValue::from_i64(128));
        assert!(ok.success);

        let fail = evaluate_default(&json!("129"), ActualValue::from_i64(128));
        assert!(!fail.success);
        assert_eq!(fail.result.actual, json!("128"));
        assert_eq!(
            fail.result.transform_chain,
            Some(vec![Transformer::ToString])
        );
        assert_eq!(fail.result.untransformed_value, Some(json!(128)));

        let num_fail = evaluate_default(&json!({"le": 10}), ActualValue::from_string("15".into()));
        assert!(!num_fail.success);
        assert_eq!(num_fail.result.actual, json!(15));
        assert_eq!(
            num_fail.result.transform_chain,
            Some(vec![Transformer::ToNumeric])
        );
    }

    #[test]
    fn evaluates_gjson_and_nested_transforms() {
        let raw = r#"{"foo": "bar", "moo": {"nested": "cow"}, "count": "15"}"#;
        let ok = evaluate_default(
            &json!({"gjson": {"moo.nested": "cow", "count": {"ge": 10}}}),
            ActualValue::from_string(raw.into()),
        );
        assert!(ok.success);

        let fail = evaluate_default(
            &json!({"gjson": {"count": {"le": 10}}}),
            ActualValue::from_string(raw.into()),
        );
        assert!(!fail.success);
        assert_eq!(
            fail.result.transform_chain,
            Some(vec![
                Transformer::Gjson {
                    path: "count".into()
                },
                Transformer::ToNumeric
            ])
        );
    }

    #[test]
    fn rejects_invalid_matcher_syntax() {
        assert!(build_matcher(&json!({"gt": 1, "lt": 5})).is_err());
        assert!(build_matcher(&json!({"unknown-matcher": 1})).is_err());
        assert!(build_matcher(&Value::Null).is_err());
    }
}
