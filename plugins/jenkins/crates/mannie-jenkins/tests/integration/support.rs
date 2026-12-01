//! In-process loopback fake Jenkins HTTP and HTTPS server with pure-Rust
//! ECDSA P-256 X.509 v3 certificate generation, nested folder/multibranch
//! jobs, parameterized builds (including `PasswordParameterDefinition`),
//! progressive console log streaming, anonymous CSRF crumb + session cookie
//! enforcement, redirect/drop injection, and planted-secret tracking.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};

use base64::Engine as _;
use mannie_jenkins::mannie_plugin;
use mannie_plugin_harness::host::{HostOptions, HostedPlugin};
use mannie_plugin_harness::runtime::HarnessOptions;
use mannie_plugin_sdk::testing::FakeSecrets;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

pub(crate) const USERNAME: &str = "ci-bot";
pub(crate) const API_TOKEN: &str = "PLANTED_JENKINS_TOKEN_4a3b2c1d9988";
pub(crate) const CRUMB_VALUE: &str = "PLANTED_CRUMB_SECRET_77665544";
pub(crate) const SESSION_COOKIE: &str = "JSESSIONID.test=PLANTED_SESSION_9900";
pub(crate) const PASSWORD_DEFAULT: &str = "PLANTED_DEFAULT_DEPLOY_PASS_1234";
pub(crate) const OWNER_PASSWORD_INPUT: &str = "PLANTED_OWNER_SUBMITTED_PASS_5678";

/// Generated ECDSA P-256 X.509 v3 certificate bundle for the fake TLS server.
#[derive(Debug, Clone)]
pub(crate) struct TestCertBundle {
    pub(crate) sha256: String,
    pub(crate) config: Arc<ServerConfig>,
}

/// One simulated Jenkins build record.
#[derive(Debug, Clone)]
pub(crate) struct FakeBuild {
    pub(crate) number: u32,
    pub(crate) result: Option<String>,
    pub(crate) building: bool,
    pub(crate) timestamp_ms: i64,
    pub(crate) duration_ms: i64,
    pub(crate) parameters: BTreeMap<String, String>,
    pub(crate) log_text: String,
    /// When `Some(n)`, `progressiveText` returns `X-More-Data: true` for the
    /// first `n` polls before marking the build complete.
    pub(crate) remaining_stream_polls: u32,
}

/// One simulated Jenkins queue item.
#[derive(Debug, Clone)]
pub(crate) struct FakeQueueItem {
    pub(crate) id: u64,
    pub(crate) job_path: String,
    pub(crate) why: String,
    pub(crate) cancelled: bool,
    pub(crate) build_number: Option<u32>,
}

/// Mutable state of `FakeJenkinsServer` inspected by tests.
#[expect(
    clippy::struct_excessive_bools,
    reason = "fake test server holds independent test-mode toggles"
)]
#[derive(Debug)]
pub(crate) struct FakeJenkinsState {
    pub(crate) prefix: String,
    pub(crate) require_auth: bool,
    pub(crate) require_crumb: bool,
    pub(crate) force_redirect: bool,
    pub(crate) drop_after_post: bool,
    pub(crate) auth_attempts: usize,
    pub(crate) crumb_requests: usize,
    pub(crate) trigger_requests: Vec<(String, BTreeMap<String, String>)>,
    pub(crate) stop_requests: Vec<(String, u32, String)>,
    pub(crate) cancel_requests: Vec<u64>,
    pub(crate) builds: BTreeMap<String, Vec<FakeBuild>>,
    pub(crate) queue_items: BTreeMap<u64, FakeQueueItem>,
    pub(crate) next_queue_id: u64,
}

impl Default for FakeJenkinsState {
    fn default() -> Self {
        let mut builds = BTreeMap::new();
        let mut deploy_params = BTreeMap::new();
        deploy_params.insert("ENV".to_owned(), "staging".to_owned());

        let mut log_lines = Vec::new();
        for idx in 1..=120 {
            if idx == 42 {
                log_lines.push("ERROR: migration checksum mismatch on staging".to_owned());
            } else {
                log_lines.push(format!("Step {idx}: running deploy verification"));
            }
        }
        let long_log = format!("{}\n", log_lines.join("\n"));

        builds.insert(
            "team-a/backend/deploy".to_owned(),
            vec![
                FakeBuild {
                    number: 12,
                    result: Some("FAILURE".to_owned()),
                    building: false,
                    timestamp_ms: 1_760_000_000_000,
                    duration_ms: 48_000,
                    parameters: deploy_params,
                    log_text: long_log,
                    remaining_stream_polls: 0,
                },
                FakeBuild {
                    number: 11,
                    result: Some("SUCCESS".to_owned()),
                    building: false,
                    timestamp_ms: 1_759_990_000_000,
                    duration_ms: 35_000,
                    parameters: BTreeMap::new(),
                    log_text: "Build #11 succeeded\nAll checks green\n".to_owned(),
                    remaining_stream_polls: 0,
                },
            ],
        );
        builds.insert(
            "simple-build".to_owned(),
            vec![FakeBuild {
                number: 5,
                result: None,
                building: true,
                timestamp_ms: 1_760_001_000_000,
                duration_ms: 12_000,
                parameters: BTreeMap::new(),
                log_text: "Running simple-build #5\n".to_owned(),
                remaining_stream_polls: 1,
            }],
        );
        builds.insert(
            "apps/web/main".to_owned(),
            vec![FakeBuild {
                number: 3,
                result: Some("SUCCESS".to_owned()),
                building: false,
                timestamp_ms: 1_760_002_000_000,
                duration_ms: 20_000,
                parameters: BTreeMap::new(),
                log_text: "Multibranch main #3 OK\n".to_owned(),
                remaining_stream_polls: 0,
            }],
        );

        let mut queue_items = BTreeMap::new();
        queue_items.insert(
            500,
            FakeQueueItem {
                id: 500,
                job_path: "team-a/backend/deploy".to_owned(),
                why: "Waiting for next available executor".to_owned(),
                cancelled: false,
                build_number: None,
            },
        );
        queue_items.insert(
            501,
            FakeQueueItem {
                id: 501,
                job_path: "simple-build".to_owned(),
                why: "Waiting for agent".to_owned(),
                cancelled: false,
                build_number: None,
            },
        );

        Self {
            prefix: String::new(),
            require_auth: true,
            require_crumb: false,
            force_redirect: false,
            drop_after_post: false,
            auth_attempts: 0,
            crumb_requests: 0,
            trigger_requests: Vec::new(),
            stop_requests: Vec::new(),
            cancel_requests: Vec::new(),
            builds,
            queue_items,
            next_queue_id: 600,
        }
    }
}

