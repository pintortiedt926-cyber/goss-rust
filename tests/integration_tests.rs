use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use goss_rs::config::loader::{load_goss_config, render_goss_config};
use goss_rs::config::{GossConfig, StoreFormat, check_yaml_aliases};
use goss_rs::engine::{ValidateOptions, run_validation, validate_with_factory};
use goss_rs::error::{EXIT_CONFIG_ERROR, EXIT_NAGIOS_CRITICAL, GossError, SafetyLimits};
use goss_rs::format::{ColorMode, OutputConfig, get_formatter};
use goss_rs::generate::{add_resources_with_sys, autoadd_resources_with_sys};
use goss_rs::platform::{
    AddrConfig, AddrProvider, CommandProvider, DnsConfig, DnsProvider, FileProvider, GroupProvider,
    HttpConfig, HttpProvider, InterfaceProvider, KernelParamProvider, MountProvider,
    PackageProvider, PortEntry, PortProvider, ProcessProvider, ServiceProvider, SysResult,
    SystemProvider, UserProvider,
};
use goss_rs::resources::{AddOptions, RESULT_FAIL, RESULT_SKIP, RESULT_SUCCESS};
use goss_rs::server::{ServeOptions, serve_with_listener};

// --- Mock SystemProvider covering all 14 system-backed resource types ---

#[derive(Clone, Default)]
struct MockSystem {
    limits: SafetyLimits,
    file_exists: bool,
    pkg_installed: bool,
    svc_enabled: bool,
    svc_running: bool,
    port_listening: bool,
    addr_reachable: bool,
    user_exists: bool,
    group_exists: bool,
    cmd_status: i64,
    cmd_stdout: String,
    cmd_stderr: String,
    dns_resolvable: bool,
    proc_running: bool,
    kparam_value: String,
    mount_exists: bool,
    iface_exists: bool,
    http_status: i64,
    call_counter: Arc<AtomicUsize>,
}

impl MockSystem {
    fn all_present() -> Self {
        Self {
            limits: SafetyLimits::default(),
            file_exists: true,
            pkg_installed: true,
            svc_enabled: true,
            svc_running: true,
            port_listening: true,
            addr_reachable: true,
            user_exists: true,
            group_exists: true,
            cmd_status: 0,
            cmd_stdout: "hello stdout\nsecond line\n".into(),
            cmd_stderr: String::new(),
            dns_resolvable: true,
            proc_running: true,
            kparam_value: "1".into(),
            mount_exists: true,
            iface_exists: true,
            http_status: 200,
            call_counter: Arc::new(AtomicUsize::new(0)),
        }
    }
}

struct MockFile(String, bool);
impl FileProvider for MockFile {
    fn path(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn contents(&self) -> SysResult<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(b"alpha\nbeta\ngamma\n".to_vec())))
    }
    fn mode(&self) -> SysResult<String> {
        Ok("0644".into())
    }
    fn size(&self) -> SysResult<i64> {
        Ok(17)
    }
    fn filetype(&self) -> SysResult<String> {
        Ok("file".into())
    }
    fn owner(&self) -> SysResult<String> {
        Ok("root".into())
    }
    fn uid(&self) -> SysResult<i64> {
        Ok(0)
    }
    fn group(&self) -> SysResult<String> {
        Ok("root".into())
    }
    fn gid(&self) -> SysResult<i64> {
        Ok(0)
    }
    fn linked_to(&self) -> SysResult<String> {
        Ok("/target/file".into())
    }
    fn md5(&self) -> SysResult<String> {
        Ok("d41d8cd98f00b204e9800998ecf8427e".into())
    }
    fn sha256(&self) -> SysResult<String> {
        Ok("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into())
    }
    fn sha512(&self) -> SysResult<String> {
        Ok("cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e".into())
    }
}

