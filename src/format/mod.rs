pub mod prometheus;

use std::io::{IsTerminal, Write};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, SecondsFormat};
use regex::Regex;
use serde_json::{Map, Value};

use crate::error::{EXIT_NAGIOS_CRITICAL, GossError, Result};
use crate::logging::{LogLevel, enabled, log_msg};
use crate::matcher::diff::unified_diff;
use crate::resources::{RESULT_FAIL, RESULT_SKIP, RESULT_SUCCESS, TestResult};

pub const FO_PERFDATA: &str = "perfdata";
pub const FO_VERBOSE: &str = "verbose";
pub const FO_PRETTY: &str = "pretty";
pub const FO_EXCLUDE_RAW: &str = "exclude_raw";
pub const FO_SORT: &str = "sort";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Auto,
    Always,
    Never,
}

impl ColorMode {
    pub fn resolve_for_stdout(self) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => {
                if std::env::var_os("NO_COLOR").is_some() {
                    return false;
                }
                if std::env::var("TERM").is_ok_and(|t| t == "dumb") {
                    return false;
                }
                std::io::stdout().is_terminal()
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct OutputConfig {
    pub format_options: Vec<String>,
    pub use_color: bool,
}

impl OutputConfig {
    pub fn has_option(&self, opt: &str) -> bool {
        self.format_options
            .iter()
            .any(|o| o.eq_ignore_ascii_case(opt))
    }
}

pub trait Formatter: Send + Sync {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32;
}

pub fn available_formats() -> &'static [&'static str] {
    &[
        "documentation",
        "json",
        "junit",
        "nagios",
        "prometheus",
        "rspecish",
        "silent",
        "structured",
        "tap",
    ]
}

pub fn available_format_options() -> &'static [&'static str] {
    &["perfdata", "pretty", "sort", "verbose"]
}

pub fn is_valid_format(name: &str) -> bool {
    available_formats().contains(&name)
}

pub fn get_formatter(name: &str) -> Result<Box<dyn Formatter>> {
    get_formatter_with_prom(name, None)
}

pub fn get_formatter_with_prom(
    name: &str,
    prom_registry: Option<Arc<prometheus::PrometheusRegistry>>,
) -> Result<Box<dyn Formatter>> {
    match name {
        "documentation" => Ok(Box::new(Documentation)),
        "json" => Ok(Box::new(Json)),
        "junit" => Ok(Box::new(JUnit)),
        "nagios" => Ok(Box::new(Nagios)),
        "prometheus" => Ok(Box::new(prometheus::Prometheus {
            registry: prom_registry
                .unwrap_or_else(|| Arc::new(prometheus::PrometheusRegistry::new())),
        })),
        "rspecish" => Ok(Box::new(Rspecish)),
        "silent" => Ok(Box::new(Silent)),
        "structured" => Ok(Box::new(Structured)),
        "tap" => Ok(Box::new(Tap)),
        other => Err(GossError::BadOutputFormat(other.to_string())),
    }
}

