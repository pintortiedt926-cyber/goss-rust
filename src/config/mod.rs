pub mod loader;
pub mod vars;
pub mod yaml_emit;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::error::{GossError, Result, SafetyLimits};
use crate::logging::{LogLevel, log_msg, log_plain};
use crate::resources::core_res::{COMMAND_ATTRS, GOSSFILE_ATTRS, MATCHING_ATTRS};
use crate::resources::net_res::{ADDR_ATTRS, DNS_ATTRS, HTTP_ATTRS, INTERFACE_ATTRS, PORT_ATTRS};
use crate::resources::system_res::{
    FILE_ATTRS, GROUP_ATTRS, KERNEL_PARAM_ATTRS, MOUNT_ATTRS, PACKAGE_ATTRS, PROCESS_ATTRS,
    SERVICE_ATTRS, USER_ATTRS,
};
use crate::resources::{
    AddrResource, CommandResource, DnsResource, ExecutableResource, FileResource, GossfileResource,
    GroupResource, HttpResource, InterfaceResource, KernelParamResource, MatchingResource,
    MountResource, PackageResource, PortResource, ProcessResource, ServiceResource, UserResource,
    parse_resource_map,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreFormat {
    Json,
    Yaml,
}

impl StoreFormat {
    pub fn from_filename(path: &str) -> Result<Self> {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        match ext.as_str() {
            ".json" => Ok(Self::Json),
            ".yaml" | ".yml" => Ok(Self::Yaml),
            _ => Err(GossError::UnknownExtension(ext)),
        }
    }

    pub fn from_data(data: &str, limits: &SafetyLimits) -> Result<Self> {
        if serde_json::from_str::<Value>(data).is_ok() {
            return Ok(Self::Json);
        }
        check_yaml_aliases(data, limits.max_yaml_aliases)?;
        if serde_yaml_ng::from_str::<serde_yaml_ng::Value>(data).is_ok() {
            return Ok(Self::Yaml);
        }
        Err(GossError::CannotDetermineFormat)
    }
}

/// Complete parsed Goss specification (`goss_config.go`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct GossConfig {
    #[serde(rename = "file", skip_serializing_if = "BTreeMap::is_empty")]
    pub files: BTreeMap<String, FileResource>,
    #[serde(rename = "package", skip_serializing_if = "BTreeMap::is_empty")]
    pub packages: BTreeMap<String, PackageResource>,
    #[serde(rename = "addr", skip_serializing_if = "BTreeMap::is_empty")]
    pub addrs: BTreeMap<String, AddrResource>,
    #[serde(rename = "port", skip_serializing_if = "BTreeMap::is_empty")]
    pub ports: BTreeMap<String, PortResource>,
    #[serde(rename = "service", skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<String, ServiceResource>,
    #[serde(rename = "user", skip_serializing_if = "BTreeMap::is_empty")]
    pub users: BTreeMap<String, UserResource>,
    #[serde(rename = "group", skip_serializing_if = "BTreeMap::is_empty")]
    pub groups: BTreeMap<String, GroupResource>,
    #[serde(rename = "command", skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, CommandResource>,
    #[serde(rename = "dns", skip_serializing_if = "BTreeMap::is_empty")]
    pub dns: BTreeMap<String, DnsResource>,
    #[serde(rename = "process", skip_serializing_if = "BTreeMap::is_empty")]
    pub processes: BTreeMap<String, ProcessResource>,
    #[serde(rename = "gossfile", skip_serializing_if = "BTreeMap::is_empty")]
    pub gossfiles: BTreeMap<String, GossfileResource>,
    #[serde(rename = "kernel-param", skip_serializing_if = "BTreeMap::is_empty")]
    pub kernel_params: BTreeMap<String, KernelParamResource>,
    #[serde(rename = "mount", skip_serializing_if = "BTreeMap::is_empty")]
    pub mounts: BTreeMap<String, MountResource>,
    #[serde(rename = "interface", skip_serializing_if = "BTreeMap::is_empty")]
    pub interfaces: BTreeMap<String, InterfaceResource>,
    #[serde(rename = "http", skip_serializing_if = "BTreeMap::is_empty")]
    pub https: BTreeMap<String, HttpResource>,
    #[serde(rename = "matching", skip_serializing_if = "BTreeMap::is_empty")]
    pub matchings: BTreeMap<String, MatchingResource>,
}

