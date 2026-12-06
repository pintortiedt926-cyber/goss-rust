pub mod core_res;
pub mod net_res;
pub mod system_res;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use chrono::{DateTime, Local, SecondsFormat};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use crate::error::{GossError, Result};
use crate::matcher::{ActualValue, MatcherResult, evaluate_expectation};
use crate::platform::SystemProvider;

pub use core_res::{CommandResource, GossfileResource, MatchingResource};
pub use net_res::{AddrResource, DnsResource, HttpResource, InterfaceResource, PortResource};
pub use system_res::{
    FileResource, GroupResource, KernelParamResource, MountResource, PackageResource,
    ProcessResource, ServiceResource, UserResource,
};

pub type Meta = BTreeMap<String, Value>;

pub const RESULT_SUCCESS: i32 = 0;
pub const RESULT_FAIL: i32 = 1;
pub const RESULT_SKIP: i32 = 2;
pub const RESULT_UNKNOWN: i32 = 3;

pub const OUTCOME_PASS: &str = "pass";
pub const OUTCOME_FAIL: &str = "fail";
pub const OUTCOME_SKIP: &str = "skip";
pub const OUTCOME_UNKNOWN: &str = "unknown";

/// Options passed to `add` / `autoadd` when generating resource entries from system state.
#[derive(Debug, Clone, Default)]
pub struct AddOptions {
    pub exclude_attrs: Vec<String>,
    pub timeout_ms: u64,
    pub server: String,
    pub allow_insecure: bool,
    pub no_follow_redirects: bool,
    pub username: String,
    pub password: String,
    pub proxy: String,
    pub local_address: String,
}

fn serialize_rfc3339_nano<S: Serializer>(
    dt: &DateTime<Local>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(&dt.to_rfc3339_opts(SecondsFormat::AutoSi, false))
}

fn serialize_duration_ns<S: Serializer>(
    dur: &Duration,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_u64(dur.as_nanos().min(u64::MAX as u128) as u64)
}

/// Shared typed validation result consumed by all CLI formatters and the HTTP health server.
#[derive(Debug, Clone, Serialize)]
pub struct TestResult {
    pub successful: bool,
    pub skipped: bool,
    #[serde(rename = "resource-id")]
    pub resource_id: String,
    #[serde(rename = "resource-type")]
    pub resource_type: String,
    pub property: String,
    pub title: String,
    pub meta: Option<Meta>,
    pub result: i32,
    pub err: Option<String>,
    #[serde(rename = "matcher-result")]
    pub matcher_result: MatcherResult,
    #[serde(rename = "start-time", serialize_with = "serialize_rfc3339_nano")]
    pub start_time: DateTime<Local>,
    #[serde(rename = "end-time", serialize_with = "serialize_rfc3339_nano")]
    pub end_time: DateTime<Local>,
    #[serde(serialize_with = "serialize_duration_ns")]
    pub duration: Duration,
}

impl TestResult {
    pub fn to_outcome(&self) -> &'static str {
        match self.result {
            RESULT_SUCCESS => OUTCOME_PASS,
            RESULT_FAIL => OUTCOME_FAIL,
            RESULT_SKIP => OUTCOME_SKIP,
            _ => OUTCOME_UNKNOWN,
        }
    }

    pub fn sort_key(&self) -> String {
        format!("{}:{}", self.resource_type, self.resource_id)
    }
}

/// Metadata accessor shared across all resources.
pub struct ResourceHeader<'a> {
    pub resource_type: &'a str,
    pub resource_id: String,
    pub title: &'a str,
    pub meta: Option<&'a Meta>,
}

/// Unified executable resource item dispatched by the validation engine.
pub trait ExecutableResource: Send + Sync {
    fn type_key(&self) -> &'static str;
    fn type_name(&self) -> &'static str;
    fn set_skip(&mut self);
    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult>;
}

pub fn format_display_id(id: &str, override_val: &str) -> String {
    if !override_val.is_empty() && override_val != id {
        format!("{id}: {override_val}")
    } else {
        id.to_string()
    }
}

pub fn should_skip(results: &[TestResult]) -> bool {
    let Some(first) = results.first() else {
        return false;
    };
    first.err.is_some()
        || first.result != RESULT_SUCCESS
        || first.matcher_result.actual == Value::Bool(false)
}

/// Matches upstream `resource/resource.go:isSet`: false for `None`, `Null`, and empty arrays.
pub fn is_set(val: &Option<Value>) -> bool {
    match val {
        None | Some(Value::Null) => false,
        Some(Value::Array(arr)) => !arr.is_empty(),
        Some(_) => true,
    }
}

/// Matches upstream `resource/resource.go:contains` using `glob::Pattern` (`filepath.Match`).
pub fn is_excluded(exclude_list: &[String], attr: &str) -> bool {
    exclude_list.iter().any(|pat| {
        glob::Pattern::new(pat)
            .map(|p| p.matches(attr))
            .unwrap_or_else(|_| pat == attr)
    })
}

/// Handles deprecated string-encoded integer fields (`exit-status`, `uid`, `gid`)
/// without panicking on invalid strings.
pub fn deprecate_atoi(val: &Option<Value>, desc: &str) -> std::result::Result<Value, String> {
    let Some(v) = val else {
        return Ok(Value::Null);
    };
    if let Value::String(s) = v {
        eprintln!("DEPRECATION WARNING: {desc} should be an integer not a string");
        let n = s
            .parse::<i64>()
            .map_err(|e| format!("invalid integer string for {desc} ({s:?}): {e}"))?;
        return Ok(Value::from(n));
    }
    Ok(v.clone())
}

