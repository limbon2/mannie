//! Domain records, validation rules, error codes and IPC DTOs for the Jenkins
//! plugin (ADR-0084).

use std::collections::BTreeMap;

use mannie_plugin_sdk::contracts::{Secret, Url, UtcMillis, credential_transport_allowed};
use mannie_plugin_sdk::ipc::{InputRefusal, PluginError, Validate};
use serde::{Deserialize, Serialize};
use specta::Type;

/// The plugin's ID.
pub const JENKINS: &str = "jenkins";

/// Maximum characters of a Jenkins server display name.
pub const MAX_NAME_CHARS: usize = 64;

/// Maximum characters of a Jenkins server base URL.
pub const MAX_URL_CHARS: usize = 512;

/// Maximum characters of a Jenkins username.
pub const MAX_USERNAME_CHARS: usize = 128;

/// Maximum bytes of a Jenkins API token stored in the OS credential store.
pub const MAX_TOKEN_BYTES: usize = 4096;

/// Maximum characters of a Jenkins server owner note.
pub const MAX_NOTE_CHARS: usize = 512;

/// Maximum characters of a canonical Jenkins job path.
pub const MAX_JOB_PATH_CHARS: usize = 512;

/// Maximum folder nesting depth of a canonical Jenkins job path.
pub const MAX_JOB_DEPTH: usize = 16;

/// Maximum number of parameters sent in one build trigger.
pub const MAX_BUILD_PARAMETERS: usize = 64;

/// Maximum characters of one parameter name.
pub const MAX_PARAMETER_NAME_CHARS: usize = 128;

/// Maximum bytes of one parameter value.
pub const MAX_PARAMETER_VALUE_BYTES: usize = 32 * 1024;

/// Maximum cached recent jobs retained per server for `@` mentions.
pub const MAX_RECENT_JOBS_PER_SERVER: usize = 200;

/// Transport trust identity string for HTTPS verified by the system trust store.
pub const OS_TRUST_IDENTITY: &str = "os_trust";

/// Transport trust identity string for plain HTTP on loopback or private LAN.
pub const HTTP_LOCAL_IDENTITY: &str = "http_local";

/// Whitelisted Jenkins build permalink selectors.
pub const BUILD_SELECTORS: [&str; 5] = [
    "lastBuild",
    "lastCompletedBuild",
    "lastSuccessfulBuild",
    "lastFailedBuild",
    "lastUnsuccessfulBuild",
];

/// Stable failure codes returned by Jenkins plugin commands, channels and tools.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, thiserror::Error)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum JenkinsError {
    /// A server with that name already exists (case-insensitive).
    #[error("a Jenkins server with that name already exists")]
    NameTaken,
    /// The referenced server ID or name does not exist.
    #[error("the Jenkins server was not found")]
    ServerNotFound,
    /// The server uses API token auth, but no token is stored in the credential store.
    #[error("the Jenkins server has no API token stored")]
    TokenMissing,
    /// The OS credential store could not read or write the server's token.
    #[error("the credential store failed")]
    CredentialsFailed,
    /// SQLite storage operation failed.
    #[error("the Jenkins store operation failed")]
    StorageFailed,
    /// The requested job or folder was not found on the Jenkins server.
    #[error("the Jenkins job was not found")]
    JobNotFound,
    /// The requested build was not found on the Jenkins server.
    #[error("the Jenkins build was not found")]
    BuildNotFound,
    /// The requested queue item was not found on the Jenkins server.
    #[error("the Jenkins queue item was not found")]
    QueueItemNotFound,
    /// The queued item does not belong to the authorized job path.
    #[error("the queued item does not belong to the specified Jenkins job")]
    QueueJobMismatch,
    /// Plain HTTP is allowed only for localhost, loopback or private LAN addresses.
    #[error("plain HTTP is allowed only for localhost, loopback or private LAN addresses")]
    TransportNotAllowed,
    /// The Jenkins server could not be reached over the network.
    #[error("could not connect to the Jenkins server: {detail}")]
    ConnectionFailed {
        /// Sanitized transport failure detail.
        detail: String,
    },
    /// The server's TLS certificate is not trusted by the OS trust store and no leaf pin is set.
    #[error("the server's TLS certificate is not trusted by this computer")]
    CertificateUntrusted,
    /// The server presented a different leaf certificate than the pinned SHA-256 fingerprint.
    #[error("the server's TLS certificate does not match the pinned fingerprint")]
    CertificateMismatch,
    /// The server's pinned leaf certificate is expired or not yet valid.
    #[error("the server's TLS certificate is outside its validity period")]
    CertificateExpired,
    /// TLS certificate inspection failed to capture a valid certificate.
    #[error("could not inspect the server's TLS certificate: {detail}")]
    CertificateInspectFailed {
        /// Sanitized detail.
        detail: String,
    },
    /// The presented certificate changed between inspection and pinning.
    #[error("the presented certificate fingerprint does not match the inspected certificate")]
    PinMismatch,
    /// Jenkins returned an HTTP redirect, which Mannie refuses to follow automatically.
    #[error("Jenkins returned an HTTP redirect, which Mannie refuses to follow automatically")]
    RedirectRefused,
    /// Jenkins rejected the username or API token (HTTP 401).
    #[error("Jenkins authentication failed")]
    AuthenticationFailed,
    /// The Jenkins account lacks permission for this action (HTTP 403).
    #[error("the Jenkins account lacks permission for this operation: {detail}")]
    PermissionDenied {
        /// Sanitized permission detail.
        detail: String,
    },
    /// Jenkins rejected the CSRF crumb or returned a crumb error.
    #[error("Jenkins CSRF crumb validation failed")]
    CsrfFailed,
    /// The Jenkins API returned an unexpected error or malformed response.
    #[error("the Jenkins API returned an error: {detail}")]
    ApiError {
        /// Sanitized detail.
        detail: String,
    },
    /// The Jenkins operation timed out before completing.
    #[error("the Jenkins operation timed out")]
    Timeout,
    /// An agent attempted to pass a raw value for a password build parameter.
    #[error("password parameter {name} cannot be supplied by an agent")]
    PasswordParamRefused {
        /// The password parameter name.
        name: String,
    },
    /// An argument or job state did not meet the operation's rules.
    #[error("invalid Jenkins request: {detail}")]
    InvalidRequest {
        /// Sanitized detail.
        detail: String,
    },
}

