use std::io::Cursor;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::matcher::ActualValue;
use crate::platform::{CommandProvider, SystemProvider};
use crate::resources::{
    AddOptions, ExecutableResource, Meta, ResourceHeader, TestResult, deprecate_atoi, error_result,
    is_excluded, is_false, is_set, reader_to_slice, validate_prop,
};

// --- Command ---

pub const COMMAND_ATTRS: &[&str] = &[
    "title",
    "meta",
    "exec",
    "exit-status",
    "stdout",
    "stderr",
    "timeout",
    "skip",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommandResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exec: String,
    #[serde(rename = "exit-status", default)]
    pub exit_status: Option<Value>,
    #[serde(default)]
    pub stdout: Option<Value>,
    #[serde(default)]
    pub stderr: Option<Value>,
    #[serde(default)]
    pub timeout: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl CommandResource {
    pub fn effective_exec(&self) -> &str {
        if self.exec.is_empty() {
            &self.id
        } else {
            &self.exec
        }
    }

    pub fn from_system(sc: &dyn CommandProvider, opts: &AddOptions) -> Result<Self, String> {
        let exit_status = sc.exit_status()?;
        let mut res = Self {
            id: sc.command(),
            exit_status: Some(Value::from(exit_status)),
            stdout: Some(Value::String(String::new())),
            stderr: Some(Value::String(String::new())),
            timeout: opts.timeout_ms as i64,
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "stdout")
            && let Ok(reader) = sc.stdout()
        {
            let slice = reader_to_slice(reader);
            if !slice.is_empty() {
                res.stdout = Some(Value::Array(slice.into_iter().map(Value::String).collect()));
            }
        }
        if !is_excluded(&opts.exclude_attrs, "stderr")
            && let Ok(reader) = sc.stderr()
        {
            let slice = reader_to_slice(reader);
            if !slice.is_empty() {
                res.stderr = Some(Value::Array(slice.into_iter().map(Value::String).collect()));
            }
        }
        Ok(res)
    }
}

impl ExecutableResource for CommandResource {
    fn type_key(&self) -> &'static str {
        "command"
    }
    fn type_name(&self) -> &'static str {
        "Command"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Command",
            resource_id: self.id.clone(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let timeout_ms = if self.timeout <= 0 {
            10_000
        } else {
            self.timeout as u64
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sc = sys.command(self.effective_exec(), timeout_ms);
        let skip = self.skip;
        let mut results = Vec::new();

        match deprecate_atoi(
            &self.exit_status,
            &format!("{}: command.exit-status", self.id),
        ) {
            Ok(exp) => results.push(validate_prop(
                &hdr,
                "exit-status",
                &exp,
                skip,
                max_line,
                || sc.exit_status().map(ActualValue::from_i64),
            )),
            Err(e) => results.push(error_result(&hdr, "exit-status", e, chrono::Local::now())),
        }
        if is_set(&self.stdout)
            && let Some(ref exp) = self.stdout
        {
            results.push(validate_prop(&hdr, "stdout", exp, skip, max_line, || {
                sc.stdout().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*bytes.Reader",
                })
            }));
        }
        if is_set(&self.stderr)
            && let Some(ref exp) = self.stderr
        {
            results.push(validate_prop(&hdr, "stderr", exp, skip, max_line, || {
                sc.stderr().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*bytes.Reader",
                })
            }));
        }
        results
    }
}

// --- Gossfile ---

pub const GOSSFILE_ATTRS: &[&str] = &["title", "meta", "skip", "file"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GossfileResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub path: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
}

impl GossfileResource {
    pub fn effective_file(&self) -> &str {
        if self.file.is_empty() {
            &self.path
        } else {
            &self.file
        }
    }
}

// --- Matching ---

pub const MATCHING_ATTRS: &[&str] = &["title", "meta", "content", "as-reader", "matches", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MatchingResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
    #[serde(rename = "as-reader", default, skip_serializing_if = "is_false")]
    pub as_reader: bool,
    #[serde(skip)]
    pub id: String,
    #[serde(default)]
    pub matches: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl ExecutableResource for MatchingResource {
    fn type_key(&self) -> &'static str {
        "matching"
    }
    fn type_name(&self) -> &'static str {
        "Matching"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Matching",
            resource_id: self.id.clone(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let exp = self.matches.as_ref().unwrap_or(&Value::Null);
        let as_reader = self.as_reader;
        let content = self.content.clone().unwrap_or(Value::Null);

        vec![validate_prop(
            &hdr,
            "matches",
            exp,
            self.skip,
            max_line,
            move || {
                if as_reader {
                    let s = match content {
                        Value::String(st) => st,
                        Value::Null => "<nil>".into(),
                        other => other.to_string(),
                    };
                    Ok(ActualValue::Reader {
                        reader: Box::new(Cursor::new(s.into_bytes())),
                        type_label: "*strings.Reader",
                    })
                } else {
                    Ok(ActualValue::Value(content))
                }
            },
        )]
    }
}