/// Running loopback fake Jenkins server (plain HTTP or HTTPS).
pub(crate) struct FakeJenkinsServer {
    pub(crate) addr: SocketAddr,
    pub(crate) scheme: &'static str,
    pub(crate) state: Arc<Mutex<FakeJenkinsState>>,
    tls_config: Option<Arc<RwLock<Arc<ServerConfig>>>>,
    cert_sha256: Option<Arc<RwLock<String>>>,
    cert_gen: tokio::sync::watch::Sender<u64>,
    task: JoinHandle<()>,
}

impl FakeJenkinsServer {
    /// Starts a plain loopback HTTP fake Jenkins server (`http://127.0.0.1:<port>[prefix]`).
    pub(crate) async fn start_http(prefix: &str, require_auth: bool, require_crumb: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake Jenkins HTTP listener");
        let addr = listener.local_addr().expect("listener local addr");
        let initial = FakeJenkinsState {
            prefix: prefix.to_owned(),
            require_auth,
            require_crumb,
            ..FakeJenkinsState::default()
        };
        let state = Arc::new(Mutex::new(initial));
        let (cert_gen, _) = tokio::sync::watch::channel(0u64);

        let task_state = Arc::clone(&state);
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    return;
                };
                let conn_state = Arc::clone(&task_state);
                tokio::spawn(async move {
                    drop(handle_connection(stream, conn_state).await);
                });
            }
        });

        Self {
            addr,
            scheme: "http",
            state,
            tls_config: None,
            cert_sha256: None,
            cert_gen,
            task,
        }
    }

    /// Starts an HTTPS fake Jenkins server with the given TLS certificate bundle.
    pub(crate) async fn start_https(cert: TestCertBundle, prefix: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake Jenkins HTTPS listener");
        let addr = listener.local_addr().expect("listener local addr");
        let initial = FakeJenkinsState {
            prefix: prefix.to_owned(),
            ..FakeJenkinsState::default()
        };
        let state = Arc::new(Mutex::new(initial));
        let tls_config = Arc::new(RwLock::new(Arc::clone(&cert.config)));
        let cert_sha256 = Arc::new(RwLock::new(cert.sha256));
        let (cert_gen, _) = tokio::sync::watch::channel(0u64);

        let task_state = Arc::clone(&state);
        let task_tls = Arc::clone(&tls_config);
        let task_gen = cert_gen.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    return;
                };
                let current_cfg = Arc::clone(&task_tls.read().unwrap());
                let acceptor = TlsAcceptor::from(current_cfg);
                let conn_state = Arc::clone(&task_state);
                let mut conn_gen = task_gen.subscribe();
                tokio::spawn(async move {
                    let Ok(tls_stream) = acceptor.accept(stream).await else {
                        return;
                    };
                    tokio::select! {
                        res = handle_connection(tls_stream, conn_state) => {
                            drop(res);
                        }
                        _ = conn_gen.changed() => {}
                    }
                });
            }
        });

        Self {
            addr,
            scheme: "https",
            state,
            tls_config: Some(tls_config),
            cert_sha256: Some(cert_sha256),
            cert_gen,
            task,
        }
    }

    pub(crate) fn base_url(&self) -> String {
        let prefix = self.state.lock().unwrap().prefix.clone();
        format!("{}://127.0.0.1:{}{prefix}", self.scheme, self.addr.port())
    }

    pub(crate) fn sha256(&self) -> String {
        self.cert_sha256
            .as_ref()
            .expect("HTTPS server has cert")
            .read()
            .unwrap()
            .clone()
    }

    pub(crate) fn rotate_cert(&self, cert: TestCertBundle) {
        if let Some(cfg) = &self.tls_config {
            *cfg.write().unwrap() = cert.config;
        }
        if let Some(sha) = &self.cert_sha256 {
            *sha.write().unwrap() = cert.sha256;
        }
        let next = self.cert_gen.borrow().wrapping_add(1);
        let _prev = self.cert_gen.send_replace(next);
    }

    pub(crate) fn auth_attempts(&self) -> usize {
        self.state.lock().unwrap().auth_attempts
    }
}

