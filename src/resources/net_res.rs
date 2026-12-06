use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::matcher::ActualValue;
use crate::platform::{
    AddrConfig, AddrProvider, DnsConfig, DnsProvider, HttpConfig, HttpProvider, InterfaceProvider,
    PortProvider, SystemProvider,
};
use crate::resources::{
    AddOptions, ExecutableResource, Meta, ResourceHeader, TestResult, format_display_id,
    is_excluded, is_false, is_set, is_zero_i64, should_skip, validate_prop,
};

// --- Port ---

pub const PORT_ATTRS: &[&str] = &["title", "meta", "port", "listening", "ip", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PortResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub port: String,
    #[serde(default)]
    pub listening: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl PortResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.port)
    }

    pub fn effective_port(&self) -> &str {
        if self.port.is_empty() {
            &self.id
        } else {
            &self.port
        }
    }

    pub fn from_system(sp: &dyn PortProvider, opts: &AddOptions) -> Result<Self, String> {
        let listening = sp.listening().unwrap_or(false);
        let mut res = Self {
            id: sp.port(),
            listening: Some(Value::Bool(listening)),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "ip")
            && let Ok(ips) = sp.ip()
        {
            res.ip = Some(Value::Array(ips.into_iter().map(Value::String).collect()));
        }
        Ok(res)
    }
}

impl ExecutableResource for PortResource {
    fn type_key(&self) -> &'static str {
        "port"
    }
    fn type_name(&self) -> &'static str {
        "Port"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Port",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sp = sys.port(self.effective_port());
        let mut skip = self.skip;
        let mut results = Vec::new();
        let exp = self.listening.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(
            &hdr,
            "listening",
            exp,
            skip,
            max_line,
            || sp.listening().map(ActualValue::from_bool),
        ));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref ip_exp) = self.ip {
            results.push(validate_prop(&hdr, "ip", ip_exp, skip, max_line, || {
                sp.ip().map(ActualValue::from_strings)
            }));
        }
        results
    }
}

// --- Addr ---

pub const ADDR_ATTRS: &[&str] = &[
    "title",
    "meta",
    "address",
    "local-address",
    "reachable",
    "timeout",
    "skip",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddrResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(
        rename = "local-address",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub local_address: String,
    #[serde(default)]
    pub reachable: Option<Value>,
    #[serde(default)]
    pub timeout: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl AddrResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.address)
    }

    pub fn effective_address(&self) -> &str {
        if self.address.is_empty() {
            &self.id
        } else {
            &self.address
        }
    }

    pub fn from_system(sa: &dyn AddrProvider, opts: &AddOptions) -> Result<Self, String> {
        let reachable = sa.reachable()?;
        Ok(Self {
            id: sa.address(),
            reachable: Some(Value::Bool(reachable)),
            timeout: opts.timeout_ms as i64,
            local_address: opts.local_address.clone(),
            ..Default::default()
        })
    }
}

impl ExecutableResource for AddrResource {
    fn type_key(&self) -> &'static str {
        "addr"
    }
    fn type_name(&self) -> &'static str {
        "Addr"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Addr",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let timeout_ms = if self.timeout <= 0 {
            500
        } else {
            self.timeout as u64
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sa = sys.addr(
            self.effective_address(),
            AddrConfig {
                timeout_ms,
                local_address: self.local_address.clone(),
            },
        );
        let exp = self.reachable.as_ref().unwrap_or(&Value::Null);
        vec![validate_prop(
            &hdr,
            "reachable",
            exp,
            self.skip,
            max_line,
            || sa.reachable().map(ActualValue::from_bool),
        )]
    }
}

// --- DNS ---