impl JenkinsError {
    /// Returns the stable machine-readable code for tool failures (`snake_case`, no dots).
    pub fn tool_code(&self) -> &'static str {
        match self {
            Self::NameTaken => "name_taken",
            Self::ServerNotFound => "server_not_found",
            Self::TokenMissing => "token_missing",
            Self::CredentialsFailed => "credentials_failed",
            Self::StorageFailed => "storage_failed",
            Self::JobNotFound => "job_not_found",
            Self::BuildNotFound => "build_not_found",
            Self::QueueItemNotFound => "queue_item_not_found",
            Self::QueueJobMismatch => "queue_job_mismatch",
            Self::TransportNotAllowed => "transport_not_allowed",
            Self::ConnectionFailed { .. } => "connection_failed",
            Self::CertificateUntrusted => "certificate_untrusted",
            Self::CertificateMismatch => "certificate_mismatch",
            Self::CertificateExpired => "certificate_expired",
            Self::CertificateInspectFailed { .. } => "certificate_inspect_failed",
            Self::PinMismatch => "pin_mismatch",
            Self::RedirectRefused => "redirect_refused",
            Self::AuthenticationFailed => "authentication_failed",
            Self::PermissionDenied { .. } => "permission_denied",
            Self::CsrfFailed => "csrf_failed",
            Self::ApiError { .. } => "api_error",
            Self::Timeout => "timeout",
            Self::PasswordParamRefused { .. } => "password_param_refused",
            Self::InvalidRequest { .. } => "invalid_request",
        }
    }
}

impl PluginError for JenkinsError {
    fn code(&self) -> &'static str {
        match self {
            Self::NameTaken => "jenkins.name_taken",
            Self::ServerNotFound => "jenkins.server_not_found",
            Self::TokenMissing => "jenkins.token_missing",
            Self::CredentialsFailed => "jenkins.credentials_failed",
            Self::StorageFailed => "jenkins.storage_failed",
            Self::JobNotFound => "jenkins.job_not_found",
            Self::BuildNotFound => "jenkins.build_not_found",
            Self::QueueItemNotFound => "jenkins.queue_item_not_found",
            Self::QueueJobMismatch => "jenkins.queue_job_mismatch",
            Self::TransportNotAllowed => "jenkins.transport_not_allowed",
            Self::ConnectionFailed { .. } => "jenkins.connection_failed",
            Self::CertificateUntrusted => "jenkins.certificate_untrusted",
            Self::CertificateMismatch => "jenkins.certificate_mismatch",
            Self::CertificateExpired => "jenkins.certificate_expired",
            Self::CertificateInspectFailed { .. } => "jenkins.certificate_inspect_failed",
            Self::PinMismatch => "jenkins.pin_mismatch",
            Self::RedirectRefused => "jenkins.redirect_refused",
            Self::AuthenticationFailed => "jenkins.authentication_failed",
            Self::PermissionDenied { .. } => "jenkins.permission_denied",
            Self::CsrfFailed => "jenkins.csrf_failed",
            Self::ApiError { .. } => "jenkins.api_error",
            Self::Timeout => "jenkins.timeout",
            Self::PasswordParamRefused { .. } => "jenkins.password_param_refused",
            Self::InvalidRequest { .. } => "jenkins.invalid_request",
        }
    }
}

/// Authentication mode for a registered Jenkins server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// HTTP Basic authentication with username and Jenkins API token.
    ApiToken,
    /// Anonymous access with no credentials (supports optional CSRF crumb).
    Anonymous,
}

impl AuthMode {
    /// Wire/SQLite storage representation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApiToken => "api_token",
            Self::Anonymous => "anonymous",
        }
    }

    /// Parses the stored representation.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "api_token" => Some(Self::ApiToken),
            "anonymous" => Some(Self::Anonymous),
            _ => None,
        }
    }
}

/// Readiness status of a registered Jenkins server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ServerStatus {
    /// Ready to connect (either anonymous or has an API token stored).
    Ready,
    /// Server uses API token authentication, but no token is stored in the credential store.
    TokenMissing,
}

/// Normalized components of a Jenkins base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBaseUrl {
    /// Canonical `http(s)://host[:port][/base-path]` without trailing slash.
    pub canonical: String,
    /// `"http"` or `"https"`.
    pub scheme: String,
    /// Hostname or IP address (IPv6 without brackets).
    pub host: String,
    /// Effective TCP port (443 for https, 80 for http when omitted).
    pub port: u16,
    /// Optional base path prefix (empty string or starting with `/`, never ending with `/`).
    pub base_path: String,
}

impl ParsedBaseUrl {
    /// Whether this server connects over HTTPS.
    pub fn is_https(&self) -> bool {
        self.scheme == "https"
    }

    /// Origin identity key `(scheme, host, port)` used to detect endpoint
    /// changes that clear a pinned TLS certificate.
    pub fn tls_target_key(&self) -> (&str, &str, u16) {
        (&self.scheme, &self.host, self.port)
    }
}

