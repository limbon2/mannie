//! Self-management provider for the Jenkins plugin (ADR-0081, ADR-0084).
//!
//! Exposes registered Jenkins servers, TLS certificate pinning status and typed
//! actions for managing Jenkins servers through the master's always-ask
//! `Access::AppConfig` policy.

use mannie_plugin_sdk::BoxFuture;
use mannie_plugin_sdk::contracts::{ConfigFieldPreview, ConfigSecretField};
use mannie_plugin_sdk::ipc::PluginError as _;
use mannie_plugin_sdk::points::management::{
    ActionResult, ExecuteActionRequest, ManagementActionSpec, ManagementError, ManagementGuide,
    ManagementProvider, ManagementSnapshot, PrepareActionRequest, PreparedAction, SecretFieldSpec,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::model::{
    AddServer, AuthMode, JenkinsError, MAX_NAME_CHARS, MAX_NOTE_CHARS, MAX_URL_CHARS,
    MAX_USERNAME_CHARS, PinCertificate, ServerStatus, UpdateServer, format_fingerprint_colon,
    is_valid_note, is_valid_server_name, is_valid_token, is_valid_username, normalize_sha256_hex,
    parse_base_url,
};
use crate::state::JenkinsManager;

const ACTION_ADD_SERVER: &str = "add_server";
const ACTION_UPDATE_SERVER: &str = "update_server";
const ACTION_REMOVE_SERVER: &str = "remove_server";
const ACTION_INSPECT_CERTIFICATE: &str = "inspect_certificate";
const ACTION_PIN_CERTIFICATE: &str = "pin_certificate";
const ACTION_CLEAR_CERTIFICATE_PIN: &str = "clear_certificate_pin";
const ACTION_TEST_CONNECTION: &str = "test_connection";
const SECRET_API_TOKEN: &str = "apiToken";

/// Management provider for the Jenkins plugin.
#[derive(Debug, Clone)]
pub(crate) struct JenkinsManagement {
    manager: JenkinsManager,
}

impl JenkinsManagement {
    /// Creates a management provider backed by the running Jenkins manager.
    pub(crate) fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

fn default_auth_mode() -> AuthMode {
    AuthMode::ApiToken
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddServerArgs {
    name: String,
    base_url: String,
    #[serde(default = "default_auth_mode")]
    auth_mode: AuthMode,
    #[serde(default)]
    username: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateServerPatch {
    server_id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    base_url: Option<String>,
    #[serde(default)]
    auth_mode: Option<AuthMode>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CanonicalUpdateServer {
    server_id: String,
    name: String,
    base_url: String,
    auth_mode: AuthMode,
    username: String,
    note: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ServerIdArgs {
    server_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PinCertArgs {
    server_id: String,
    sha256: String,
}

fn map_jenkins_error(error: JenkinsError) -> ManagementError {
    match error {
        JenkinsError::NameTaken | JenkinsError::PinMismatch => {
            ManagementError::conflict(error.to_string())
        }
        JenkinsError::ServerNotFound | JenkinsError::JobNotFound | JenkinsError::BuildNotFound => {
            ManagementError::not_found(error.to_string())
        }
        JenkinsError::InvalidRequest { ref detail } => ManagementError::invalid_arguments(detail),
        other => ManagementError::new(other.code(), other.to_string()),
    }
}

fn status_label(status: ServerStatus) -> &'static str {
    match status {
        ServerStatus::Ready => "ready",
        ServerStatus::TokenMissing => "token_missing",
    }
}

fn validate_fields(
    name: &str,
    base_url: &str,
    auth_mode: AuthMode,
    username: &str,
    note: &str,
) -> Result<String, ManagementError> {
    if !is_valid_server_name(name) {
        return Err(ManagementError::invalid_field(
            "name",
            format!("name must be 1..={MAX_NAME_CHARS} printable characters"),
        ));
    }

    let parsed = parse_base_url(base_url)
        .map_err(|error| ManagementError::invalid_field("baseUrl", error.to_string()))?;

    if auth_mode == AuthMode::ApiToken && !is_valid_username(username) {
        return Err(ManagementError::invalid_field(
            "username",
            format!(
                "username is required for api_token auth (1..={MAX_USERNAME_CHARS} chars, no spaces or colons)"
            ),
        ));
    }

    if !is_valid_note(note) {
        return Err(ManagementError::invalid_field(
            "note",
            format!("note must be at most {MAX_NOTE_CHARS} characters"),
        ));
    }

    Ok(parsed.canonical)
}

impl ManagementProvider for JenkinsManagement {
    fn guide(&self) -> ManagementGuide {
        ManagementGuide {
            summary: "Connects Mannie to one or more Jenkins servers for inspecting jobs, folders, multibranch pipelines, build history and live console output, and running or stopping builds under master policy and per-job grants (ADR-0084).".to_owned(),
            storage: "Server metadata lives in SQLite `jenkins_servers` and recent jobs for `@` mentions in `jenkins_recent_jobs`. API tokens live only in the master's OS credential store under `jenkins/server/<server-id>` and never reach SQLite, logs or transcripts.".to_owned(),
            troubleshooting: "If HTTPS connections fail with `certificate_untrusted`, run `inspect_certificate` and then `pin_certificate` with the presented leaf SHA-256 fingerprint. Include any reverse-proxy prefix (for example `/jenkins`) in `baseUrl`. Plain HTTP is allowed only for localhost, loopback or private LAN IP addresses. Generate an API token in Jenkins under User -> Configure -> API Token.".to_owned(),
            actions: management_actions(),
        }
    }

    fn inspect(
        &self,
        _query: Option<String>,
    ) -> BoxFuture<'static, Result<ManagementSnapshot, ManagementError>> {
        let states = self.manager.states();
        let servers: Vec<serde_json::Value> = states
            .iter()
            .map(|state| {
                json!({
                    "id": state.server.id,
                    "name": state.server.name,
                    "baseUrl": state.server.base_url,
                    "authMode": state.server.auth_mode.as_str(),
                    "username": state.server.username,
                    "tokenSet": state.server.token_set,
                    "status": status_label(state.server.status()),
                    "pinnedCertSha256": state.server.pinned_cert_sha256,
                    "pinnedCertSubject": state.server.pinned_cert_subject,
                    "note": state.server.note,
                    "recentJobsCount": state.recent_jobs.len()
                })
            })
            .collect();
        let ready_count = states
            .iter()
            .filter(|state| state.server.status() == ServerStatus::Ready)
            .count();
        let summary = format!("{} Jenkins server(s) configured.", servers.len());
        let snapshot = ManagementSnapshot::new(
            summary,
            json!({ "servers": servers, "readyCount": ready_count }),
        );
        Box::pin(std::future::ready(Ok(snapshot)))
    }

    fn prepare_action(
        &self,
        request: PrepareActionRequest,
    ) -> BoxFuture<'static, Result<PreparedAction, ManagementError>> {
        let manager = self.manager.clone();
        Box::pin(async move { prepare_jenkins_action(&manager, request) })
    }

    fn execute_action(
        &self,
        request: ExecuteActionRequest,
    ) -> BoxFuture<'static, Result<ActionResult, ManagementError>> {
        let manager = self.manager.clone();
        Box::pin(async move { execute_jenkins_action(&manager, request).await })
    }
}

fn management_actions() -> Vec<ManagementActionSpec> {
    vec![
        add_server_action_spec(),
        update_server_action_spec(),
        server_id_action_spec(
            ACTION_REMOVE_SERVER,
            "Delete a registered Jenkins server and its stored API token.",
            true,
        ),
        server_id_action_spec(
            ACTION_INSPECT_CERTIFICATE,
            "Perform a TLS-only handshake to inspect an HTTPS Jenkins server's leaf certificate without sending credentials.",
            false,
        ),
        ManagementActionSpec {
            name: ACTION_PIN_CERTIFICATE.to_owned(),
            description:
                "Pin a verified leaf certificate SHA-256 fingerprint on an HTTPS Jenkins server."
                    .to_owned(),
            security_sensitive: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "serverId": { "type": "string" },
                    "sha256": { "type": "string" }
                },
                "required": ["serverId", "sha256"],
                "additionalProperties": false
            }),
            secret_fields: Vec::new(),
        },
        server_id_action_spec(
            ACTION_CLEAR_CERTIFICATE_PIN,
            "Clear a Jenkins server's pinned certificate to restore OS certificate trust.",
            true,
        ),
        server_id_action_spec(
            ACTION_TEST_CONNECTION,
            "Test TLS trust, authentication and job visibility for a registered Jenkins server.",
            false,
        ),
    ]
}

