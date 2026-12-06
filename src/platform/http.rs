use std::io::{Cursor, Read};
use std::sync::{Arc, Once, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};

use crate::error::SafetyLimits;
use crate::platform::{HttpConfig, HttpProvider, SysResult};

static CRYPTO_INIT: Once = Once::new();

#[allow(deprecated)] // `ring` keeps cross-builds (musl / Windows GNU) free of CMake/NASM build requirements.
fn ensure_crypto_provider() {
    CRYPTO_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

struct HttpState {
    status: i64,
    headers_text: String,
    body: Vec<u8>,
    err: Option<String>,
}

pub struct DefHttp {
    url: String,
    cfg: HttpConfig,
    limits: SafetyLimits,
    state: OnceLock<HttpState>,
}

impl DefHttp {
    pub fn new(url: &str, cfg: HttpConfig, limits: SafetyLimits) -> Self {
        Self {
            url: url.to_string(),
            cfg,
            limits,
            state: OnceLock::new(),
        }
    }

    fn setup(&self) -> &HttpState {
        self.state.get_or_init(|| match self.execute() {
            Ok(st) => st,
            Err(e) => HttpState {
                status: 0,
                headers_text: String::new(),
                body: Vec::new(),
                err: Some(e),
            },
        })
    }

    fn execute(&self) -> SysResult<HttpState> {
        ensure_crypto_provider();
        let tls_config = build_tls_config(&self.cfg)?;
        let timeout = Duration::from_millis(self.cfg.timeout_ms.max(1));

        let mut builder = ureq::AgentBuilder::new()
            .tls_config(Arc::new(tls_config))
            .timeout(timeout)
            .try_proxy_from_env(self.cfg.proxy.is_empty());

        if self.cfg.no_follow_redirects {
            builder = builder.redirects(0);
        }

        if !self.cfg.proxy.is_empty() {
            let proxy =
                ureq::Proxy::new(&self.cfg.proxy).map_err(|e| format!("invalid proxy: {e}"))?;
            builder = builder.proxy(proxy);
        }

        let agent = builder.build();
        let method = if self.cfg.method.is_empty() {
            "GET"
        } else {
            self.cfg.method.as_str()
        };

        let mut req = agent.request(method, &self.url);

        // Disable keep-alives matching upstream `DisableKeepAlives: true`.
        req = req.set("Connection", "close");

        let has_ua = self
            .cfg
            .request_headers
            .iter()
            .any(|h| h.to_ascii_lowercase().starts_with("user-agent:"));
        if !has_ua {
            req = req.set("User-Agent", &format!("goss/{}", crate::VERSION));
        }

        for raw_header in &self.cfg.request_headers {
            let (name, value) = raw_header
                .split_once(": ")
                .or_else(|| raw_header.split_once(':'))
                .ok_or_else(|| {
                    format!("invalid request header (expected 'Name: value'): {raw_header:?}")
                })?;
            req = req.set(name.trim(), value.trim_start());
        }

        if !self.cfg.username.is_empty() || !self.cfg.password.is_empty() {
            let creds = format!("{}:{}", self.cfg.username, self.cfg.password);
            let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
            req = req.set("Authorization", &format!("Basic {encoded}"));
        }

        let response = if self.cfg.request_body.is_empty() {
            req.call()
        } else {
            req.send_bytes(self.cfg.request_body.as_bytes())
        };

        let resp = match response {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => r,
            Err(ureq::Error::Transport(t)) => return Err(t.to_string()),
        };

        let status = i64::from(resp.status());
        let mut header_lines = Vec::new();
        for name in resp.headers_names() {
            let canonical = canonical_header_name(&name);
            for val in resp.all(&name) {
                header_lines.push(format!("{canonical}: {val}"));
            }
        }
        header_lines.sort();
        let headers_text = header_lines.join("\n");

        let max_bytes = self.limits.max_http_body_bytes;
        let mut body = Vec::new();
        let mut reader = resp.into_reader().take((max_bytes + 1) as u64);
        reader
            .read_to_end(&mut body)
            .map_err(|e| format!("reading HTTP response body: {e}"))?;
        if body.len() > max_bytes {
            return Err(format!(
                "HTTP response body exceeds limit of {max_bytes} bytes"
            ));
        }

        Ok(HttpState {
            status,
            headers_text,
            body,
            err: None,
        })
    }
}

impl HttpProvider for DefHttp {
    fn url(&self) -> String {
        self.url.clone()
    }

    fn status(&self) -> SysResult<i64> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(st.status)
    }

    fn headers(&self) -> SysResult<Box<dyn Read>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(Box::new(Cursor::new(st.headers_text.as_bytes().to_vec())))
    }

    fn body(&self) -> SysResult<Box<dyn Read>> {
        let st = self.setup();
        if let Some(ref e) = st.err {
            return Err(e.clone());
        }
        Ok(Box::new(Cursor::new(st.body.clone())))
    }
}