/// Validates and canonicalizes a Jenkins base URL.
///
/// Accepts `https://...` everywhere, and `http://...` only when
/// `credential_transport_allowed` holds (localhost, loopback or private LAN).
/// Refuses embedded userinfo, queries, fragments, control characters and
/// traversal segments.
pub fn parse_base_url(raw: &str) -> Result<ParsedBaseUrl, JenkinsError> {
    let trimmed = raw.trim();
    let len_ok = !trimmed.is_empty() && trimmed.chars().count() <= MAX_URL_CHARS;

    if !len_ok {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL must be between 1 and 512 characters".to_owned(),
        });
    }

    let has_forbidden_chars = trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '\\');

    if has_forbidden_chars {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL cannot contain whitespace, backslashes or control characters"
                .to_owned(),
        });
    }

    validate_raw_url_path(trimmed)?;

    let parsed = Url::parse(trimmed).map_err(|_err| JenkinsError::InvalidRequest {
        detail: "base URL must be a valid http or https URL".to_owned(),
    })?;

    let scheme_ok = matches!(parsed.scheme(), "http" | "https");

    if !scheme_ok {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL must use http or https".to_owned(),
        });
    }

    let has_userinfo = !parsed.username().is_empty() || parsed.password().is_some();

    if has_userinfo {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL cannot contain embedded credentials".to_owned(),
        });
    }

    let has_query_or_fragment = parsed.query().is_some() || parsed.fragment().is_some();

    if has_query_or_fragment {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL cannot contain a query string or fragment".to_owned(),
        });
    }

    if !credential_transport_allowed(&parsed) {
        return Err(JenkinsError::TransportNotAllowed);
    }

    let host_raw = parsed
        .host_str()
        .ok_or_else(|| JenkinsError::InvalidRequest {
            detail: "base URL must include a host".to_owned(),
        })?;

    let host = host_raw
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host_raw)
        .to_ascii_lowercase();
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| JenkinsError::InvalidRequest {
            detail: "base URL must have a valid port".to_owned(),
        })?;

    let trimmed_path = parsed.path().trim_end_matches('/');
    let path_valid = trimmed_path.is_empty()
        || trimmed_path.split('/').skip(1).all(|segment| {
            let not_traversal = segment != "." && segment != "..";
            !segment.is_empty() && not_traversal
        });

    if !path_valid {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL path cannot contain empty or traversal segments".to_owned(),
        });
    }

    let origin = parsed.origin().ascii_serialization();
    let canonical = format!("{origin}{trimmed_path}");

    if canonical.chars().count() > MAX_URL_CHARS {
        return Err(JenkinsError::InvalidRequest {
            detail: "canonical base URL exceeds maximum length".to_owned(),
        });
    }

    Ok(ParsedBaseUrl {
        canonical,
        scheme: parsed.scheme().to_owned(),
        host,
        port,
        base_path: trimmed_path.to_owned(),
    })
}

fn validate_raw_url_path(trimmed: &str) -> Result<(), JenkinsError> {
    let Some((_, after_scheme)) = trimmed.split_once("://") else {
        return Ok(());
    };
    let Some((_, raw_path)) = after_scheme.split_once('/') else {
        return Ok(());
    };
    let raw_trimmed = raw_path.trim_end_matches('/');
    let raw_path_valid = raw_trimmed.is_empty()
        || raw_trimmed.split('/').all(|segment| {
            let lower = segment.to_ascii_lowercase();
            let is_dot = segment == "."
                || segment == ".."
                || lower == "%2e"
                || lower == "%2e%2e"
                || lower == ".%2e"
                || lower == "%2e.";
            !segment.is_empty() && !is_dot
        });

    if !raw_path_valid {
        return Err(JenkinsError::InvalidRequest {
            detail: "base URL path cannot contain empty or traversal segments".to_owned(),
        });
    }

    Ok(())
}

/// Validates and normalizes a canonical Jenkins job path (`"my-job"` or
/// `"folder/sub-folder/main"`). Rejects empty segments, `.`, `..`, `?`, `#`,
/// `\`, control characters and excessive depth or length.
pub fn normalize_job_path(raw: &str) -> Result<String, JenkinsError> {
    let trimmed = raw.trim().trim_matches('/');
    let len_ok = !trimmed.is_empty() && trimmed.chars().count() <= MAX_JOB_PATH_CHARS;

    if !len_ok {
        return Err(JenkinsError::InvalidRequest {
            detail: "job path must be between 1 and 512 characters".to_owned(),
        });
    }

    let mut segments = Vec::new();

    for segment in trimmed.split('/') {
        let bad_segment = segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '?' | '#' | '\\'));

        if bad_segment {
            return Err(JenkinsError::InvalidRequest {
                detail: "job path contains an invalid segment".to_owned(),
            });
        }

        segments.push(segment);
    }

    if segments.len() > MAX_JOB_DEPTH {
        return Err(JenkinsError::InvalidRequest {
            detail: "job path exceeds maximum folder nesting depth".to_owned(),
        });
    }

    Ok(segments.join("/"))
}

/// Validates an optional folder path (`None` or empty means the server root).
pub fn normalize_optional_folder_path(raw: Option<&str>) -> Result<Option<String>, JenkinsError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let trimmed = text.trim().trim_matches('/');

    if trimmed.is_empty() {
        return Ok(None);
    }

    normalize_job_path(trimmed).map(Some)
}

/// A validated Jenkins build selector: either a positive build number or one
/// of the five whitelisted Jenkins permalinks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildSelector {
    /// Positive integer build number.
    Number(u32),
    /// Whitelisted permalink such as `lastBuild` or `lastFailedBuild`.
    Permalink(&'static str),
}

impl BuildSelector {
    /// Parses a build selector string (`"42"` or `"lastBuild"`).
    pub fn parse(raw: &str) -> Result<Self, JenkinsError> {
        let trimmed = raw.trim();

        if let Ok(number) = trimmed.parse::<u32>() {
            if number > 0 {
                return Ok(Self::Number(number));
            }
            return Err(JenkinsError::InvalidRequest {
                detail: "build number must be a positive integer".to_owned(),
            });
        }

        for allowed in BUILD_SELECTORS {
            if trimmed == allowed {
                return Ok(Self::Permalink(allowed));
            }
        }

        Err(JenkinsError::InvalidRequest {
            detail: format!(
                "build must be a positive number or one of: {}",
                BUILD_SELECTORS.join(", ")
            ),
        })
    }

    /// URL path segment representation of this selector.
    pub fn as_path_segment(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Permalink(name) => (*name).to_owned(),
        }
    }
}

/// Validates a server display name.
pub fn is_valid_server_name(name: &str) -> bool {
    let trimmed = name.trim();
    let len = trimmed.chars().count();
    let len_ok = (1..=MAX_NAME_CHARS).contains(&len);
    len_ok && !trimmed.chars().any(char::is_control)
}

/// Validates a Jenkins username when `auth_mode == AuthMode::ApiToken`.
pub fn is_valid_username(username: &str) -> bool {
    let trimmed = username.trim();
    let len = trimmed.chars().count();
    let len_ok = (1..=MAX_USERNAME_CHARS).contains(&len);
    let clean = !trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || ch == ':');
    len_ok && clean
}

/// Validates an API token value.
pub fn is_valid_token(token: &str) -> bool {
    let len_ok = !token.is_empty() && token.len() <= MAX_TOKEN_BYTES;
    len_ok && !token.chars().any(char::is_control)
}