struct MockPkg(String, bool);
impl PackageProvider for MockPkg {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn installed(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn versions(&self) -> SysResult<Vec<String>> {
        Ok(vec!["2.4.62-1".into()])
    }
}

struct MockSvc(String, bool, bool);
impl ServiceProvider for MockSvc {
    fn service(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1 || self.2)
    }
    fn enabled(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn running(&self) -> SysResult<bool> {
        Ok(self.2)
    }
    fn runlevels(&self) -> SysResult<Vec<String>> {
        Ok(vec!["default".into()])
    }
}

struct MockPort(String, bool);
impl PortProvider for MockPort {
    fn port(&self) -> String {
        if self.0.contains(':') {
            self.0.clone()
        } else {
            format!("tcp:{}", self.0)
        }
    }
    fn listening(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn ip(&self) -> SysResult<Vec<String>> {
        Ok(vec!["127.0.0.1".into()])
    }
}

struct MockAddr(String, bool);
impl AddrProvider for MockAddr {
    fn address(&self) -> String {
        if self.0.contains("://") {
            self.0.clone()
        } else {
            format!("tcp://{}", self.0)
        }
    }
    fn reachable(&self) -> SysResult<bool> {
        Ok(self.1)
    }
}

struct MockUser(String, bool);
impl UserProvider for MockUser {
    fn username(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn uid(&self) -> SysResult<i64> {
        Ok(1000)
    }
    fn gid(&self) -> SysResult<i64> {
        Ok(1000)
    }
    fn groups(&self) -> SysResult<Vec<String>> {
        Ok(vec!["adm".into(), "demo".into()])
    }
    fn home(&self) -> SysResult<String> {
        Ok("/home/demo".into())
    }
    fn shell(&self) -> SysResult<String> {
        Ok("/bin/bash".into())
    }
}

struct MockGroup(String, bool);
impl GroupProvider for MockGroup {
    fn groupname(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn gid(&self) -> SysResult<i64> {
        Ok(1000)
    }
}

struct MockCmd(String, i64, String, String);
impl CommandProvider for MockCmd {
    fn command(&self) -> String {
        self.0.clone()
    }
    fn exit_status(&self) -> SysResult<i64> {
        Ok(self.1)
    }
    fn stdout(&self) -> SysResult<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(self.2.as_bytes().to_vec())))
    }
    fn stderr(&self) -> SysResult<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(self.3.as_bytes().to_vec())))
    }
}

struct MockDns(String, bool, String);
impl DnsProvider for MockDns {
    fn host(&self) -> String {
        self.0.clone()
    }
    fn qtype(&self) -> String {
        String::new()
    }
    fn server(&self) -> String {
        self.2.clone()
    }
    fn resolvable(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn addrs(&self) -> SysResult<Vec<String>> {
        Ok(vec!["127.0.0.1".into()])
    }
}

struct MockProc(String, bool);
impl ProcessProvider for MockProc {
    fn executable(&self) -> String {
        self.0.clone()
    }
    fn running(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn pids(&self) -> SysResult<Vec<i32>> {
        Ok(if self.1 { vec![4242] } else { vec![] })
    }
}

struct MockKParam(String, String);
impl KernelParamProvider for MockKParam {
    fn key(&self) -> String {
        self.0.clone()
    }
    fn value(&self) -> SysResult<String> {
        Ok(self.1.clone())
    }
}

struct MockMount(String, bool);
impl MountProvider for MockMount {
    fn mountpoint(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn opts(&self) -> SysResult<Vec<String>> {
        Ok(vec!["rw".into(), "relatime".into()])
    }
    fn vfs_opts(&self) -> SysResult<Vec<String>> {
        Ok(vec!["mode=755".into()])
    }
    fn source(&self) -> SysResult<String> {
        Ok("tmpfs".into())
    }
    fn filesystem(&self) -> SysResult<String> {
        Ok("tmpfs".into())
    }
    fn usage(&self) -> SysResult<i64> {
        Ok(25)
    }
}

struct MockIface(String, bool);
impl InterfaceProvider for MockIface {
    fn name(&self) -> String {
        self.0.clone()
    }
    fn exists(&self) -> SysResult<bool> {
        Ok(self.1)
    }
    fn addrs(&self) -> SysResult<Vec<String>> {
        Ok(vec!["127.0.0.1/8".into(), "::1/128".into()])
    }
    fn mtu(&self) -> SysResult<i64> {
        Ok(65536)
    }
}

struct MockHttp(String, i64);
impl HttpProvider for MockHttp {
    fn url(&self) -> String {
        self.0.clone()
    }
    fn status(&self) -> SysResult<i64> {
        Ok(self.1)
    }
    fn headers(&self) -> SysResult<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(
            b"Content-Type: application/json\nX-Test: ok".to_vec(),
        )))
    }
    fn body(&self) -> SysResult<Box<dyn Read>> {
        Ok(Box::new(Cursor::new(b"{\"status\":\"healthy\"}".to_vec())))
    }
}

