use std::fs;
use std::path::PathBuf;

use regex::Regex;

use goss_rs::engine::ValidateOptions;
use goss_rs::error::SafetyLimits;
use goss_rs::format::ColorMode;

fn sanitize_output(s: &str) -> String {
    let dur_re = Regex::new(r"\d+\.\d{3}s").expect("valid regex");
    let no_dur = dur_re.replace_all(s, "");
    let ws_re = Regex::new(r" +\n").expect("valid regex");
    ws_re
        .replace_all(&no_dur.replace("\r\n", "\n"), "\n")
        .into_owned()
}

#[test]
fn matches_all_upstream_golden_matcher_outputs() {
    let fixtures_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("upstream");

    let mut golden_files: Vec<PathBuf> = fs::read_dir(&fixtures_dir)
        .expect("upstream fixtures directory must exist")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("out_matching_"))
        })
        .collect();
    golden_files.sort();
    assert_eq!(
        golden_files.len(),
        16,
        "expected all 16 upstream golden files in tests/fixtures/upstream"
    );

    let mut mismatches = Vec::new();
    for golden in golden_files {
        let fname = golden.file_name().unwrap().to_str().unwrap();
        let parts: Vec<&str> = fname.split('.').collect();
        assert_eq!(parts.len(), 3, "unexpected golden filename: {fname}");
        let spec_stem = parts[0].strip_prefix("out_").unwrap();
        let want_code: i32 = parts[1].parse().unwrap();
        let out_format = parts[2];
        let spec_path = fixtures_dir.join(format!("{spec_stem}.yaml"));

        let opts = ValidateOptions {
            output_format: out_format.to_string(),
            format_options: vec!["sort".into(), "pretty".into()],
            color: ColorMode::Never,
            max_concurrent: 4,
            limits: SafetyLimits::default(),
            ..Default::default()
        };

        let mut buf = Vec::new();
        let (got_code, err) = goss_rs::validate_file(
            spec_path.to_str().unwrap(),
            "",
            "",
            "ERROR",
            &opts,
            &mut buf,
        );
        assert!(err.is_none(), "{fname}: unexpected error: {err:?}");
        assert_eq!(got_code, want_code, "{fname}: exit code mismatch");

        let got_out = sanitize_output(&String::from_utf8(buf).unwrap());
        let want_raw = fs::read_to_string(&golden).unwrap();
        let want_out = sanitize_output(&want_raw);
        if got_out != want_out {
            let diff = goss_rs::matcher::diff::unified_diff(&want_out, &got_out);
            mismatches.push(format!("=== {fname} ===\n{diff}"));
        }
    }

    assert!(
        mismatches.is_empty(),
        "Golden output mismatches ({}):\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