pub fn paint_green(s: &str, color: bool) -> String {
    if color {
        format!("\x1b[32m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn paint_red(s: &str, color: bool) -> String {
    if color {
        format!("\x1b[31m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

pub fn paint_yellow(s: &str, color: bool) -> String {
    if color {
        format!("\x1b[33m{s}\x1b[0m")
    } else {
        s.to_string()
    }
}

fn maybe_sort(mut groups: Vec<Vec<TestResult>>, do_sort: bool) -> Vec<Vec<TestResult>> {
    groups.retain(|g| !g.is_empty());
    if do_sort {
        groups.sort_by(|a, b| a[0].sort_key().cmp(&b[0].sort_key()));
    }
    groups
}

fn time_span(groups: &[Vec<TestResult>]) -> Duration {
    let mut start: Option<DateTime<Local>> = None;
    let mut end: Option<DateTime<Local>> = None;
    for g in groups {
        for r in g {
            start = Some(match start {
                None => r.start_time,
                Some(s) if r.start_time < s => r.start_time,
                Some(s) => s,
            });
            end = Some(match end {
                None => r.end_time,
                Some(e) if r.end_time > e => r.end_time,
                Some(e) => e,
            });
        }
    }
    match (start, end) {
        (Some(s), Some(e)) => (e - s).to_std().unwrap_or(Duration::ZERO),
        _ => Duration::ZERO,
    }
}

fn format_header(t: &TestResult) -> String {
    let mut out = String::new();
    if !t.title.is_empty() {
        out.push_str(&format!("Title: {}\n", t.title));
    }
    if let Some(ref meta) = t.meta {
        out.push_str("Meta:\n");
        for (k, v) in meta {
            out.push_str(&format!("    {k}: {}\n", format_meta_val(v)));
        }
    }
    out
}

fn format_meta_val(v: &Value) -> String {
    match v {
        Value::Null => "<nil>".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(format_meta_val).collect();
            format!("[{}]", parts.join(" "))
        }
        Value::Object(m) => {
            let parts: Vec<String> = m
                .iter()
                .map(|(k, val)| format!("{k}:{}", format_meta_val(val)))
                .collect();
            format!("map[{}]", parts.join(" "))
        }
    }
}

pub fn humanize_result(r: &TestResult, compact: bool, include_raw: bool, color: bool) -> String {
    let sep = if compact { " " } else { "\n" };
    match r.result {
        RESULT_SUCCESS => {
            let line = format!(
                "{}: {}: {}: {}: {}",
                r.resource_type,
                r.resource_id,
                r.property,
                r.matcher_result.message,
                pretty_print(&r.matcher_result.expected, false)
            );
            paint_green(&line, color)
        }
        RESULT_FAIL => {
            let body = pretty_print_test_result(r, compact, include_raw);
            let line = format!(
                "{}: {}: {}:{sep}{body}",
                r.resource_type, r.resource_id, r.property
            );
            paint_red(&line, color)
        }
        RESULT_SKIP => {
            let line = format!(
                "{}: {}: {}: skipped",
                r.resource_type, r.resource_id, r.property
            );
            paint_yellow(&line, color)
        }
        _ => format!(
            "{}: {}: {}: unknown",
            r.resource_type, r.resource_id, r.property
        ),
    }
}

fn pretty_print_test_result(t: &TestResult, compact: bool, include_raw: bool) -> String {
    let sep = if compact { " " } else { "\n" };
    let m = &t.matcher_result;
    let mut parts = Vec::new();

    if let Some(ref err) = t.err {
        let formatted_err = if compact {
            let re = Regex::new(r"\s+").expect("valid static regex");
            re.replace_all(err, " ").into_owned()
        } else {
            indent_lines(err)
        };
        parts.push("Error".to_string());
        parts.push(formatted_err);
    } else {
        parts.push("Expected".to_string());
        parts.push(pretty_print(&m.actual, !compact));
        parts.push(m.message.clone());
        parts.push(pretty_print(&m.expected, !compact));
        if !compact
            && let (Some(want), Some(got)) = (m.expected.as_str(), m.actual.as_str())
            && want != got
        {
            parts.push("diff".to_string());
            let d = unified_diff(want, got);
            parts.push(indent_lines(&d));
        }
    }

    if let Some(ref missing) = m.missing_elements
        && !missing.is_null()
    {
        parts.push("the missing elements were".to_string());
        parts.push(pretty_print(missing, !compact));
    }
    if let Some(ref extra) = m.extra_elements
        && !extra.is_null()
    {
        parts.push("the extra elements were".to_string());
        parts.push(pretty_print(extra, !compact));
    }
    if let Some(ref chain) = m.transform_chain
        && !chain.is_empty()
    {
        parts.push("the transform chain was".to_string());
        let chain_val = serde_json::to_value(chain).unwrap_or(Value::Null);
        parts.push(pretty_print(&chain_val, !compact));
        if include_raw {
            parts.push("the raw value was".to_string());
            let raw_val = m.untransformed_value.as_ref().unwrap_or(&Value::Null);
            parts.push(pretty_print(raw_val, !compact));
        }
    }

    parts.join(sep)
}

fn pretty_print(v: &Value, indent: bool) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|e| e.to_string());
    let trimmed = s.trim_end();
    if indent {
        indent_lines(trimmed)
    } else {
        trimmed.to_string()
    }
}

fn indent_lines(text: &str) -> String {
    let trimmed = text.trim_end_matches('\n');
    let mut out = String::new();
    for (i, line) in trimmed.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str("    ");
        out.push_str(line);
    }
    out
}

fn failed_or_skipped_summary(
    mut groups: Vec<Vec<TestResult>>,
    include_raw: bool,
    color: bool,
) -> String {
    if groups.is_empty() {
        return String::new();
    }
    let mut out = String::from("Failures/Skipped:\n\n");
    groups.sort_by(|a, b| a[0].sort_key().cmp(&b[0].sort_key()));
    for g in groups {
        let hdr = format_header(&g[0]);
        if !hdr.is_empty() {
            out.push_str(&hdr);
        }
        for tr in g {
            out.push_str(&humanize_result(&tr, false, include_raw, color));
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

fn summary_text(
    duration: Duration,
    count: usize,
    failed: usize,
    skipped: usize,
    color: bool,
) -> String {
    let mut out = format!("Total Duration: {:.3}s\n", duration.as_secs_f64());
    let counts = format!("Count: {count}, Failed: {failed}, Skipped: {skipped}\n");
    if failed > 0 {
        out.push_str(&paint_red(&counts, color));
    } else {
        out.push_str(&paint_green(&counts, color));
    }
    out
}

fn log_trace_result(msg: &str, tr: &TestResult, with_int: bool) {
    if !enabled(LogLevel::Trace) {
        return;
    }
    if with_int {
        log_msg(
            LogLevel::Trace,
            &format!(
                "{msg}: {} => {} ({} {} {}) [{:.2}] [{}]",
                tr.resource_type,
                tr.resource_id,
                tr.property,
                tr.matcher_result.expected,
                tr.matcher_result.actual,
                tr.duration.as_secs_f64(),
                tr.result
            ),
        );
    } else {
        log_msg(
            LogLevel::Trace,
            &format!(
                "{msg}: {} => {} ({} {} {}) [{:.2}]",
                tr.resource_type,
                tr.resource_id,
                tr.property,
                tr.matcher_result.expected,
                tr.matcher_result.actual,
                tr.duration.as_secs_f64()
            ),
        );
    }
}

// --- Rspecish ---

pub struct Rspecish;

impl Formatter for Rspecish {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let color = cfg.use_color;

        let mut test_count = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        let mut failed_or_skipped = Vec::new();

        for group in groups {
            let mut bad = Vec::new();
            for tr in group {
                match tr.result {
                    RESULT_SUCCESS => {
                        log_trace_result("SUCCESS", &tr, false);
                        let _ = write!(w, "{}", paint_green(".", color));
                    }
                    RESULT_SKIP => {
                        log_trace_result("SKIP", &tr, false);
                        let _ = write!(w, "{}", paint_yellow("S", color));
                        bad.push(tr);
                        skipped += 1;
                    }
                    _ => {
                        log_trace_result("FAIL", &tr, false);
                        let _ = write!(w, "{}", paint_red("F", color));
                        bad.push(tr);
                        failed += 1;
                    }
                }
                test_count += 1;
            }
            if !bad.is_empty() {
                failed_or_skipped.push(bad);
            }
        }

        let _ = write!(w, "\n\n");
        let _ = write!(
            w,
            "{}",
            failed_or_skipped_summary(failed_or_skipped, include_raw, color)
        );
        let sum = summary_text(duration, test_count, failed, skipped, color);
        let _ = write!(w, "{sum}");

        if failed > 0 {
            log_msg(
                LogLevel::Debug,
                &format!("FAIL SUMMARY: {}", sum.replace('\n', " ")),
            );
            1
        } else {
            log_msg(
                LogLevel::Debug,
                &format!("OK SUMMARY: {}", sum.replace('\n', " ")),
            );
            0
        }
    }
}

// --- Documentation ---

pub struct Documentation;

impl Formatter for Documentation {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let color = cfg.use_color;

        let mut test_count = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        let mut failed_or_skipped = Vec::new();

        for group in groups {
            let hdr = format_header(&group[0]);
            if !hdr.is_empty() {
                let _ = write!(w, "{hdr}");
            }
            let mut bad = Vec::new();
            for tr in group {
                let _ = writeln!(w, "{}", humanize_result(&tr, false, include_raw, color));
                match tr.result {
                    RESULT_SUCCESS => {}
                    RESULT_SKIP => {
                        bad.push(tr);
                        skipped += 1;
                    }
                    _ => {
                        bad.push(tr);
                        failed += 1;
                    }
                }
                test_count += 1;
            }
            if !bad.is_empty() {
                failed_or_skipped.push(bad);
            }
        }

        let _ = write!(w, "\n\n");
        let _ = write!(
            w,
            "{}",
            failed_or_skipped_summary(failed_or_skipped, include_raw, color)
        );
        let _ = write!(
            w,
            "{}",
            summary_text(duration, test_count, failed, skipped, color)
        );
        if failed > 0 { 1 } else { 0 }
    }
}

// --- JSON ---

pub struct Json;

impl Formatter for Json {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let pretty = cfg.has_option(FO_PRETTY);
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);

        let mut test_count = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        let mut results_out: Vec<Value> = Vec::new();

        for group in groups {
            for tr in group {
                if tr.result == RESULT_FAIL {
                    failed += 1;
                    log_trace_result("FAIL", &tr, true);
                } else {
                    log_trace_result("SUCCESS", &tr, true);
                }
                if tr.skipped {
                    skipped += 1;
                }
                let mut map = match serde_json::to_value(&tr).unwrap_or(Value::Null) {
                    Value::Object(m) => m,
                    _ => Map::new(),
                };
                map.insert("successful".into(), Value::Bool(tr.result != RESULT_FAIL));
                map.insert(
                    "summary-line".into(),
                    Value::String(humanize_result(&tr, false, include_raw, false)),
                );
                map.insert(
                    "summary-line-compact".into(),
                    Value::String(humanize_result(&tr, true, include_raw, false)),
                );
                map.insert(
                    "duration".into(),
                    Value::from(tr.duration.as_nanos().min(u64::MAX as u128) as u64),
                );
                results_out.push(Value::Object(map));
                test_count += 1;
            }
        }

        let mut summary = Map::new();
        summary.insert("test-count".into(), Value::from(test_count as u64));
        summary.insert("failed-count".into(), Value::from(failed as u64));
        summary.insert("skipped-count".into(), Value::from(skipped as u64));
        summary.insert(
            "total-duration".into(),
            Value::from(duration.as_nanos().min(u64::MAX as u128) as u64),
        );
        summary.insert(
            "summary-line".into(),
            Value::String(format!(
                "Count: {test_count}, Failed: {failed}, Skipped: {skipped}, Duration: {:.3}s",
                duration.as_secs_f64()
            )),
        );

        let mut root = Map::new();
        root.insert(
            "results".into(),
            if results_out.is_empty() {
                Value::Null
            } else {
                Value::Array(results_out)
            },
        );
        root.insert("summary".into(), Value::Object(summary));

        let serialized = if pretty {
            let mut buf = Vec::new();
            let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
            let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
            let _ = serde::Serialize::serialize(&Value::Object(root), &mut ser);
            String::from_utf8(buf).unwrap_or_default()
        } else {
            serde_json::to_string(&Value::Object(root)).unwrap_or_default()
        };

        let _ = writeln!(w, "{serialized}");

        if failed > 0 {
            log_msg(LogLevel::Debug, &format!("FAIL SUMMARY: {serialized}"));
            1
        } else {
            log_msg(LogLevel::Debug, &format!("OK SUMMARY: {serialized}"));
            0
        }
    }
}

