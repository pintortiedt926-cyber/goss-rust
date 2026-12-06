use std::collections::HashMap;

use crate::template::lexer::{Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParsedTemplates {
    pub root: Vec<Node>,
    pub named: HashMap<String, Vec<Node>>,
}

#[derive(Debug, Clone)]
pub enum Node {
    Text(String),
    Action(Pipeline),
    If {
        pipe: Pipeline,
        then_branch: Vec<Node>,
        else_branch: Vec<Node>,
    },
    With {
        pipe: Pipeline,
        then_branch: Vec<Node>,
        else_branch: Vec<Node>,
    },
    Range {
        pipe: Pipeline,
        body: Vec<Node>,
        else_branch: Vec<Node>,
    },
    Template {
        name: String,
        pipe: Option<Pipeline>,
    },
    Break,
    Continue,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    pub decls: Vec<String>,
    pub is_assign: bool,
    pub cmds: Vec<Command>,
}

#[derive(Debug, Clone)]
pub struct Command {
    pub args: Vec<Expr>,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Dot,
    FieldChain(Vec<String>),
    Variable {
        name: String,
        fields: Vec<String>,
    },
    Ident(String),
    Bool(bool),
    Nil,
    Int(i64),
    Float(f64),
    String(String),
    Paren {
        pipe: Box<Pipeline>,
        fields: Vec<String>,
    },
}

enum StopKind {
    Eof,
    End,
    Else,
    ElseIf(Pipeline),
    ElseWith(Pipeline),
}

pub fn parse(tokens: &[Token]) -> Result<ParsedTemplates, String> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        named: HashMap::new(),
    };
    let (root, stop) = parser.parse_list(false, false)?;
    if !matches!(stop, StopKind::Eof) {
        return Err("template: test: unexpected {{else}} or {{end}}".into());
    }
    Ok(ParsedTemplates {
        root,
        named: parser.named,
    })
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    named: HashMap<String, Vec<Node>>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn next(&mut self) -> &Token {
        let idx = self.pos.min(self.tokens.len() - 1);
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        &self.tokens[idx]
    }

    fn expect_right_delim(&mut self) -> Result<(), String> {
        let tok = self.next();
        if tok.kind == TokenKind::RightDelim {
            Ok(())
        } else {
            Err(format!(
                "template: test:{}: expected }}, found {:?}",
                tok.line, tok.kind
            ))
        }
    }

    fn parse_list(
        &mut self,
        allow_else_end: bool,
        in_range: bool,
    ) -> Result<(Vec<Node>, StopKind), String> {
        let mut nodes = Vec::new();
        loop {
            match &self.peek().kind {
                TokenKind::Eof => {
                    if allow_else_end {
                        return Err(format!(
                            "template: test:{}: unexpected EOF, missing {{{{end}}}}",
                            self.peek().line
                        ));
                    }
                    return Ok((nodes, StopKind::Eof));
                }
                TokenKind::Text(t) => {
                    let text = t.clone();
                    self.next();
                    nodes.push(Node::Text(text));
                }
                TokenKind::LeftDelim => {
                    let line = self.next().line;
                    match self.peek().kind.clone() {
                        TokenKind::End => {
                            if !allow_else_end {
                                return Err(format!(
                                    "template: test:{line}: unexpected {{{{end}}}}"
                                ));
                            }
                            self.next();
                            self.expect_right_delim()?;
                            return Ok((nodes, StopKind::End));
                        }
                        TokenKind::Else => {
                            if !allow_else_end {
                                return Err(format!(
                                    "template: test:{line}: unexpected {{{{else}}}}"
                                ));
                            }
                            self.next();
                            if self.peek().kind == TokenKind::If {
                                self.next();
                                let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                                self.expect_right_delim()?;
                                return Ok((nodes, StopKind::ElseIf(pipe)));
                            }
                            if self.peek().kind == TokenKind::With {
                                self.next();
                                let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                                self.expect_right_delim()?;
                                return Ok((nodes, StopKind::ElseWith(pipe)));
                            }
                            self.expect_right_delim()?;
                            return Ok((nodes, StopKind::Else));
                        }
                        TokenKind::If => {
                            self.next();
                            let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                            self.expect_right_delim()?;
                            nodes.push(self.parse_if_tail(pipe, in_range)?);
                        }
                        TokenKind::With => {
                            self.next();
                            let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                            self.expect_right_delim()?;
                            nodes.push(self.parse_with_tail(pipe, in_range)?);
                        }
                        TokenKind::Range => {
                            self.next();
                            let pipe = self.parse_pipeline(TokenKind::RightDelim, true)?;
                            self.expect_right_delim()?;
                            let (body, stop) = self.parse_list(true, true)?;
                            let else_branch = match stop {
                                StopKind::End => Vec::new(),
                                StopKind::Else => {
                                    let (eb, estop) = self.parse_list(true, in_range)?;
                                    if !matches!(estop, StopKind::End) {
                                        return Err(format!(
                                            "template: test:{line}: expected {{{{end}}}} after {{{{else}}}}"
                                        ));
                                    }
                                    eb
                                }
                                _ => {
                                    return Err(format!(
                                        "template: test:{line}: unexpected else-if/else-with in range"
                                    ));
                                }
                            };
                            nodes.push(Node::Range {
                                pipe,
                                body,
                                else_branch,
                            });
                        }
                        TokenKind::Break => {
                            if !in_range {
                                return Err(format!(
                                    "template: test:{line}: {{{{break}}}} outside {{{{range}}}}"
                                ));
                            }
                            self.next();
                            self.expect_right_delim()?;
                            nodes.push(Node::Break);
                        }
                        TokenKind::Continue => {
                            if !in_range {
                                return Err(format!(
                                    "template: test:{line}: {{{{continue}}}} outside {{{{range}}}}"
                                ));
                            }
                            self.next();
                            self.expect_right_delim()?;
                            nodes.push(Node::Continue);
                        }
                        TokenKind::Define => {
                            self.next();
                            let name = match self.next().kind.clone() {
                                TokenKind::String(s) => s,
                                other => {
                                    return Err(format!(
                                        "template: test:{line}: expected string after define, got {other:?}"
                                    ));
                                }
                            };
                            self.expect_right_delim()?;
                            let (body, stop) = self.parse_list(true, false)?;
                            if !matches!(stop, StopKind::End) {
                                return Err(format!(
                                    "template: test:{line}: expected {{{{end}}}} for define {name:?}"
                                ));
                            }
                            self.named.insert(name, body);
                        }
                        TokenKind::Block => {
                            self.next();
                            let name = match self.next().kind.clone() {
                                TokenKind::String(s) => s,
                                other => {
                                    return Err(format!(
                                        "template: test:{line}: expected string after block, got {other:?}"
                                    ));
                                }
                            };
                            let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                            self.expect_right_delim()?;
                            let (body, stop) = self.parse_list(true, false)?;
                            if !matches!(stop, StopKind::End) {
                                return Err(format!(
                                    "template: test:{line}: expected {{{{end}}}} for block {name:?}"
                                ));
                            }
                            self.named.entry(name.clone()).or_insert(body);
                            nodes.push(Node::Template {
                                name,
                                pipe: Some(pipe),
                            });
                        }
                        TokenKind::Template => {
                            self.next();
                            let name = match self.next().kind.clone() {
                                TokenKind::String(s) => s,
                                other => {
                                    return Err(format!(
                                        "template: test:{line}: expected string after template, got {other:?}"
                                    ));
                                }
                            };
                            let pipe = if self.peek().kind == TokenKind::RightDelim {
                                None
                            } else {
                                Some(self.parse_pipeline(TokenKind::RightDelim, false)?)
                            };
                            self.expect_right_delim()?;
                            nodes.push(Node::Template { name, pipe });
                        }
                        _ => {
                            let pipe = self.parse_pipeline(TokenKind::RightDelim, false)?;
                            self.expect_right_delim()?;
                            nodes.push(Node::Action(pipe));
                        }
                    }
                }
                other => {
                    return Err(format!(
                        "template: test:{}: unexpected token {other:?}",
                        self.peek().line
                    ));
                }
            }
        }
    }

    fn parse_if_tail(&mut self, pipe: Pipeline, in_range: bool) -> Result<Node, String> {
        let (then_branch, stop) = self.parse_list(true, in_range)?;
        let else_branch = match stop {
            StopKind::End => Vec::new(),
            StopKind::Else => {
                let (eb, estop) = self.parse_list(true, in_range)?;
                if !matches!(estop, StopKind::End) {
                    return Err("template: test: expected {{end}} after {{else}}".into());
                }
                eb
            }
            StopKind::ElseIf(next_pipe) => vec![self.parse_if_tail(next_pipe, in_range)?],
            _ => return Err("template: test: unexpected {{else with}} in {{if}}".into()),
        };
        Ok(Node::If {
            pipe,
            then_branch,
            else_branch,
        })
    }

    fn parse_with_tail(&mut self, pipe: Pipeline, in_range: bool) -> Result<Node, String> {
        let (then_branch, stop) = self.parse_list(true, in_range)?;
        let else_branch = match stop {
            StopKind::End => Vec::new(),
            StopKind::Else => {
                let (eb, estop) = self.parse_list(true, in_range)?;
                if !matches!(estop, StopKind::End) {
                    return Err("template: test: expected {{end}} after {{else}}".into());
                }
                eb
            }
            StopKind::ElseWith(next_pipe) => vec![self.parse_with_tail(next_pipe, in_range)?],
            _ => return Err("template: test: unexpected {{else if}} in {{with}}".into()),
        };
        Ok(Node::With {
            pipe,
            then_branch,
            else_branch,
        })
    }

    fn parse_pipeline(
        &mut self,
        end_tok: TokenKind,
        allow_two_vars: bool,
    ) -> Result<Pipeline, String> {
        let mut decls = Vec::new();
        let mut is_assign = false;

        if let TokenKind::Variable(v1) = self.peek().kind.clone() {
            match self.peek_at(1).kind {
                TokenKind::Declare => {
                    decls.push(v1);
                    self.next();
                    self.next();
                }
                TokenKind::Assign => {
                    decls.push(v1);
                    is_assign = true;
                    self.next();
                    self.next();
                }
                TokenKind::Comma if allow_two_vars => {
                    if let TokenKind::Variable(v2) = self.peek_at(2).kind.clone() {
                        match self.peek_at(3).kind {
                            TokenKind::Declare => {
                                decls.push(v1);
                                decls.push(v2);
                                self.pos += 4;
                            }
                            TokenKind::Assign => {
                                decls.push(v1);
                                decls.push(v2);
                                is_assign = true;
                                self.pos += 4;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        let mut cmds = Vec::new();
        loop {
            let cmd = self.parse_command(&end_tok)?;
            if cmd.args.is_empty() {
                return Err(format!(
                    "template: test:{}: missing value for command",
                    self.peek().line
                ));
            }
            cmds.push(cmd);
            if self.peek().kind == TokenKind::Pipe {
                self.next();
                continue;
            }
            break;
        }
        Ok(Pipeline {
            decls,
            is_assign,
            cmds,
        })
    }

    fn parse_command(&mut self, end_tok: &TokenKind) -> Result<Command, String> {
        let mut args = Vec::new();
        loop {
            let k = &self.peek().kind;
            if k == end_tok || matches!(k, TokenKind::Pipe | TokenKind::Eof) {
                break;
            }
            let expr = self.parse_operand()?;
            args.push(expr);
        }
        Ok(Command { args })
    }

    fn parse_operand(&mut self) -> Result<Expr, String> {
        let tok = self.next().clone();
        match tok.kind {
            TokenKind::Dot => Ok(Expr::Dot),
            TokenKind::Field(first) => {
                let mut fields = vec![first];
                while !self.peek().preceded_by_ws
                    && let TokenKind::Field(f) = self.peek().kind.clone()
                {
                    self.next();
                    fields.push(f);
                }
                Ok(Expr::FieldChain(fields))
            }
            TokenKind::Variable(name) => {
                let mut fields = Vec::new();
                while !self.peek().preceded_by_ws
                    && let TokenKind::Field(f) = self.peek().kind.clone()
                {
                    self.next();
                    fields.push(f);
                }
                Ok(Expr::Variable { name, fields })
            }
            TokenKind::Ident(name) => Ok(Expr::Ident(name)),
            TokenKind::Bool(b) => Ok(Expr::Bool(b)),
            TokenKind::Nil => Ok(Expr::Nil),
            TokenKind::Int(i) => Ok(Expr::Int(i)),
            TokenKind::Float(f) => Ok(Expr::Float(f)),
            TokenKind::String(s) => Ok(Expr::String(s)),
            TokenKind::LeftParen => {
                let pipe = self.parse_pipeline(TokenKind::RightParen, false)?;
                let close = self.next();
                if close.kind != TokenKind::RightParen {
                    return Err(format!(
                        "template: test:{}: expected ), found {:?}",
                        close.line, close.kind
                    ));
                }
                let mut fields = Vec::new();
                while !self.peek().preceded_by_ws
                    && let TokenKind::Field(f) = self.peek().kind.clone()
                {
                    self.next();
                    fields.push(f);
                }
                Ok(Expr::Paren {
                    pipe: Box::new(pipe),
                    fields,
                })
            }
            other => Err(format!(
                "template: test:{}: unexpected {other:?} in command",
                tok.line
            )),
        }
    }
}