impl GossConfig {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.packages.is_empty()
            && self.addrs.is_empty()
            && self.ports.is_empty()
            && self.services.is_empty()
            && self.users.is_empty()
            && self.groups.is_empty()
            && self.commands.is_empty()
            && self.dns.is_empty()
            && self.processes.is_empty()
            && self.gossfiles.is_empty()
            && self.kernel_params.is_empty()
            && self.mounts.is_empty()
            && self.interfaces.is_empty()
            && self.https.is_empty()
            && self.matchings.is_empty()
    }

    /// Parses a `GossConfig` from a JSON or YAML string with upstream attribute whitelisting.
    /// Unknown top-level keys are ignored matching upstream Go `yaml.v3` / `encoding/json`.
    pub fn parse(data: &str, format: StoreFormat, limits: &SafetyLimits) -> Result<Self> {
        let root: Value = match format {
            StoreFormat::Json => {
                if data.trim().is_empty() {
                    return Err(GossError::Parse("unexpected end of JSON input".into()));
                }
                serde_json::from_str(data).map_err(|e| GossError::Parse(e.to_string()))?
            }
            StoreFormat::Yaml => {
                check_yaml_aliases(data, limits.max_yaml_aliases)?;
                let yv: serde_yaml_ng::Value =
                    serde_yaml_ng::from_str(data).map_err(|e| GossError::Parse(e.to_string()))?;
                yaml_to_json(yv)?
            }
        };

        if root.is_null() {
            return Ok(Self::default());
        }
        let Value::Object(map) = root else {
            return Err(GossError::Parse(
                "cannot unmarshal gossfile: expected top-level mapping".into(),
            ));
        };

        Ok(Self {
            files: parse_resource_map(
                map.get("file"),
                "File",
                FILE_ATTRS,
                |r: &mut FileResource, id| r.id = id,
            )?,
            packages: parse_resource_map(
                map.get("package"),
                "Package",
                PACKAGE_ATTRS,
                |r: &mut PackageResource, id| r.id = id,
            )?,
            addrs: parse_resource_map(
                map.get("addr"),
                "Addr",
                ADDR_ATTRS,
                |r: &mut AddrResource, id| r.id = id,
            )?,
            ports: parse_resource_map(
                map.get("port"),
                "Port",
                PORT_ATTRS,
                |r: &mut PortResource, id| r.id = id,
            )?,
            services: parse_resource_map(
                map.get("service"),
                "Service",
                SERVICE_ATTRS,
                |r: &mut ServiceResource, id| r.id = id,
            )?,
            users: parse_resource_map(
                map.get("user"),
                "User",
                USER_ATTRS,
                |r: &mut UserResource, id| r.id = id,
            )?,
            groups: parse_resource_map(
                map.get("group"),
                "Group",
                GROUP_ATTRS,
                |r: &mut GroupResource, id| r.id = id,
            )?,
            commands: parse_resource_map(
                map.get("command"),
                "Command",
                COMMAND_ATTRS,
                |r: &mut CommandResource, id| r.id = id,
            )?,
            dns: parse_resource_map(
                map.get("dns"),
                "DNS",
                DNS_ATTRS,
                |r: &mut DnsResource, id| r.id = id,
            )?,
            processes: parse_resource_map(
                map.get("process"),
                "Process",
                PROCESS_ATTRS,
                |r: &mut ProcessResource, id| r.id = id,
            )?,
            gossfiles: parse_resource_map(
                map.get("gossfile"),
                "Gossfile",
                GOSSFILE_ATTRS,
                |r: &mut GossfileResource, id| r.path = id,
            )?,
            kernel_params: parse_resource_map(
                map.get("kernel-param"),
                "KernelParam",
                KERNEL_PARAM_ATTRS,
                |r: &mut KernelParamResource, id| r.id = id,
            )?,
            mounts: parse_resource_map(
                map.get("mount"),
                "Mount",
                MOUNT_ATTRS,
                |r: &mut MountResource, id| r.id = id,
            )?,
            interfaces: parse_resource_map(
                map.get("interface"),
                "Interface",
                INTERFACE_ATTRS,
                |r: &mut InterfaceResource, id| r.id = id,
            )?,
            https: parse_resource_map(
                map.get("http"),
                "HTTP",
                HTTP_ATTRS,
                |r: &mut HttpResource, id| r.id = id,
            )?,
            matchings: parse_resource_map(
                map.get("matching"),
                "Matching",
                MATCHING_ATTRS,
                |r: &mut MatchingResource, id| r.id = id,
            )?,
        })
    }

    /// Merges all non-`gossfile` resources from `other` into `self`, overwriting duplicates
    /// with a `[WARN]` log matching `goss_config.go:52`.
    pub fn merge(&mut self, other: Self) {
        merge_map(&mut self.files, "file", other.files);
        merge_map(&mut self.packages, "package", other.packages);
        merge_map(&mut self.addrs, "addr", other.addrs);
        merge_map(&mut self.ports, "port", other.ports);
        merge_map(&mut self.services, "service", other.services);
        merge_map(&mut self.users, "user", other.users);
        merge_map(&mut self.groups, "group", other.groups);
        merge_map(&mut self.commands, "command", other.commands);
        merge_map(&mut self.dns, "dns", other.dns);
        merge_map(&mut self.processes, "process", other.processes);
        merge_map(&mut self.kernel_params, "kernel-param", other.kernel_params);
        merge_map(&mut self.mounts, "mount", other.mounts);
        merge_map(&mut self.interfaces, "interface", other.interfaces);
        merge_map(&mut self.https, "http", other.https);
        merge_map(&mut self.matchings, "matching", other.matchings);
    }

    /// Returns all executable resources in upstream `GossConfig.Resources()` type order.
    pub fn executable_resources(&self) -> Vec<Box<dyn ExecutableResource>> {
        let mut out: Vec<Box<dyn ExecutableResource>> = Vec::new();
        for r in self.commands.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.https.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.addrs.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.dns.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.packages.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.services.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.files.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.processes.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.users.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.groups.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.ports.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.kernel_params.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.mounts.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.interfaces.values() {
            out.push(Box::new(r.clone()));
        }
        for r in self.matchings.values() {
            out.push(Box::new(r.clone()));
        }
        out
    }

    pub fn test_resource_count(&self) -> usize {
        self.commands.len()
            + self.https.len()
            + self.addrs.len()
            + self.dns.len()
            + self.packages.len()
            + self.services.len()
            + self.files.len()
            + self.processes.len()
            + self.users.len()
            + self.groups.len()
            + self.ports.len()
            + self.kernel_params.len()
            + self.mounts.len()
            + self.interfaces.len()
            + self.matchings.len()
    }
}

