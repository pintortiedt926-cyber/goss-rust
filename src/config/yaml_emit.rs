use serde_yaml_ng::Value;

/// Emits deterministic 4-space indented YAML matching upstream Go `gopkg.in/yaml.v3`.
pub fn emit_yaml(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::Mapping(m) if m.is_empty() => return "{}\n".to_string(),
        Value::Sequence(s) if s.is_empty() => return "[]\n".to_string(),
        _ => {}
    }
    write_value(value, 0, &mut out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn write_value(val: &Value, indent: usize, out: &mut String) {
    match val {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&format_yaml_string(s)),
        Value::Sequence(seq) => {
            if seq.is_empty() {
                out.push_str("[]");
                return;
            }
            let pad = " ".repeat(indent);
            for (i, item) in seq.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                out.push_str(&pad);
                out.push('-');
                match item {
                    Value::Mapping(m) if !m.is_empty() => {
                        out.push(' ');
                        write_mapping_inline_first(m, indent + 2, out);
                    }
                    Value::Sequence(s) if !s.is_empty() => {
                        out.push('\n');
                        write_value(item, indent + 4, out);
                    }
                    _ => {
                        out.push(' ');
                        write_value(item, indent + 4, out);
                    }
                }
            }
        }
        Value::Mapping(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let pad = " ".repeat(indent);
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                out.push_str(&pad);
                write_key(k, out);
                out.push(':');
                match v {
                    Value::Mapping(m) if !m.is_empty() => {
                        out.push('\n');
                        write_value(v, indent + 4, out);
                    }
                    Value::Sequence(s) if !s.is_empty() => {
                        out.push('\n');
                        write_value(v, indent + 4, out);
                    }
                    Value::String(s) if s.contains('\n') => {
                        write_block_string(s, indent + 4, out);
                    }
                    _ => {
                        out.push(' ');
                        write_value(v, indent + 4, out);
                    }
                }
            }
        }
        Value::Tagged(t) => write_value(&t.value, indent, out),
    }
}

fn write_mapping_inline_first(map: &serde_yaml_ng::Mapping, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    for (i, (k, v)) in map.iter().enumerate() {
        if i > 0 {
            out.push('\n');
            out.push_str(&pad);
        }
        write_key(k, out);
        out.push(':');
        match v {
            Value::Mapping(m) if !m.is_empty() => {
                out.push('\n');
                write_value(v, indent + 4, out);
            }
            Value::Sequence(s) if !s.is_empty() => {
                out.push('\n');
                write_value(v, indent + 4, out);
            }
            _ => {
                out.push(' ');
                write_value(v, indent + 4, out);
            }
        }
    }
}

fn write_key(k: &Value, out: &mut String) {
    match k {
        Value::String(s) => out.push_str(&format_yaml_string(s)),
        other => write_value(other, 0, out),
    }
}

fn write_block_string(s: &str, indent: usize, out: &mut String) {
    if s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        out.push(' ');
        out.push_str(&format_yaml_double_quoted(s));
        return;
    }
    let chomp = if s.ends_with("\n\n") {
        "|+"
    } else if s.ends_with('\n') {
        "|"
    } else {
        "|-"
    };
    out.push(' ');
    out.push_str(chomp);
    let pad = " ".repeat(indent);
    let trimmed = s.strip_suffix('\n').unwrap_or(s);
    for line in trimmed.split('\n') {
        out.push('\n');
        if !line.is_empty() {
            out.push_str(&pad);
            out.push_str(line);
        }
    }
}

fn format_yaml_string(s: &str) -> String {
    if s.is_empty() {
        return "\"\"".to_string();
    }
    if needs_quoting(s) {
        if !s.contains('\'') && !s.chars().any(|c| c.is_control()) && !s.contains('\\') {
            return format!("'{s}'");
        }
        return format_yaml_double_quoted(s);
    }
    s.to_string()
}

fn format_yaml_double_quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("{s:?}"))
}

fn needs_quoting(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if s.chars().any(|c| c.is_control() || c == '\u{007f}') {
        return true;
    }
    if s.starts_with([' ', '\t']) || s.ends_with([' ', '\t']) {
        return true;
    }
    if matches!(
        s.as_bytes()[0],
        b'!' | b'&'
            | b'*'
            | b'{'
            | b'}'
            | b'['
            | b']'
            | b','
            | b'#'
            | b'|'
            | b'>'
            | b'\''
            | b'"'
            | b'%'
            | b'@'
            | b'`'
            | b'?'
    ) {
        return true;
    }
    if matches!(s.as_bytes()[0], b'-' | b':')
        && (s.len() == 1 || s.as_bytes()[1].is_ascii_whitespace())
    {
        return true;
    }
    if s.contains(": ") || s.contains(" #") || s.ends_with(':') || s.contains('\t') {
        return true;
    }
    // YAML 1.1 / 1.2 reserved booleans and nulls
    if matches!(
        s.to_ascii_lowercase().as_str(),
        "null"
            | "~"
            | "true"
            | "false"
            | "yes"
            | "no"
            | "on"
            | "off"
            | "y"
            | "n"
            | ".nan"
            | ".inf"
            | "+.inf"
            | "-.inf"
    ) {
        return true;
    }
    // Anything that parses as a number (including octal like "0644" or hex like "0x10")
    if s.parse::<i64>().is_ok()
        || s.parse::<f64>().is_ok()
        || s.starts_with("0x")
        || s.starts_with("0X")
        || s.starts_with("0o")
        || (s.len() > 1 && s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    false
}