impl Drop for FakeJenkinsServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Hosts `mannie-jenkins` on the real plugin host with in-memory secrets.
pub(crate) async fn hosted_plugin(secrets: &FakeSecrets, use_tools: bool) -> HostedPlugin {
    let core = HarnessOptions {
        use_tools,
        ..HarnessOptions::default()
    };
    let options = HostOptions::new()
        .with_core(core)
        .with_provider(Arc::new(secrets.clone()));
    let hosted = HostedPlugin::new(mannie_plugin(), options).await;
    hosted.turn_on().await;
    hosted
}

/// Registers an HTTPS server and inspects + pins its leaf certificate.
pub(crate) async fn register_pinned_https_server(
    hosted: &HostedPlugin,
    name: &str,
    fake: &FakeJenkinsServer,
) -> Value {
    let added = hosted
        .invoke(
            "add_server",
            json!({
                "name": name,
                "baseUrl": fake.base_url(),
                "authMode": "api_token",
                "username": USERNAME,
                "apiToken": API_TOKEN,
                "note": "Primary CI server",
            }),
        )
        .await
        .expect("add_server");
    let server_id = added["id"].as_str().unwrap().to_owned();

    let cert = hosted
        .invoke("inspect_certificate", json!({ "serverId": server_id }))
        .await
        .expect("inspect_certificate");
    let sha256 = cert["sha256"].as_str().unwrap();

    hosted
        .invoke(
            "pin_certificate",
            json!({ "serverId": server_id, "sha256": sha256 }),
        )
        .await
        .expect("pin_certificate")
}

/// Registers a plain loopback HTTP server (authenticated or anonymous).
pub(crate) async fn register_http_server(
    hosted: &HostedPlugin,
    name: &str,
    fake: &FakeJenkinsServer,
    anonymous: bool,
) -> Value {
    let payload = if anonymous {
        json!({
            "name": name,
            "baseUrl": fake.base_url(),
            "authMode": "anonymous",
            "username": "",
            "note": "Local anonymous CI",
        })
    } else {
        json!({
            "name": name,
            "baseUrl": fake.base_url(),
            "authMode": "api_token",
            "username": USERNAME,
            "apiToken": API_TOKEN,
            "note": "Local HTTP CI",
        })
    };

    hosted
        .invoke("add_server", payload)
        .await
        .expect("add_server")
}

// ---------------------------------------------------------------------------
// Pure-Rust ECDSA P-256 X.509 v3 DER certificate builder
// ---------------------------------------------------------------------------

pub(crate) fn build_ecdsa_cert(
    subject_cn: &str,
    issuer_cn: &str,
    not_before_utc: &str,
    not_after_utc: &str,
    serial_byte: u8,
) -> TestCertBundle {
    drop(rustls::crypto::ring::default_provider().install_default());
    let rng = SystemRandom::new();
    let leaf_pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
    let leaf_kp =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, leaf_pkcs8.as_ref(), &rng)
            .unwrap();

    let signer_pkcs8 = if issuer_cn == subject_cn {
        None
    } else {
        Some(EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap())
    };
    let signer_kp = signer_pkcs8.as_ref().map(|pkcs8| {
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap()
    });
    let signer = signer_kp.as_ref().unwrap_or(&leaf_kp);

    let sig_alg = der_seq(&der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]));
    let ec_alg = der_seq(
        &[
            der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]),
            der_oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]),
        ]
        .concat(),
    );
    let version = der_explicit(0, &der_int(&[2]));
    let serial = der_int(&[serial_byte.max(1)]);
    let issuer = der_cn_name(issuer_cn);
    let subject = der_cn_name(subject_cn);
    let validity = der_seq(&[der_utc_time(not_before_utc), der_utc_time(not_after_utc)].concat());
    let spki = der_seq(&[ec_alg, der_bit_string(leaf_kp.public_key().as_ref())].concat());

    let bc_ext = der_extension(&[0x55, 0x1d, 0x13], true, &der_seq(&[]));
    let ku_ext = der_extension(
        &[0x55, 0x1d, 0x0f],
        true,
        &der_bit_string_unused(7, &[0x80]),
    );
    let eku_ext = der_extension(
        &[0x55, 0x1d, 0x25],
        false,
        &der_seq(&der_oid(&[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01])),
    );
    let san_dns = der_tlv(0x82, b"localhost");
    let san_ip = der_tlv(0x87, &[127, 0, 0, 1]);
    let san_ext = der_extension(
        &[0x55, 0x1d, 0x11],
        false,
        &der_seq(&[san_dns, san_ip].concat()),
    );
    let extensions = der_explicit(3, &der_seq(&[bc_ext, ku_ext, eku_ext, san_ext].concat()));

    let tbs = der_seq(
        &[
            version,
            serial,
            sig_alg.clone(),
            issuer,
            validity,
            subject,
            spki,
            extensions,
        ]
        .concat(),
    );
    let sig = signer.sign(&rng, &tbs).unwrap();
    let cert_der = der_seq(&[tbs, sig_alg, der_bit_string(sig.as_ref())].concat());

    let mut hasher = Sha256::new();
    hasher.update(&cert_der);
    let sha256 = hex_lower(&hasher.finalize());

    let mut config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert_der)],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_pkcs8.as_ref().to_vec())),
        )
        .expect("build rustls ServerConfig");
    config.alpn_protocols = vec![b"http/1.1".to_vec()];

    TestCertBundle {
        sha256,
        config: Arc::new(config),
    }
}

