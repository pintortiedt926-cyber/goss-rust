use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tempfile::TempDir;

use goss_rs::engine::ValidateOptions;
use goss_rs::format::ColorMode;

fn goss_bin() -> &'static str {
    env!("CARGO_BIN_EXE_goss")
}

#[test]
fn cli_version_help_completion_and_stdin() {
    let ver = Command::new(goss_bin()).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert_eq!(
        String::from_utf8_lossy(&ver.stdout).trim(),
        format!("goss version {}", goss_rs::VERSION)
    );

    let short_v = Command::new(goss_bin()).arg("-v").output().unwrap();
    assert!(short_v.status.success());
    assert_eq!(short_v.stdout, ver.stdout);

    let help_alias = Command::new(goss_bin())
        .args(["h", "validate"])
        .output()
        .unwrap();
    assert!(help_alias.status.success());
    assert!(String::from_utf8_lossy(&help_alias.stdout).contains("--retry-timeout"));

    let comp = Command::new(goss_bin())
        .args(["completion", "bash"])
        .output()
        .unwrap();
    assert!(comp.status.success());
    assert!(String::from_utf8_lossy(&comp.stdout).contains("goss"));

    // Alpha gate on Windows/macOS
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let blocked = Command::new(goss_bin())
            .env_remove("GOSS_USE_ALPHA")
            .arg("validate")
            .output()
            .unwrap();
        assert_eq!(blocked.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&blocked.stderr).contains("GOSS_USE_ALPHA=1"));
    }

    // Validate from STDIN (`-g -`)
    let mut child = Command::new(goss_bin())
        .env("GOSS_USE_ALPHA", "1")
        .args(["-g", "-", "v", "-f", "tap"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"matching:\n  stdin_ok:\n    content: 42\n    matches: 42\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("1..1\nok 1 - Matching: stdin_ok: matches: matches expectation: 42"));

    // Invalid log level and invalid format exit 1
    let bad_log = Command::new(goss_bin())
        .env("GOSS_USE_ALPHA", "1")
        .args(["--log-level", "NOPE", "validate"])
        .output()
        .unwrap();
    assert_eq!(bad_log.status.code(), Some(1));

    let dir = TempDir::new().unwrap();
    let p = dir.path().join("ok.yaml");
    fs::write(&p, "matching:\n  a:\n    content: 1\n    matches: 1\n").unwrap();
    let bad_fmt = Command::new(goss_bin())
        .env("GOSS_USE_ALPHA", "1")
        .args(["-g", p.to_str().unwrap(), "validate", "-f", "bogus"])
        .output()
        .unwrap();
    assert_eq!(bad_fmt.status.code(), Some(1));

    // Render with --debug
    let dbg = Command::new(goss_bin())
        .env("GOSS_USE_ALPHA", "1")
        .args(["-g", p.to_str().unwrap(), "render", "-d"])
        .output()
        .unwrap();
    assert!(dbg.status.success());
    assert!(
        String::from_utf8_lossy(&dbg.stdout).contains("DEBUG: file after text/template render")
    );

    // Missing spec -> exit 78
    let missing = Command::new(goss_bin())
        .env("GOSS_USE_ALPHA", "1")
        .args([
            "-g",
            dir.path().join("nope.yaml").to_str().unwrap(),
            "validate",
        ])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(78));
}

#[test]
fn live_https_tls_strict_ca_file_and_allow_insecure() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into(), "localhost".into()])
        .expect("generate self-signed cert");
    let cert_pem = cert.cert.pem();
    let cert_der = CertificateDer::from(cert.cert.der().to_vec());
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.key_pair.serialize_der()));

    let server_cfg = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der], key_der)
            .unwrap(),
    );

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut tcp, _)) => {
                    let _ = tcp.set_nonblocking(false);
                    let _ = tcp.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut conn = rustls::ServerConnection::new(Arc::clone(&server_cfg)).unwrap();
                    let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
                    let mut buf = [0u8; 1024];
                    if tls.read(&mut buf).is_ok() {
                        let _ = tls.write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\ntls-ok",
                        );
                        let _ = tls.flush();
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let dir = TempDir::new().unwrap();
    let ca_path = dir.path().join("ca.pem");
    fs::write(&ca_path, cert_pem).unwrap();
    let ca_yaml_path = ca_path.to_str().unwrap().replace('\\', "/");

    // 1. Default strict TLS must reject self-signed cert
    let strict_spec = dir.path().join("strict.yaml");
    fs::write(
        &strict_spec,
        format!("http:\n  https://{addr}/:\n    status: 200\n    timeout: 2000\n"),
    )
    .unwrap();
    let opts = ValidateOptions {
        output_format: "documentation".into(),
        color: ColorMode::Never,
        ..Default::default()
    };
    let mut out_strict = Vec::new();
    let (code_strict, _) = goss_rs::validate_file(
        strict_spec.to_str().unwrap(),
        "",
        "",
        "ERROR",
        &opts,
        &mut out_strict,
    );
    assert_eq!(code_strict, 1, "strict TLS must fail on untrusted cert");

    // 2. Trusted via `ca-file` -> PASS
    // 3. Explicit `allow-insecure: true` -> PASS
    let ok_spec = dir.path().join("ok.yaml");
    fs::write(
        &ok_spec,
        format!(
            "http:\n  with-ca:\n    url: https://{addr}/\n    ca-file: \"{ca_yaml_path}\"\n    status: 200\n    body: [\"tls-ok\"]\n    timeout: 2000\n  insecure:\n    url: https://{addr}/\n    allow-insecure: true\n    status: 200\n    body: [\"tls-ok\"]\n    timeout: 2000\n"
        ),
    )
    .unwrap();
    let mut out_ok = Vec::new();
    let (code_ok, err_ok) = goss_rs::validate_file(
        ok_spec.to_str().unwrap(),
        "",
        "",
        "ERROR",
        &opts,
        &mut out_ok,
    );
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();

    assert!(err_ok.is_none());
    assert_eq!(
        code_ok,
        0,
        "TLS check failed:\n{}",
        String::from_utf8_lossy(&out_ok)
    );
}