fn merge_map<V>(dst: &mut BTreeMap<String, V>, typ: &str, src: BTreeMap<String, V>) {
    for (k, v) in src {
        if dst.contains_key(&k) {
            log_msg(
                LogLevel::Warn,
                &format!(
                    "Duplicate key detected: '{typ}: {k}'. The value from a later-loaded goss file has overwritten the previous value."
                ),
            );
        }
        dst.insert(k, v);
    }
}

/// Serializes any `Serialize` value using Goss's canonical 4-space JSON or 4-space YAML format.
pub fn marshal_value<T: Serialize>(value: &T, format: StoreFormat) -> Result<String> {
    match format {
        StoreFormat::Json => {
            let mut buf = Vec::new();
            let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
            let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
            value
                .serialize(&mut ser)
                .map_err(|e| GossError::Render(e.to_string()))?;
            String::from_utf8(buf).map_err(|e| GossError::Render(e.to_string()))
        }
        StoreFormat::Yaml => {
            let yv =
                serde_yaml_ng::to_value(value).map_err(|e| GossError::Render(e.to_string()))?;
            Ok(yaml_emit::emit_yaml(&yv))
        }
    }
}

/// Atomically writes `config` to `file_path` (temp file in same directory + rename),
/// refusing to write an empty config matching upstream `store.go:258`.
pub fn write_config_atomic(
    file_path: &str,
    config: &GossConfig,
    format: StoreFormat,
) -> Result<()> {
    let encoded = marshal_value(config, format)?;
    let empty_encoded = marshal_value(&GossConfig::default(), format)?;
    if encoded == empty_encoded {
        log_plain("Can't write empty configuration file. Please check resource name(s).");
        return Ok(());
    }

    let target = Path::new(file_path);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("goss.yaml");
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{pid}.{nanos}"));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(encoded.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(GossError::Write {
            path: file_path.to_string(),
            message: e.to_string(),
        });
    }

    #[cfg(windows)]
    {
        if target.exists() {
            let backup_path = parent.join(format!(".{file_name}.bak.{pid}.{nanos}"));
            if let Err(e) = fs::rename(target, &backup_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(GossError::Write {
                    path: file_path.to_string(),
                    message: e.to_string(),
                });
            }
            if let Err(e) = fs::rename(&tmp_path, target) {
                let _ = fs::rename(&backup_path, target);
                let _ = fs::remove_file(&tmp_path);
                return Err(GossError::Write {
                    path: file_path.to_string(),
                    message: e.to_string(),
                });
            }
            let _ = fs::remove_file(&backup_path);
            return Ok(());
        }
    }

    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(GossError::Write {
            path: file_path.to_string(),
            message: e.to_string(),
        });
    }
    Ok(())
}

