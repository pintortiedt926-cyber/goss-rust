use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::matcher::ActualValue;
use crate::platform::{
    FileProvider, GroupProvider, KernelParamProvider, MountProvider, PackageProvider,
    ProcessProvider, ServiceProvider, SystemProvider, UserProvider,
};
use crate::resources::{
    AddOptions, ExecutableResource, Meta, ResourceHeader, TestResult, deprecate_atoi, error_result,
    format_display_id, is_excluded, is_false, is_set, should_skip, validate_prop,
};

// --- File ---

pub const FILE_ATTRS: &[&str] = &[
    "title",
    "meta",
    "path",
    "exists",
    "mode",
    "size",
    "owner",
    "uid",
    "group",
    "gid",
    "linked-to",
    "filetype",
    "contains",
    "contents",
    "md5",
    "sha256",
    "sha512",
    "skip",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default)]
    pub exists: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<Value>,
    #[serde(rename = "linked-to", default, skip_serializing_if = "Option::is_none")]
    pub linked_to: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filetype: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<Value>,
    #[serde(default)]
    pub contents: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl FileResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.path)
    }

    pub fn effective_path(&self) -> &str {
        if self.path.is_empty() {
            &self.id
        } else {
            &self.path
        }
    }

    pub fn from_system(sys_file: &dyn FileProvider, opts: &AddOptions) -> Result<Self, String> {
        let path = sys_file.path();
        let exists = sys_file.exists()?;
        let mut res = Self {
            id: path,
            exists: Some(Value::Bool(exists)),
            contents: Some(Value::Array(Vec::new())),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "mode")
            && let Ok(v) = sys_file.mode()
        {
            res.mode = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "owner")
            && let Ok(v) = sys_file.owner()
        {
            res.owner = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "group")
            && let Ok(v) = sys_file.group()
        {
            res.group = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "linked-to")
            && let Ok(v) = sys_file.linked_to()
        {
            res.linked_to = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "filetype")
            && let Ok(v) = sys_file.filetype()
        {
            res.filetype = Some(Value::String(v));
        }
        Ok(res)
    }
}