fn add_server_action_spec() -> ManagementActionSpec {
    ManagementActionSpec {
        name: ACTION_ADD_SERVER.to_owned(),
        description: "Register a new Jenkins server (API token enters via the masked approval field when authMode is `api_token`).".to_owned(),
        security_sensitive: true,
        parameters: json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "maxLength": MAX_NAME_CHARS },
                "baseUrl": { "type": "string", "maxLength": MAX_URL_CHARS },
                "authMode": { "type": "string", "enum": ["api_token", "anonymous"] },
                "username": { "type": "string", "maxLength": MAX_USERNAME_CHARS },
                "note": { "type": "string", "maxLength": MAX_NOTE_CHARS }
            },
            "required": ["name", "baseUrl"],
            "additionalProperties": false
        }),
        secret_fields: vec![SecretFieldSpec {
            key: SECRET_API_TOKEN.to_owned(),
            label: "Jenkins API token".to_owned(),
            description: "Required when authMode is `api_token`; stored only in the OS credential store.".to_owned(),
            required: false,
        }],
    }
}

fn update_server_action_spec() -> ManagementActionSpec {
    ManagementActionSpec {
        name: ACTION_UPDATE_SERVER.to_owned(),
        description: "Update a registered Jenkins server. Changing scheme, host or port clears any pinned certificate.".to_owned(),
        security_sensitive: true,
        parameters: json!({
            "type": "object",
            "properties": {
                "serverId": { "type": "string" },
                "name": { "type": "string" },
                "baseUrl": { "type": "string" },
                "authMode": { "type": "string", "enum": ["api_token", "anonymous"] },
                "username": { "type": "string" },
                "note": { "type": "string" }
            },
            "required": ["serverId"],
            "additionalProperties": false
        }),
        secret_fields: vec![SecretFieldSpec {
            key: SECRET_API_TOKEN.to_owned(),
            label: "Replacement API token".to_owned(),
            description: "Optional new API token; leave blank to keep the stored token.".to_owned(),
            required: false,
        }],
    }
}