// --- Structured ---

pub struct Structured;

impl Formatter for Structured {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);

        #[derive(serde::Serialize)]
        struct StructuredResult {
            #[serde(flatten)]
            inner: TestResult,
            #[serde(rename = "summary-line")]
            summary_line: String,
            #[serde(rename = "summary-line-compact")]
            summary_line_compact: String,
        }

        #[derive(serde::Serialize)]
        struct StructuredSummary {
            #[serde(rename = "test-count")]
            test_count: usize,
            #[serde(rename = "failed-count")]
            failed_count: usize,
            #[serde(rename = "total-duration")]
            total_duration: u64,
        }

        #[derive(serde::Serialize)]
        struct StructuredDoc {
            results: Vec<StructuredResult>,
            summary: StructuredSummary,
            #[serde(rename = "summary-line")]
            summary_line: String,
        }

        let mut items = Vec::new();
        let mut failed = 0usize;
        for group in groups {
            for tr in group {
                if tr.result == RESULT_FAIL {
                    failed += 1;
                }
                let sl = humanize_result(&tr, false, include_raw, cfg.use_color);
                let slc = humanize_result(&tr, true, include_raw, cfg.use_color);
                items.push(StructuredResult {
                    inner: tr,
                    summary_line: sl,
                    summary_line_compact: slc,
                });
            }
        }
        let test_count = items.len();
        let summary_line = format!(
            "Count: {test_count}, Failed: {failed}, Duration: {:.3}s",
            duration.as_secs_f64()
        );
        let doc = StructuredDoc {
            results: items,
            summary: StructuredSummary {
                test_count,
                failed_count: failed,
                total_duration: duration.as_nanos().min(u64::MAX as u128) as u64,
            },
            summary_line,
        };

        let out = if cfg.has_option(FO_PRETTY) {
            serde_json::to_string_pretty(&doc).unwrap_or_default()
        } else {
            serde_json::to_string(&doc).unwrap_or_default()
        };
        let _ = writeln!(w, "{out}");
        // Matches upstream `outputs/structured.go:100`: always returns exit code 0.
        0
    }
}