/// Validates an optional server note.
pub fn is_valid_note(note: &str) -> bool {
    note.chars().count() <= MAX_NOTE_CHARS && !note.contains('\0')
}

/// Normalizes a SHA-256 fingerprint (with or without `sha256:` prefix or
/// colons/spaces) into 64 lowercase hex characters, or returns `None`.
pub fn normalize_sha256_hex(raw: &str) -> Option<String> {
    let stripped = raw
        .trim()
        .strip_prefix("sha256:")
        .or_else(|| raw.trim().strip_prefix("SHA256:"))
        .unwrap_or(raw.trim());
    let cleaned: String = stripped
        .chars()
        .filter(|ch| !matches!(ch, ':' | ' ' | '-'))
        .collect();

    if cleaned.len() != 64 {
        return None;
    }

    let valid_hex = cleaned.bytes().all(|b| b.is_ascii_hexdigit());

    if !valid_hex {
        return None;
    }

    Some(cleaned.to_ascii_lowercase())
}

/// Formats a 64-character hex SHA-256 digest as colon-separated uppercase pairs.
pub fn format_fingerprint_colon(hex: &str) -> String {
    let upper = hex.to_ascii_uppercase();
    let bytes = upper.as_bytes();
    let mut out = String::with_capacity(hex.len() + hex.len() / 2);

    for (index, chunk) in bytes.chunks(2).enumerate() {
        if index > 0 {
            out.push(':');
        }

        if let Ok(pair) = std::str::from_utf8(chunk) {
            out.push_str(pair);
        }
    }

    out
}

/// Validates a build parameter name and value.
pub fn is_valid_parameter_name(name: &str) -> bool {
    let len = name.chars().count();
    let len_ok = (1..=MAX_PARAMETER_NAME_CHARS).contains(&len);
    let clean = !name.chars().any(char::is_control);
    len_ok && clean
}

/// Validates a build parameter value.
pub fn is_valid_parameter_value(value: &str) -> bool {
    value.len() <= MAX_PARAMETER_VALUE_BYTES && !value.contains('\0')
}

/// A stored Jenkins server row in `jenkins_servers`. Tokens never live here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRecord {
    /// Immutable UUIDv7 identifier.
    pub id: String,
    /// Unique display name (case-insensitive).
    pub name: String,
    /// Canonical `http(s)://host[:port][/base-path]` without trailing slash.
    pub base_url: String,
    /// Authentication mode (`api_token` or `anonymous`).
    pub auth_mode: AuthMode,
    /// Jenkins username (empty when `anonymous`).
    pub username: String,
    /// Whether the OS credential store holds an API token for this server.
    pub token_set: bool,
    /// Optional pinned leaf certificate SHA-256 hex digest (64 lowercase chars).
    pub pinned_cert_sha256: Option<String>,
    /// Optional subject DN captured when the leaf certificate was pinned.
    pub pinned_cert_subject: Option<String>,
    /// Optional UTC milliseconds when the leaf certificate was pinned.
    pub pinned_cert_at: Option<i64>,
    /// Optional note shown to agents.
    pub note: String,
}

impl ServerRecord {
    /// Parses the stored canonical base URL.
    pub fn parsed_url(&self) -> Result<ParsedBaseUrl, JenkinsError> {
        parse_base_url(&self.base_url)
    }

    /// Transport trust identity used in `Access::JenkinsJob` and grants.
    pub fn transport_identity(&self) -> String {
        if self.base_url.starts_with("http://") {
            return HTTP_LOCAL_IDENTITY.to_owned();
        }

        match &self.pinned_cert_sha256 {
            Some(sha) => format!("sha256:{sha}"),
            None => OS_TRUST_IDENTITY.to_owned(),
        }
    }

    /// Readiness status of this server.
    pub fn status(&self) -> ServerStatus {
        match self.auth_mode {
            AuthMode::Anonymous => ServerStatus::Ready,
            AuthMode::ApiToken if self.token_set => ServerStatus::Ready,
            AuthMode::ApiToken => ServerStatus::TokenMissing,
        }
    }

    /// Whether the server uses HTTPS.
    pub fn is_https(&self) -> bool {
        self.base_url.starts_with("https://")
    }

    /// Builds the UI view for this server.
    pub fn view(&self) -> ServerView {
        ServerView {
            id: self.id.clone(),
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            is_https: self.is_https(),
            auth_mode: self.auth_mode,
            username: self.username.clone(),
            token_set: self.token_set,
            pinned_cert_sha256: self.pinned_cert_sha256.clone(),
            pinned_cert_fingerprint: self
                .pinned_cert_sha256
                .as_deref()
                .map(format_fingerprint_colon),
            pinned_cert_subject: self.pinned_cert_subject.clone(),
            pinned_cert_at: self.pinned_cert_at.map(UtcMillis::from_millis),
            note: self.note.clone(),
            status: self.status(),
        }
    }
}

/// A recently seen job cached in `jenkins_recent_jobs` for instant `@` suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentJobRecord {
    /// Owning Jenkins server ID.
    pub server_id: String,
    /// Canonical job full path.
    pub job_path: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Normalized job kind (`folder`, `multibranch`, `pipeline`, `freestyle`, `other`).
    pub kind: JobKind,
    /// Last time this job was observed (UTC millis).
    pub last_seen_at: i64,
}

/// Combined state of one server and its cached recent jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerState {
    /// Stored server record.
    pub server: ServerRecord,
    /// Cached recent jobs on this server.
    pub recent_jobs: Vec<RecentJobRecord>,
}

impl ServerState {
    /// Builds the UI view of this server.
    pub fn view(&self) -> ServerView {
        self.server.view()
    }
}

/// A Jenkins server shown in Settings and the Jenkins activity. Tokens never cross IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    /// Server ID.
    pub id: String,
    /// Owner-chosen server name.
    pub name: String,
    /// Canonical base URL.
    pub base_url: String,
    /// Whether the server uses HTTPS.
    pub is_https: bool,
    /// Authentication mode.
    pub auth_mode: AuthMode,
    /// Username (empty when anonymous).
    pub username: String,
    /// Whether an API token is stored in the OS credential store.
    pub token_set: bool,
    /// Pinned leaf SHA-256 hex digest (64 lowercase chars), if pinned.
    pub pinned_cert_sha256: Option<String>,
    /// Colon-separated uppercase SHA-256 fingerprint, if pinned.
    pub pinned_cert_fingerprint: Option<String>,
    /// Subject DN of the pinned leaf certificate, if pinned.
    pub pinned_cert_subject: Option<String>,
    /// When the leaf certificate was pinned.
    pub pinned_cert_at: Option<UtcMillis>,
    /// Optional note for agents.
    pub note: String,
    /// Readiness status.
    pub status: ServerStatus,
}