pub fn skip_result(
    header: &ResourceHeader<'_>,
    property: &str,
    start: DateTime<Local>,
) -> TestResult {
    let end = Local::now();
    let duration = (end - start).to_std().unwrap_or(Duration::ZERO);
    TestResult {
        successful: false,
        skipped: true,
        resource_id: header.resource_id.clone(),
        resource_type: header.resource_type.to_string(),
        property: property.to_string(),
        title: header.title.to_string(),
        meta: header.meta.cloned(),
        result: RESULT_SKIP,
        err: None,
        matcher_result: MatcherResult::default(),
        start_time: start,
        end_time: end,
        duration,
    }
}

pub fn error_result(
    header: &ResourceHeader<'_>,
    property: &str,
    err: String,
    start: DateTime<Local>,
) -> TestResult {
    let end = Local::now();
    let duration = (end - start).to_std().unwrap_or(Duration::ZERO);
    TestResult {
        successful: false,
        skipped: false,
        resource_id: header.resource_id.clone(),
        resource_type: header.resource_type.to_string(),
        property: property.to_string(),
        title: header.title.to_string(),
        meta: header.meta.cloned(),
        result: RESULT_FAIL,
        err: Some(err),
        matcher_result: MatcherResult::default(),
        start_time: start,
        end_time: end,
        duration,
    }
}

pub fn validate_prop<F>(
    header: &ResourceHeader<'_>,
    property: &str,
    expected: &Value,
    skip: bool,
    max_scan_line_bytes: usize,
    fetch: F,
) -> TestResult
where
    F: FnOnce() -> std::result::Result<ActualValue, String>,
{
    let start = Local::now();
    if skip {
        return skip_result(header, property, start);
    }
    let actual = match fetch() {
        Ok(a) => a,
        Err(e) => return error_result(header, property, e, start),
    };
    let outcome = evaluate_expectation(expected, actual, max_scan_line_bytes);
    let end = Local::now();
    let duration = (end - start).to_std().unwrap_or(Duration::ZERO);
    TestResult {
        successful: false, // Matches upstream: JSON formatter overrides with `result != FAIL`.
        skipped: false,
        resource_id: header.resource_id.clone(),
        resource_type: header.resource_type.to_string(),
        property: property.to_string(),
        title: header.title.to_string(),
        meta: header.meta.cloned(),
        result: if outcome.success {
            RESULT_SUCCESS
        } else {
            RESULT_FAIL
        },
        err: outcome.error,
        matcher_result: outcome.result,
        start_time: start,
        end_time: end,
        duration,
    }
}

/// Validates every entry in a resource map against `allowed_attrs`, rejects null resource entries,
/// and deserializes each entry via `serde_json::from_value`.
pub fn parse_resource_map<T>(
    section: Option<&Value>,
    type_name: &str,
    allowed_attrs: &[&str],
    set_id: fn(&mut T, String),
) -> Result<BTreeMap<String, T>>
where
    T: serde::de::DeserializeOwned,
{
    let mut out = BTreeMap::new();
    let Some(val) = section else {
        return Ok(out);
    };
    if val.is_null() {
        return Ok(out);
    }
    let Value::Object(map) = val else {
        return Err(GossError::Parse(format!(
            "cannot unmarshal {type_name} section: expected mapping"
        )));
    };
    for (id, entry) in map {
        if entry.is_null() {
            return Err(GossError::NullResource {
                resource_type: type_name.to_string(),
                id: id.clone(),
            });
        }
        let Value::Object(attrs) = entry else {
            return Err(GossError::Parse(format!(
                "cannot unmarshal resource {type_name}:{id}: expected mapping"
            )));
        };
        for attr in attrs.keys() {
            if !allowed_attrs.contains(&attr.as_str()) {
                return Err(GossError::InvalidAttribute {
                    resource_type: type_name.to_string(),
                    id: id.clone(),
                    attribute: attr.clone(),
                });
            }
        }
        let mut parsed: T = serde_json::from_value(entry.clone())
            .map_err(|e| GossError::Parse(format!("{type_name}:{id}: {e}")))?;
        set_id(&mut parsed, id.clone());
        out.insert(id.clone(), parsed);
    }
    Ok(out)
}

pub fn escape_pattern(s: &str) -> String {
    if s.starts_with('!') || s.starts_with('/') {
        format!("\\{s}")
    } else {
        s.to_string()
    }
}

pub fn reader_to_slice<R: Read>(reader: R) -> Vec<String> {
    let mut out = Vec::new();
    let buf = BufReader::new(reader);
    for line in buf.lines().map_while(std::result::Result::ok) {
        let trimmed = line.trim();
        let escaped = escape_pattern(trimmed);
        if !escaped.is_empty() {
            out.push(escaped);
        }
    }
    out
}

/// Inserts a key/value into a JSON map cleanly when serializing `add` previews.
pub fn single_resource_map<T: Serialize>(id: &str, res: &T) -> Value {
    let mut m = Map::new();
    if let Ok(v) = serde_json::to_value(res) {
        m.insert(id.to_string(), v);
    }
    Value::Object(m)
}

pub fn is_false(b: &bool) -> bool {
    !*b
}

pub fn is_zero_i64(n: &i64) -> bool {
    *n == 0
}