// --- JUnit ---

pub struct JUnit;

impl Formatter for JUnit {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);
        let timestamp = Local::now().to_rfc3339_opts(SecondsFormat::Secs, false);

        let mut test_count = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        let mut cases = Vec::new();

        for group in groups {
            for tr in group {
                let dur_s = format!("{:.3}", tr.duration.as_secs_f64());
                let mut entry = format!(
                    "<testcase name=\"{} {} {}\" time=\"{dur_s}\">\n",
                    tr.resource_type,
                    xml_escape(&tr.resource_id),
                    tr.property
                );
                let compact = xml_escape(&humanize_result(&tr, true, include_raw, false));
                if tr.result == RESULT_FAIL {
                    entry.push_str(&format!("<system-err>{compact}</system-err>\n"));
                    entry.push_str(&format!("<failure>{compact}</failure>\n</testcase>\n"));
                    failed += 1;
                } else {
                    if tr.result == RESULT_SKIP {
                        entry.push_str("<skipped/>");
                        skipped += 1;
                    }
                    entry.push_str(&format!(
                        "<system-out>{compact}</system-out>\n</testcase>\n"
                    ));
                }
                cases.push(entry);
                test_count += 1;
            }
        }

        let _ = writeln!(w, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        let _ = writeln!(
            w,
            "<testsuite name=\"goss\" errors=\"0\" tests=\"{test_count}\" failures=\"{failed}\" skipped=\"{skipped}\" time=\"{:.3}\" timestamp=\"{timestamp}\">",
            duration.as_secs_f64()
        );
        for c in cases {
            let _ = write!(w, "{c}");
        }
        let _ = writeln!(w, "</testsuite>");
        if failed > 0 { 1 } else { 0 }
    }
}