/// Channel update pushed on `follow_servers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServerListUpdate {
    /// Full snapshot of all registered servers.
    Servers {
        /// All registered Jenkins servers in display order.
        servers: Vec<ServerView>,
    },
}

/// Reference to one Jenkins server by ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServerRef {
    /// Server ID.
    pub server_id: String,
}

impl Validate for ServerRef {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)
    }
}

/// Input to `add_server`.
#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddServer {
    /// Display name, unique case-insensitively.
    pub name: String,
    /// Base URL (`https://...` or private-LAN `http://...`, optional path prefix).
    pub base_url: String,
    /// Authentication mode (`api_token` or `anonymous`).
    pub auth_mode: AuthMode,
    /// Jenkins username (required when `auth_mode == api_token`).
    #[serde(default)]
    pub username: String,
    /// Jenkins API token stored only in the OS credential store (required when `api_token`).
    #[serde(default)]
    pub api_token: Option<Secret>,
    /// Optional note for agents.
    #[serde(default)]
    pub note: String,
}

impl Validate for AddServer {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_fields(
            &self.name,
            &self.base_url,
            self.auth_mode,
            &self.username,
            &self.note,
        )?;

        if self.auth_mode == AuthMode::ApiToken {
            let valid = self
                .api_token
                .as_ref()
                .is_some_and(|secret| is_valid_token(secret.expose()));

            if !valid {
                return Err(InputRefusal::new("apiToken"));
            }
        }

        Ok(())
    }
}

/// Input to `update_server`.
#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateServer {
    /// Target server ID.
    pub server_id: String,
    /// Display name.
    pub name: String,
    /// Base URL. Changing scheme, host or port clears any pinned TLS certificate.
    pub base_url: String,
    /// Authentication mode. Switching to anonymous deletes any stored token.
    pub auth_mode: AuthMode,
    /// Jenkins username (required when `auth_mode == api_token`).
    #[serde(default)]
    pub username: String,
    /// Optional replacement API token; omit or leave `None` to keep stored token.
    #[serde(default)]
    pub api_token: Option<Secret>,
    /// Optional note for agents.
    #[serde(default)]
    pub note: String,
}

impl Validate for UpdateServer {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_server_fields(
            &self.name,
            &self.base_url,
            self.auth_mode,
            &self.username,
            &self.note,
        )?;

        let token_invalid = self
            .api_token
            .as_ref()
            .is_some_and(|secret| !is_valid_token(secret.expose()));

        if token_invalid {
            return Err(InputRefusal::new("apiToken"));
        }

        Ok(())
    }
}

/// Input to `pin_certificate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinCertificate {
    /// Target server ID.
    pub server_id: String,
    /// Inspected leaf SHA-256 fingerprint to pin.
    pub sha256: String,
}

impl Validate for PinCertificate {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;

        if normalize_sha256_hex(&self.sha256).is_none() {
            return Err(InputRefusal::new("sha256"));
        }

        Ok(())
    }
}

/// X.509 metadata captured during a TLS-only certificate inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    /// Lowercase 64-character SHA-256 hex digest of the leaf DER bytes.
    pub sha256: String,
    /// Colon-separated uppercase SHA-256 fingerprint for display.
    pub fingerprint: String,
    /// Leaf certificate Subject DN.
    pub subject: String,
    /// Leaf certificate Issuer DN.
    pub issuer: String,
    /// Subject Alternative Names.
    pub sans: Vec<String>,
    /// Validity start in ISO-8601 UTC.
    pub not_before: String,
    /// Validity end in ISO-8601 UTC.
    pub not_after: String,
    /// Whether the certificate is valid at the current clock time.
    pub valid_now: bool,
    /// Whether the operating system trust store accepts the presented chain.
    pub os_trusted: bool,
    /// Whether the leaf matches the server's currently pinned fingerprint, if any.
    pub matches_pin: Option<bool>,
}

/// Outcome of testing connectivity and authentication against a Jenkins server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResult {
    /// Jenkins server version reported by `X-Jenkins` header, if present.
    pub jenkins_version: Option<String>,
    /// Jenkins server mode (`NORMAL`, `EXCLUSIVE`, etc.) or description if present.
    pub mode: Option<String>,
    /// Number of top-level jobs/folders visible to this account.
    pub job_count: u32,
}

/// Kind of a Jenkins item (job or container).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// Folder containing nested jobs or folders (`com.cloudbees.hudson.plugins.folder.Folder`).
    Folder,
    /// Multibranch pipeline or organization folder containing branch/repo jobs.
    Multibranch,
    /// Jenkins Pipeline (`org.jenkinsci.plugins.workflow.job.WorkflowJob`).
    Pipeline,
    /// Classic Freestyle project (`hudson.model.FreeStyleProject`).
    Freestyle,
    /// Any other Jenkins item type.
    Other,
}

impl JobKind {
    /// Classifies a Jenkins `_class` string.
    pub fn from_jenkins_class(class: Option<&str>) -> Self {
        let Some(name) = class else {
            return Self::Other;
        };

        if name.contains("WorkflowMultiBranchProject") || name.contains("OrganizationFolder") {
            return Self::Multibranch;
        }
        if name.contains("Folder") {
            return Self::Folder;
        }
        if name.contains("WorkflowJob") {
            return Self::Pipeline;
        }
        if name.contains("FreeStyleProject") {
            return Self::Freestyle;
        }

        Self::Other
    }

    /// Whether this item is a container whose children can be listed.
    pub const fn is_container(self) -> bool {
        matches!(self, Self::Folder | Self::Multibranch)
    }