impl ExecutableResource for FileResource {
    fn type_key(&self) -> &'static str {
        "file"
    }
    fn type_name(&self) -> &'static str {
        "File"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "File",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sf = sys.file(self.effective_path());
        let mut skip = self.skip;
        let mut results = Vec::new();

        let exists_exp = self.exists.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(
            &hdr,
            "exists",
            exists_exp,
            skip,
            max_line,
            || sf.exists().map(ActualValue::from_bool),
        ));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref exp) = self.mode {
            results.push(validate_prop(&hdr, "mode", exp, skip, max_line, || {
                sf.mode().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.owner {
            results.push(validate_prop(&hdr, "owner", exp, skip, max_line, || {
                sf.owner().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.uid {
            results.push(validate_prop(&hdr, "uid", exp, skip, max_line, || {
                sf.uid().map(ActualValue::from_i64)
            }));
        }
        if let Some(ref exp) = self.group {
            results.push(validate_prop(&hdr, "group", exp, skip, max_line, || {
                sf.group().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.gid {
            results.push(validate_prop(&hdr, "gid", exp, skip, max_line, || {
                sf.gid().map(ActualValue::from_i64)
            }));
        }
        if let Some(ref exp) = self.linked_to {
            results.push(validate_prop(&hdr, "linkedto", exp, skip, max_line, || {
                sf.linked_to().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.filetype {
            results.push(validate_prop(&hdr, "filetype", exp, skip, max_line, || {
                sf.filetype().map(ActualValue::from_string)
            }));
        }
        if is_set(&self.contains)
            && let Some(ref exp) = self.contains
        {
            eprintln!("DEPRECATION WARNING: file.contains has been renamed to file.contents");
            results.push(validate_prop(&hdr, "contains", exp, skip, max_line, || {
                sf.contents().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*os.File",
                })
            }));
        }
        if is_set(&self.contents)
            && let Some(ref exp) = self.contents
        {
            results.push(validate_prop(&hdr, "contents", exp, skip, max_line, || {
                sf.contents().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*os.File",
                })
            }));
        }
        if let Some(ref exp) = self.size {
            results.push(validate_prop(&hdr, "size", exp, skip, max_line, || {
                sf.size().map(ActualValue::from_i64)
            }));
        }
        if let Some(ref exp) = self.md5 {
            results.push(validate_prop(&hdr, "md5", exp, skip, max_line, || {
                sf.md5().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.sha256 {
            results.push(validate_prop(&hdr, "sha256", exp, skip, max_line, || {
                sf.sha256().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.sha512 {
            results.push(validate_prop(&hdr, "sha512", exp, skip, max_line, || {
                sf.sha512().map(ActualValue::from_string)
            }));
        }
        results
    }
}

// --- Package ---

pub const PACKAGE_ATTRS: &[&str] = &["title", "meta", "name", "installed", "versions", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PackageResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub installed: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl PackageResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.name)
    }

    pub fn effective_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    pub fn from_system(sp: &dyn PackageProvider, opts: &AddOptions) -> Result<Self, String> {
        let installed = sp.installed().unwrap_or(false);
        let mut res = Self {
            id: sp.name(),
            installed: Some(Value::Bool(installed)),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "versions")
            && let Ok(vers) = sp.versions()
        {
            res.versions = Some(Value::Array(vers.into_iter().map(Value::String).collect()));
        }
        Ok(res)
    }
}

impl ExecutableResource for PackageResource {
    fn type_key(&self) -> &'static str {
        "package"
    }
    fn type_name(&self) -> &'static str {
        "Package"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Package",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sp = sys.package(self.effective_name());
        let mut skip = self.skip;
        let mut results = Vec::new();
        let inst_exp = self.installed.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(
            &hdr,
            "installed",
            inst_exp,
            skip,
            max_line,
            || sp.installed().map(ActualValue::from_bool),
        ));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref exp) = self.versions {
            results.push(validate_prop(&hdr, "version", exp, skip, max_line, || {
                sp.versions().map(ActualValue::from_strings)
            }));
        }
        results
    }
}

// --- Service ---

pub const SERVICE_ATTRS: &[&str] = &[
    "title",
    "meta",
    "name",
    "enabled",
    "running",
    "skip",
    "runlevels",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServiceResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub enabled: Option<Value>,
    #[serde(default)]
    pub running: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runlevels: Option<Value>,
}

impl ServiceResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.name)
    }

    pub fn effective_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    pub fn from_system(ss: &dyn ServiceProvider, _opts: &AddOptions) -> Result<Self, String> {
        let enabled = ss.enabled()?;
        let running = ss.running()?;
        Ok(Self {
            id: ss.service(),
            enabled: Some(Value::Bool(enabled)),
            running: Some(Value::Bool(running)),
            ..Default::default()
        })
    }
}

impl ExecutableResource for ServiceResource {
    fn type_key(&self) -> &'static str {
        "service"
    }
    fn type_name(&self) -> &'static str {
        "Service"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Service",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let ss = sys.service(self.effective_name());
        let skip = self.skip;
        let mut results = Vec::new();
        if let Some(ref exp) = self.enabled {
            results.push(validate_prop(&hdr, "enabled", exp, skip, max_line, || {
                ss.enabled().map(ActualValue::from_bool)
            }));
        }
        if let Some(ref exp) = self.running {
            results.push(validate_prop(&hdr, "running", exp, skip, max_line, || {
                ss.running().map(ActualValue::from_bool)
            }));
        }
        if let Some(ref exp) = self.runlevels {
            results.push(validate_prop(
                &hdr,
                "runlevels",
                exp,
                skip,
                max_line,
                || ss.runlevels().map(ActualValue::from_strings),
            ));
        }
        results
    }
}

// --- User ---

pub const USER_ATTRS: &[&str] = &[
    "title", "meta", "username", "exists", "uid", "gid", "groups", "home", "shell", "skip",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default)]
    pub exists: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl UserResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.username)
    }

    pub fn effective_username(&self) -> &str {
        if self.username.is_empty() {
            &self.id
        } else {
            &self.username
        }
    }

    pub fn from_system(su: &dyn UserProvider, opts: &AddOptions) -> Result<Self, String> {
        let exists = su.exists().unwrap_or(false);
        let mut res = Self {
            id: su.username(),
            exists: Some(Value::Bool(exists)),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "uid")
            && let Ok(v) = su.uid()
        {
            res.uid = Some(Value::from(v));
        }
        if !is_excluded(&opts.exclude_attrs, "gid")
            && let Ok(v) = su.gid()
        {
            res.gid = Some(Value::from(v));
        }
        if !is_excluded(&opts.exclude_attrs, "groups")
            && let Ok(v) = su.groups()
        {
            res.groups = Some(Value::Array(v.into_iter().map(Value::String).collect()));
        }
        if !is_excluded(&opts.exclude_attrs, "home")
            && let Ok(v) = su.home()
        {
            res.home = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "shell")
            && let Ok(v) = su.shell()
        {
            res.shell = Some(Value::String(v));
        }
        Ok(res)
    }
}

impl ExecutableResource for UserResource {
    fn type_key(&self) -> &'static str {
        "user"
    }
    fn type_name(&self) -> &'static str {
        "User"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "User",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let su = sys.user(self.effective_username());
        let mut skip = self.skip;
        let mut results = Vec::new();
        let ex = self.exists.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(&hdr, "exists", ex, skip, max_line, || {
            su.exists().map(ActualValue::from_bool)
        }));
        if should_skip(&results) {
            skip = true;
        }
        if self.uid.is_some() {
            match deprecate_atoi(&self.uid, &format!("{}: user.uid", self.username)) {
                Ok(exp) => results.push(validate_prop(&hdr, "uid", &exp, skip, max_line, || {
                    su.uid().map(ActualValue::from_i64)
                })),
                Err(e) => results.push(error_result(&hdr, "uid", e, chrono::Local::now())),
            }
        }
        if self.gid.is_some() {
            match deprecate_atoi(&self.gid, &format!("{}: user.gid", self.username)) {
                Ok(exp) => results.push(validate_prop(&hdr, "gid", &exp, skip, max_line, || {
                    su.gid().map(ActualValue::from_i64)
                })),
                Err(e) => results.push(error_result(&hdr, "gid", e, chrono::Local::now())),
            }
        }
        if let Some(ref exp) = self.home {
            results.push(validate_prop(&hdr, "home", exp, skip, max_line, || {
                su.home().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.groups {
            results.push(validate_prop(&hdr, "groups", exp, skip, max_line, || {
                su.groups().map(ActualValue::from_strings)
            }));
        }
        if let Some(ref exp) = self.shell {
            results.push(validate_prop(&hdr, "shell", exp, skip, max_line, || {
                su.shell().map(ActualValue::from_string)
            }));
        }
        results
    }
}

// --- Group ---

pub const GROUP_ATTRS: &[&str] = &["title", "meta", "groupname", "exists", "gid", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub groupname: String,
    #[serde(default)]
    pub exists: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl GroupResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.groupname)
    }

    pub fn effective_groupname(&self) -> &str {
        if self.groupname.is_empty() {
            &self.id
        } else {
            &self.groupname
        }
    }

    pub fn from_system(sg: &dyn GroupProvider, opts: &AddOptions) -> Result<Self, String> {
        let exists = sg.exists().unwrap_or(false);
        let mut res = Self {
            id: sg.groupname(),
            exists: Some(Value::Bool(exists)),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "gid")
            && let Ok(v) = sg.gid()
        {
            res.gid = Some(Value::from(v));
        }
        Ok(res)
    }
}

impl ExecutableResource for GroupResource {
    fn type_key(&self) -> &'static str {
        "group"
    }
    fn type_name(&self) -> &'static str {
        "Group"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Group",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sg = sys.group(self.effective_groupname());
        let mut skip = self.skip;
        let mut results = Vec::new();
        let ex = self.exists.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(&hdr, "exists", ex, skip, max_line, || {
            sg.exists().map(ActualValue::from_bool)
        }));
        if should_skip(&results) {
            skip = true;
        }
        if self.gid.is_some() {
            match deprecate_atoi(&self.gid, &format!("{}: group.gid", self.display_id())) {
                Ok(exp) => results.push(validate_prop(&hdr, "gid", &exp, skip, max_line, || {
                    sg.gid().map(ActualValue::from_i64)
                })),
                Err(e) => results.push(error_result(&hdr, "gid", e, chrono::Local::now())),
            }
        }
        results
    }
}