/// Reads a file up to `max_bytes`, failing cleanly if larger.
pub fn read_file_bounded(path: &str, max_bytes: usize) -> Result<String> {
    let file = File::open(path).map_err(|e| GossError::File(format!("open {path}: {e}")))?;
    let mut buf = Vec::new();
    let mut limited = file.take((max_bytes + 1) as u64);
    limited
        .read_to_end(&mut buf)
        .map_err(|e| GossError::File(format!("read {path}: {e}")))?;
    if buf.len() > max_bytes {
        return Err(GossError::FileTooLarge {
            path: path.to_string(),
            limit: max_bytes,
        });
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Converts a `serde_yaml_ng::Value` into `serde_json::Value`, including coercing
/// non-string YAML mapping keys (e.g. integers or booleans) to strings like Go `yaml.v3`.
pub fn yaml_to_json(val: serde_yaml_ng::Value) -> Result<Value> {
    match val {
        serde_yaml_ng::Value::Null => Ok(Value::Null),
        serde_yaml_ng::Value::Bool(b) => Ok(Value::Bool(b)),
        serde_yaml_ng::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::from(i))
            } else if let Some(u) = n.as_u64() {
                Ok(Value::from(u))
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return Err(GossError::Parse(format!("non-finite YAML number: {f}")));
                }
                Ok(crate::matcher::float_to_json_number(f))
            } else {
                Ok(Value::Null)
            }
        }
        serde_yaml_ng::Value::String(s) => Ok(Value::String(s)),
        serde_yaml_ng::Value::Sequence(seq) => {
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                out.push(yaml_to_json(item)?);
            }
            Ok(Value::Array(out))
        }
        serde_yaml_ng::Value::Mapping(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let key = match k {
                    serde_yaml_ng::Value::String(s) => s,
                    serde_yaml_ng::Value::Number(n) => n.to_string(),
                    serde_yaml_ng::Value::Bool(b) => b.to_string(),
                    serde_yaml_ng::Value::Null => "null".to_string(),
                    other => {
                        return Err(GossError::Parse(format!(
                            "unsupported non-scalar YAML mapping key: {other:?}"
                        )));
                    }
                };
                out.insert(key, yaml_to_json(v)?);
            }
            Ok(Value::Object(out))
        }
        serde_yaml_ng::Value::Tagged(tagged) => yaml_to_json(tagged.value),
    }
}

/// Defends against YAML alias-expansion ("billion laughs") payloads before parsing.
pub fn check_yaml_aliases(input: &str, max_aliases: usize) -> Result<()> {
    let bytes = input.as_bytes();
    let mut count = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;
    let mut in_comment = false;

    for i in 0..bytes.len() {
        let b = bytes[i];
        if in_comment {
            if b == b'\n' {
                in_comment = false;
            }
            continue;
        }
        if in_double {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
            continue;
        }
        match b {
            b'"' => in_double = true,
            b'\'' => in_single = true,
            b'#' if i == 0 || bytes[i - 1].is_ascii_whitespace() => in_comment = true,
            b'*' => {
                let prev_delim = i == 0
                    || matches!(
                        bytes[i - 1],
                        b' ' | b'\t' | b'\r' | b'\n' | b':' | b'[' | b',' | b'-'
                    );
                let next_ident = bytes
                    .get(i + 1)
                    .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
                if prev_delim && next_ident {
                    count += 1;
                    if count > max_aliases {
                        return Err(GossError::YamlAliasLimit(max_aliases));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
