#![no_main]
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

use goss_rs::matcher::{ActualValue, build_matcher, evaluate_expectation, gjson};

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = gjson::get(s, "@this");
        if let Ok(v) = serde_json::from_str::<Value>(s) {
            let _ = build_matcher(&v);
            let _ = evaluate_expectation(&v, ActualValue::from_string(s.to_string()), 4096);
        }
    }
});