/// Escapes XML text matching Go `encoding/xml.EscapeText`.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c if !is_valid_xml_char(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

fn is_valid_xml_char(c: char) -> bool {
    let u = c as u32;
    u == 0x09
        || u == 0x0A
        || u == 0x0D
        || (0x20..=0xD7FF).contains(&u)
        || (0xE000..=0xFFFD).contains(&u)
        || (0x10000..=0x10FFFF).contains(&u)
}

// --- Nagios ---

pub struct Nagios;

impl Formatter for Nagios {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let perfdata = cfg.has_option(FO_PERFDATA);
        let verbose = cfg.has_option(FO_VERBOSE);
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));
        let duration = time_span(&groups);

        let mut test_count = 0usize;
        let mut failed = 0usize;
        let mut skipped = 0usize;
        let mut fail_lines = Vec::new();

        for group in groups {
            for tr in group {
                match tr.result {
                    RESULT_FAIL => {
                        if verbose {
                            fail_lines.push(format!(
                                "Fail {} - {}\n",
                                failed + 1,
                                humanize_result(&tr, true, include_raw, cfg.use_color)
                            ));
                        }
                        failed += 1;
                    }
                    RESULT_SKIP => skipped += 1,
                    _ => {}
                }
                test_count += 1;
            }
        }

        let secs = duration.as_secs_f64();
        let status = if failed > 0 { "CRITICAL" } else { "OK" };
        let _ = write!(
            w,
            "GOSS {status} - Count: {test_count}, Failed: {failed}, Skipped: {skipped}, Duration: {secs:.3}s"
        );
        if perfdata {
            let _ = write!(
                w,
                "|total={test_count} failed={failed} skipped={skipped} duration={secs:.3}s"
            );
        }
        let _ = writeln!(w);

        if failed > 0 {
            if verbose {
                for line in fail_lines {
                    let _ = write!(w, "{line}");
                }
            }
            return EXIT_NAGIOS_CRITICAL;
        }
        0
    }
}