// --- Process ---

pub const PROCESS_ATTRS: &[&str] = &["title", "meta", "comm", "running", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProcessResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comm: String,
    #[serde(default)]
    pub running: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl ProcessResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.comm)
    }

    pub fn effective_comm(&self) -> &str {
        if self.comm.is_empty() {
            &self.id
        } else {
            &self.comm
        }
    }

    pub fn from_system(sp: &dyn ProcessProvider, _opts: &AddOptions) -> Result<Self, String> {
        let running = sp.running()?;
        Ok(Self {
            id: sp.executable(),
            running: Some(Value::Bool(running)),
            ..Default::default()
        })
    }
}

impl ExecutableResource for ProcessResource {
    fn type_key(&self) -> &'static str {
        "process"
    }
    fn type_name(&self) -> &'static str {
        "Process"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Process",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sp = sys.process(self.effective_comm());
        let exp = self.running.as_ref().unwrap_or(&Value::Null);
        vec![validate_prop(
            &hdr,
            "running",
            exp,
            self.skip,
            max_line,
            || sp.running().map(ActualValue::from_bool),
        )]
    }
}

// --- KernelParam ---

pub const KERNEL_PARAM_ATTRS: &[&str] = &["title", "meta", "name", "value", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KernelParamResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl KernelParamResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.name)
    }

    pub fn effective_name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    pub fn from_system(sk: &dyn KernelParamProvider, _opts: &AddOptions) -> Result<Self, String> {
        let value = sk.value()?;
        Ok(Self {
            id: sk.key(),
            value: Some(Value::String(value)),
            ..Default::default()
        })
    }
}

