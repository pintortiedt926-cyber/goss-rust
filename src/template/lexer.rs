/// Token produced by the Go `text/template` lexer.
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Text(String),
    LeftDelim,
    RightDelim,
    Pipe,
    Declare, // :=
    Assign,  // =
    Comma,
    LeftParen,
    RightParen,
    Dot,
    Field(String),    // .Foo
    Variable(String), // $ or $foo
    Ident(String),
    Bool(bool),
    Nil,
    Int(i64),
    Float(f64),
    String(String),
    // Keywords
    If,
    Else,
    End,
    Range,
    With,
    Template,
    Define,
    Block,
    Break,
    Continue,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub preceded_by_ws: bool,
}

pub fn lex(input: &str) -> Result<Vec<Token>, String> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut line = 1usize;
    let mut tokens: Vec<Token> = Vec::new();
    let mut trim_next_leading_ws = false;

    while pos < len {
        let Some(rel) = input[pos..].find("{{") else {
            let mut text = &input[pos..];
            if trim_next_leading_ws {
                text = text.trim_start_matches(is_go_space);
            }
            if !text.is_empty() {
                tokens.push(Token {
                    kind: TokenKind::Text(text.to_string()),
                    line,
                    preceded_by_ws: false,
                });
            }
            break;
        };

        let delim_pos = pos + rel;
        let trim_prev = input[delim_pos + 2..].starts_with('-')
            && input[delim_pos + 3..]
                .chars()
                .next()
                .is_some_and(is_go_space);

        let mut text = &input[pos..delim_pos];
        if trim_next_leading_ws {
            text = text.trim_start_matches(is_go_space);
            trim_next_leading_ws = false;
        }
        if trim_prev {
            text = text.trim_end_matches(is_go_space);
        }
        if !text.is_empty() {
            tokens.push(Token {
                kind: TokenKind::Text(text.to_string()),
                line,
                preceded_by_ws: false,
            });
        }
        line += input[pos..delim_pos]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();

        let action_start_line = line;
        pos = delim_pos + 2;
        if trim_prev {
            pos += 1;
        }

        // Skip leading whitespace inside action.
        skip_ws(input, &mut pos, &mut line);

        // Handle comment `/* ... */`
        if input[pos..].starts_with("/*") {
            let Some(end_rel) = input[pos + 2..].find("*/") else {
                return Err(format!(
                    "template: test:{action_start_line}: unclosed comment"
                ));
            };
            let comment_end = pos + 2 + end_rel + 2;
            line += input[pos..comment_end]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            pos = comment_end;
            let had_ws = skip_ws(input, &mut pos, &mut line);
            if had_ws && input[pos..].starts_with("-}}") {
                trim_next_leading_ws = true;
                pos += 3;
            } else if input[pos..].starts_with("}}") {
                pos += 2;
            } else {
                return Err(format!(
                    "template: test:{line}: comment ends before closing delimiter"
                ));
            }
            continue;
        }

        tokens.push(Token {
            kind: TokenKind::LeftDelim,
            line: action_start_line,
            preceded_by_ws: false,
        });

        let mut paren_depth = 0usize;
        let mut closed = false;
        let mut prev_was_ws = true;
        while pos < len {
            let skipped = skip_ws(input, &mut pos, &mut line);
            if skipped {
                prev_was_ws = true;
            }
            if pos >= len {
                break;
            }
            if prev_was_ws && input[pos..].starts_with("-}}") {
                if paren_depth != 0 {
                    return Err(format!("template: test:{line}: unclosed left paren"));
                }
                trim_next_leading_ws = true;
                pos += 3;
                tokens.push(Token {
                    kind: TokenKind::RightDelim,
                    line,
                    preceded_by_ws: prev_was_ws,
                });
                closed = true;
                break;
            }
            if input[pos..].starts_with("}}") {
                if paren_depth != 0 {
                    return Err(format!("template: test:{line}: unclosed left paren"));
                }
                pos += 2;
                tokens.push(Token {
                    kind: TokenKind::RightDelim,
                    line,
                    preceded_by_ws: prev_was_ws,
                });
                closed = true;
                break;
            }

            let b = bytes[pos];
            match b {
                b'|' => {
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::Pipe,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b',' => {
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::Comma,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'(' => {
                    paren_depth += 1;
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::LeftParen,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b')' => {
                    if paren_depth == 0 {
                        return Err(format!("template: test:{line}: unexpected right paren"));
                    }
                    paren_depth -= 1;
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::RightParen,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b':' if input[pos..].starts_with(":=") => {
                    pos += 2;
                    tokens.push(Token {
                        kind: TokenKind::Declare,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'=' => {
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::Assign,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'"' => {
                    let s = scan_quoted_string(input, &mut pos, &mut line)?;
                    tokens.push(Token {
                        kind: TokenKind::String(s),
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'`' => {
                    let s = scan_raw_string(input, &mut pos, &mut line)?;
                    tokens.push(Token {
                        kind: TokenKind::String(s),
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'\'' => {
                    let ch = scan_char_literal(input, &mut pos, &mut line)?;
                    tokens.push(Token {
                        kind: TokenKind::Int(i64::from(ch as u32)),
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'$' => {
                    let start = pos;
                    pos += 1;
                    while pos < len && is_ident_continue(input[pos..].chars().next().unwrap()) {
                        pos += input[pos..].chars().next().unwrap().len_utf8();
                    }
                    tokens.push(Token {
                        kind: TokenKind::Variable(input[start..pos].to_string()),
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'.' => {
                    let next = input[pos + 1..].chars().next();
                    if let Some(c) = next {
                        if c.is_ascii_digit() {
                            let tok = scan_number(input, &mut pos, line)?;
                            tokens.push(Token {
                                kind: tok,
                                line,
                                preceded_by_ws: prev_was_ws,
                            });
                            prev_was_ws = false;
                            continue;
                        }
                        if is_ident_start(c) {
                            pos += 1;
                            let start = pos;
                            while pos < len {
                                let ch = input[pos..].chars().next().unwrap();
                                if is_ident_continue(ch) {
                                    pos += ch.len_utf8();
                                } else {
                                    break;
                                }
                            }
                            tokens.push(Token {
                                kind: TokenKind::Field(input[start..pos].to_string()),
                                line,
                                preceded_by_ws: prev_was_ws,
                            });
                            prev_was_ws = false;
                            continue;
                        }
                    }
                    pos += 1;
                    tokens.push(Token {
                        kind: TokenKind::Dot,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'0'..=b'9' => {
                    let tok = scan_number(input, &mut pos, line)?;
                    tokens.push(Token {
                        kind: tok,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                b'+' | b'-'
                    if input[pos + 1..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit() || c == '.') =>
                {
                    let tok = scan_number(input, &mut pos, line)?;
                    tokens.push(Token {
                        kind: tok,
                        line,
                        preceded_by_ws: prev_was_ws,
                    });
                    prev_was_ws = false;
                }
                _ => {
                    let ch = input[pos..].chars().next().unwrap();
                    if is_ident_start(ch) {
                        let start = pos;
                        while pos < len {
                            let c = input[pos..].chars().next().unwrap();
                            if is_ident_continue(c) {
                                pos += c.len_utf8();
                            } else {
                                break;
                            }
                        }
                        let word = &input[start..pos];
                        let kind = match word {
                            "if" => TokenKind::If,
                            "else" => TokenKind::Else,
                            "end" => TokenKind::End,
                            "range" => TokenKind::Range,
                            "with" => TokenKind::With,
                            "template" => TokenKind::Template,
                            "define" => TokenKind::Define,
                            "block" => TokenKind::Block,
                            "break" => TokenKind::Break,
                            "continue" => TokenKind::Continue,
                            "true" => TokenKind::Bool(true),
                            "false" => TokenKind::Bool(false),
                            "nil" => TokenKind::Nil,
                            _ => TokenKind::Ident(word.to_string()),
                        };
                        tokens.push(Token {
                            kind,
                            line,
                            preceded_by_ws: prev_was_ws,
                        });
                        prev_was_ws = false;
                    } else {
                        return Err(format!(
                            "template: test:{line}: unrecognized character in action: {ch:?}"
                        ));
                    }
                }
            }
        }
        if !closed {
            return Err(format!(
                "template: test:{action_start_line}: unclosed action"
            ));
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        preceded_by_ws: false,
    });
    Ok(tokens)
}

fn is_go_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn skip_ws(input: &str, pos: &mut usize, line: &mut usize) -> bool {
    let start = *pos;
    while *pos < input.len() {
        let ch = input[*pos..].chars().next().unwrap();
        if is_go_space(ch) {
            if ch == '\n' {
                *line += 1;
            }
            *pos += ch.len_utf8();
        } else {
            break;
        }
    }
    *pos > start
}

fn scan_raw_string(input: &str, pos: &mut usize, line: &mut usize) -> Result<String, String> {
    let start_line = *line;
    *pos += 1; // opening `
    let start = *pos;
    while *pos < input.len() {
        let b = input.as_bytes()[*pos];
        if b == b'`' {
            let s = input[start..*pos].replace('\r', "");
            *pos += 1;
            return Ok(s);
        }
        if b == b'\n' {
            *line += 1;
        }
        *pos += 1;
    }
    Err(format!(
        "template: test:{start_line}: unterminated raw quoted string"
    ))
}

fn scan_quoted_string(input: &str, pos: &mut usize, line: &mut usize) -> Result<String, String> {
    let start_line = *line;
    *pos += 1; // opening "
    let mut out = String::new();
    while *pos < input.len() {
        let ch = input[*pos..].chars().next().unwrap();
        if ch == '"' {
            *pos += 1;
            return Ok(out);
        }
        if ch == '\n' {
            return Err(format!(
                "template: test:{start_line}: unterminated quoted string"
            ));
        }
        if ch == '\\' {
            *pos += 1;
            let esc = scan_escape(input, pos, start_line)?;
            out.push(esc);
        } else {
            out.push(ch);
            *pos += ch.len_utf8();
        }
    }
    Err(format!(
        "template: test:{start_line}: unterminated quoted string"
    ))
}

fn scan_char_literal(input: &str, pos: &mut usize, line: &mut usize) -> Result<char, String> {
    let start_line = *line;
    *pos += 1; // opening '
    if *pos >= input.len() {
        return Err(format!(
            "template: test:{start_line}: unterminated character constant"
        ));
    }
    let ch = input[*pos..].chars().next().unwrap();
    let result = if ch == '\\' {
        *pos += 1;
        scan_escape(input, pos, start_line)?
    } else if ch == '\'' || ch == '\n' {
        return Err(format!(
            "template: test:{start_line}: illegal character literal"
        ));
    } else {
        *pos += ch.len_utf8();
        ch
    };
    if !input[*pos..].starts_with('\'') {
        return Err(format!(
            "template: test:{start_line}: unterminated character constant"
        ));
    }
    *pos += 1;
    Ok(result)
}

fn scan_escape(input: &str, pos: &mut usize, line: usize) -> Result<char, String> {
    if *pos >= input.len() {
        return Err(format!("template: test:{line}: unterminated escape"));
    }
    let ch = input[*pos..].chars().next().unwrap();
    *pos += ch.len_utf8();
    match ch {
        'a' => Ok('\x07'),
        'b' => Ok('\x08'),
        'f' => Ok('\x0c'),
        'n' => Ok('\n'),
        'r' => Ok('\r'),
        't' => Ok('\t'),
        'v' => Ok('\x0b'),
        '\\' => Ok('\\'),
        '"' => Ok('"'),
        '\'' => Ok('\''),
        'x' => scan_hex_char(input, pos, 2, line),
        'u' => scan_hex_char(input, pos, 4, line),
        'U' => scan_hex_char(input, pos, 8, line),
        '0'..='7' => {
            let mut val = (ch as u32) - ('0' as u32);
            for _ in 0..2 {
                if let Some(d) = input[*pos..].chars().next()
                    && ('0'..='7').contains(&d)
                {
                    val = val * 8 + ((d as u32) - ('0' as u32));
                    *pos += 1;
                } else {
                    return Err(format!("template: test:{line}: invalid octal escape"));
                }
            }
            char::from_u32(val).ok_or_else(|| format!("template: test:{line}: invalid char escape"))
        }
        _ => Err(format!(
            "template: test:{line}: unknown escape sequence \\{ch}"
        )),
    }
}

fn scan_hex_char(input: &str, pos: &mut usize, count: usize, line: usize) -> Result<char, String> {
    if *pos + count > input.len() {
        return Err(format!("template: test:{line}: invalid hex escape"));
    }
    let hex = &input[*pos..*pos + count];
    let val = u32::from_str_radix(hex, 16)
        .map_err(|_| format!("template: test:{line}: invalid hex escape {hex:?}"))?;
    *pos += count;
    char::from_u32(val).ok_or_else(|| format!("template: test:{line}: invalid unicode scalar"))
}

fn scan_number(input: &str, pos: &mut usize, line: usize) -> Result<TokenKind, String> {
    let start = *pos;
    let bytes = input.as_bytes();
    if bytes[*pos] == b'+' || bytes[*pos] == b'-' {
        *pos += 1;
    }
    while *pos < bytes.len() {
        let b = bytes[*pos];
        if b.is_ascii_alphanumeric() || b == b'.' || b == b'_' {
            if matches!(b, b'e' | b'E' | b'p' | b'P')
                && *pos + 1 < bytes.len()
                && matches!(bytes[*pos + 1], b'+' | b'-')
            {
                *pos += 2;
                continue;
            }
            *pos += 1;
        } else {
            break;
        }
    }
    let raw = &input[start..*pos];
    let clean = raw.replace('_', "");
    let (neg, body) = if let Some(r) = clean.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = clean.strip_prefix('+') {
        (false, r)
    } else {
        (false, clean.as_str())
    };

    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        let v = i64::from_str_radix(hex, 16)
            .map_err(|_| format!("template: test:{line}: bad number syntax: {raw:?}"))?;
        return Ok(TokenKind::Int(if neg { -v } else { v }));
    }
    if let Some(oct) = body.strip_prefix("0o").or_else(|| body.strip_prefix("0O")) {
        let v = i64::from_str_radix(oct, 8)
            .map_err(|_| format!("template: test:{line}: bad number syntax: {raw:?}"))?;
        return Ok(TokenKind::Int(if neg { -v } else { v }));
    }
    if let Some(bin) = body.strip_prefix("0b").or_else(|| body.strip_prefix("0B")) {
        let v = i64::from_str_radix(bin, 2)
            .map_err(|_| format!("template: test:{line}: bad number syntax: {raw:?}"))?;
        return Ok(TokenKind::Int(if neg { -v } else { v }));
    }
    if !body.contains(['.', 'e', 'E']) {
        if body.len() > 1
            && body.starts_with('0')
            && body.bytes().all(|b| (b'0'..=b'7').contains(&b))
        {
            let v = i64::from_str_radix(body, 8)
                .map_err(|_| format!("template: test:{line}: bad number syntax: {raw:?}"))?;
            return Ok(TokenKind::Int(if neg { -v } else { v }));
        }
        if let Ok(v) = clean.parse::<i64>() {
            return Ok(TokenKind::Int(v));
        }
    }
    if let Ok(f) = clean.parse::<f64>() {
        return Ok(TokenKind::Float(f));
    }
    Err(format!("template: test:{line}: bad number syntax: {raw:?}"))
}
