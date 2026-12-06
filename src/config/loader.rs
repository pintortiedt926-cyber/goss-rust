use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config::vars::load_vars;
use crate::config::{GossConfig, StoreFormat, marshal_value, read_file_bounded};
use crate::error::{GossError, Result, SafetyLimits};
use crate::template::TemplateFilter;

/// Loads, renders templates, recursively resolves `gossfile` imports, and validates
/// that at least one test resource exists (matching `validate.go:getGossConfig`).
pub fn load_goss_config(
    spec_file: &str,
    vars_file: &str,
    vars_inline: &str,
    debug: bool,
    limits: &SafetyLimits,
) -> Result<(GossConfig, StoreFormat)> {
    let vars = load_vars(vars_file, vars_inline, limits)?;
    let filter = TemplateFilter::new(vars, *limits);

    let (root_cfg, out_format, base_dir, source_label) = if spec_file == "-" {
        let mut buf = Vec::new();
        std::io::stdin()
            .take((limits.max_config_file_bytes + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| GossError::File(format!("reading stdin: {e}")))?;
        if buf.len() > limits.max_config_file_bytes {
            return Err(GossError::FileTooLarge {
                path: "STDIN".into(),
                limit: limits.max_config_file_bytes,
            });
        }
        let raw = String::from_utf8_lossy(&buf).into_owned();
        let rendered = apply_template(&filter, &raw, debug)?;
        let fmt = StoreFormat::from_data(&rendered, limits)?;
        let cfg = GossConfig::parse(&rendered, fmt, limits)?;
        (cfg, fmt, PathBuf::from("."), "STDIN".to_string())
    } else {
        let fmt = StoreFormat::from_filename(spec_file)?;
        let raw = read_file_bounded(spec_file, limits.max_config_file_bytes)?;
        let rendered = apply_template(&filter, &raw, debug)?;
        let cfg = GossConfig::parse(&rendered, fmt, limits)?;
        let dir = Path::new(spec_file)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        (cfg, fmt, dir, spec_file.to_string())
    };

    let mut total_imports = 0usize;
    let merged = merge_imports(
        root_cfg,
        0,
        &base_dir,
        out_format,
        &filter,
        debug,
        limits,
        &mut total_imports,
    )?;

    if merged.test_resource_count() == 0 {
        return Err(GossError::NoTests(source_label));
    }

    Ok((merged, out_format))
}

/// Renders templates and recursive `gossfile` imports and returns serialized YAML/JSON
/// (matching `store.go:RenderJSON`; allows 0 tests just like upstream `render`).
pub fn render_goss_config(
    spec_file: &str,
    vars_file: &str,
    vars_inline: &str,
    debug: bool,
    limits: &SafetyLimits,
) -> Result<String> {
    let vars = load_vars(vars_file, vars_inline, limits)?;
    let filter = TemplateFilter::new(vars, *limits);
    let out_format = StoreFormat::from_filename(spec_file)?;

    let raw = read_file_bounded(spec_file, limits.max_config_file_bytes)?;
    let rendered = apply_template(&filter, &raw, debug)?;
    let root_cfg = GossConfig::parse(&rendered, out_format, limits)?;
    let base_dir = Path::new(spec_file)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    let mut total_imports = 0usize;
    let merged = merge_imports(
        root_cfg,
        0,
        &base_dir,
        out_format,
        &filter,
        debug,
        limits,
        &mut total_imports,
    )?;

    marshal_value(&merged, out_format)
}

/// Reads an existing gossfile WITHOUT executing templates (used by `add` and `autoadd`,
/// matching upstream `add.go:28`).
pub fn load_raw_config(
    spec_file: &str,
    limits: &SafetyLimits,
) -> Result<(GossConfig, StoreFormat)> {
    let fmt = StoreFormat::from_filename(spec_file)?;
    if !Path::new(spec_file).exists() {
        return Ok((GossConfig::default(), fmt));
    }
    let raw = read_file_bounded(spec_file, limits.max_config_file_bytes)?;
    let cfg = GossConfig::parse(&raw, fmt, limits)?;
    Ok((cfg, fmt))
}

fn apply_template(filter: &TemplateFilter, raw: &str, debug: bool) -> Result<String> {
    let rendered = filter.render(raw)?;
    if debug {
        println!("DEBUG: file after text/template render");
        println!("{rendered}");
    }
    Ok(rendered)
}

#[allow(clippy::too_many_arguments)]
fn merge_imports(
    goss_config: GossConfig,
    depth: usize,
    base_dir: &Path,
    format: StoreFormat,
    filter: &TemplateFilter,
    debug: bool,
    limits: &SafetyLimits,
    total_imports: &mut usize,
) -> Result<GossConfig> {
    let next_depth = depth + 1;
    if next_depth >= limits.max_import_depth {
        return Err(GossError::MaxDepth(limits.max_import_depth));
    }

    let imports = goss_config.gossfiles.clone();
    let mut ret = GossConfig::default();
    ret.merge(goss_config);

    // `BTreeMap` already iterates keys in sorted lexicographical order (matches `sort.Strings(keys)`).
    for (_key, g) in imports {
        if g.skip {
            continue;
        }
        let target = g.effective_file();
        let fpath = if Path::new(target).is_absolute() || target.starts_with('/') {
            PathBuf::from(target)
        } else {
            base_dir.join(target)
        };
        let pattern = fpath.to_string_lossy().into_owned();

        let paths_iter = glob::glob(&pattern).map_err(|e| GossError::GlobPattern(e.to_string()))?;
        let mut matches: Vec<PathBuf> = Vec::new();
        for item in paths_iter {
            let p = item.map_err(|e| GossError::GlobPattern(e.to_string()))?;
            matches.push(p);
            if matches.len() > limits.max_glob_matches {
                return Err(GossError::GlobLimit(limits.max_glob_matches));
            }
        }
        if matches.is_empty() {
            return Err(GossError::GlobNoMatch(pattern));
        }
        matches.sort();

        for m in matches {
            *total_imports += 1;
            if *total_imports > limits.max_total_imports {
                return Err(GossError::MaxImports(limits.max_total_imports));
            }
            let m_str = m.to_string_lossy().into_owned();
            let raw = read_file_bounded(&m_str, limits.max_config_file_bytes).map_err(|e| {
                GossError::Other(format!("could not read json data in {m_str}: {e}"))
            })?;
            let rendered = apply_template(filter, &raw, debug).map_err(|e| {
                GossError::Other(format!("could not read json data in {m_str}: {e}"))
            })?;
            let child_fmt = StoreFormat::from_filename(&m_str).unwrap_or(format);
            let child_cfg = GossConfig::parse(&rendered, child_fmt, limits).map_err(|e| {
                GossError::Other(format!("could not read json data in {m_str}: {e}"))
            })?;
            let child_dir = m
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let merged_child = merge_imports(
                child_cfg,
                next_depth,
                child_dir,
                format,
                filter,
                debug,
                limits,
                total_imports,
            )?;
            ret.merge(merged_child);
        }
    }

    Ok(ret)
}
