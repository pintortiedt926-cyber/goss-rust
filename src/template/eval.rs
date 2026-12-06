use std::collections::HashMap;

use crate::error::SafetyLimits;
use crate::template::builtins::call_goss_or_builtin;
use crate::template::parser::{Command, Expr, Node, ParsedTemplates, Pipeline};
use crate::template::sprig::call_sprig;
use crate::template::value::{TmplValue, env_map};

enum Flow {
    None,
    Break,
    Continue,
}

pub fn execute(
    parsed: &ParsedTemplates,
    root: TmplValue,
    limits: &SafetyLimits,
) -> Result<String, String> {
    let mut out = String::new();
    let mut state = EvalState {
        parsed,
        root: root.clone(),
        scopes: vec![HashMap::from([("$".to_string(), root.clone())])],
        limits,
        iterations: 0,
        call_depth: 0,
    };
    state.eval_nodes(&parsed.root, &root, &mut out)?;
    Ok(out)
}

struct EvalState<'a> {
    parsed: &'a ParsedTemplates,
    root: TmplValue,
    scopes: Vec<HashMap<String, TmplValue>>,
    limits: &'a SafetyLimits,
    iterations: usize,
    call_depth: usize,
}

impl<'a> EvalState<'a> {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn declare_var(&mut self, name: &str, val: TmplValue) {
        if let Some(top) = self.scopes.last_mut() {
            top.insert(name.to_string(), val);
        }
    }