    /// Storage tag for SQLite.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Multibranch => "multibranch",
            Self::Pipeline => "pipeline",
            Self::Freestyle => "freestyle",
            Self::Other => "other",
        }
    }

    /// Parses the stored tag.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "folder" => Self::Folder,
            "multibranch" => Self::Multibranch,
            "pipeline" => Self::Pipeline,
            "freestyle" => Self::Freestyle,
            _ => Self::Other,
        }
    }
}

/// High-level build or job outcome status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum BuildStatus {
    /// Build succeeded (`SUCCESS` / `blue`).
    Success,
    /// Build failed (`FAILURE` / `red`).
    Failure,
    /// Build completed with test/unstable warnings (`UNSTABLE` / `yellow`).
    Unstable,
    /// Build was aborted (`ABORTED` / `aborted`).
    Aborted,
    /// Build is currently running.
    Running,
    /// Job has not been built yet (`notbuilt`).
    NotBuilt,
    /// Job is disabled (`disabled`).
    Disabled,
    /// Any other or unknown status.
    Unknown,
}

impl BuildStatus {
    /// Parses a Jenkins job `color` field (e.g. `blue`, `red_anime`, `notbuilt`).
    pub fn from_color(color: Option<&str>) -> Self {
        let Some(raw) = color else {
            return Self::Unknown;
        };

        if raw.ends_with("_anime") {
            return Self::Running;
        }

        match raw {
            "blue" => Self::Success,
            "red" => Self::Failure,
            "yellow" => Self::Unstable,
            "aborted" => Self::Aborted,
            "notbuilt" => Self::NotBuilt,
            "disabled" => Self::Disabled,
            _ => Self::Unknown,
        }
    }

    /// Parses a Jenkins build's `(building, result)` fields.
    pub fn from_build(building: bool, result: Option<&str>) -> Self {
        if building {
            return Self::Running;
        }

        match result {
            Some("SUCCESS") => Self::Success,
            Some("FAILURE") => Self::Failure,
            Some("UNSTABLE") => Self::Unstable,
            Some("ABORTED") => Self::Aborted,
            Some("NOT_BUILT") => Self::NotBuilt,
            _ => Self::Unknown,
        }
    }
}

/// Summary of a Jenkins job or folder shown in trees and tables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobSummary {
    /// Short name of the job or folder.
    pub name: String,
    /// Canonical full path relative to the server root.
    pub full_path: String,
    /// Display name reported by Jenkins.
    pub display_name: String,
    /// Classified job kind.
    pub kind: JobKind,
    /// Whether this job can be triggered.
    pub buildable: bool,
    /// Last known status (derived from Jenkins color).
    pub status: BuildStatus,
    /// Last build number, if any.
    pub last_build_number: Option<u32>,
    /// Web URL of the job on the Jenkins server.
    pub url: String,
}

/// Typed kind of a Jenkins build parameter definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKind {
    /// Single-line string parameter.
    String,
    /// Multi-line text parameter.
    Text,
    /// Boolean checkbox parameter.
    Boolean,
    /// Choice dropdown parameter.
    Choice,
    /// Secret password parameter (masked in UI, blocked from agent raw input).
    Password,
    /// Other parameter type (treated as text in UI).
    Other,
}

impl ParameterKind {
    /// Classifies a Jenkins parameter definition `_class` or `type` string.
    pub fn from_jenkins_type(type_name: Option<&str>, class_name: Option<&str>) -> Self {
        let candidates = [class_name.unwrap_or(""), type_name.unwrap_or("")];

        if candidates.iter().any(|c| c.contains("PasswordParameter")) {
            return Self::Password;
        }

        if candidates.iter().any(|c| c.contains("BooleanParameter")) {
            return Self::Boolean;
        }

        if candidates.iter().any(|c| {
            c.contains("ChoiceParameter")
                || c.contains("ActiveChoice")
                || matches!(*c, "PT_SINGLE_SELECT" | "PT_MULTI_SELECT" | "PT_RADIO")
        }) {
            return Self::Choice;
        }

        if candidates.iter().any(|c| c.contains("TextParameter")) {
            return Self::Text;
        }

        if candidates.iter().any(|c| c.contains("StringParameter")) {
            return Self::String;
        }

        Self::Other
    }
}

/// One parameter definition declared on a parameterized Jenkins job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ParameterDefinition {
    /// Parameter name.
    pub name: String,
    /// Parameter kind.
    pub kind: ParameterKind,
    /// Raw Jenkins parameter type/class name for reference.
    pub raw_type: String,
    /// Optional owner-visible parameter description.
    pub description: String,
    /// Default value (always `None` for `Password` parameters so secrets never leak).
    pub default_value: Option<String>,
    /// Whether a password parameter has a non-empty default configured on Jenkins.
    pub has_default: bool,
    /// Choices for `Choice` parameters.
    pub choices: Vec<String>,
}

/// Summary of one build in a job's build history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BuildSummary {
    /// Build number.
    pub number: u32,
    /// Display name (such as `#42`).
    pub display_name: String,
    /// Outcome or running status.
    pub status: BuildStatus,
    /// Whether the build is currently running.
    pub building: bool,
    /// Start time in UTC milliseconds.
    pub timestamp: UtcMillis,
    /// Elapsed duration in milliseconds.
    pub duration_ms: u32,
    /// Estimated duration in milliseconds.
    pub estimated_duration_ms: u32,
    /// Short trigger cause descriptions.
    pub causes: Vec<String>,
    /// Web URL of the build on Jenkins.
    pub url: String,
}

/// Detailed view of a Jenkins job or folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct JobDetail {
    /// Server ID.
    pub server_id: String,
    /// Canonical full path.
    pub full_path: String,
    /// Display name.
    pub display_name: String,
    /// Job description (plain text).
    pub description: String,
    /// Job kind.
    pub kind: JobKind,
    /// Whether builds can be triggered.
    pub buildable: bool,
    /// Whether a build is currently queued.
    pub in_queue: bool,
    /// Current status derived from Jenkins color.
    pub status: BuildStatus,
    /// Parameter definitions for parameterized jobs (empty if non-parameterized).
    pub parameters: Vec<ParameterDefinition>,
    /// Recent build history (newest first).
    pub builds: Vec<BuildSummary>,
    /// Child jobs when this item is a folder or multibranch project.
    pub child_jobs: Vec<JobSummary>,
    /// Web URL of the job on Jenkins.
    pub url: String,
}

