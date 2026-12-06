use crate::template::value::{TmplValue, format_go_float};

/// Go `fmt.Sprintf`-compatible formatter for template `printf`.
pub fn go_sprintf(fmt_str: &str, args: &[TmplValue]) -> String {
    let chars: Vec<char> = fmt_str.chars().collect();
    let mut out = String::with_capacity(fmt_str.len());
    let mut i = 0usize;
    let mut arg_idx = 0usize;

    while i < chars.len() {
        if chars[i] != '%' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            out.push_str("%!(NOVERB)");
            break;
        }
        if chars[i] == '%' {
            out.push('%');
            i += 1;
            continue;
        }

        let mut flag_plus = false;
        let mut flag_minus = false;
        let mut flag_zero = false;
        let mut flag_space = false;
        let mut flag_sharp = false;

        while i < chars.len() {
            match chars[i] {
                '+' => flag_plus = true,
                '-' => flag_minus = true,
                '0' => flag_zero = true,
                ' ' => flag_space = true,
                '#' => flag_sharp = true,
                _ => break,
            }
            i += 1;
        }

        // Optional explicit argument index `[n]`
        if let Some(explicit) = parse_arg_index(&chars, &mut i) {
            arg_idx = explicit;
        }

        let width = parse_width_or_prec(&chars, &mut i, args, &mut arg_idx);
        let prec = if i < chars.len() && chars[i] == '.' {
            i += 1;
            Some(parse_width_or_prec(&chars, &mut i, args, &mut arg_idx).unwrap_or(0))
        } else {
            None
        };

        if let Some(explicit) = parse_arg_index(&chars, &mut i) {
            arg_idx = explicit;
        }

        if i >= chars.len() {
            out.push_str("%!(NOVERB)");
            break;
        }
        let verb = chars[i];
        i += 1;

        let Some(val) = args.get(arg_idx) else {
            out.push_str(&format!("%!{verb}(MISSING)"));
            continue;
        };
        arg_idx += 1;

        let formatted = match verb {
            'v' => {
                if flag_sharp {
                    val.go_syntax()
                } else {
                    val.go_sprint_inner()
                }
            }
            'T' => val.type_of().to_string(),
            't' => match val {
                TmplValue::Bool(b) => b.to_string(),
                _ => format!("%!t({}={})", val.type_of(), val.go_sprint_inner()),
            },
            's' => {
                let s = val.go_sprint_inner();
                match prec {
                    Some(p) => s.chars().take(p).collect(),
                    None => s,
                }
            }
            'q' => format!("{:?}", val.go_sprint_inner()),
            'd' => match val.as_i64() {
                Some(n) => format_signed(n, flag_plus, flag_space, flag_zero, flag_minus, width),
                None => format!("%!d({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'b' => match val.as_i64() {
                Some(n) => format_radix(n, 2, false, flag_sharp, "0b"),
                None => format!("%!b({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'o' => match val.as_i64() {
                Some(n) => format_radix(n, 8, false, flag_sharp, "0"),
                None => format!("%!o({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'O' => match val.as_i64() {
                Some(n) => format_radix(n, 8, false, true, "0o"),
                None => format!("%!O({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'x' | 'X' => {
                let upper = verb == 'X';
                match val {
                    TmplValue::String(s) => s
                        .as_bytes()
                        .iter()
                        .map(|b| {
                            if upper {
                                format!("{b:02X}")
                            } else {
                                format!("{b:02x}")
                            }
                        })
                        .collect(),
                    _ => match val.as_i64() {
                        Some(n) => {
                            format_radix(n, 16, upper, flag_sharp, if upper { "0X" } else { "0x" })
                        }
                        None => format!("%!{verb}({}={})", val.type_of(), val.go_sprint_inner()),
                    },
                }
            }
            'c' => match val
                .as_i64()
                .and_then(|n| u32::try_from(n).ok())
                .and_then(char::from_u32)
            {
                Some(c) => c.to_string(),
                None => "\u{FFFD}".into(),
            },
            'f' | 'F' => match val.as_f64() {
                Some(f) => {
                    let p = prec.unwrap_or(6);
                    let sign = if f < 0.0 {
                        ""
                    } else if flag_plus {
                        "+"
                    } else if flag_space {
                        " "
                    } else {
                        ""
                    };
                    format!("{sign}{f:.p$}")
                }
                None => format!("%!{verb}({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'e' | 'E' => match val.as_f64() {
                Some(f) => {
                    let p = prec.unwrap_or(6);
                    if verb == 'E' {
                        format!("{f:.p$E}")
                    } else {
                        format!("{f:.p$e}")
                    }
                }
                None => format!("%!{verb}({}={})", val.type_of(), val.go_sprint_inner()),
            },
            'g' | 'G' => match val.as_f64() {
                Some(f) => match prec {
                    Some(p) => {
                        let s = format!("{f:.p$}");
                        if s.contains('.') {
                            s.trim_end_matches('0').trim_end_matches('.').to_string()
                        } else {
                            s
                        }
                    }
                    None => {
                        let s = format_go_float(f);
                        if verb == 'G' { s.to_uppercase() } else { s }
                    }
                },
                None => format!("%!{verb}({}={})", val.type_of(), val.go_sprint_inner()),
            },
            _ => format!("%!{verb}({}={})", val.type_of(), val.go_sprint_inner()),
        };

        if verb == 'd' && val.as_i64().is_some() {
            out.push_str(&formatted);
        } else if let Some(w) = width {
            let len = formatted.chars().count();
            if len < w {
                let pad_char = if flag_zero
                    && !flag_minus
                    && matches!(
                        verb,
                        'b' | 'o' | 'x' | 'X' | 'f' | 'F' | 'e' | 'E' | 'g' | 'G'
                    ) {
                    '0'
                } else {
                    ' '
                };
                let pad: String = std::iter::repeat_n(pad_char, w - len).collect();
                if flag_minus {
                    out.push_str(&formatted);
                    out.push_str(&pad);
                } else {
                    out.push_str(&pad);
                    out.push_str(&formatted);
                }
            } else {
                out.push_str(&formatted);
            }
        } else {
            out.push_str(&formatted);
        }
    }

    if arg_idx < args.len() {
        for extra in &args[arg_idx..] {
            out.push_str(&format!(
                "%!(EXTRA {}={})",
                extra.type_of(),
                extra.go_sprint_inner()
            ));
        }
    }

    out
}

fn parse_arg_index(chars: &[char], i: &mut usize) -> Option<usize> {
    if *i >= chars.len() || chars[*i] != '[' {
        return None;
    }
    let save = *i;
    *i += 1;
    let start = *i;
    while *i < chars.len() && chars[*i].is_ascii_digit() {
        *i += 1;
    }
    if *i < chars.len() && chars[*i] == ']' && *i > start {
        let num_s: String = chars[start..*i].iter().collect();
        if let Ok(n) = num_s.parse::<usize>()
            && n >= 1
        {
            *i += 1;
            return Some(n - 1);
        }
    }
    *i = save;
    None
}

fn parse_width_or_prec(
    chars: &[char],
    i: &mut usize,
    args: &[TmplValue],
    arg_idx: &mut usize,
) -> Option<usize> {
    if *i < chars.len() && chars[*i] == '*' {
        *i += 1;
        let v = args.get(*arg_idx).and_then(TmplValue::as_i64).unwrap_or(0);
        *arg_idx += 1;
        return Some(v.max(0) as usize);
    }
    let start = *i;
    while *i < chars.len() && chars[*i].is_ascii_digit() {
        *i += 1;
    }
    if *i > start {
        let s: String = chars[start..*i].iter().collect();
        s.parse::<usize>().ok()
    } else {
        None
    }
}

fn format_signed(
    n: i64,
    plus: bool,
    space: bool,
    zero: bool,
    minus: bool,
    width: Option<usize>,
) -> String {
    let sign = if n < 0 {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let digits = n.unsigned_abs().to_string();
    let total = sign.len() + digits.len();
    match width {
        Some(w) if total < w => {
            let pad_len = w - total;
            if minus {
                format!("{sign}{digits}{}", " ".repeat(pad_len))
            } else if zero {
                format!("{sign}{}{digits}", "0".repeat(pad_len))
            } else {
                format!("{}{sign}{digits}", " ".repeat(pad_len))
            }
        }
        _ => format!("{sign}{digits}"),
    }
}

fn format_radix(n: i64, radix: u32, upper: bool, sharp: bool, prefix: &str) -> String {
    let sign = if n < 0 { "-" } else { "" };
    let abs = n.unsigned_abs();
    let body = match radix {
        2 => format!("{abs:b}"),
        8 => format!("{abs:o}"),
        16 if upper => format!("{abs:X}"),
        16 => format!("{abs:x}"),
        _ => abs.to_string(),
    };
    let pref = if sharp && (abs != 0 || prefix == "0o") {
        prefix
    } else {
        ""
    };
    format!("{sign}{pref}{body}")
}
