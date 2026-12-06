#![no_main]
use libfuzzer_sys::fuzz_target;

use goss_rs::format::{OutputConfig, available_formats, get_formatter};
use goss_rs::resources::{RESULT_FAIL, TestResult};

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let now = chrono::Local::now();
        let groups = vec![vec![TestResult {
            successful: false,
            skipped: false,
            resource_id: s.to_string(),
            resource_type: "Matching".into(),
            property: "matches".into(),
            title: s.to_string(),
            meta: None,
            result: RESULT_FAIL,
            err: Some(s.to_string()),
            matcher_result: Default::default(),
            start_time: now,
            end_time: now,
            duration: std::time::Duration::ZERO,
        }]];
        let cfg = OutputConfig {
            format_options: vec!["sort".into(), "pretty".into(), "verbose".into(), "perfdata".into()],
            use_color: false,
        };
        for name in available_formats() {
            if let Ok(fmt) = get_formatter(name) {
                let mut out = Vec::new();
                let _ = fmt.output(&mut out, groups.clone(), &cfg);
            }
        }
    }
});