/// One parameter recorded on a completed or running build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BuildParameterValue {
    /// Parameter name.
    pub name: String,
    /// Parameter value (always `"[redacted]"` for password or secret-named parameters).
    pub value: String,
    /// Whether the value was redacted because it is a password or secret.
    pub redacted: bool,
}

/// Detailed view of a single Jenkins build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BuildDetail {
    /// Server ID.
    pub server_id: String,
    /// Canonical job full path.
    pub job_path: String,
    /// Build number.
    pub number: u32,
    /// Display name (such as `#42`).
    pub display_name: String,
    /// Optional build description.
    pub description: String,
    /// Outcome or running status.
    pub status: BuildStatus,
    /// Whether the build is currently running.
    pub building: bool,
    /// Start time in UTC milliseconds.
    pub timestamp: UtcMillis,
    /// Elapsed duration in milliseconds.
    pub duration_ms: u32,
    /// Estimated duration in milliseconds.
    pub estimated_duration_ms: u32,
    /// Queue item ID that spawned this build, if reported.
    pub queue_id: Option<u32>,
    /// Trigger cause descriptions.
    pub causes: Vec<String>,
    /// Parameters used for this build (password/secret values redacted).
    pub parameters: Vec<BuildParameterValue>,
    /// Web URL of the build on Jenkins.
    pub url: String,
}

/// Status of a Jenkins build queue item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueueItemDetail {
    /// Jenkins queue item ID.
    pub queue_id: u32,
    /// Associated job path, if resolved from Jenkins task metadata.
    pub job_path: Option<String>,
    /// Why the item is waiting, if reported.
    pub why: Option<String>,
    /// Whether the item is blocked.
    pub blocked: bool,
    /// Whether the item is buildable.
    pub buildable: bool,
    /// Whether the item was cancelled before starting.
    pub cancelled: bool,
    /// Assigned build number once the build has started.
    pub build_number: Option<u32>,
    /// Assigned build URL once the build has started.
    pub build_url: Option<String>,
}

/// Outcome of triggering a Jenkins build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TriggerBuildResult {
    /// Server ID.
    pub server_id: String,
    /// Canonical job full path.
    pub job_path: String,
    /// Jenkins queue item ID returned in the `Location` header, if present.
    pub queue_id: Option<u32>,
    /// Build number if the build already left the queue during the brief initial check.
    pub build_number: Option<u32>,
}

/// A chunk of progressive console log output returned by `read_build_log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BuildLogChunk {
    /// Console text chunk (UTF-8 lossy, API token scrubbed).
    pub text: String,
    /// Byte offset where this chunk began.
    pub start_offset: u32,
    /// Next byte offset reported by `X-Text-Size`.
    pub next_offset: u32,
    /// Whether Jenkins reports `X-More-Data: true` (build still producing output).
    pub has_more: bool,
    /// Whether the chunk was capped by Mannie's size limit.
    pub truncated: bool,
}

/// Channel update pushed on `follow_build_log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BuildLogUpdate {
    /// Initial or incremental console output chunk.
    Chunk {
        /// Appended text (token-scrubbed).
        text: String,
        /// Byte offset after this chunk.
        next_offset: u32,
        /// Whether more data may arrive.
        has_more: bool,
        /// Whether output hit the viewer buffer cap.
        truncated: bool,
    },
    /// Updated build status metadata while following a running build.
    Status {
        /// Latest build status.
        status: BuildStatus,
        /// Whether the build is still running.
        building: bool,
        /// Elapsed duration in milliseconds.
        duration_ms: u32,
    },
    /// Stream reached end of log for a finished build.
    Complete {
        /// Final build status, if fetched.
        status: BuildStatus,
        /// Final elapsed duration in milliseconds.
        duration_ms: u32,
    },
    /// Transient or fatal error while streaming console output.
    Error {
        /// Failure details.
        error: JenkinsError,
    },
}

/// Input to `list_jobs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListJobsInput {
    /// Target server ID.
    pub server_id: String,
    /// Optional folder or multibranch path (`None` for root).
    #[serde(default)]
    pub folder_path: Option<String>,
}

impl Validate for ListJobsInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;

        if normalize_optional_folder_path(self.folder_path.as_deref()).is_err() {
            return Err(InputRefusal::new("folderPath"));
        }

        Ok(())
    }
}

/// Input to `get_job`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetJobInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Optional cap on returned build history entries (1..=100, default 25).
    #[serde(default)]
    pub builds_limit: Option<u32>,
}

impl Validate for GetJobInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        let bad_limit = self
            .builds_limit
            .is_some_and(|limit| limit == 0 || limit > 100);

        if bad_limit {
            return Err(InputRefusal::new("buildsLimit"));
        }

        Ok(())
    }
}

/// Input to `get_build`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetBuildInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Positive build number or whitelisted permalink (`lastBuild`, etc.).
    pub build: String,
}

impl Validate for GetBuildInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        if BuildSelector::parse(&self.build).is_err() {
            return Err(InputRefusal::new("build"));
        }

        Ok(())
    }
}

/// Input to `get_queue_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetQueueItemInput {
    /// Target server ID.
    pub server_id: String,
    /// Positive Jenkins queue item ID.
    pub queue_id: u32,
}

impl Validate for GetQueueItemInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;

        if self.queue_id == 0 {
            return Err(InputRefusal::new("queueId"));
        }

        Ok(())
    }
}

/// Input to `read_build_log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadBuildLogInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Positive build number or whitelisted permalink.
    pub build: String,
    /// Byte offset to start reading from (default 0).
    #[serde(default)]
    pub start_offset: u32,
}

impl Validate for ReadBuildLogInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        if BuildSelector::parse(&self.build).is_err() {
            return Err(InputRefusal::new("build"));
        }

        Ok(())
    }
}

/// Input to `follow_build_log` channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowBuildLogInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Positive build number.
    pub build_number: u32,
}

impl Validate for FollowBuildLogInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        if self.build_number == 0 {
            return Err(InputRefusal::new("buildNumber"));
        }

        Ok(())
    }
}

