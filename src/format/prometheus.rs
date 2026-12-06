use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local};

use crate::format::{FO_VERBOSE, Formatter, OutputConfig};
use crate::resources::{OUTCOME_FAIL, OUTCOME_PASS, OUTCOME_SKIP, OUTCOME_UNKNOWN, TestResult};

#[derive(Debug, Default)]
struct PromState {
    initialized: bool,
    verbose: bool,
    /// Key: (outcome, resource_id_opt, type)
    test_outcomes: BTreeMap<(String, Option<String>, String), f64>,
    test_durations: BTreeMap<(String, Option<String>, String), f64>,
    /// Key: outcome
    run_outcomes: BTreeMap<String, f64>,
    run_durations: BTreeMap<String, f64>,
}

/// Thread-safe Prometheus text exposition (0.0.4) counter registry matching `outputs/prometheus.go`.
#[derive(Debug, Default)]
pub struct PrometheusRegistry {
    state: Mutex<PromState>,
}

impl PrometheusRegistry {
    pub fn new() -> Self {
        Self::default()
    }
}

pub struct Prometheus {
    pub registry: Arc<PrometheusRegistry>,
}

impl Formatter for Prometheus {
    fn output(&self, w: &mut dyn Write, results: Vec<Vec<TestResult>>, cfg: &OutputConfig) -> i32 {
        let req_verbose = cfg.has_option(FO_VERBOSE);
        let mut st = self
            .registry
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !st.initialized {
            st.initialized = true;
            st.verbose = req_verbose;
        }
        let verbose = st.verbose;

        let mut overall_outcome = OUTCOME_UNKNOWN;
        let mut seen_any = false;
        let mut start_time: Option<DateTime<Local>> = None;

        for group in results {
            for tr in group {
                start_time = Some(match start_time {
                    None => tr.start_time,
                    Some(s) if tr.start_time < s => tr.start_time,
                    Some(s) => s,
                });
                let res_type = tr.resource_type.to_ascii_lowercase();
                let outcome = tr.to_outcome().to_string();
                let res_id = if verbose {
                    Some(tr.resource_id.clone())
                } else {
                    None
                };
                let key = (outcome.clone(), res_id, res_type);
                *st.test_outcomes.entry(key.clone()).or_insert(0.0) += 1.0;
                *st.test_durations.entry(key).or_insert(0.0) += tr.duration.as_millis() as f64;

                if !seen_any || can_change_overall_outcome(overall_outcome, tr.to_outcome()) {
                    overall_outcome = tr.to_outcome();
                    seen_any = true;
                }
            }
        }

        let elapsed_ms = start_time
            .map(|s| (Local::now() - s).num_milliseconds().max(0) as f64)
            .unwrap_or(0.0);
        *st.run_outcomes
            .entry(overall_outcome.to_string())
            .or_insert(0.0) += 1.0;
        *st.run_durations
            .entry(overall_outcome.to_string())
            .or_insert(0.0) += elapsed_ms;

        // Prometheus Gather() sorts metric families alphabetically.
        if !st.test_durations.is_empty() {
            let _ = writeln!(
                w,
                "# HELP goss_tests_outcomes_duration_milliseconds The duration of tests from this run. Note; tests run concurrently."
            );
            let _ = writeln!(
                w,
                "# TYPE goss_tests_outcomes_duration_milliseconds counter"
            );
            for ((outcome, res_id, res_type), val) in &st.test_durations {
                write_test_metric(
                    w,
                    "goss_tests_outcomes_duration_milliseconds",
                    outcome,
                    res_id.as_deref(),
                    res_type,
                    *val,
                );
            }
        }

        if !st.test_outcomes.is_empty() {
            let _ = writeln!(
                w,
                "# HELP goss_tests_outcomes_total The number of test-outcomes from this run."
            );
            let _ = writeln!(w, "# TYPE goss_tests_outcomes_total counter");
            for ((outcome, res_id, res_type), val) in &st.test_outcomes {
                write_test_metric(
                    w,
                    "goss_tests_outcomes_total",
                    outcome,
                    res_id.as_deref(),
                    res_type,
                    *val,
                );
            }
        }

        if !st.run_durations.is_empty() {
            let _ = writeln!(
                w,
                "# HELP goss_tests_run_duration_milliseconds The end-to-end duration of this run."
            );
            let _ = writeln!(w, "# TYPE goss_tests_run_duration_milliseconds counter");
            for (outcome, val) in &st.run_durations {
                let _ = writeln!(
                    w,
                    "goss_tests_run_duration_milliseconds{{outcome=\"{}\"}} {}",
                    escape_label(outcome),
                    format_prom_float(*val)
                );
            }
        }

        if !st.run_outcomes.is_empty() {
            let _ = writeln!(
                w,
                "# HELP goss_tests_run_outcomes_total The outcomes of this run as a whole."
            );
            let _ = writeln!(w, "# TYPE goss_tests_run_outcomes_total counter");
            for (outcome, val) in &st.run_outcomes {
                let _ = writeln!(
                    w,
                    "goss_tests_run_outcomes_total{{outcome=\"{}\"}} {}",
                    escape_label(outcome),
                    format_prom_float(*val)
                );
            }
        }

        0
    }
}

fn write_test_metric(
    w: &mut dyn Write,
    name: &str,
    outcome: &str,
    res_id: Option<&str>,
    res_type: &str,
    val: f64,
) {
    match res_id {
        Some(id) => {
            let _ = writeln!(
                w,
                "{name}{{outcome=\"{}\",resource_id=\"{}\",type=\"{}\"}} {}",
                escape_label(outcome),
                escape_label(id),
                escape_label(res_type),
                format_prom_float(val)
            );
        }
        None => {
            let _ = writeln!(
                w,
                "{name}{{outcome=\"{}\",type=\"{}\"}} {}",
                escape_label(outcome),
                escape_label(res_type),
                format_prom_float(val)
            );
        }
    }
}

fn can_change_overall_outcome(current: &str, result: &str) -> bool {
    match current {
        OUTCOME_SKIP => true,
        OUTCOME_FAIL => false,
        OUTCOME_PASS => result != OUTCOME_SKIP,
        _ => result == OUTCOME_FAIL,
    }
}

pub fn escape_label(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out
}

fn format_prom_float(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}