impl ExecutableResource for KernelParamResource {
    fn type_key(&self) -> &'static str {
        "kernel-param"
    }
    fn type_name(&self) -> &'static str {
        "KernelParam"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "KernelParam",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sk = sys.kernel_param(self.effective_name());
        let exp = self.value.as_ref().unwrap_or(&Value::Null);
        vec![validate_prop(
            &hdr,
            "value",
            exp,
            self.skip,
            max_line,
            || sk.value().map(ActualValue::from_string),
        )]
    }
}

// --- Mount ---

pub const MOUNT_ATTRS: &[&str] = &[
    "title",
    "meta",
    "mountpoint",
    "exists",
    "opts",
    "vfs-opts",
    "source",
    "filesystem",
    "timeout",
    "skip",
    "usage",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MountResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mountpoint: String,
    #[serde(default)]
    pub exists: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opts: Option<Value>,
    #[serde(rename = "vfs-opts", default, skip_serializing_if = "Option::is_none")]
    pub vfs_opts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filesystem: Option<Value>,
    #[serde(default)]
    pub timeout: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Value>,
}

impl MountResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.mountpoint)
    }

    pub fn effective_mountpoint(&self) -> &str {
        if self.mountpoint.is_empty() {
            &self.id
        } else {
            &self.mountpoint
        }
    }

    pub fn from_system(sm: &dyn MountProvider, opts: &AddOptions) -> Result<Self, String> {
        let exists = sm.exists().unwrap_or(false);
        let mut res = Self {
            id: sm.mountpoint(),
            exists: Some(Value::Bool(exists)),
            timeout: opts.timeout_ms as i64,
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "opts")
            && let Ok(v) = sm.opts()
        {
            res.opts = Some(Value::Array(v.into_iter().map(Value::String).collect()));
        }
        if !is_excluded(&opts.exclude_attrs, "vfs-opts")
            && let Ok(v) = sm.vfs_opts()
        {
            res.vfs_opts = Some(Value::Array(v.into_iter().map(Value::String).collect()));
        }
        if !is_excluded(&opts.exclude_attrs, "source")
            && let Ok(v) = sm.source()
        {
            res.source = Some(Value::String(v));
        }
        if !is_excluded(&opts.exclude_attrs, "filesystem")
            && let Ok(v) = sm.filesystem()
        {
            res.filesystem = Some(Value::String(v));
        }
        Ok(res)
    }
}

impl ExecutableResource for MountResource {
    fn type_key(&self) -> &'static str {
        "mount"
    }
    fn type_name(&self) -> &'static str {
        "Mount"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Mount",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let timeout = if self.timeout <= 0 {
            1000
        } else {
            self.timeout as u64
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sm = sys.mount(self.effective_mountpoint(), timeout);
        let mut skip = self.skip;
        let mut results = Vec::new();
        let ex = self.exists.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(&hdr, "exists", ex, skip, max_line, || {
            sm.exists().map(ActualValue::from_bool)
        }));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref exp) = self.opts {
            results.push(validate_prop(&hdr, "opts", exp, skip, max_line, || {
                sm.opts().map(ActualValue::from_strings)
            }));
        }
        if let Some(ref exp) = self.vfs_opts {
            results.push(validate_prop(&hdr, "vfs-opts", exp, skip, max_line, || {
                sm.vfs_opts().map(ActualValue::from_strings)
            }));
        }
        if let Some(ref exp) = self.source {
            results.push(validate_prop(&hdr, "source", exp, skip, max_line, || {
                sm.source().map(ActualValue::from_string)
            }));
        }
        if let Some(ref exp) = self.filesystem {
            results.push(validate_prop(
                &hdr,
                "filesystem",
                exp,
                skip,
                max_line,
                || sm.filesystem().map(ActualValue::from_string),
            ));
        }
        if let Some(ref exp) = self.usage {
            results.push(validate_prop(&hdr, "usage", exp, skip, max_line, || {
                sm.usage().map(ActualValue::from_i64)
            }));
        }
        results
    }
}