fn server_id_action_spec(
    name: &str,
    description: &str,
    security_sensitive: bool,
) -> ManagementActionSpec {
    ManagementActionSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        security_sensitive,
        parameters: json!({
            "type": "object",
            "properties": { "serverId": { "type": "string" } },
            "required": ["serverId"],
            "additionalProperties": false
        }),
        secret_fields: Vec::new(),
    }
}

fn prepare_jenkins_action(
    manager: &JenkinsManager,
    request: PrepareActionRequest,
) -> Result<PreparedAction, ManagementError> {
    let provided_token = request.has_provided_secret(SECRET_API_TOKEN);

    match request.action.as_str() {
        ACTION_ADD_SERVER => prepare_add_server(request.arguments, provided_token),
        ACTION_UPDATE_SERVER => prepare_update_server(manager, request.arguments, provided_token),
        ACTION_REMOVE_SERVER => prepare_server_id_action(
            manager,
            request.arguments,
            "Remove Jenkins server",
            true,
            true,
        ),
        ACTION_INSPECT_CERTIFICATE => prepare_server_id_action(
            manager,
            request.arguments,
            "Inspect TLS certificate of",
            false,
            false,
        ),
        ACTION_PIN_CERTIFICATE => prepare_pin_certificate(manager, request.arguments),
        ACTION_CLEAR_CERTIFICATE_PIN => prepare_server_id_action(
            manager,
            request.arguments,
            "Clear TLS certificate pin for",
            true,
            false,
        ),
        ACTION_TEST_CONNECTION => prepare_server_id_action(
            manager,
            request.arguments,
            "Test Jenkins connection to",
            false,
            false,
        ),
        other => Err(ManagementError::unknown_action(other)),
    }
}