pub(crate) fn valid_self_signed_cert(serial: u8) -> TestCertBundle {
    build_ecdsa_cert(
        "jenkins.local",
        "jenkins.local",
        "250101000000Z",
        "350101000000Z",
        serial,
    )
}

pub(crate) fn valid_ca_signed_cert(serial: u8) -> TestCertBundle {
    build_ecdsa_cert(
        "ci.corp.lan",
        "Corporate Internal Root CA",
        "250101000000Z",
        "350101000000Z",
        serial,
    )
}

pub(crate) fn expired_cert(serial: u8) -> TestCertBundle {
    build_ecdsa_cert(
        "jenkins-old.local",
        "jenkins-old.local",
        "200101000000Z",
        "210101000000Z",
        serial,
    )
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(tag);
    if body.len() < 0x80 {
        out.push(u8::try_from(body.len()).unwrap());
    } else if let Ok(short_len) = u8::try_from(body.len()) {
        out.push(0x81);
        out.push(short_len);
    } else {
        let len16 = u16::try_from(body.len()).unwrap();
        out.push(0x82);
        out.extend_from_slice(&len16.to_be_bytes());
    }
    out.extend_from_slice(body);
    out
}

fn der_seq(body: &[u8]) -> Vec<u8> {
    der_tlv(0x30, body)
}

fn der_set(body: &[u8]) -> Vec<u8> {
    der_tlv(0x31, body)
}

fn der_int(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x02, bytes)
}

fn der_oid(bytes: &[u8]) -> Vec<u8> {
    der_tlv(0x06, bytes)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    der_bit_string_unused(0, bytes)
}

fn der_bit_string_unused(unused: u8, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 1);
    body.push(unused);
    body.extend_from_slice(bytes);
    der_tlv(0x03, &body)
}

fn der_explicit(tag_num: u8, body: &[u8]) -> Vec<u8> {
    der_tlv(0xa0 | tag_num, body)
}

fn der_utc_time(text: &str) -> Vec<u8> {
    der_tlv(0x17, text.as_bytes())
}

fn der_cn_name(cn: &str) -> Vec<u8> {
    let attr = der_seq(&[der_oid(&[0x55, 0x04, 0x03]), der_tlv(0x0c, cn.as_bytes())].concat());
    der_seq(&der_set(&attr))
}

fn der_extension(oid: &[u8], critical: bool, value: &[u8]) -> Vec<u8> {
    let mut inner = der_oid(oid);
    if critical {
        inner.extend_from_slice(&der_tlv(0x01, &[0xff]));
    }
    inner.extend_from_slice(&der_tlv(0x04, value));
    der_seq(&inner)
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        write!(&mut out, "{b:02x}").unwrap();
    }
    out
}

// ---------------------------------------------------------------------------
// HTTP/1.1 Jenkins REST API handler
// ---------------------------------------------------------------------------

struct HttpRequest {
    method: String,
    path: String,
    query: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct HttpResponse {
    status: u16,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    drop_connection: bool,
}

impl HttpResponse {
    fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: vec![("X-Jenkins".to_owned(), "2.492.1".to_owned())],
            body: serde_json::to_vec(value).unwrap(),
            drop_connection: false,
        }
    }

    fn text(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            headers: vec![("X-Jenkins".to_owned(), "2.492.1".to_owned())],
            body: body.into_bytes(),
            drop_connection: false,
        }
    }

    fn html(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "text/html; charset=utf-8",
            headers: vec![("X-Jenkins".to_owned(), "2.492.1".to_owned())],
            body: body.into_bytes(),
            drop_connection: false,
        }
    }
}

async fn handle_connection<S>(
    mut stream: S,
    state: Arc<Mutex<FakeJenkinsState>>,
) -> std::io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    loop {
        let Some(req) = read_http_request(&mut stream).await? else {
            return Ok(());
        };
        let resp = route_request(&req, &state);

        if resp.drop_connection {
            return Ok(());
        }

        write_http_response(&mut stream, &resp).await?;
    }
}

async fn read_http_request<S: AsyncRead + Unpin>(
    stream: &mut S,
) -> std::io::Result<Option<HttpRequest>> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];

    loop {
        let n = stream.read(&mut byte).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated HTTP request headers",
            ));
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }

    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default();
    let (path, query) = target.split_once('?').map_or_else(
        || (target.to_owned(), String::new()),
        |(p, q)| (p.to_owned(), q.to_owned()),
    );

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), val.trim().to_owned());
        }
    }

    let content_len = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        stream.read_exact(&mut body).await?;
    }

    Ok(Some(HttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

async fn write_http_response<S: AsyncWrite + Unpin>(
    stream: &mut S,
    resp: &HttpResponse,
) -> std::io::Result<()> {
    let reason = match resp.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n",
        resp.status,
        resp.content_type,
        resp.body.len()
    );
    for (name, val) in &resp.headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(val);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&resp.body).await?;
    stream.flush().await
}