    fn assign_var(&mut self, name: &str, val: TmplValue) -> Result<(), String> {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(slot) = scope.get_mut(name) {
                *slot = val;
                return Ok(());
            }
        }
        Err(format!("undefined variable: {name}"))
    }

    fn get_var(&self, name: &str) -> Result<TmplValue, String> {
        if name == "$" {
            return Ok(self.root.clone());
        }
        for scope in self.scopes.iter().rev() {
            if let Some(val) = scope.get(name) {
                return Ok(val.clone());
            }
        }
        Err(format!("undefined variable: {name}"))
    }

    fn set_var(&mut self, name: &str, val: TmplValue, is_assign: bool) -> Result<(), String> {
        if is_assign {
            self.assign_var(name, val)
        } else {
            self.declare_var(name, val);
            Ok(())
        }
    }

    fn eval_nodes(
        &mut self,
        nodes: &[Node],
        dot: &TmplValue,
        out: &mut String,
    ) -> Result<Flow, String> {
        for node in nodes {
            match node {
                Node::Text(t) => out.push_str(t),
                Node::Action(pipe) => {
                    let val = self.eval_pipeline(pipe, dot)?;
                    if pipe.decls.is_empty() {
                        out.push_str(&val.go_print());
                    }
                }
                Node::If {
                    pipe,
                    then_branch,
                    else_branch,
                } => {
                    self.push_scope();
                    let val = self.eval_pipeline(pipe, dot)?;
                    let flow = if val.is_truthy() {
                        self.eval_nodes(then_branch, dot, out)?
                    } else {
                        self.eval_nodes(else_branch, dot, out)?
                    };
                    self.pop_scope();
                    if !matches!(flow, Flow::None) {
                        return Ok(flow);
                    }
                }
                Node::With {
                    pipe,
                    then_branch,
                    else_branch,
                } => {
                    self.push_scope();
                    let val = self.eval_pipeline(pipe, dot)?;
                    let flow = if val.is_truthy() {
                        self.eval_nodes(then_branch, &val, out)?
                    } else {
                        self.eval_nodes(else_branch, dot, out)?
                    };
                    self.pop_scope();
                    if !matches!(flow, Flow::None) {
                        return Ok(flow);
                    }
                }
                Node::Range {
                    pipe,
                    body,
                    else_branch,
                } => {
                    let collection = self.eval_pipeline_raw(&pipe.cmds, dot)?;
                    let entries: Vec<(TmplValue, TmplValue)> = match collection {
                        TmplValue::Nil => Vec::new(),
                        TmplValue::Slice(items) => items
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| (TmplValue::Int(i as i64), v))
                            .collect(),
                        TmplValue::Map(map) => map
                            .into_iter()
                            .map(|(k, v)| (TmplValue::String(k), v))
                            .collect(),
                        TmplValue::Int(n) if n > 0 => (0..n)
                            .map(|i| (TmplValue::Int(i), TmplValue::Int(i)))
                            .collect(),
                        TmplValue::Int(_) => Vec::new(),
                        other => {
                            return Err(format!("range can't iterate over {}", other.type_of()));
                        }
                    };

                    if entries.is_empty() {
                        self.push_scope();
                        let flow = self.eval_nodes(else_branch, dot, out)?;
                        self.pop_scope();
                        if !matches!(flow, Flow::None) {
                            return Ok(flow);
                        }
                    } else {
                        for (k, v) in entries {
                            self.iterations += 1;
                            if self.iterations > self.limits.max_template_iterations {
                                return Err(format!(
                                    "template iteration limit of {} exceeded",
                                    self.limits.max_template_iterations
                                ));
                            }
                            self.push_scope();
                            match pipe.decls.as_slice() {
                                [] => {}
                                [v_name] => self.set_var(v_name, v.clone(), pipe.is_assign)?,
                                [k_name, v_name] => {
                                    self.set_var(k_name, k, pipe.is_assign)?;
                                    self.set_var(v_name, v.clone(), pipe.is_assign)?;
                                }
                                _ => return Err("too many declarations in range".into()),
                            }
                            let flow = self.eval_nodes(body, &v, out)?;
                            self.pop_scope();
                            match flow {
                                Flow::None | Flow::Continue => {}
                                Flow::Break => break,
                            }
                        }
                    }
                }
                Node::Template { name, pipe } => {
                    self.call_depth += 1;
                    if self.call_depth > self.limits.max_template_depth {
                        return Err(format!(
                            "template recursion limit of {} exceeded",
                            self.limits.max_template_depth
                        ));
                    }
                    let Some(body) = self.parsed.named.get(name) else {
                        self.call_depth -= 1;
                        return Err(format!(
                            "template: no template {name:?} associated with template"
                        ));
                    };
                    let sub_dot = match pipe {
                        Some(p) => self.eval_pipeline(p, dot)?,
                        None => TmplValue::Nil,
                    };
                    let prev_root = std::mem::replace(&mut self.root, sub_dot.clone());
                    let prev_scopes = std::mem::replace(
                        &mut self.scopes,
                        vec![HashMap::from([("$".to_string(), sub_dot.clone())])],
                    );
                    let res = self.eval_nodes(body, &sub_dot, out);
                    self.scopes = prev_scopes;
                    self.root = prev_root;
                    self.call_depth -= 1;
                    res?;
                }
                Node::Break => return Ok(Flow::Break),
                Node::Continue => return Ok(Flow::Continue),
            }
        }
        Ok(Flow::None)
    }

    fn eval_pipeline(&mut self, pipe: &Pipeline, dot: &TmplValue) -> Result<TmplValue, String> {
        let val = self.eval_pipeline_raw(&pipe.cmds, dot)?;
        if let Some(var_name) = pipe.decls.first() {
            self.set_var(var_name, val.clone(), pipe.is_assign)?;
        }
        Ok(val)
    }

    fn eval_pipeline_raw(
        &mut self,
        cmds: &[Command],
        dot: &TmplValue,
    ) -> Result<TmplValue, String> {
        let mut piped: Option<TmplValue> = None;
        for cmd in cmds {
            let val = self.eval_command(cmd, dot, piped)?;
            piped = Some(val);
        }
        Ok(piped.unwrap_or(TmplValue::Nil))
    }

    fn eval_command(
        &mut self,
        cmd: &Command,
        dot: &TmplValue,
        piped: Option<TmplValue>,
    ) -> Result<TmplValue, String> {
        let first = cmd
            .args
            .first()
            .ok_or_else(|| "empty command in pipeline".to_string())?;

        if let Expr::Ident(func_name) = first {
            // Short-circuit `and` / `or` matching Go text/template semantics
            if func_name == "and" {
                let mut last = TmplValue::Nil;
                let mut had_any = false;
                for arg in &cmd.args[1..] {
                    had_any = true;
                    let v = self.eval_expr(arg, dot)?;
                    if !v.is_truthy() {
                        return Ok(v);
                    }
                    last = v;
                }
                if let Some(p) = piped {
                    had_any = true;
                    if !p.is_truthy() {
                        return Ok(p);
                    }
                    last = p;
                }
                if !had_any {
                    return Err("wrong number of args for and: want at least 1 got 0".into());
                }
                return Ok(last);
            }
            if func_name == "or" {
                let mut last = TmplValue::Nil;
                let mut had_any = false;
                for arg in &cmd.args[1..] {
                    had_any = true;
                    let v = self.eval_expr(arg, dot)?;
                    if v.is_truthy() {
                        return Ok(v);
                    }
                    last = v;
                }
                if let Some(p) = piped {
                    had_any = true;
                    if p.is_truthy() {
                        return Ok(p);
                    }
                    last = p;
                }
                if !had_any {
                    return Err("wrong number of args for or: want at least 1 got 0".into());
                }
                return Ok(last);
            }

            let mut evaluated_args = Vec::with_capacity(cmd.args.len());
            for arg in &cmd.args[1..] {
                evaluated_args.push(self.eval_expr(arg, dot)?);
            }
            if let Some(p) = piped {
                evaluated_args.push(p);
            }

            return self.call_function(func_name, &evaluated_args);
        }

        if cmd.args.len() > 1 || piped.is_some() {
            return Err("can't give argument to non-function".into());
        }
        self.eval_expr(first, dot)
    }

    fn eval_expr(&mut self, expr: &Expr, dot: &TmplValue) -> Result<TmplValue, String> {
        match expr {
            Expr::Dot => Ok(dot.clone()),
            Expr::Bool(b) => Ok(TmplValue::Bool(*b)),
            Expr::Nil => Ok(TmplValue::Nil),
            Expr::Int(i) => Ok(TmplValue::Int(*i)),
            Expr::Float(f) => Ok(TmplValue::Float(*f)),
            Expr::String(s) => Ok(TmplValue::String(s.clone())),
            Expr::FieldChain(fields) => resolve_fields(dot.clone(), fields),
            Expr::Variable { name, fields } => {
                let base = self.get_var(name)?;
                resolve_fields(base, fields)
            }
            Expr::Ident(name) => self.call_function(name, &[]),
            Expr::Paren { pipe, fields } => {
                let base = self.eval_pipeline(pipe, dot)?;
                resolve_fields(base, fields)
            }
        }
    }

    fn call_function(&self, name: &str, args: &[TmplValue]) -> Result<TmplValue, String> {
        if let Some(val) = call_goss_or_builtin(name, args, self.limits)? {
            return Ok(val);
        }
        if let Some(val) = call_sprig(name, args)? {
            return Ok(val);
        }
        Err(format!("function {name:?} not defined"))
    }
}

/// Resolves chained `.Field.Sub` lookups with `missingkey=error` (upstream `template.go:35`).
fn resolve_fields(mut current: TmplValue, fields: &[String]) -> Result<TmplValue, String> {
    for field in fields {
        current = match current {
            TmplValue::RootVars { vars } => match field.as_str() {
                "Vars" => TmplValue::Map(vars),
                "Env" => env_map(),
                other => {
                    return Err(format!(
                        "can't evaluate field {other} in type *goss.TmplVars"
                    ));
                }
            },
            TmplValue::Map(mut map) => map
                .remove(field)
                .ok_or_else(|| format!("map has no entry for key {field:?}"))?,
            TmplValue::Nil => {
                return Err(format!("nil pointer evaluating interface {{}}.{field}"));
            }
            other => {
                return Err(format!(
                    "can't evaluate field {field} in type {}",
                    other.type_of()
                ));
            }
        };
    }
    Ok(current)
}