fn prepare_add_server(
    arguments: serde_json::Value,
    provided_in_chat: bool,
) -> Result<PreparedAction, ManagementError> {
    let args: AddServerArgs = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    let canonical_url = validate_fields(
        &args.name,
        &args.base_url,
        args.auth_mode,
        &args.username,
        &args.note,
    )?;

    let name = args.name.trim().to_owned();
    let username = if args.auth_mode == AuthMode::ApiToken {
        args.username.trim().to_owned()
    } else {
        String::new()
    };
    let note = args.note.trim().to_owned();

    let mut fields = vec![
        ConfigFieldPreview {
            label: "Name".to_owned(),
            value: name.clone(),
        },
        ConfigFieldPreview {
            label: "Base URL".to_owned(),
            value: canonical_url.clone(),
        },
        ConfigFieldPreview {
            label: "Auth".to_owned(),
            value: args.auth_mode.as_str().to_owned(),
        },
    ];

    if !username.is_empty() {
        fields.push(ConfigFieldPreview {
            label: "Username".to_owned(),
            value: username.clone(),
        });
    }

    let secret_fields = if args.auth_mode == AuthMode::ApiToken {
        vec![ConfigSecretField {
            key: SECRET_API_TOKEN.to_owned(),
            label: "Jenkins API token".to_owned(),
            required: true,
            provided_in_chat,
        }]
    } else {
        Vec::new()
    };

    Ok(PreparedAction {
        title: format!("Add Jenkins server {name}"),
        fields,
        secret_fields,
        security_sensitive: true,
        canonical_arguments: serde_json::to_value(AddServerArgs {
            name,
            base_url: canonical_url,
            auth_mode: args.auth_mode,
            username,
            note,
        })
        .map_err(|error| ManagementError::failed(error.to_string()))?,
    })
}

fn prepare_update_server(
    manager: &JenkinsManager,
    arguments: serde_json::Value,
    provided_in_chat: bool,
) -> Result<PreparedAction, ManagementError> {
    let patch: UpdateServerPatch = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    let existing = manager
        .server_by_id(&patch.server_id)
        .map_err(map_jenkins_error)?;

    let name = patch.name.unwrap_or(existing.name).trim().to_owned();
    let raw_url = patch.base_url.unwrap_or(existing.base_url);
    let auth_mode = patch.auth_mode.unwrap_or(existing.auth_mode);
    let username = patch
        .username
        .unwrap_or(existing.username)
        .trim()
        .to_owned();
    let note = patch.note.unwrap_or(existing.note).trim().to_owned();
    let canonical_url = validate_fields(&name, &raw_url, auth_mode, &username, &note)?;
    let needs_token = auth_mode == AuthMode::ApiToken && !existing.token_set;
    let secret_fields = if auth_mode == AuthMode::ApiToken {
        vec![ConfigSecretField {
            key: SECRET_API_TOKEN.to_owned(),
            label: "Jenkins API token".to_owned(),
            required: needs_token,
            provided_in_chat,
        }]
    } else {
        Vec::new()
    };

    Ok(PreparedAction {
        title: format!("Update Jenkins server {name}"),
        fields: vec![
            ConfigFieldPreview {
                label: "Server ID".to_owned(),
                value: patch.server_id.clone(),
            },
            ConfigFieldPreview {
                label: "Name".to_owned(),
                value: name.clone(),
            },
            ConfigFieldPreview {
                label: "Base URL".to_owned(),
                value: canonical_url.clone(),
            },
            ConfigFieldPreview {
                label: "Auth".to_owned(),
                value: auth_mode.as_str().to_owned(),
            },
        ],
        secret_fields,
        security_sensitive: true,
        canonical_arguments: serde_json::to_value(CanonicalUpdateServer {
            server_id: patch.server_id,
            name,
            base_url: canonical_url,
            auth_mode,
            username: if auth_mode == AuthMode::ApiToken {
                username
            } else {
                String::new()
            },
            note,
        })
        .map_err(|error| ManagementError::failed(error.to_string()))?,
    })
}