pub const DNS_ATTRS: &[&str] = &[
    "title",
    "meta",
    "resolve",
    "resolveable",
    "resolvable",
    "addrs",
    "timeout",
    "server",
    "skip",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DnsResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resolve: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolveable: Option<Value>,
    #[serde(default)]
    pub resolvable: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addrs: Option<Value>,
    #[serde(default)]
    pub timeout: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub server: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl DnsResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.resolve)
    }

    pub fn effective_resolve(&self) -> &str {
        if self.resolve.is_empty() {
            &self.id
        } else {
            &self.resolve
        }
    }

    pub fn from_system(sd: &dyn DnsProvider, opts: &AddOptions) -> Result<Self, String> {
        let host = if sd.qtype().is_empty() {
            sd.host()
        } else {
            format!("{}:{}", sd.qtype(), sd.host())
        };
        let resolvable = sd.resolvable()?;
        let mut res = Self {
            id: host,
            resolvable: Some(Value::Bool(resolvable)),
            timeout: opts.timeout_ms as i64,
            server: sd.server(),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "addrs") {
            let addrs = sd.addrs().unwrap_or_default();
            res.addrs = Some(Value::Array(addrs.into_iter().map(Value::String).collect()));
        }
        Ok(res)
    }
}

impl ExecutableResource for DnsResource {
    fn type_key(&self) -> &'static str {
        "dns"
    }
    fn type_name(&self) -> &'static str {
        "DNS"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "DNS",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let timeout_ms = if self.timeout <= 0 {
            500
        } else {
            self.timeout as u64
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sd = sys.dns(
            self.effective_resolve(),
            DnsConfig {
                timeout_ms,
                server: self.server.clone(),
            },
        );
        let mut skip = self.skip;
        let mut results = Vec::new();
        let resolvable_exp = self
            .resolvable
            .as_ref()
            .or(self.resolveable.as_ref())
            .unwrap_or(&Value::Null);
        results.push(validate_prop(
            &hdr,
            "resolvable",
            resolvable_exp,
            skip,
            max_line,
            || sd.resolvable().map(ActualValue::from_bool),
        ));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref exp) = self.addrs {
            results.push(validate_prop(&hdr, "addrs", exp, skip, max_line, || {
                sd.addrs().map(ActualValue::from_strings)
            }));
        }
        results
    }
}

// --- Interface ---

pub const INTERFACE_ATTRS: &[&str] = &["title", "meta", "name", "exists", "addrs", "mtu", "skip"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InterfaceResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub exists: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addrs: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
}

impl InterfaceResource {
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

    pub fn from_system(si: &dyn InterfaceProvider, opts: &AddOptions) -> Result<Self, String> {
        let exists = si.exists().unwrap_or(false);
        let mut res = Self {
            id: si.name(),
            exists: Some(Value::Bool(exists)),
            ..Default::default()
        };
        if !is_excluded(&opts.exclude_attrs, "addrs")
            && let Ok(v) = si.addrs()
        {
            res.addrs = Some(Value::Array(v.into_iter().map(Value::String).collect()));
        }
        if !is_excluded(&opts.exclude_attrs, "mtu")
            && let Ok(v) = si.mtu()
        {
            res.mtu = Some(Value::from(v));
        }
        Ok(res)
    }
}

impl ExecutableResource for InterfaceResource {
    fn type_key(&self) -> &'static str {
        "interface"
    }
    fn type_name(&self) -> &'static str {
        "Interface"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "Interface",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let si = sys.interface(self.effective_name());
        let mut skip = self.skip;
        let mut results = Vec::new();
        let ex = self.exists.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(&hdr, "exists", ex, skip, max_line, || {
            si.exists().map(ActualValue::from_bool)
        }));
        if should_skip(&results) {
            skip = true;
        }
        if let Some(ref exp) = self.addrs {
            results.push(validate_prop(&hdr, "addrs", exp, skip, max_line, || {
                si.addrs().map(ActualValue::from_strings)
            }));
        }
        if let Some(ref exp) = self.mtu {
            results.push(validate_prop(&hdr, "mtu", exp, skip, max_line, || {
                si.mtu().map(ActualValue::from_i64)
            }));
        }
        results
    }
}

// --- HTTP ---