fn check_basic_auth(req: &HttpRequest) -> bool {
    let expected_raw = format!("{USERNAME}:{API_TOKEN}");
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(expected_raw.as_bytes())
    );
    req.headers
        .get("authorization")
        .is_some_and(|val| val == &expected)
}

#[expect(
    clippy::too_many_lines,
    reason = "fake Jenkins REST router dispatches all test endpoints in one table"
)]
fn route_request(req: &HttpRequest, state: &Arc<Mutex<FakeJenkinsState>>) -> HttpResponse {
    let mut guard = state.lock().unwrap();

    if req.headers.contains_key("authorization") {
        guard.auth_attempts += 1;
    }

    if guard.force_redirect {
        let mut resp = HttpResponse::text(302, String::new());
        resp.headers.push((
            "Location".to_owned(),
            "https://evil.example.com/steal".to_owned(),
        ));
        return resp;
    }

    let rel_path = if guard.prefix.is_empty() {
        req.path.as_str()
    } else if let Some(stripped) = req.path.strip_prefix(guard.prefix.as_str()) {
        stripped
    } else {
        return HttpResponse::text(404, "prefix mismatch".to_owned());
    };

    if guard.require_auth && !check_basic_auth(req) {
        return HttpResponse::text(401, "Invalid credentials".to_owned());
    }

    if req.method == "GET" && rel_path == "/crumbIssuer/api/json" {
        guard.crumb_requests += 1;
        let mut resp = HttpResponse::json(
            200,
            &json!({
                "crumbRequestField": "Jenkins-Crumb",
                "crumb": CRUMB_VALUE
            }),
        );
        resp.headers.push((
            "Set-Cookie".to_owned(),
            format!("{SESSION_COOKIE}; Path=/; HttpOnly"),
        ));
        return resp;
    }

    if req.method == "POST" && guard.require_crumb {
        let crumb_ok = req
            .headers
            .get("jenkins-crumb")
            .is_some_and(|v| v == CRUMB_VALUE);
        let cookie_ok = req
            .headers
            .get("cookie")
            .is_some_and(|v| v.contains(SESSION_COOKIE));

        if !crumb_ok || !cookie_ok {
            return HttpResponse::text(
                403,
                "No valid crumb was included in the request".to_owned(),
            );
        }
    }

    if req.method == "GET" && rel_path == "/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "nodeDescription": "the Jenkins controller's built-in node",
                "jobs": [
                    {
                        "_class": "com.cloudbees.hudson.plugins.folder.Folder",
                        "name": "team-a",
                        "fullName": "team-a",
                        "displayName": "Team A",
                        "url": "http://placeholder/job/team-a/",
                        "color": null,
                        "buildable": false
                    },
                    {
                        "_class": "org.jenkinsci.plugins.workflow.multibranch.WorkflowMultiBranchProject",
                        "name": "apps",
                        "fullName": "apps",
                        "displayName": "Apps",
                        "url": "http://placeholder/job/apps/",
                        "color": null,
                        "buildable": false
                    },
                    {
                        "_class": "hudson.model.FreeStyleProject",
                        "name": "simple-build",
                        "fullName": "simple-build",
                        "displayName": "Simple Build",
                        "url": "http://placeholder/job/simple-build/",
                        "color": "blue_anime",
                        "buildable": true,
                        "inQueue": false,
                        "lastBuild": { "number": 5, "result": null, "building": true, "timestamp": 1_760_001_000_000_i64, "duration": 12_000 }
                    }
                ]
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/team-a/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "_class": "com.cloudbees.hudson.plugins.folder.Folder",
                "name": "team-a",
                "fullName": "team-a",
                "displayName": "Team A",
                "description": "Team A folder",
                "jobs": [
                    {
                        "_class": "com.cloudbees.hudson.plugins.folder.Folder",
                        "name": "backend",
                        "fullName": "team-a/backend",
                        "displayName": "Backend",
                        "url": "http://placeholder/job/team-a/job/backend/",
                        "buildable": false
                    }
                ]
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/team-a/job/backend/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "_class": "com.cloudbees.hudson.plugins.folder.Folder",
                "name": "backend",
                "fullName": "team-a/backend",
                "displayName": "Backend",
                "jobs": [
                    {
                        "_class": "org.jenkinsci.plugins.workflow.job.WorkflowJob",
                        "name": "deploy",
                        "fullName": "team-a/backend/deploy",
                        "displayName": "Backend Deploy",
                        "url": "http://placeholder/job/team-a/job/backend/job/deploy/",
                        "color": "red",
                        "buildable": true,
                        "inQueue": true,
                        "lastBuild": { "number": 12, "result": "FAILURE", "building": false, "timestamp": 1_760_000_000_000_i64, "duration": 48_000 }
                    }
                ]
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/apps/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "_class": "org.jenkinsci.plugins.workflow.multibranch.WorkflowMultiBranchProject",
                "name": "apps",
                "fullName": "apps",
                "displayName": "Apps",
                "jobs": [
                    {
                        "_class": "org.jenkinsci.plugins.workflow.multibranch.WorkflowMultiBranchProject",
                        "name": "web",
                        "fullName": "apps/web",
                        "displayName": "Web",
                        "url": "http://placeholder/job/apps/job/web/",
                        "buildable": false
                    }
                ]
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/apps/job/web/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "_class": "org.jenkinsci.plugins.workflow.multibranch.WorkflowMultiBranchProject",
                "name": "web",
                "fullName": "apps/web",
                "displayName": "Web",
                "jobs": [
                    {
                        "_class": "org.jenkinsci.plugins.workflow.job.WorkflowJob",
                        "name": "main",
                        "fullName": "apps/web/main",
                        "displayName": "main",
                        "url": "http://placeholder/job/apps/job/web/job/main/",
                        "color": "blue",
                        "buildable": true,
                        "lastBuild": { "number": 3, "result": "SUCCESS", "building": false, "timestamp": 1_760_002_000_000_i64, "duration": 20_000 }
                    }
                ]
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/team-a/job/backend/job/deploy/api/json" {
        let builds_json = format_builds_json(guard.builds.get("team-a/backend/deploy"));
        return HttpResponse::json(
            200,
            &json!({
                "_class": "org.jenkinsci.plugins.workflow.job.WorkflowJob",
                "name": "deploy",
                "fullName": "team-a/backend/deploy",
                "displayName": "Backend Deploy",
                "description": "Deploys backend services to staging or production",
                "color": "red",
                "buildable": true,
                "inQueue": true,
                "nextBuildNumber": 13,
                "property": [
                    {
                        "_class": "hudson.model.ParametersDefinitionProperty",
                        "parameterDefinitions": [
                            {
                                "_class": "hudson.model.ChoiceParameterDefinition",
                                "name": "ENV",
                                "description": "Target environment",
                                "choices": ["staging", "production"],
                                "defaultParameterValue": { "value": "staging" }
                            },
                            {
                                "_class": "hudson.model.BooleanParameterDefinition",
                                "name": "DRY_RUN",
                                "description": "Skip actual deployment",
                                "defaultParameterValue": { "value": false }
                            },
                            {
                                "_class": "hudson.model.StringParameterDefinition",
                                "name": "TAG",
                                "description": "Release git tag",
                                "defaultParameterValue": { "value": "v1.0.0" }
                            },
                            {
                                "_class": "hudson.model.PasswordParameterDefinition",
                                "name": "VAULT_UNLOCK",
                                "description": "Vault unlock value",
                                "defaultParameterValue": { "value": PASSWORD_DEFAULT }
                            }
                        ]
                    }
                ],
                "builds": builds_json
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/simple-build/api/json" {
        let builds_json = format_builds_json(guard.builds.get("simple-build"));
        return HttpResponse::json(
            200,
            &json!({
                "_class": "hudson.model.FreeStyleProject",
                "name": "simple-build",
                "fullName": "simple-build",
                "displayName": "Simple Build",
                "description": "Non-parameterized build",
                "color": "blue_anime",
                "buildable": true,
                "inQueue": false,
                "nextBuildNumber": 6,
                "property": [],
                "builds": builds_json
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/dynamic-deploy/api/json" {
        return HttpResponse::json(
            200,
            &json!({
                "_class": "org.jenkinsci.plugins.workflow.job.WorkflowJob",
                "name": "dynamic-deploy",
                "fullName": "dynamic-deploy",
                "displayName": "Dynamic Deploy",
                "description": "Uses Active Choices, Extended Choice and Git Parameter",
                "color": "blue",
                "buildable": true,
                "inQueue": false,
                "nextBuildNumber": 1,
                "property": [
                    {
                        "_class": "hudson.model.ParametersDefinitionProperty",
                        "parameterDefinitions": [
                            {
                                "_class": "org.biouno.unochoice.ChoiceParameter",
                                "name": "REGION",
                                "description": "Active Choices target region",
                                "defaultParameterValue": { "value": "us-east-1" }
                            },
                            {
                                "_class": "com.cwctravel.hudson.plugins.extended_choice_parameter.ExtendedChoiceParameterDefinition",
                                "type": "PT_SINGLE_SELECT",
                                "name": "STRATEGY",
                                "description": "Deployment strategy",
                                "value": "rolling,blue-green,canary",
                                "multiSelectDelimiter": ",",
                                "defaultParameterValue": { "value": "rolling" }
                            },
                            {
                                "_class": "net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition",
                                "name": "BRANCH",
                                "description": "Git branch to deploy"
                            },
                            {
                                "_class": "hudson.model.PasswordParameterDefinition",
                                "name": "DEPLOY_TOKEN",
                                "description": "Secret deploy credential",
                                "defaultParameterValue": { "value": PASSWORD_DEFAULT }
                            }
                        ]
                    }
                ],
                "builds": []
            }),
        );
    }

    if req.method == "GET" && rel_path == "/job/dynamic-deploy/build" {
        let fill_url = format!(
            "{}/job/dynamic-deploy/descriptorByName/net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition/fillValueItems",
            guard.prefix
        );
        let html = format!(
            r#"<!doctype html><html><body>
            <form method="post" action="build?delay=0sec">
              <div name="parameter">
                <input name="name" type="hidden" value="REGION">
                <select name="value">
                  <option value="us-east-1" selected="selected">us-east-1</option>
                  <option value="eu-west-1">eu-west-1</option>
                  <option value="ap-south-1">ap-south-1</option>
                </select>
              </div>
              <div name="parameter">
                <input name="name" type="hidden" value="BRANCH">
                <select name="value" fillUrl="{fill_url}" fillDependsOn="param"></select>
              </div>
              <div name="parameter">
                <input name="name" type="hidden" value="DEPLOY_TOKEN">
                <input type="password" name="value" value="{PASSWORD_DEFAULT}">
                <select name="value"><option value="must-not-leak">must-not-leak</option></select>
              </div>
            </form>
            </body></html>"#
        );
        return HttpResponse::html(200, html);
    }

    if rel_path
        == "/job/dynamic-deploy/descriptorByName/net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition/fillValueItems"
    {
        if req.method == "GET" {
            return HttpResponse::text(405, "POST is required".to_owned());
        }

        if req.method == "POST" && req.query.contains("param=BRANCH") {
            return HttpResponse::json(
                200,
                &json!({
                    "values": [
                        { "name": "origin/main", "value": "origin/main", "selected": true },
                        { "name": "origin/release-2", "value": "origin/release-2", "selected": false }
                    ]
                }),
            );
        }

        return HttpResponse::text(400, "missing param query".to_owned());
    }

    if req.method == "GET"
        && rel_path.starts_with("/queue/item/")
        && rel_path.ends_with("/api/json")
    {
        let id_str = rel_path
            .trim_start_matches("/queue/item/")
            .trim_end_matches("/api/json");
        if let Ok(qid) = id_str.parse::<u64>()
            && let Some(item) = guard.queue_items.get(&qid)
        {
            let task_url = format!(
                "http://placeholder{}/job/{}/",
                guard.prefix,
                item.job_path.replace('/', "/job/")
            );
            let executable = item.build_number.map(|n| json!({ "number": n }));
            return HttpResponse::json(
                200,
                &json!({
                    "id": item.id,
                    "why": item.why,
                    "cancelled": item.cancelled,
                    "inQueueSince": 1_760_000_500_000_i64,
                    "task": {
                        "name": item.job_path.rsplit('/').next().unwrap_or(&item.job_path),
                        "fullName": item.job_path,
                        "url": task_url
                    },
                    "executable": executable
                }),
            );
        }
        return HttpResponse::text(404, "queue item not found".to_owned());
    }

    if req.method == "POST" && rel_path == "/queue/cancelItem" {
        if guard.drop_after_post {
            return HttpResponse {
                status: 204,
                content_type: "text/plain",
                headers: Vec::new(),
                body: Vec::new(),
                drop_connection: true,
            };
        }
        let qid = url::form_urlencoded::parse(req.query.as_bytes())
            .find(|(k, _)| k == "id")
            .and_then(|(_, v)| v.parse::<u64>().ok());
        if let Some(id) = qid {
            guard.cancel_requests.push(id);
            if let Some(item) = guard.queue_items.get_mut(&id) {
                item.cancelled = true;
            }
            return HttpResponse::text(204, String::new());
        }
        return HttpResponse::text(400, "missing id".to_owned());
    }

    // Build trigger, stop, detail, and progressive console log endpoints.
    if let Some((job_path, rest)) = split_job_and_rest(rel_path) {
        if req.method == "POST" && (rest == "/build" || rest == "/buildWithParameters") {
            let params: BTreeMap<String, String> = url::form_urlencoded::parse(&req.body)
                .into_owned()
                .collect();
            guard
                .trigger_requests
                .push((job_path.clone(), params.clone()));

            if guard.drop_after_post {
                return HttpResponse {
                    status: 201,
                    content_type: "text/plain",
                    headers: Vec::new(),
                    body: Vec::new(),
                    drop_connection: true,
                };
            }

            let qid = guard.next_queue_id;
            guard.next_queue_id += 1;
            let next_num = guard
                .builds
                .get(&job_path)
                .and_then(|list| list.first())
                .map_or(1, |b| b.number + 1);
            guard.builds.entry(job_path.clone()).or_default().insert(
                0,
                FakeBuild {
                    number: next_num,
                    result: Some("SUCCESS".to_owned()),
                    building: false,
                    timestamp_ms: 1_760_005_000_000,
                    duration_ms: 1_500,
                    parameters: params,
                    log_text: format!("Started {job_path} #{next_num}\nFinished: SUCCESS\n"),
                    remaining_stream_polls: 0,
                },
            );
            guard.queue_items.insert(
                qid,
                FakeQueueItem {
                    id: qid,
                    job_path,
                    why: String::new(),
                    cancelled: false,
                    build_number: Some(next_num),
                },
            );
            let mut resp = HttpResponse::text(201, String::new());
            resp.headers.push((
                "Location".to_owned(),
                format!("http://127.0.0.1{}/queue/item/{qid}/", guard.prefix),
            ));
            return resp;
        }

        if let Some((build_seg, action)) = rest.trim_start_matches('/').split_once('/') {
            let build_idx = resolve_build_index(guard.builds.get(&job_path), build_seg);

            if req.method == "POST"
                && matches!(action, "stop" | "term" | "kill")
                && let Ok(num) = build_seg.parse::<u32>()
            {
                guard
                    .stop_requests
                    .push((job_path.clone(), num, action.to_owned()));
                if guard.drop_after_post {
                    return HttpResponse {
                        status: 200,
                        content_type: "text/plain",
                        headers: Vec::new(),
                        body: Vec::new(),
                        drop_connection: true,
                    };
                }
                if let Some(idx) = build_idx
                    && let Some(list) = guard.builds.get_mut(&job_path)
                {
                    list[idx].building = false;
                    list[idx].result = Some("ABORTED".to_owned());
                }
                return HttpResponse::text(200, String::new());
            }

            if req.method == "GET" && action == "api/json" {
                if let Some(idx) = build_idx
                    && let Some(build) = guard.builds.get(&job_path).and_then(|l| l.get(idx))
                {
                    let params: Vec<Value> = build
                        .parameters
                        .iter()
                        .map(|(k, v)| json!({ "name": k, "value": v }))
                        .collect();
                    return HttpResponse::json(
                        200,
                        &json!({
                            "number": build.number,
                            "fullDisplayName": format!("{job_path} #{}", build.number),
                            "result": build.result,
                            "building": build.building,
                            "timestamp": build.timestamp_ms,
                            "duration": build.duration_ms,
                            "estimatedDuration": 30_000,
                            "url": format!("http://placeholder/job/{job_path}/{}/", build.number),
                            "actions": [
                                {
                                    "_class": "hudson.model.CauseAction",
                                    "causes": [{ "shortDescription": "Started by user ci-bot" }]
                                },
                                {
                                    "_class": "hudson.model.ParametersAction",
                                    "parameters": params
                                }
                            ]
                        }),
                    );
                }
                return HttpResponse::text(404, "build not found".to_owned());
            }

            if req.method == "GET" && action == "logText/progressiveText" {
                return serve_progressive_log(&mut guard, &job_path, build_idx, &req.query);
            }
        }
    }

    HttpResponse::text(404, format!("unhandled path {rel_path}"))
}

fn serve_progressive_log(
    guard: &mut FakeJenkinsState,
    job_path: &str,
    build_idx: Option<usize>,
    query: &str,
) -> HttpResponse {
    let start = url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == "start")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);

    let Some(idx) = build_idx else {
        return HttpResponse::text(404, "build log not found".to_owned());
    };
    let Some(build) = guard.builds.get_mut(job_path).and_then(|l| l.get_mut(idx)) else {
        return HttpResponse::text(404, "build log not found".to_owned());
    };

    let more = if build.remaining_stream_polls > 0 {
        build.remaining_stream_polls -= 1;

        if build.remaining_stream_polls == 0 {
            build.log_text.push_str("Finished: SUCCESS\n");
            build.building = false;
            build.result = Some("SUCCESS".to_owned());
        }

        true
    } else {
        false
    };
    let bytes = build.log_text.as_bytes();
    let slice = if start >= bytes.len() {
        ""
    } else {
        std::str::from_utf8(&bytes[start..]).unwrap_or("")
    };
    let mut resp = HttpResponse::text(200, slice.to_owned());
    resp.headers
        .push(("X-Text-Size".to_owned(), bytes.len().to_string()));

    if more {
        resp.headers
            .push(("X-More-Data".to_owned(), "true".to_owned()));
    }

    resp
}

fn format_builds_json(builds: Option<&Vec<FakeBuild>>) -> Vec<Value> {
    builds
        .map(|list| {
            list.iter()
                .map(|b| {
                    json!({
                        "number": b.number,
                        "result": b.result,
                        "building": b.building,
                        "timestamp": b.timestamp_ms,
                        "duration": b.duration_ms,
                        "url": format!("http://placeholder/{}/", b.number)
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_build_index(builds: Option<&Vec<FakeBuild>>, selector: &str) -> Option<usize> {
    let list = builds?;
    if let Ok(num) = selector.parse::<u32>() {
        return list.iter().position(|b| b.number == num);
    }

    match selector {
        "lastBuild" => (!list.is_empty()).then_some(0),
        "lastCompletedBuild" => list.iter().position(|b| !b.building),
        "lastSuccessfulBuild" => list
            .iter()
            .position(|b| b.result.as_deref() == Some("SUCCESS")),
        "lastFailedBuild" => list
            .iter()
            .position(|b| b.result.as_deref() == Some("FAILURE")),
        _ => None,
    }
}

fn split_job_and_rest(rel_path: &str) -> Option<(String, String)> {
    let mut parts = rel_path.trim_start_matches('/').split('/').peekable();
    let mut job_segments = Vec::new();

    while parts.peek() == Some(&"job") {
        let _job_kw = parts.next();
        let seg = parts.next()?;
        job_segments.push(seg.to_owned());
    }

    if job_segments.is_empty() {
        return None;
    }

    let rest_vec: Vec<&str> = parts.collect();
    let rest = if rest_vec.is_empty() {
        String::new()
    } else {
        format!("/{}", rest_vec.join("/"))
    };
    Some((job_segments.join("/"), rest))
}