fn prepare_server_id_action(
    manager: &JenkinsManager,
    arguments: serde_json::Value,
    title_prefix: &str,
    security_sensitive: bool,
    include_server_name_field: bool,
) -> Result<PreparedAction, ManagementError> {
    let args: ServerIdArgs = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    let existing = manager
        .server_by_id(&args.server_id)
        .map_err(map_jenkins_error)?;

    let mut fields = Vec::new();

    if include_server_name_field {
        fields.push(ConfigFieldPreview {
            label: "Server".to_owned(),
            value: existing.name.clone(),
        });
    }

    fields.push(ConfigFieldPreview {
        label: "Base URL".to_owned(),
        value: existing.base_url,
    });

    Ok(PreparedAction {
        title: format!("{title_prefix} {}", existing.name),
        fields,
        secret_fields: Vec::new(),
        security_sensitive,
        canonical_arguments: json!({ "serverId": args.server_id }),
    })
}

fn prepare_pin_certificate(
    manager: &JenkinsManager,
    arguments: serde_json::Value,
) -> Result<PreparedAction, ManagementError> {
    let args: PinCertArgs = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    let existing = manager
        .server_by_id(&args.server_id)
        .map_err(map_jenkins_error)?;

    let sha256 = normalize_sha256_hex(&args.sha256).ok_or_else(|| {
        ManagementError::invalid_field("sha256", "must be a 64-character SHA-256 hex digest")
    })?;

    Ok(PreparedAction {
        title: format!("Pin TLS certificate for {}", existing.name),
        fields: vec![
            ConfigFieldPreview {
                label: "Base URL".to_owned(),
                value: existing.base_url,
            },
            ConfigFieldPreview {
                label: "SHA-256".to_owned(),
                value: format_fingerprint_colon(&sha256),
            },
        ],
        secret_fields: Vec::new(),
        security_sensitive: true,
        canonical_arguments: json!({ "serverId": args.server_id, "sha256": sha256 }),
    })
}