/// Input to owner-initiated `trigger_build` from the Jenkins activity UI.
///
/// Regular parameters cross in `parameters`; password parameters cross in
/// `secret_parameters` wrapped in `Secret` so they are never serialized back
/// out, stored or logged (ADR-0084, decision 3).
#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TriggerBuildInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Non-secret build parameters (key -> stringified value).
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    /// Owner-entered secret password parameters (key -> Secret, never stored or logged).
    #[serde(default)]
    pub secret_parameters: BTreeMap<String, Secret>,
}

impl Validate for TriggerBuildInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        let total = self.parameters.len() + self.secret_parameters.len();

        if total > MAX_BUILD_PARAMETERS {
            return Err(InputRefusal::new("parameters"));
        }

        for (name, value) in &self.parameters {
            let ok = is_valid_parameter_name(name) && is_valid_parameter_value(value);

            if !ok {
                return Err(InputRefusal::new("parameters"));
            }
        }

        for (name, secret) in &self.secret_parameters {
            let ok = is_valid_parameter_name(name) && is_valid_parameter_value(secret.expose());

            if !ok {
                return Err(InputRefusal::new("secretParameters"));
            }
        }

        Ok(())
    }
}

/// How to stop a running Jenkins build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum StopMode {
    /// Graceful abort (`POST .../stop`).
    #[default]
    Stop,
    /// Terminate pipeline step (`POST .../term`).
    Term,
    /// Hard kill (`POST .../kill`).
    Kill,
}

impl StopMode {
    /// Jenkins URL suffix for this stop mode.
    pub const fn endpoint_suffix(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Term => "term",
            Self::Kill => "kill",
        }
    }

    /// Stable label for summaries.
    pub const fn as_str(self) -> &'static str {
        self.endpoint_suffix()
    }
}

/// Input to `stop_build`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopBuildInput {
    /// Target server ID.
    pub server_id: String,
    /// Canonical job path.
    pub job_path: String,
    /// Positive build number.
    pub build_number: u32,
    /// Graceful stop (default), term or hard kill.
    #[serde(default)]
    pub mode: StopMode,
}

impl Validate for StopBuildInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        if self.build_number == 0 {
            return Err(InputRefusal::new("buildNumber"));
        }

        Ok(())
    }
}

/// Input to `cancel_queue_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CancelQueueItemInput {
    /// Target server ID.
    pub server_id: String,
    /// Expected job path owning the queued item (verified before canceling).
    pub job_path: String,
    /// Positive queue item ID.
    pub queue_id: u32,
}

impl Validate for CancelQueueItemInput {
    fn validate(&self) -> Result<(), InputRefusal> {
        check_server_id(&self.server_id)?;
        check_job_path(&self.job_path)?;

        if self.queue_id == 0 {
            return Err(InputRefusal::new("queueId"));
        }

        Ok(())
    }
}

fn check_server_id(server_id: &str) -> Result<(), InputRefusal> {
    let valid = !server_id.is_empty()
        && server_id.len() <= 64
        && server_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');

    if !valid {
        return Err(InputRefusal::new("serverId"));
    }

    Ok(())
}

fn check_job_path(job_path: &str) -> Result<(), InputRefusal> {
    if normalize_job_path(job_path).is_err() {
        return Err(InputRefusal::new("jobPath"));
    }

    Ok(())
}

fn check_server_fields(
    name: &str,
    base_url: &str,
    auth_mode: AuthMode,
    username: &str,
    note: &str,
) -> Result<(), InputRefusal> {
    if !is_valid_server_name(name) {
        return Err(InputRefusal::new("name"));
    }

    match parse_base_url(base_url) {
        Ok(_) | Err(JenkinsError::TransportNotAllowed) => {}
        Err(_) => return Err(InputRefusal::new("baseUrl")),
    }

    if auth_mode == AuthMode::ApiToken && !is_valid_username(username) {
        return Err(InputRefusal::new("username"));
    }

    if !is_valid_note(note) {
        return Err(InputRefusal::new("note"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{BuildSelector, normalize_job_path, normalize_sha256_hex, parse_base_url};

    #[test]
    fn parses_canonical_jenkins_urls_and_rejects_unsafe_ones() {
        let https_root = parse_base_url("https://CI.Example.COM/").unwrap();
        assert_eq!(https_root.canonical, "https://ci.example.com");
        assert_eq!(https_root.port, 443);
        assert_eq!(https_root.base_path, "");

        let https_prefix = parse_base_url("https://ci.example.com:8443/jenkins/").unwrap();
        assert_eq!(
            https_prefix.canonical,
            "https://ci.example.com:8443/jenkins"
        );
        assert_eq!(https_prefix.port, 8443);
        assert_eq!(https_prefix.base_path, "/jenkins");

        let local_http = parse_base_url("http://127.0.0.1:8080/ci").unwrap();
        assert_eq!(local_http.canonical, "http://127.0.0.1:8080/ci");
        assert!(!local_http.is_https());

        for bad in [
            "",
            "ftp://ci.example.com",
            "http://ci.example.com",
            "https://user:token@ci.example.com",
            "https://ci.example.com?foo=bar",
            "https://ci.example.com#frag",
            "https://ci.example.com/a/../b",
            "https://ci.example.com/a//b",
        ] {
            assert!(parse_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn normalizes_job_paths_and_rejects_traversal() {
        assert_eq!(
            normalize_job_path(" /team-a/backend/main/ ").unwrap(),
            "team-a/backend/main"
        );
        assert_eq!(normalize_job_path("my job name").unwrap(), "my job name");

        for bad in [
            "",
            "/",
            ".",
            "..",
            "team/../script",
            "team//api",
            "team/api?token=1",
            "team/api#hash",
            "team\\api",
            "team/\x00api",
        ] {
            assert!(normalize_job_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn validates_build_selectors_and_sha256_fingerprints() {
        assert_eq!(
            BuildSelector::parse("42").unwrap(),
            BuildSelector::Number(42)
        );
        assert_eq!(
            BuildSelector::parse("lastFailedBuild").unwrap(),
            BuildSelector::Permalink("lastFailedBuild")
        );
        let _err = BuildSelector::parse("0").unwrap_err();
        let _err = BuildSelector::parse("../script").unwrap_err();

        let hex = "a1".repeat(32);
        assert_eq!(normalize_sha256_hex(&format!("sha256:{hex}")), Some(hex));
        assert!(normalize_sha256_hex("deadbeef").is_none());
    }
}