// --- TAP ---

pub struct Tap;

impl Formatter for Tap {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let include_raw = !cfg.has_option(FO_EXCLUDE_RAW);
        let groups = maybe_sort(results, cfg.has_option(FO_SORT));

        let mut lines = Vec::new();
        let mut failed = 0usize;
        for group in groups {
            for tr in group {
                let idx = lines.len() + 1;
                let text = humanize_result(&tr, true, include_raw, cfg.use_color);
                match tr.result {
                    RESULT_SUCCESS => lines.push(format!("ok {idx} - {text}\n")),
                    RESULT_SKIP => lines.push(format!("ok {idx} - # SKIP {text}\n")),
                    _ => {
                        lines.push(format!("not ok {idx} - {text}\n"));
                        failed += 1;
                    }
                }
            }
        }

        let _ = writeln!(w, "1..{}", lines.len());
        for line in lines {
            let _ = write!(w, "{line}");
        }
        if failed > 0 { 1 } else { 0 }
    }
}

// --- Silent ---

pub struct Silent;

impl Formatter for Silent {
    fn output(
        &self,
        _w: &mut dyn Write,
        results: Vec<Vec<TestResult>>,
        _cfg: &OutputConfig,
    ) -> i32 {
        let any_fail = results.iter().flatten().any(|tr| tr.result == RESULT_FAIL);
        if any_fail { 1 } else { 0 }
    }
}