async fn execute_jenkins_action(
    manager: &JenkinsManager,
    mut request: ExecuteActionRequest,
) -> Result<ActionResult, ManagementError> {
    let token = request.secrets.remove(SECRET_API_TOKEN);

    match request.action.as_str() {
        ACTION_ADD_SERVER => execute_add_server(manager, request.arguments, token).await,
        ACTION_UPDATE_SERVER => execute_update_server(manager, request.arguments, token).await,
        ACTION_REMOVE_SERVER => {
            let args: ServerIdArgs = serde_json::from_value(request.arguments)
                .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;
            manager
                .remove_server(&args.server_id)
                .await
                .map_err(map_jenkins_error)?;
            Ok(ActionResult::new("Removed Jenkins server."))
        }
        ACTION_INSPECT_CERTIFICATE => {
            let args: ServerIdArgs = serde_json::from_value(request.arguments)
                .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

            let info = manager
                .inspect_certificate(&args.server_id)
                .await
                .map_err(map_jenkins_error)?;
            Ok(ActionResult::new(format!(
                "Inspected leaf certificate: {} (OS trusted: {}).",
                info.fingerprint, info.os_trusted
            ))
            .with_data(
                serde_json::to_value(info)
                    .map_err(|error| ManagementError::failed(error.to_string()))?,
            ))
        }
        ACTION_PIN_CERTIFICATE => {
            let args: PinCertArgs = serde_json::from_value(request.arguments)
                .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

            let updated = manager
                .pin_certificate(PinCertificate {
                    server_id: args.server_id,
                    sha256: args.sha256,
                })
                .await
                .map_err(map_jenkins_error)?;
            Ok(ActionResult::new(format!(
                "Pinned TLS leaf certificate on Jenkins server {}.",
                updated.server.name
            )))
        }
        ACTION_CLEAR_CERTIFICATE_PIN => {
            let args: ServerIdArgs = serde_json::from_value(request.arguments)
                .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

            let updated = manager
                .clear_certificate_pin(&args.server_id)
                .await
                .map_err(map_jenkins_error)?;
            Ok(ActionResult::new(format!(
                "Cleared TLS certificate pin on Jenkins server {}.",
                updated.server.name
            )))
        }
        ACTION_TEST_CONNECTION => {
            let args: ServerIdArgs = serde_json::from_value(request.arguments)
                .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

            let result = manager
                .test_connection(&args.server_id)
                .await
                .map_err(map_jenkins_error)?;
            Ok(ActionResult::new(format!(
                "Connected to Jenkins ({} top-level job(s) visible).",
                result.job_count
            ))
            .with_data(
                serde_json::to_value(result)
                    .map_err(|error| ManagementError::failed(error.to_string()))?,
            ))
        }
        other => Err(ManagementError::unknown_action(other)),
    }
}

async fn execute_add_server(
    manager: &JenkinsManager,
    arguments: serde_json::Value,
    token: Option<mannie_plugin_sdk::contracts::Secret>,
) -> Result<ActionResult, ManagementError> {
    let args: AddServerArgs = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    if args.auth_mode == AuthMode::ApiToken {
        let valid = token
            .as_ref()
            .is_some_and(|secret| is_valid_token(secret.expose()));

        if !valid {
            return Err(ManagementError::invalid_field(
                SECRET_API_TOKEN,
                "a non-empty API token is required for api_token authentication",
            ));
        }
    }

    let created = manager
        .add_server(AddServer {
            name: args.name,
            base_url: args.base_url,
            auth_mode: args.auth_mode,
            username: args.username,
            api_token: token,
            note: args.note,
        })
        .await
        .map_err(map_jenkins_error)?;

    Ok(
        ActionResult::new(format!("Added Jenkins server {}.", created.server.name)).with_data(
            json!({
                "serverId": created.server.id,
                "name": created.server.name,
                "baseUrl": created.server.base_url
            }),
        ),
    )
}

async fn execute_update_server(
    manager: &JenkinsManager,
    arguments: serde_json::Value,
    token: Option<mannie_plugin_sdk::contracts::Secret>,
) -> Result<ActionResult, ManagementError> {
    let args: CanonicalUpdateServer = serde_json::from_value(arguments)
        .map_err(|error| ManagementError::invalid_arguments(error.to_string()))?;

    if let Some(ref secret) = token
        && !is_valid_token(secret.expose())
    {
        return Err(ManagementError::invalid_field(
            SECRET_API_TOKEN,
            "invalid API token",
        ));
    }

    let updated = manager
        .update_server(UpdateServer {
            server_id: args.server_id,
            name: args.name,
            base_url: args.base_url,
            auth_mode: args.auth_mode,
            username: args.username,
            api_token: token,
            note: args.note,
        })
        .await
        .map_err(map_jenkins_error)?;

    Ok(
        ActionResult::new(format!("Updated Jenkins server {}.", updated.server.name)).with_data(
            json!({
                "serverId": updated.server.id,
                "name": updated.server.name,
                "baseUrl": updated.server.base_url
            }),
        ),
    )
}