impl SystemProvider for MockSystem {
    fn limits(&self) -> &SafetyLimits {
        &self.limits
    }
    fn file(&self, path: &str) -> Box<dyn FileProvider> {
        self.call_counter.fetch_add(1, Ordering::Relaxed);
        Box::new(MockFile(path.into(), self.file_exists))
    }
    fn package(&self, name: &str) -> Box<dyn PackageProvider> {
        Box::new(MockPkg(name.into(), self.pkg_installed))
    }
    fn service(&self, name: &str) -> Box<dyn ServiceProvider> {
        Box::new(MockSvc(name.into(), self.svc_enabled, self.svc_running))
    }
    fn port(&self, port: &str) -> Box<dyn PortProvider> {
        Box::new(MockPort(port.into(), self.port_listening))
    }
    fn addr(&self, address: &str, _cfg: AddrConfig) -> Box<dyn AddrProvider> {
        Box::new(MockAddr(address.into(), self.addr_reachable))
    }
    fn user(&self, username: &str) -> Box<dyn UserProvider> {
        Box::new(MockUser(username.into(), self.user_exists))
    }
    fn group(&self, groupname: &str) -> Box<dyn GroupProvider> {
        Box::new(MockGroup(groupname.into(), self.group_exists))
    }
    fn command(&self, cmd: &str, _timeout_ms: u64) -> Box<dyn CommandProvider> {
        self.call_counter.fetch_add(1, Ordering::Relaxed);
        Box::new(MockCmd(
            cmd.into(),
            self.cmd_status,
            self.cmd_stdout.clone(),
            self.cmd_stderr.clone(),
        ))
    }
    fn dns(&self, host: &str, cfg: DnsConfig) -> Box<dyn DnsProvider> {
        Box::new(MockDns(host.into(), self.dns_resolvable, cfg.server))
    }
    fn process(&self, comm: &str) -> Box<dyn ProcessProvider> {
        Box::new(MockProc(comm.into(), self.proc_running))
    }
    fn kernel_param(&self, key: &str) -> Box<dyn KernelParamProvider> {
        Box::new(MockKParam(key.into(), self.kparam_value.clone()))
    }
    fn mount(&self, mountpoint: &str, _timeout_ms: u64) -> Box<dyn MountProvider> {
        Box::new(MockMount(mountpoint.into(), self.mount_exists))
    }
    fn interface(&self, name: &str) -> Box<dyn InterfaceProvider> {
        Box::new(MockIface(name.into(), self.iface_exists))
    }
    fn http(&self, url: &str, _cfg: HttpConfig) -> Box<dyn HttpProvider> {
        Box::new(MockHttp(url.into(), self.http_status))
    }
    fn ports_with_pids(&self) -> HashMap<String, Vec<PortEntry>> {
        HashMap::from([(
            "tcp:8080".into(),
            vec![PortEntry {
                ip: "127.0.0.1".into(),
                pid: "4242".into(),
            }],
        )])
    }
}