fn build_tls_config(cfg: &HttpConfig) -> SysResult<ClientConfig> {
    let builder = ClientConfig::builder();
    let with_roots = if cfg.allow_insecure {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(InsecureCertVerifier))
    } else {
        let mut roots = RootCertStore::empty();
        if !cfg.ca_file.is_empty() {
            let certs = load_certs(&cfg.ca_file)?;
            if certs.is_empty() {
                return Err(format!("Failed parse root certificate: {}", cfg.ca_file));
            }
            let (added, _) = roots.add_parsable_certificates(certs);
            if added == 0 {
                return Err(format!("Failed parse root certificate: {}", cfg.ca_file));
            }
        } else {
            let native = rustls_native_certs::load_native_certs();
            roots.add_parsable_certificates(native.certs);
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        }
        builder.with_root_certificates(roots)
    };

    if !cfg.cert_file.is_empty() && !cfg.key_file.is_empty() {
        let certs = load_certs(&cfg.cert_file)?;
        let key = load_private_key(&cfg.key_file)?;
        with_roots
            .with_client_auth_cert(certs, key)
            .map_err(|e| format!("invalid client TLS certificate/key: {e}"))
    } else {
        Ok(with_roots.with_no_client_auth())
    }
}

fn load_certs(path: &str) -> SysResult<Vec<CertificateDer<'static>>> {
    CertificateDer::pem_file_iter(path)
        .map_err(|e| format!("open {path}: {e}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed parse root certificate: {path}: {e}"))
}

fn load_private_key(path: &str) -> SysResult<PrivateKeyDer<'static>> {
    PrivateKeyDer::from_pem_file(path).map_err(|e| format!("parse private key {path}: {e}"))
}

/// Only installed when `allow-insecure: true` is explicitly configured in the gossfile
/// or `-k/--insecure` is passed to `goss add http`.
#[derive(Debug)]
struct InsecureCertVerifier;

impl ServerCertVerifier for InsecureCertVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PKCS1_SHA384,
            SignatureScheme::RSA_PKCS1_SHA512,
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::ECDSA_NISTP384_SHA384,
            SignatureScheme::ECDSA_NISTP521_SHA512,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PSS_SHA512,
            SignatureScheme::ED25519,
            SignatureScheme::ED448,
        ]
    }
}

/// Converts HTTP header names to Go's `textproto.CanonicalMIMEHeaderKey` form (`Content-Type`).
pub fn canonical_header_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = true;
    for b in name.bytes() {
        if b == b'-' {
            out.push('-');
            upper = true;
        } else if upper {
            out.push(b.to_ascii_uppercase() as char);
            upper = false;
        } else {
            out.push(b.to_ascii_lowercase() as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_header_names() {
        assert_eq!(canonical_header_name("content-type"), "Content-Type");
        assert_eq!(canonical_header_name("x-custom-id"), "X-Custom-Id");
        assert_eq!(canonical_header_name("ETAG"), "Etag");
    }
}