pub const HTTP_ATTRS: &[&str] = &[
    "title",
    "meta",
    "url",
    "method",
    "status",
    "allow-insecure",
    "no-follow-redirects",
    "timeout",
    "request-headers",
    "request-body",
    "headers",
    "body",
    "username",
    "password",
    "ca-file",
    "cert-file",
    "key-file",
    "skip",
    "proxy",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HttpResource {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Meta>,
    #[serde(skip)]
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub method: String,
    #[serde(default)]
    pub status: Option<Value>,
    #[serde(rename = "allow-insecure", default)]
    pub allow_insecure: bool,
    #[serde(rename = "no-follow-redirects", default)]
    pub no_follow_redirects: bool,
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub timeout: i64,
    #[serde(
        rename = "request-headers",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub request_headers: Vec<String>,
    #[serde(
        rename = "request-body",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub request_body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub username: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(rename = "ca-file", default, skip_serializing_if = "String::is_empty")]
    pub ca_file: String,
    #[serde(
        rename = "cert-file",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub cert_file: String,
    #[serde(rename = "key-file", default, skip_serializing_if = "String::is_empty")]
    pub key_file: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proxy: String,
}

impl HttpResource {
    pub fn display_id(&self) -> String {
        format_display_id(&self.id, &self.url)
    }

    pub fn effective_url(&self) -> &str {
        if self.url.is_empty() {
            &self.id
        } else {
            &self.url
        }
    }

    pub fn from_system(sh: &dyn HttpProvider, opts: &AddOptions) -> Result<Self, String> {
        let status = sh.status()?;
        Ok(Self {
            id: sh.url(),
            status: Some(Value::from(status)),
            request_headers: Vec::new(),
            headers: None,
            body: Some(Value::Array(Vec::new())),
            allow_insecure: opts.allow_insecure,
            no_follow_redirects: opts.no_follow_redirects,
            timeout: opts.timeout_ms as i64,
            username: opts.username.clone(),
            password: opts.password.clone(),
            proxy: opts.proxy.clone(),
            ..Default::default()
        })
    }
}

impl ExecutableResource for HttpResource {
    fn type_key(&self) -> &'static str {
        "http"
    }
    fn type_name(&self) -> &'static str {
        "HTTP"
    }
    fn set_skip(&mut self) {
        self.skip = true;
    }

    fn validate(&self, sys: &dyn SystemProvider) -> Vec<TestResult> {
        let hdr = ResourceHeader {
            resource_type: "HTTP",
            resource_id: self.display_id(),
            title: &self.title,
            meta: self.meta.as_ref(),
        };
        let timeout_ms = if self.timeout <= 0 {
            5000
        } else {
            self.timeout as u64
        };
        let max_line = sys.limits().max_scan_line_bytes;
        let sh = sys.http(
            self.effective_url(),
            HttpConfig {
                method: self.method.clone(),
                timeout_ms,
                allow_insecure: self.allow_insecure,
                no_follow_redirects: self.no_follow_redirects,
                request_headers: self.request_headers.clone(),
                request_body: self.request_body.clone(),
                username: self.username.clone(),
                password: self.password.clone(),
                ca_file: self.ca_file.clone(),
                cert_file: self.cert_file.clone(),
                key_file: self.key_file.clone(),
                proxy: self.proxy.clone(),
            },
        );
        let mut skip = self.skip;
        let mut results = Vec::new();
        let st_exp = self.status.as_ref().unwrap_or(&Value::Null);
        results.push(validate_prop(
            &hdr,
            "status",
            st_exp,
            skip,
            max_line,
            || sh.status().map(ActualValue::from_i64),
        ));
        if should_skip(&results) {
            skip = true;
        }
        if is_set(&self.headers)
            && let Some(ref exp) = self.headers
        {
            results.push(validate_prop(&hdr, "Headers", exp, skip, max_line, || {
                sh.headers().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*strings.Reader",
                })
            }));
        }
        if is_set(&self.body)
            && let Some(ref exp) = self.body
        {
            results.push(validate_prop(&hdr, "Body", exp, skip, max_line, || {
                sh.body().map(|r| ActualValue::Reader {
                    reader: r,
                    type_label: "*http.bodyEOFSignal",
                })
            }));
        }
        results
    }
}