#[test]
fn validates_all_15_executable_resources_and_property_names() {
    let yaml = r#"
file:
  app-cfg:
    title: App Config
    meta:
      env: test
    path: /etc/app.conf
    exists: true
    mode: "0644"
    size: 17
    owner: root
    uid: 0
    group: root
    gid: 0
    linked-to: /target/file
    filetype: file
    contents: [alpha, "/^beta$/", "!delta"]
    md5: d41d8cd98f00b204e9800998ecf8427e
    sha256: e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
    sha512: cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e
package:
  httpd:
    installed: true
    versions: ["2.4.62-1"]
service:
  nginx:
    enabled: true
    running: true
    runlevels: [default]
port:
  tcp:8080:
    listening: true
    ip: [127.0.0.1]
addr:
  tcp://127.0.0.1:8080:
    reachable: true
user:
  demo:
    exists: true
    uid: 1000
    gid: 1000
    groups: [adm, demo]
    home: /home/demo
    shell: /bin/bash
group:
  demo:
    exists: true
    gid: 1000
command:
  say-hi:
    exec: echo hello
    exit-status: 0
    stdout: [hello stdout]
    stderr: []
dns:
  legacy-dns:
    resolve: example.local
    resolveable: true
    addrs: [127.0.0.1]
process:
  demo-proc:
    running: true
kernel-param:
  net.ipv4.ip_forward:
    value: "1"
mount:
  /run:
    exists: true
    opts: [rw]
    vfs-opts: [mode=755]
    source: tmpfs
    filesystem: tmpfs
    usage:
      lt: 80
interface:
  lo:
    exists: true
    addrs: [127.0.0.1/8]
    mtu: 65536
http:
  api-health:
    url: http://127.0.0.1/health
    status: 200
    headers: ["Content-Type: application/json"]
    body:
      gjson:
        status: healthy
matching:
  check-val:
    content: "ok"
    matches: "ok"
"#;
    let cfg = GossConfig::parse(yaml, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();
    let sys = MockSystem::all_present();
    let groups = run_validation(&sys, &cfg, &[], 8);
    let flat: Vec<_> = groups.into_iter().flatten().collect();
    assert!(flat.len() >= 38, "got only {} assertions", flat.len());
    for tr in &flat {
        assert_eq!(
            tr.result, RESULT_SUCCESS,
            "failed {}:{}:{}: err={:?} mr={:?}",
            tr.resource_type, tr.resource_id, tr.property, tr.err, tr.matcher_result
        );
    }
    // Verify exact upstream quirk property names
    assert!(
        flat.iter()
            .any(|r| r.resource_type == "Package" && r.property == "version")
    );
    assert!(
        flat.iter()
            .any(|r| r.resource_type == "File" && r.property == "linkedto")
    );
    assert!(
        flat.iter()
            .any(|r| r.resource_type == "File" && r.resource_id == "app-cfg: /etc/app.conf")
    );
    assert!(
        flat.iter()
            .any(|r| r.resource_type == "HTTP" && r.property == "Headers")
    );
    assert!(
        flat.iter()
            .any(|r| r.resource_type == "HTTP" && r.property == "Body")
    );
}

#[test]
fn skips_dependent_properties_when_primary_check_fails_or_false() {
    let yaml = r#"
file:
  /missing:
    exists: false
    mode: "0644"
    owner: root
package:
  absent:
    installed: true
    versions: ["1.0"]
"#;
    let cfg = GossConfig::parse(yaml, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();
    let mut sys = MockSystem::all_present();
    sys.file_exists = false;
    sys.pkg_installed = false;
    let flat: Vec<_> = run_validation(&sys, &cfg, &[], 4)
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(
        flat.iter()
            .find(|r| r.resource_id == "/missing" && r.property == "exists")
            .unwrap()
            .result,
        RESULT_SUCCESS
    );
    assert_eq!(
        flat.iter()
            .find(|r| r.resource_id == "/missing" && r.property == "mode")
            .unwrap()
            .result,
        RESULT_SKIP
    );
    assert_eq!(
        flat.iter()
            .find(|r| r.resource_id == "absent" && r.property == "installed")
            .unwrap()
            .result,
        RESULT_FAIL
    );
    assert_eq!(
        flat.iter()
            .find(|r| r.resource_id == "absent" && r.property == "version")
            .unwrap()
            .result,
        RESULT_SKIP
    );
}

#[test]
fn recursive_imports_globs_skip_override_and_cycle_detection() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    fs::write(
        dir.path().join("sub/a.yaml"),
        "matching:\n  k:\n    content: from_a\n    matches: from_a\n  only_a:\n    content: {{.Vars.who}}\n    matches: alice\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("sub/b.yaml"),
        "matching:\n  k:\n    content: from_b\n    matches: from_b\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("root.yaml"),
        r#"
matching:
  k:
    content: from_root
    matches: from_root
gossfile:
  sub/*.yaml: {}
  skipped-missing:
    file: does-not-exist.yaml
    skip: true
"#,
    )
    .unwrap();

    let rendered = render_goss_config(
        dir.path().join("root.yaml").to_str().unwrap(),
        "",
        r#"{"who":"alice"}"#,
        false,
        &SafetyLimits::default(),
    )
    .unwrap();
    assert!(rendered.contains("from_b"));
    assert!(!rendered.contains("from_root"));
    assert!(rendered.contains("alice"));

    // Cycle detection (max depth 50)
    fs::write(
        dir.path().join("loop_a.yaml"),
        "gossfile:\n  loop_b.yaml: {}\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("loop_b.yaml"),
        "gossfile:\n  loop_a.yaml: {}\n",
    )
    .unwrap();
    let err = load_goss_config(
        dir.path().join("loop_a.yaml").to_str().unwrap(),
        "",
        "",
        false,
        &SafetyLimits::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("max depth of 50 reached"), "{err}");

    // Unmatched glob
    fs::write(
        dir.path().join("bad_glob.yaml"),
        "gossfile:\n  nope/*.yaml: {}\n",
    )
    .unwrap();
    let err = load_goss_config(
        dir.path().join("bad_glob.yaml").to_str().unwrap(),
        "",
        "",
        false,
        &SafetyLimits::default(),
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("no matched files were found"),
        "{err}"
    );

    // Unknown resource attribute -> exit 78
    fs::write(
        dir.path().join("bad_attr.yaml"),
        "matching:\n  x:\n    content: 1\n    matches: 1\n    bogus: true\n",
    )
    .unwrap();
    let (code, err) = goss_rs::validate_file(
        dir.path().join("bad_attr.yaml").to_str().unwrap(),
        "",
        "",
        "ERROR",
        &ValidateOptions::default(),
        &mut Vec::new(),
    );
    assert_eq!(code, EXIT_CONFIG_ERROR);
    assert!(
        err.unwrap()
            .to_string()
            .contains("invalid Attribute for Matching:x: bogus")
    );

    // YAML alias bomb guard
    let bomb = format!("a: &a [x]\nb: [{}]\n", vec!["*a"; 40].join(", "));
    assert!(matches!(
        check_yaml_aliases(&bomb, 10),
        Err(GossError::YamlAliasLimit(10))
    ));
}

#[test]
fn retry_succeeds_and_times_out_with_exit_3() {
    let yaml = "command:\n  check:\n    exit-status: 0\n";
    let cfg = GossConfig::parse(yaml, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();

    // Succeeds on 2nd attempt
    let attempts = Arc::new(AtomicUsize::new(0));
    let a2 = Arc::clone(&attempts);
    let opts = ValidateOptions {
        output_format: "silent".into(),
        sleep: Duration::from_millis(10),
        retry_timeout: Duration::from_millis(500),
        color: ColorMode::Never,
        ..Default::default()
    };
    let mut out = Vec::new();
    let code = validate_with_factory(&cfg, &opts, &mut out, move || {
        let n = a2.fetch_add(1, Ordering::SeqCst);
        let mut s = MockSystem::all_present();
        s.cmd_status = if n == 0 { 1 } else { 0 };
        Box::new(s)
    })
    .unwrap();
    assert_eq!(code, 0);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);

    // Times out -> RetryTimeout (exit 3)
    let opts_fail = ValidateOptions {
        output_format: "silent".into(),
        sleep: Duration::from_millis(30),
        retry_timeout: Duration::from_millis(45),
        color: ColorMode::Never,
        ..Default::default()
    };
    let err = validate_with_factory(&cfg, &opts_fail, &mut Vec::new(), || {
        let mut s = MockSystem::all_present();
        s.cmd_status = 1;
        Box::new(s)
    })
    .unwrap_err();
    assert!(matches!(err, GossError::RetryTimeout(_)));
    assert_eq!(goss_rs::engine::error_exit_code(&err), 3);
}

#[test]
fn all_9_formatters_and_options_exit_codes() {
    let yaml = r#"
matching:
  pass_case:
    title: Passing check
    meta:
      tag: smoke
    content: "ok"
    matches: "ok"
  fail_case:
    content: "a < b & c"
    matches: "expected"
  skip_case:
    content: "x"
    matches: "y"
    skip: true
"#;
    let cfg = GossConfig::parse(yaml, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();
    let sys = MockSystem::all_present();
    let groups = run_validation(&sys, &cfg, &[], 1);

    let expected_codes = [
        ("rspecish", 1),
        ("documentation", 1),
        ("json", 1),
        ("structured", 0),
        ("junit", 1),
        ("nagios", EXIT_NAGIOS_CRITICAL),
        ("prometheus", 0),
        ("tap", 1),
        ("silent", 1),
    ];

    for (name, want_code) in expected_codes {
        let fmt = get_formatter(name).unwrap();
        let mut buf = Vec::new();
        let ocfg = OutputConfig {
            format_options: vec![
                "sort".into(),
                "pretty".into(),
                "perfdata".into(),
                "verbose".into(),
            ],
            use_color: false,
        };
        let code = fmt.output(&mut buf, groups.clone(), &ocfg);
        assert_eq!(code, want_code, "formatter {name} exit code");
        let text = String::from_utf8(buf).unwrap();
        match name {
            "silent" => assert!(text.is_empty()),
            "json" => {
                let v: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(v["summary"]["test-count"], json!(3));
                assert_eq!(v["summary"]["failed-count"], json!(1));
                assert_eq!(v["summary"]["skipped-count"], json!(1));
                // In JSON, skipped test has successful: true
                let skip_item = v["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["resource-id"] == "skip_case")
                    .unwrap();
                assert_eq!(skip_item["successful"], json!(true));
            }
            "structured" => {
                let v: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(v["summary"]["test-count"], json!(3));
                assert_eq!(v["summary"]["failed-count"], json!(1));
            }
            "junit" => {
                assert!(text.contains("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
                assert!(text.contains("failures=\"1\" skipped=\"1\""));
                assert!(text.contains("&lt;"));
                assert!(text.contains("&amp;"));
                assert!(text.contains("<skipped/>"));
            }
            "nagios" => {
                assert!(text.starts_with("GOSS CRITICAL - Count: 3, Failed: 1, Skipped: 1"));
                assert!(text.contains("|total=3 failed=1 skipped=1"));
                assert!(text.contains("Fail 1 - "));
            }
            "prometheus" => {
                assert!(text.contains("goss_tests_outcomes_total{outcome=\"fail\",resource_id=\"fail_case\",type=\"matching\"} 1"));
                assert!(text.contains("goss_tests_run_outcomes_total{outcome=\"fail\"} 1"));
            }
            "tap" => {
                assert!(text.starts_with("1..3\n"));
                assert!(text.contains("not ok "));
                assert!(text.contains("# SKIP "));
            }
            _ => {}
        }
    }
}

#[test]
fn add_and_autoadd_preserve_title_meta_and_exclude_attrs() {
    let dir = TempDir::new().unwrap();
    let spec = dir.path().join("goss.yaml");
    fs::write(
        &spec,
        "file:\n  /etc/demo:\n    title: Keep Me\n    meta:\n      owner: ops\n    exists: false\n    contents: []\nmatching:\n  untouched:\n    content: 1\n    matches: 1\n",
    )
    .unwrap();

    let sys = MockSystem::all_present();
    let opts = AddOptions {
        exclude_attrs: vec!["mode".into(), "gid".into()],
        ..Default::default()
    };
    add_resources_with_sys(
        spec.to_str().unwrap(),
        "File",
        &["/etc/demo".into()],
        &opts,
        &sys,
        false,
        &SafetyLimits::default(),
    )
    .unwrap();
    add_resources_with_sys(
        spec.to_str().unwrap(),
        "Group",
        &["demo".into()],
        &opts,
        &sys,
        false,
        &SafetyLimits::default(),
    )
    .unwrap();

    let content = fs::read_to_string(&spec).unwrap();
    let parsed = GossConfig::parse(&content, StoreFormat::Yaml, &SafetyLimits::default()).unwrap();
    let f = &parsed.files["/etc/demo"];
    assert_eq!(f.title, "Keep Me");
    assert_eq!(
        f.meta.as_ref().unwrap().get("owner"),
        Some(&Value::String("ops".into()))
    );
    assert_eq!(f.exists, Some(Value::Bool(true)));
    assert!(f.mode.is_none(), "mode should have been excluded");
    assert!(
        parsed.groups["demo"].gid.is_none(),
        "gid should be excluded"
    );
    assert!(parsed.matchings.contains_key("untouched"));

    // autoadd detects process + its listening port tcp:8080
    let auto_spec = dir.path().join("auto.json");
    autoadd_resources_with_sys(
        auto_spec.to_str().unwrap(),
        &["demo-proc".into()],
        &sys,
        false,
        &SafetyLimits::default(),
    )
    .unwrap();
    let auto_raw = fs::read_to_string(&auto_spec).unwrap();
    let auto_cfg =
        GossConfig::parse(&auto_raw, StoreFormat::Json, &SafetyLimits::default()).unwrap();
    assert!(auto_cfg.processes.contains_key("demo-proc"));
    assert!(auto_cfg.ports.contains_key("tcp:8080"));
}

#[test]
fn live_local_tcp_http_and_dns_fixtures() {
    // 1. Local TCP + HTTP server
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    listener.set_nonblocking(true).unwrap();
    let srv_thread = thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let resp = if req.starts_with("GET /redirect ") {
                        "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                    } else if req.starts_with("GET /auth ") {
                        if req.contains("Authorization: Basic dXNlcjpzZWNyZXQ=") {
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_string()
                        } else {
                            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndeny".to_string()
                        }
                    } else if req.starts_with("PUT /echo ") {
                        let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    } else {
                        let has_ua = req.contains(&format!("goss/{}", goss_rs::VERSION));
                        let body = format!("{{\"ok\":true,\"ua\":{has_ua}}}");
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Custom: val\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        )
                    };
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    // 2. Local UDP DNS server responding to A, TXT, MX
    let dns_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let dns_addr = dns_sock.local_addr().unwrap();
    dns_sock
        .set_read_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    let stop_dns = Arc::clone(&stop);
    let dns_thread = thread::spawn(move || {
        let mut buf = [0u8; 512];
        while !stop_dns.load(Ordering::Relaxed) {
            if let Ok((n, peer)) = dns_sock.recv_from(&mut buf)
                && n >= 17
            {
                // Locate end of QNAME
                let mut p = 12usize;
                while p < n && buf[p] != 0 {
                    p += 1 + buf[p] as usize;
                }
                if p + 5 <= n {
                    let qtype = u16::from_be_bytes([buf[p + 1], buf[p + 2]]);
                    let q_end = p + 5;
                    let mut resp = Vec::new();
                    resp.extend_from_slice(&buf[0..2]); // ID
                    resp.extend_from_slice(&0x8180u16.to_be_bytes()); // standard response, noerror
                    resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
                    let rdata: Option<Vec<u8>> = match qtype {
                        1 => Some(vec![192, 0, 2, 42]), // A
                        16 => {
                            let s = b"Hello DNS";
                            let mut v = vec![s.len() as u8];
                            v.extend_from_slice(s);
                            Some(v)
                        }
                        15 => {
                            // MX 10 mail.test.
                            let mut v = vec![0, 10];
                            v.extend_from_slice(b"\x04mail\x04test\x00");
                            Some(v)
                        }
                        _ => None,
                    };
                    if let Some(rd) = rdata {
                        resp.extend_from_slice(&1u16.to_be_bytes()); // ANCOUNT=1
                        resp.extend_from_slice(&0u16.to_be_bytes());
                        resp.extend_from_slice(&0u16.to_be_bytes());
                        resp.extend_from_slice(&buf[12..q_end]); // echo question
                        resp.extend_from_slice(&[0xC0, 0x0C]); // pointer to QNAME
                        resp.extend_from_slice(&qtype.to_be_bytes());
                        resp.extend_from_slice(&1u16.to_be_bytes()); // IN
                        resp.extend_from_slice(&60u32.to_be_bytes()); // TTL
                        resp.extend_from_slice(&(rd.len() as u16).to_be_bytes());
                        resp.extend_from_slice(&rd);
                    } else {
                        resp.extend_from_slice(&0u16.to_be_bytes());
                        resp.extend_from_slice(&0u16.to_be_bytes());
                        resp.extend_from_slice(&0u16.to_be_bytes());
                        resp.extend_from_slice(&buf[12..q_end]);
                    }
                    let _ = dns_sock.send_to(&resp, peer);
                }
            }
        }
    });

    let spec = format!(
        r#"
addr:
  tcp://{addr}:
    reachable: true
    timeout: 1000
  tcp://127.0.0.1:1:
    reachable: false
    timeout: 200
http:
  http://{addr}/ok:
    status: 200
    headers: ["Content-Type: application/json", "X-Custom: val"]
    body:
      gjson:
        ok: true
        ua: true
  http://{addr}/redirect:
    status: 302
    no-follow-redirects: true
  redirect-follow:
    url: http://{addr}/redirect
    status: 200
  auth-ok:
    url: http://{addr}/auth
    username: user
    password: secret
    status: 200
    body: ["ok"]
  auth-fail:
    url: http://{addr}/auth
    username: user
    password: wrong
    status: 401
  put-echo:
    url: http://{addr}/echo
    method: PUT
    request-body: '{{"k":"v"}}'
    status: 200
    body:
      gjson:
        k: v
dns:
  A:host.test:
    resolvable: true
    server: {dns_addr}
    timeout: 1000
    addrs: ["192.0.2.42"]
  TXT:host.test:
    resolvable: true
    server: {dns_addr}
    timeout: 1000
    addrs: ["Hello DNS"]
  MX:host.test:
    resolvable: true
    server: {dns_addr}
    timeout: 1000
    addrs: ["10 mail.test."]
  AAAA:host.test:
    resolvable: false
    server: {dns_addr}
    timeout: 500
"#
    );

    let dir = TempDir::new().unwrap();
    let spec_path = dir.path().join("net.yaml");
    fs::write(&spec_path, spec).unwrap();

    let opts = ValidateOptions {
        output_format: "documentation".into(),
        format_options: vec!["sort".into()],
        color: ColorMode::Never,
        ..Default::default()
    };
    let mut out = Vec::new();
    let (code, err) = goss_rs::validate_file(
        spec_path.to_str().unwrap(),
        "",
        "",
        "ERROR",
        &opts,
        &mut out,
    );
    stop.store(true, Ordering::Relaxed);
    let _ = srv_thread.join();
    let _ = dns_thread.join();

    let text = String::from_utf8(out).unwrap();
    assert!(err.is_none(), "err={err:?}\n{text}");
    assert_eq!(code, 0, "network fixture failed:\n{text}");
}

#[test]
fn live_serve_endpoint_negotiation_cache_singleflight_and_shutdown() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let cfg = GossConfig::parse(
            "file:\n  /virtual:\n    exists: true\n",
            StoreFormat::Yaml,
            &SafetyLimits::default(),
        )
        .unwrap();

        let runs = Arc::new(AtomicUsize::new(0));
        let runs_clone = Arc::clone(&runs);
        let should_pass = Arc::new(AtomicBool::new(true));
        let pass_clone = Arc::clone(&should_pass);

        let factory = Arc::new(move || -> Box<dyn SystemProvider> {
            runs_clone.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(40));
            let mut s = MockSystem::all_present();
            s.file_exists = pass_clone.load(Ordering::SeqCst);
            Box::new(s)
        });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let opts = ServeOptions {
            endpoint: "/healthz".into(),
            output_format: "rspecish".into(),
            cache: Duration::from_millis(200),
            ..Default::default()
        };
        let addr = serve_with_listener(listener, cfg, opts, Some(factory), async move {
            let _ = rx.await;
        })
        .await
        .unwrap();

        // 8 concurrent requests against cold cache -> singleflight yields exactly 1 validation run!
        let mut handles = Vec::new();
        for _ in 0..8 {
            let url = format!("http://{addr}/healthz");
            handles.push(tokio::task::spawn_blocking(move || {
                ureq::get(&url).call().unwrap()
            }));
        }
        for h in handles {
            let resp = h.await.unwrap();
            assert_eq!(resp.status(), 200);
            assert_eq!(
                resp.header("content-type"),
                Some("application/vnd.goss-rspecish")
            );
        }
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "singleflight cache must prevent concurrent stampede"
        );

        // Content negotiation: application/json & prometheus
        let url_json = format!("http://{addr}/healthz");
        let resp_json = tokio::task::spawn_blocking(move || {
            ureq::get(&url_json)
                .set("Accept", "application/json")
                .call()
                .unwrap()
        })
        .await
        .unwrap();
        assert_eq!(resp_json.header("content-type"), Some("application/json"));

        let url_prom = format!("http://{addr}/healthz");
        let resp_prom = tokio::task::spawn_blocking(move || {
            ureq::get(&url_prom)
                .set("Accept", "application/vnd.goss-prometheus")
                .call()
                .unwrap()
        })
        .await
        .unwrap();
        assert_eq!(
            resp_prom.header("content-type"),
            Some("text/plain; version=0.0.4")
        );

        // /metrics endpoint
        let url_metrics = format!("http://{addr}/metrics");
        let metrics_body = tokio::task::spawn_blocking(move || {
            ureq::get(&url_metrics)
                .call()
                .unwrap()
                .into_string()
                .unwrap()
        })
        .await
        .unwrap();
        assert!(metrics_body.contains("goss_serve_requests_total"));

        // Wait for cache TTL to expire, flip check to fail -> HTTP 503
        should_pass.store(false, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(260)).await;
        let url_fail = format!("http://{addr}/healthz");
        let status_fail = tokio::task::spawn_blocking(move || match ureq::get(&url_fail).call() {
            Ok(r) => r.status(),
            Err(ureq::Error::Status(code, _)) => code,
            Err(e) => panic!("unexpected error: {e}"),
        })
        .await
        .unwrap();
        assert_eq!(status_fail, 503);
        assert_eq!(runs.load(Ordering::SeqCst), 2);

        // Graceful shutdown
        let _ = tx.send(());
        let _ = BTreeMap::<String, String>::new();
    });
}
