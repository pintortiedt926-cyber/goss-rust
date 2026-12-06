#![no_main]
use std::collections::BTreeMap;
use libfuzzer_sys::fuzz_target;

use goss_rs::error::SafetyLimits;
use goss_rs::template::TemplateFilter;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let limits = SafetyLimits {
            max_template_iterations: 500,
            max_template_depth: 12,
            ..Default::default()
        };
        let filter = TemplateFilter::new(BTreeMap::new(), limits);
        let _ = filter.render(s);
    }
});
