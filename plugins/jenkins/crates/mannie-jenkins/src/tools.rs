//! Static tools contributed by the Jenkins plugin (ADR-0084, decision 4):
//! - Read-only (`ReadsOwnData`, offered to `AgentSelector::Every`):
//!   - `jenkins_list_jobs`
//!   - `jenkins_get_job`
//!   - `jenkins_get_build`
//!   - `jenkins_read_build_log`
//!   - `jenkins_wait_for_build`
//! - Side-effect (`SideEffects`, offered to `conversation` and `general`):
//!   - `jenkins_trigger_build` (`Build`)
//!   - `jenkins_stop_build` (`Stop`)
//!   - `jenkins_cancel_queue` (`Stop`)
//!
//! Side-effect tools verify TOCTOU parity between `prepare()` and `execute()`,
//! block raw password parameter values in agent arguments, verify queue item
//! job-path ownership before canceling, and mark dropped HTTP responses after
//! state-changing POSTs as uncertain (`with_lost_answer()`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::FutureExt as _;
use mannie_plugin_sdk::BoxFuture;
use mannie_plugin_sdk::contracts::{JenkinsJobScope, MAX_ITEM_KEY_BYTES, looks_like_secret};
use mannie_plugin_sdk::points::context::{ContextItem, cite_link};
use mannie_plugin_sdk::points::tools::{
    AgentSelector, CitedItem, JenkinsJobAccess, MAX_CITED_TEXT_BYTES, MAX_TOOL_ARCHIVE_BYTES,
    PluginTool, Tool, ToolAccess, ToolArchive, ToolCall, ToolExecution, ToolRefusal, ToolResult,
    ToolSpec,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{PostOutcome, percent_encode_component};
use crate::model::{
    AuthMode, BuildSelector, BuildStatus, JENKINS, JenkinsError, MAX_BUILD_PARAMETERS,
    ServerRecord, StopMode, is_valid_parameter_name, is_valid_parameter_value, normalize_job_path,
    normalize_optional_folder_path,
};
use crate::section::SIDE_EFFECT_AGENTS;
use crate::state::JenkinsManager;

/// Tool listing registered Jenkins servers or jobs/folders on a server.
pub const TOOL_LIST_JOBS: &str = "jenkins_list_jobs";

/// Tool inspecting a job's parameter definitions, status and recent build history.
pub const TOOL_GET_JOB: &str = "jenkins_get_job";

/// Tool inspecting a specific build or queued item.
pub const TOOL_GET_BUILD: &str = "jenkins_get_build";

/// Tool reading or searching console output of a Jenkins build.
pub const TOOL_READ_BUILD_LOG: &str = "jenkins_read_build_log";

/// Tool waiting cleanly for a queued or running Jenkins build to complete.
pub const TOOL_WAIT_FOR_BUILD: &str = "jenkins_wait_for_build";

/// Tool triggering a Jenkins build (with or without typed parameters).
pub const TOOL_TRIGGER_BUILD: &str = "jenkins_trigger_build";

/// Tool stopping or aborting a running Jenkins build.
pub const TOOL_STOP_BUILD: &str = "jenkins_stop_build";

/// Tool canceling a queued Jenkins build item.
pub const TOOL_CANCEL_QUEUE: &str = "jenkins_cancel_queue";

/// Maximum lines returned inline by `jenkins_read_build_log`.
const MAX_INLINE_LOG_LINES: usize = 1000;

/// Default lines returned inline by `jenkins_read_build_log`.
const DEFAULT_INLINE_LOG_LINES: usize = 200;

/// Maximum wait timeout for `jenkins_wait_for_build` (5 minutes).
const MAX_WAIT_TIMEOUT_SECS: u64 = 300;

/// Default wait timeout for `jenkins_wait_for_build`.
const DEFAULT_WAIT_TIMEOUT_SECS: u64 = 60;

/// Polling interval used by `jenkins_wait_for_build`.
const WAIT_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Builds all 8 static `PluginTool` registrations for the Jenkins plugin.
pub(crate) fn all_tools(manager: &JenkinsManager) -> Vec<PluginTool> {
    let side_agents: Vec<String> = SIDE_EFFECT_AGENTS.iter().map(|s| (*s).to_owned()).collect();
    vec![
        PluginTool::new(
            Arc::new(ListJobsTool::new(manager.clone())),
            AgentSelector::Every,
        ),
        PluginTool::new(
            Arc::new(GetJobTool::new(manager.clone())),
            AgentSelector::Every,
        ),
        PluginTool::new(
            Arc::new(GetBuildTool::new(manager.clone())),
            AgentSelector::Every,
        ),
        PluginTool::new(
            Arc::new(ReadBuildLogTool::new(manager.clone())),
            AgentSelector::Every,
        ),
        PluginTool::new(
            Arc::new(WaitForBuildTool::new(manager.clone())),
            AgentSelector::Every,
        ),
        PluginTool::new(
            Arc::new(TriggerBuildTool::new(manager.clone())),
            AgentSelector::Agents(side_agents.clone()),
        )
        .with_side_effects(),
        PluginTool::new(
            Arc::new(StopBuildTool::new(manager.clone())),
            AgentSelector::Agents(side_agents.clone()),
        )
        .with_side_effects(),
        PluginTool::new(
            Arc::new(CancelQueueTool::new(manager.clone())),
            AgentSelector::Agents(side_agents),
        )
        .with_side_effects(),
    ]
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolRefusal> {
    let text = if raw.trim().is_empty() || raw.trim() == "null" {
        "{}"
    } else {
        raw
    };
    serde_json::from_str(text)
        .map_err(|error| ToolRefusal::new(format!("invalid arguments: {error}")))
}

fn error_refusal(error: &JenkinsError) -> ToolRefusal {
    ToolRefusal::new(error.to_string()).with_code(error.tool_code())
}

fn error_result(error: &JenkinsError) -> ToolResult {
    let text = match error {
        JenkinsError::CertificateUntrusted => {
            "The Jenkins server's TLS certificate is not trusted by this computer. Ask the owner to inspect and pin the certificate in the Jenkins activity or Settings -> Jenkins."
                .to_owned()
        }
        JenkinsError::CertificateMismatch => {
            "The Jenkins server presented a different TLS certificate than the pinned fingerprint. Ask the owner to re-inspect the certificate in the Jenkins activity or Settings -> Jenkins."
                .to_owned()
        }
        JenkinsError::PasswordParamRefused { name } => {
            format!(
                "Cannot supply a value for password parameter {name:?} from chat. Omit {name:?} to use Jenkins's configured default value, or ask the owner to trigger this build directly in the Jenkins activity."
            )
        }
        JenkinsError::QueueJobMismatch => {
            "The specified queue item belongs to a different Jenkins job than the authorized job path, so it was not canceled."
                .to_owned()
        }
        other => format!("Jenkins operation failed: {other}"),
    };
    ToolResult::new(text).with_failure(error.tool_code())
}

fn resolve_ready_server(
    manager: &JenkinsManager,
    server_ref: &str,
) -> Result<ServerRecord, ToolRefusal> {
    let server = manager
        .resolve_server(server_ref)
        .map_err(|error| error_refusal(&error))?;

    if server.auth_mode == AuthMode::ApiToken && !server.token_set {
        return Err(error_refusal(&JenkinsError::TokenMissing));
    }

    Ok(server)
}

fn verify_authorized_access(
    authorized: &[ToolAccess],
    expected: &JenkinsJobAccess,
) -> Option<ToolResult> {
    let matched = authorized.iter().any(|access| match access {
        ToolAccess::JenkinsJob(actual) => actual == expected,
        _ => false,
    });

    if matched {
        None
    } else {
        Some(
            ToolResult::new(
                "Jenkins server configuration or target changed after approval; the action did not run.",
            )
            .with_failure("server_changed"),
        )
    }
}

const MAX_LISTED_JOBS: usize = 300;

fn build_cite_key(server_id: &str, build_number: u32, job_path: &str) -> Option<String> {
    let encoded_job = percent_encode_component(job_path);
    let key = format!("{server_id}/{build_number}/{encoded_job}");
    (key.len() <= MAX_ITEM_KEY_BYTES.saturating_sub(32)).then_some(key)
}

fn format_status(status: BuildStatus) -> &'static str {
    match status {
        BuildStatus::Success => "SUCCESS",
        BuildStatus::Failure => "FAILURE",
        BuildStatus::Unstable => "UNSTABLE",
        BuildStatus::Aborted => "ABORTED",
        BuildStatus::Running => "RUNNING",
        BuildStatus::NotBuilt => "NOT_BUILT",
        BuildStatus::Disabled => "DISABLED",
        BuildStatus::Unknown => "UNKNOWN",
    }
}

// ---------------------------------------------------------------------------
// 1. jenkins_list_jobs (read-only)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListJobsArgs {
    #[serde(default)]
    server: Option<String>,
    #[serde(default)]
    folder_path: Option<String>,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    depth: Option<u32>,
}

#[derive(Debug)]
struct ListJobsTool {
    manager: JenkinsManager,
}

impl ListJobsTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl Tool for ListJobsTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_LIST_JOBS,
            "Lists configured Jenkins servers (when `server` is omitted) or lists jobs and folders on a Jenkins server (optionally inside a `folderPath`, with `filter` and recursion `depth` 1..=3).",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": ["string", "null"],
                        "description": "Jenkins server name or ID. Omit or pass null to list configured servers."
                    },
                    "folderPath": {
                        "type": ["string", "null"],
                        "description": "Optional folder or multibranch path to list inside, such as `team-a/backend`."
                    },
                    "filter": {
                        "type": ["string", "null"],
                        "description": "Optional case-insensitive substring filter applied to job names and paths."
                    },
                    "depth": {
                        "type": ["integer", "null"],
                        "description": "Folder recursion depth from 1 to 3 (default 1)."
                    }
                },
                "required": ["server", "folderPath", "filter", "depth"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: ListJobsArgs = parse_args(&call.arguments)?;

            if let Some(depth) = args.depth
                && (depth == 0 || depth > 3)
            {
                return Err(ToolRefusal::new("depth must be between 1 and 3"));
            }

            if let Some(server_ref) = args.server.as_deref().filter(|s| !s.trim().is_empty()) {
                let _server = resolve_ready_server(&manager, server_ref)?;
                drop(
                    normalize_optional_folder_path(args.folder_path.as_deref())
                        .map_err(|error| error_refusal(&error))?,
                );
            }

            Ok(Vec::new())
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: ListJobsArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
            };

            let Some(server_ref) = args.server.as_deref().filter(|s| !s.trim().is_empty()) else {
                let states = manager.states();

                if states.is_empty() {
                    return ToolResult::new(
                        "No Jenkins servers are configured yet. Ask the owner to add one in the Jenkins activity or Settings -> Jenkins.",
                    );
                }

                let mut lines = Vec::with_capacity(states.len() + 1);
                lines.push(format!("Configured Jenkins servers ({}):", states.len()));

                for state in &states {
                    lines.push(format!(
                        "- {} (id: {}, url: {}, status: {:?})",
                        state.server.name,
                        state.server.id,
                        state.server.base_url,
                        state.server.status()
                    ));
                }

                return ToolResult::new(lines.join("\n")).with_data(json!({
                    "serverCount": states.len()
                }));
            };

            let server = match resolve_ready_server(&manager, server_ref) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail)
                        .with_failure(refusal.code.unwrap_or_else(|| "server_not_found".to_owned()));
                }
            };
            let folder = match normalize_optional_folder_path(args.folder_path.as_deref()) {
                Ok(path) => path,
                Err(error) => return error_result(&error),
            };
            let max_depth = args.depth.unwrap_or(1).clamp(1, 3);
            let needle = args
                .filter
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());

            let mut collected = Vec::new();
            let mut queue: Vec<(Option<String>, u32)> = vec![(folder.clone(), 1)];

            while let Some((current_folder, current_depth)) = queue.pop() {
                if collected.len() >= MAX_LISTED_JOBS {
                    break;
                }

                let jobs = match manager
                    .list_jobs(&server.id, current_folder.as_deref())
                    .await
                {
                    Ok(list) => list,
                    Err(error) => return error_result(&error),
                };

                for job in jobs {
                    if job.kind.is_container() && current_depth < max_depth {
                        queue.push((Some(job.full_path.clone()), current_depth + 1));
                    }

                    let matches_filter = needle.as_deref().is_none_or(|q| {
                        job.full_path.to_ascii_lowercase().contains(q)
                            || job.display_name.to_ascii_lowercase().contains(q)
                    });

                    if matches_filter && collected.len() < MAX_LISTED_JOBS {
                        collected.push(job);
                    }
                }
            }

            let mut lines = Vec::with_capacity(collected.len() + 2);
            let place = folder.as_deref().unwrap_or("/");
            lines.push(format!(
                "Jenkins jobs on {} under `{place}` ({} shown):",
                server.name,
                collected.len()
            ));

            for job in &collected {
                let last_text = job
                    .last_build_number
                    .map_or_else(|| "none".to_owned(), |n| format!("#{n}"));
                lines.push(format!(
                    "- `{}` [kind: {}, status: {}, buildable: {}, lastBuild: {}]",
                    job.full_path,
                    job.kind.as_str(),
                    format_status(job.status),
                    job.buildable,
                    last_text
                ));
            }

            ToolResult::new(lines.join("\n")).with_data(json!({
                "serverId": server.id,
                "serverName": server.name,
                "folderPath": folder,
                "jobCount": collected.len()
            }))
        }
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// 2. jenkins_get_job (read-only)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GetJobArgs {
    server: String,
    job_path: String,
    #[serde(default)]
    builds_limit: Option<u32>,
}

#[derive(Debug)]
struct GetJobTool {
    manager: JenkinsManager,
}

impl GetJobTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl Tool for GetJobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_GET_JOB,
            "Inspects a Jenkins job or folder: description, buildable state, parameter definitions (names, types, choices and non-secret defaults) and recent build history.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path, such as `team-a/backend/main`."
                    },
                    "buildsLimit": {
                        "type": ["integer", "null"],
                        "description": "Maximum number of recent builds to return (1..=50, default 20)."
                    }
                },
                "required": ["server", "jobPath", "buildsLimit"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: GetJobArgs = parse_args(&call.arguments)?;
            let _server = resolve_ready_server(&manager, &args.server)?;
            let _job = normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?;

            if let Some(limit) = args.builds_limit
                && (limit == 0 || limit > 50)
            {
                return Err(ToolRefusal::new("buildsLimit must be between 1 and 50"));
            }

            Ok(Vec::new())
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: GetJobArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail).with_failure("invalid_request");
                }
            };
            let server = match resolve_ready_server(&manager, &args.server) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail).with_failure(
                        refusal
                            .code
                            .unwrap_or_else(|| "server_not_found".to_owned()),
                    );
                }
            };
            let limit = args.builds_limit.unwrap_or(20).clamp(1, 50);
            let detail = match manager.get_job(&server.id, &args.job_path, limit).await {
                Ok(job) => job,
                Err(error) => return error_result(&error),
            };

            let mut lines = vec![
                format!("Job `{}` on {}:", detail.full_path, server.name),
                format!(
                    "Kind: {} | Status: {} | Buildable: {} | In queue: {}",
                    detail.kind.as_str(),
                    format_status(detail.status),
                    detail.buildable,
                    detail.in_queue
                ),
            ];

            if !detail.description.trim().is_empty() {
                lines.push(format!("Description: {}", detail.description.trim()));
            }

            if !detail.parameters.is_empty() {
                lines.push(format!("Parameters ({}):", detail.parameters.len()));

                for param in &detail.parameters {
                    let default_display = format_parameter_default(param);
                    let choices_note = if param.choices.is_empty() {
                        String::new()
                    } else {
                        format!(", choices: {:?}", param.choices)
                    };
                    let desc_note = if param.description.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" - {}", param.description.trim())
                    };

                    lines.push(format!(
                        "- `{}` ({:?}, default: {default_display}{choices_note}){desc_note}",
                        param.name, param.kind
                    ));
                }
            }

            if !detail.child_jobs.is_empty() {
                lines.push(format!("Child jobs ({}):", detail.child_jobs.len()));

                for child in &detail.child_jobs {
                    lines.push(format!(
                        "- `{}` [kind: {}, status: {}]",
                        child.full_path,
                        child.kind.as_str(),
                        format_status(child.status)
                    ));
                }
            }

            if !detail.builds.is_empty() {
                lines.push(format!("Recent builds ({}):", detail.builds.len()));

                for build in &detail.builds {
                    let cause_note = build
                        .causes
                        .first()
                        .map(|c| format!(" ({c})"))
                        .unwrap_or_default();
                    lines.push(format!(
                        "- #{} [status: {}, durationMs: {}, timestampMs: {}]{cause_note}",
                        build.number,
                        format_status(build.status),
                        build.duration_ms,
                        build.timestamp.as_millis()
                    ));
                }
            }

            ToolResult::new(lines.join("\n")).with_data(json!({
                "serverId": server.id,
                "serverName": server.name,
                "jobPath": detail.full_path,
                "parameterCount": detail.parameters.len(),
                "buildCount": detail.builds.len()
            }))
        }
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// 3. jenkins_get_build (read-only)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GetBuildArgs {
    server: String,
    #[serde(default)]
    job_path: Option<String>,
    #[serde(default)]
    build: Option<String>,
    #[serde(default)]
    queue_id: Option<u32>,
}

#[derive(Debug)]
struct GetBuildTool {
    manager: JenkinsManager,
}

impl GetBuildTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl Tool for GetBuildTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_GET_BUILD,
            "Inspects a Jenkins build (by `jobPath` and `build`, such as `42` or `lastBuild`) or a queued build item (by `queueId`). Returns status, duration, trigger causes and sanitized parameters.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": ["string", "null"],
                        "description": "Canonical job path (required when inspecting a build)."
                    },
                    "build": {
                        "type": ["string", "null"],
                        "description": "Positive build number or permalink (`lastBuild`, `lastCompletedBuild`, `lastSuccessfulBuild`, `lastFailedBuild`, `lastUnsuccessfulBuild`)."
                    },
                    "queueId": {
                        "type": ["integer", "null"],
                        "description": "Jenkins queue item ID (alternative to `jobPath` + `build`)."
                    }
                },
                "required": ["server", "jobPath", "build", "queueId"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: GetBuildArgs = parse_args(&call.arguments)?;
            let _server = resolve_ready_server(&manager, &args.server)?;

            if let Some(qid) = args.queue_id {
                if qid == 0 {
                    return Err(ToolRefusal::new("queueId must be a positive integer"));
                }
                return Ok(Vec::new());
            }

            let Some(job_path) = args.job_path.as_deref() else {
                return Err(ToolRefusal::new(
                    "pass either `queueId` or both `jobPath` and `build`",
                ));
            };
            let Some(build) = args.build.as_deref() else {
                return Err(ToolRefusal::new(
                    "pass `build` (a number or permalink) alongside `jobPath`",
                ));
            };
            drop(normalize_job_path(job_path).map_err(|e| error_refusal(&e))?);

            let _selector = BuildSelector::parse(build).map_err(|e| error_refusal(&e))?;
            Ok(Vec::new())
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: GetBuildArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail).with_failure("invalid_request");
                }
            };
            let server = match resolve_ready_server(&manager, &args.server) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail).with_failure(
                        refusal
                            .code
                            .unwrap_or_else(|| "server_not_found".to_owned()),
                    );
                }
            };

            if let Some(queue_id) = args.queue_id {
                let item = match manager.get_queue_item(&server.id, queue_id).await {
                    Ok(found) => found,
                    Err(error) => return error_result(&error),
                };
                let mut lines = vec![
                    format!("Queue item #{queue_id} on {}:", server.name),
                    format!(
                        "Job: {} | Cancelled: {} | Blocked: {} | Buildable: {}",
                        item.job_path.as_deref().unwrap_or("(unknown)"),
                        item.cancelled,
                        item.blocked,
                        item.buildable
                    ),
                ];

                if let Some(why) = &item.why {
                    lines.push(format!("Why: {why}"));
                }
                if let Some(num) = item.build_number {
                    lines.push(format!("Started as build #{num}"));
                }

                return ToolResult::new(lines.join("\n")).with_data(json!({
                    "serverId": server.id,
                    "serverName": server.name,
                    "queueId": queue_id,
                    "jobPath": item.job_path,
                    "buildNumber": item.build_number
                }));
            }

            let job_path = args.job_path.as_deref().unwrap_or("");
            let build = args.build.as_deref().unwrap_or("lastBuild");
            let detail = match manager.get_build(&server.id, job_path, build).await {
                Ok(found) => found,
                Err(error) => return error_result(&error),
            };

            let mut lines = vec![
                format!(
                    "Build #{} of `{}` on {}:",
                    detail.number, detail.job_path, server.name
                ),
                format!(
                    "Status: {} | Building: {} | Duration: {}ms | Started: {}",
                    format_status(detail.status),
                    detail.building,
                    detail.duration_ms,
                    detail.timestamp.as_millis()
                ),
            ];

            if !detail.causes.is_empty() {
                lines.push(format!("Causes: {}", detail.causes.join("; ")));
            }
            if !detail.parameters.is_empty() {
                lines.push("Parameters:".to_owned());

                for param in &detail.parameters {
                    lines.push(format!("- {} = {}", param.name, param.value));
                }
            }

            ToolResult::new(lines.join("\n")).with_data(json!({
                "serverId": server.id,
                "serverName": server.name,
                "jobPath": detail.job_path,
                "buildNumber": detail.number,
                "status": format_status(detail.status),
                "building": detail.building
            }))
        }
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// 4. jenkins_read_build_log (read-only, with archives & citations)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LogReadMode {
    #[default]
    Tail,
    Head,
    Search,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadBuildLogArgs {
    server: String,
    job_path: String,
    build: String,
    #[serde(default)]
    mode: Option<LogReadMode>,
    #[serde(default)]
    start_line: Option<u32>,
    #[serde(default)]
    max_lines: Option<u32>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    context_lines: Option<u32>,
    #[serde(default)]
    start_byte: Option<u32>,
}

#[derive(Debug)]
struct ReadBuildLogTool {
    manager: JenkinsManager,
}

impl ReadBuildLogTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl Tool for ReadBuildLogTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_READ_BUILD_LOG,
            "Reads or searches the console output of a Jenkins build. Supports `tail` (default), `head` (from `startLine`), `search` (case-insensitive substring with `contextLines`) and progressive `startByte` offsets. Archives large logs for `read_tool_output` and returns a `cite:jenkins/...` link.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path."
                    },
                    "build": {
                        "type": "string",
                        "description": "Positive build number or permalink (`lastBuild`, `lastFailedBuild`, etc.)."
                    },
                    "mode": {
                        "anyOf": [
                            { "type": "string", "enum": ["tail", "head", "search"] },
                            { "type": "null" }
                        ],
                        "description": "How to slice the log: `tail` (default), `head`, or `search`, or null for default."
                    },
                    "startLine": {
                        "type": ["integer", "null"],
                        "description": "1-based starting line number when `mode` is `head`."
                    },
                    "maxLines": {
                        "type": ["integer", "null"],
                        "description": "Maximum lines to return inline (1..=1000, default 200)."
                    },
                    "query": {
                        "type": ["string", "null"],
                        "description": "Case-insensitive substring to match when `mode` is `search`."
                    },
                    "contextLines": {
                        "type": ["integer", "null"],
                        "description": "Context lines before and after each match in `search` mode (0..=10, default 2)."
                    },
                    "startByte": {
                        "type": ["integer", "null"],
                        "description": "Optional progressive byte offset to read incremental output from."
                    }
                },
                "required": [
                    "server", "jobPath", "build", "mode", "startLine",
                    "maxLines", "query", "contextLines", "startByte"
                ],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: ReadBuildLogArgs = parse_args(&call.arguments)?;
            let _server = resolve_ready_server(&manager, &args.server)?;
            drop(normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?);

            let _selector = BuildSelector::parse(&args.build).map_err(|e| error_refusal(&e))?;

            if args.mode == Some(LogReadMode::Search)
                && args
                    .query
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(str::is_empty)
            {
                return Err(ToolRefusal::new("query is required when mode is `search`"));
            }

            if let Some(max_lines) = args.max_lines
                && (max_lines == 0
                    || usize::try_from(max_lines).unwrap_or(usize::MAX) > MAX_INLINE_LOG_LINES)
            {
                return Err(ToolRefusal::new(format!(
                    "maxLines must be between 1 and {MAX_INLINE_LOG_LINES}"
                )));
            }

            if let Some(ctx) = args.context_lines
                && ctx > 10
            {
                return Err(ToolRefusal::new("contextLines must be between 0 and 10"));
            }

            Ok(Vec::new())
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move { execute_read_build_log(&manager, &execution).await }.boxed()
    }
}

fn format_parameter_default(param: &crate::model::ParameterDefinition) -> String {
    if param.kind == crate::model::ParameterKind::Password {
        return if param.has_default {
            "[redacted default; omit to keep Jenkins default]".to_owned()
        } else {
            "[password parameter; owner must trigger in Jenkins activity]".to_owned()
        };
    }

    param
        .default_value
        .as_deref()
        .map_or_else(|| "(none)".to_owned(), |v| format!("{v:?}"))
}

async fn execute_read_build_log(manager: &JenkinsManager, execution: &ToolExecution) -> ToolResult {
    let args: ReadBuildLogArgs = match parse_args(&execution.arguments) {
        Ok(parsed) => parsed,
        Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
    };
    let server = match resolve_ready_server(manager, &args.server) {
        Ok(found) => found,
        Err(refusal) => {
            return ToolResult::new(refusal.detail).with_failure(
                refusal
                    .code
                    .unwrap_or_else(|| "server_not_found".to_owned()),
            );
        }
    };
    let job_path = match normalize_job_path(&args.job_path) {
        Ok(path) => path,
        Err(error) => return error_result(&error),
    };
    let selector = match BuildSelector::parse(&args.build) {
        Ok(sel) => sel,
        Err(error) => return error_result(&error),
    };
    let concrete_number = match &selector {
        BuildSelector::Number(n) => Some(*n),
        BuildSelector::Permalink(_) => manager
            .get_build(&server.id, &job_path, &args.build)
            .await
            .ok()
            .map(|detail| detail.number),
    };
    let start_byte = args.start_byte.unwrap_or(0);
    let chunk = match manager
        .read_build_log_for_agent(&server, &job_path, &selector, start_byte)
        .await
    {
        Ok(found) => found,
        Err(error) => return error_result(&error),
    };

    let all_lines: Vec<&str> = chunk.text.lines().collect();
    let total_lines = all_lines.len();
    let (selected_lines, first_line, last_line) = select_log_lines(&all_lines, &args);
    let rendered_body: String = selected_lines
        .iter()
        .map(|(line_no, text)| format!("{line_no}: {text}"))
        .collect::<Vec<_>>()
        .join("\n");
    let build_label = concrete_number.map_or_else(|| args.build.clone(), |n| format!("#{n}"));

    let (cited, cite_note) = build_log_citation(
        &server.id,
        concrete_number,
        start_byte,
        &job_path,
        &rendered_body,
        first_line,
        last_line,
        !selected_lines.is_empty(),
    );
    let (archives, archive_note) = build_log_archive(
        execution,
        &job_path,
        &build_label,
        &chunk.text,
        selected_lines.len() < total_lines
            || rendered_body.len() > usize::try_from(execution.result_limit).unwrap_or(65_536),
    );

    let header = format!(
        "Console output for `{job_path}` {build_label} on {} (lines {first_line}-{last_line} of {total_lines}, nextByte: {}, hasMore: {}, truncated: {}):{cite_note}{archive_note}",
        server.name, chunk.next_offset, chunk.has_more, chunk.truncated
    );
    let output = if rendered_body.is_empty() {
        format!("{header}\n(no matching console output)")
    } else {
        format!("{header}\n\n{rendered_body}")
    };

    let mut result = ToolResult::new(output)
        .with_archives(archives)
        .with_cited(cited);
    result.data = Some(json!({
        "serverId": server.id,
        "serverName": server.name,
        "jobPath": job_path,
        "buildNumber": concrete_number,
        "linesShown": selected_lines.len(),
        "totalLines": total_lines,
        "hasMore": chunk.has_more
    }));
    result
}

fn select_log_lines<'a>(
    all_lines: &[&'a str],
    args: &ReadBuildLogArgs,
) -> (Vec<(usize, &'a str)>, usize, usize) {
    let total_lines = all_lines.len();
    let max_lines = args
        .max_lines
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_INLINE_LOG_LINES)
        .clamp(1, MAX_INLINE_LOG_LINES);
    let mode = args.mode.unwrap_or_default();

    let numbered: Vec<(usize, &'a str)> = match mode {
        LogReadMode::Tail => {
            let start = total_lines.saturating_sub(max_lines);
            all_lines[start..]
                .iter()
                .enumerate()
                .map(|(idx, line)| (start + idx + 1, *line))
                .collect()
        }
        LogReadMode::Head => {
            let start_1 = args
                .start_line
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(1)
                .max(1);
            let start_0 = start_1.saturating_sub(1).min(total_lines);
            let end_0 = start_0.saturating_add(max_lines).min(total_lines);
            all_lines[start_0..end_0]
                .iter()
                .enumerate()
                .map(|(idx, line)| (start_0 + idx + 1, *line))
                .collect()
        }
        LogReadMode::Search => search_log_lines(all_lines, args, max_lines),
    };

    let first = numbered.first().map_or(0, |(n, _)| *n);
    let last = numbered.last().map_or(0, |(n, _)| *n);
    (numbered, first, last)
}

fn search_log_lines<'a>(
    all_lines: &[&'a str],
    args: &ReadBuildLogArgs,
    max_lines: usize,
) -> Vec<(usize, &'a str)> {
    let query = args
        .query
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let context = args
        .context_lines
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(2)
        .min(10);
    let total_lines = all_lines.len();
    let mut included = vec![false; total_lines];

    for (idx, line) in all_lines.iter().enumerate() {
        if !line.to_ascii_lowercase().contains(&query) {
            continue;
        }

        let from = idx.saturating_sub(context);
        let to = idx
            .saturating_add(context)
            .min(total_lines.saturating_sub(1));

        for slot in &mut included[from..=to] {
            *slot = true;
        }
    }

    all_lines
        .iter()
        .enumerate()
        .filter(|(idx, _)| included[*idx])
        .take(max_lines)
        .map(|(idx, line)| (idx + 1, *line))
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "citation helper bundles resolved build metadata and line bounds cleanly"
)]
fn build_log_citation(
    server_id: &str,
    concrete_number: Option<u32>,
    start_byte: u32,
    job_path: &str,
    rendered_body: &str,
    first_line: usize,
    last_line: usize,
    has_lines: bool,
) -> (Vec<CitedItem>, String) {
    if let Some(build_num) = concrete_number
        && start_byte == 0
        && has_lines
        && let Some(key) = build_cite_key(server_id, build_num, job_path)
    {
        let label = format!("{job_path} #{build_num}");
        let cite_text = truncate_utf8(rendered_body, MAX_CITED_TEXT_BYTES);
        let link = cite_link(
            JENKINS,
            &format!("{key}#L{first_line}-L{last_line}"),
            &label,
        );
        let note = format!("\nCite link: {link}");
        let cited = vec![CitedItem::new(
            JENKINS,
            ContextItem::new(key, label, None, cite_text),
        )];
        return (cited, note);
    }

    (Vec::new(), String::new())
}

fn build_log_archive(
    execution: &ToolExecution,
    job_path: &str,
    build_label: &str,
    full_text: &str,
    partial: bool,
) -> (Vec<ToolArchive>, String) {
    if partial
        && !full_text.is_empty()
        && let Some(archive_id) = execution.archive_ids.first().cloned()
    {
        let archived_text = truncate_utf8(full_text, MAX_TOOL_ARCHIVE_BYTES);
        let note = format!(
            "\nFull console output archived as `{}` (use `read_tool_output` to read additional lines).",
            archive_id.as_str()
        );
        let archives = vec![ToolArchive::new(
            archive_id,
            format!("{job_path}-{build_label}-console.log"),
            archived_text,
        )];
        return (archives, note);
    }

    (Vec::new(), String::new())
}

fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }

    let end = text.floor_char_boundary(max_bytes);
    text[..end].to_owned()
}

// ---------------------------------------------------------------------------
// 5. jenkins_wait_for_build (read-only, cancellable via Stop)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WaitForBuildArgs {
    server: String,
    job_path: String,
    #[serde(default)]
    build_number: Option<u32>,
    #[serde(default)]
    queue_id: Option<u32>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

#[derive(Debug)]
struct WaitForBuildTool {
    manager: JenkinsManager,
}

impl WaitForBuildTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl Tool for WaitForBuildTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_WAIT_FOR_BUILD,
            "Waits for a queued item (`queueId`) to start and/or a running build (`buildNumber`) to finish, up to `timeoutSeconds` (1..=300, default 60). Stops cleanly if the owner cancels the reply.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path."
                    },
                    "buildNumber": {
                        "type": ["integer", "null"],
                        "description": "Positive build number to wait on (optional if `queueId` is given)."
                    },
                    "queueId": {
                        "type": ["integer", "null"],
                        "description": "Positive queue item ID to resolve and wait on."
                    },
                    "timeoutSeconds": {
                        "type": ["integer", "null"],
                        "description": "Maximum seconds to wait (1..=300, default 60)."
                    }
                },
                "required": ["server", "jobPath", "buildNumber", "queueId", "timeoutSeconds"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: WaitForBuildArgs = parse_args(&call.arguments)?;
            let _server = resolve_ready_server(&manager, &args.server)?;
            drop(normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?);

            let has_target =
                args.build_number.is_some_and(|n| n > 0) || args.queue_id.is_some_and(|q| q > 0);

            if !has_target {
                return Err(ToolRefusal::new(
                    "pass a positive `buildNumber` or `queueId`",
                ));
            }

            if let Some(secs) = args.timeout_seconds
                && (secs == 0 || secs > MAX_WAIT_TIMEOUT_SECS)
            {
                return Err(ToolRefusal::new(format!(
                    "timeoutSeconds must be between 1 and {MAX_WAIT_TIMEOUT_SECS}"
                )));
            }

            Ok(Vec::new())
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move { execute_wait_for_build(&manager, &execution).await }.boxed()
    }
}

async fn execute_wait_for_build(manager: &JenkinsManager, execution: &ToolExecution) -> ToolResult {
    let args: WaitForBuildArgs = match parse_args(&execution.arguments) {
        Ok(parsed) => parsed,
        Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
    };
    let server = match resolve_ready_server(manager, &args.server) {
        Ok(found) => found,
        Err(refusal) => {
            return ToolResult::new(refusal.detail).with_failure(
                refusal
                    .code
                    .unwrap_or_else(|| "server_not_found".to_owned()),
            );
        }
    };
    let job_path = match normalize_job_path(&args.job_path) {
        Ok(path) => path,
        Err(error) => return error_result(&error),
    };
    let timeout = Duration::from_secs(
        args.timeout_seconds
            .unwrap_or(DEFAULT_WAIT_TIMEOUT_SECS)
            .clamp(1, MAX_WAIT_TIMEOUT_SECS),
    );
    let deadline = Instant::now() + timeout;
    let build_number = match args.build_number.filter(|&n| n > 0) {
        Some(num) => num,
        None => match wait_for_queue_build(
            manager,
            &server,
            &job_path,
            args.queue_id,
            timeout,
            deadline,
        )
        .await
        {
            Ok(num) => num,
            Err(early_result) => return *early_result,
        },
    };

    poll_running_build(manager, &server, &job_path, build_number, timeout, deadline).await
}

async fn wait_for_queue_build(
    manager: &JenkinsManager,
    server: &ServerRecord,
    job_path: &str,
    queue_id: Option<u32>,
    timeout: Duration,
    deadline: Instant,
) -> Result<u32, Box<ToolResult>> {
    let Some(queue_id) = queue_id else {
        return Err(Box::new(
            ToolResult::new("No build number could be resolved.").with_failure("build_not_found"),
        ));
    };

    loop {
        let item = manager
            .get_queue_item(&server.id, queue_id)
            .await
            .map_err(|error| Box::new(error_result(&error)))?;

        if item.cancelled {
            return Err(Box::new(
                ToolResult::new(format!(
                    "Queue item #{queue_id} for `{job_path}` on {} was canceled before starting.",
                    server.name
                ))
                .with_data(json!({
                    "serverId": server.id,
                    "serverName": server.name,
                    "jobPath": job_path,
                    "queueId": queue_id,
                    "cancelled": true
                })),
            ));
        }

        if let Some(num) = item.build_number {
            return Ok(num);
        }

        if Instant::now() >= deadline {
            let why = item.why.as_deref().unwrap_or("still queued");
            return Err(Box::new(
                ToolResult::new(format!(
                    "Timed out after {}s while queue item #{queue_id} for `{job_path}` on {} was still waiting ({why}).",
                    timeout.as_secs(),
                    server.name
                ))
                .with_data(json!({
                    "serverId": server.id,
                    "serverName": server.name,
                    "jobPath": job_path,
                    "queueId": queue_id,
                    "timedOut": true
                })),
            ));
        }

        tokio::time::sleep(WAIT_POLL_INTERVAL).await;
    }
}

async fn poll_running_build(
    manager: &JenkinsManager,
    server: &ServerRecord,
    job_path: &str,
    num: u32,
    timeout: Duration,
    deadline: Instant,
) -> ToolResult {
    let num_str = num.to_string();

    loop {
        let detail = match manager.get_build(&server.id, job_path, &num_str).await {
            Ok(found) => found,
            Err(error) => return error_result(&error),
        };

        if !detail.building {
            let mut text = format!(
                "Build #{num} of `{job_path}` on {} finished with status {} in {}ms.",
                server.name,
                format_status(detail.status),
                detail.duration_ms
            );

            if matches!(detail.status, BuildStatus::Failure | BuildStatus::Unstable) {
                append_failure_log_tail(manager, server, job_path, num, &mut text).await;
            }

            return ToolResult::new(text).with_data(json!({
                "serverId": server.id,
                "serverName": server.name,
                "jobPath": job_path,
                "buildNumber": num,
                "status": format_status(detail.status),
                "durationMs": detail.duration_ms
            }));
        }

        if Instant::now() >= deadline {
            return ToolResult::new(format!(
                "Timed out after {}s: build #{num} of `{job_path}` on {} is still running (elapsed {}ms).",
                timeout.as_secs(),
                server.name,
                detail.duration_ms
            ))
            .with_data(json!({
                "serverId": server.id,
                "serverName": server.name,
                "jobPath": job_path,
                "buildNumber": num,
                "status": "RUNNING",
                "timedOut": true
            }));
        }

        tokio::time::sleep(WAIT_POLL_INTERVAL).await;
    }
}

async fn append_failure_log_tail(
    manager: &JenkinsManager,
    server: &ServerRecord,
    job_path: &str,
    num: u32,
    text: &mut String,
) {
    let Ok(log) = manager
        .read_build_log_for_agent(server, job_path, &BuildSelector::Number(num), 0)
        .await
    else {
        return;
    };

    let lines: Vec<&str> = log.text.lines().collect();
    let start = lines.len().saturating_sub(50);
    let tail = lines[start..].join("\n");

    if !tail.trim().is_empty() {
        text.push_str("\n\nLast 50 lines of console output:\n");
        text.push_str(&tail);
    }
}

// ---------------------------------------------------------------------------
// 6. jenkins_trigger_build (side-effect, scope: Build)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TriggerBuildArgs {
    server: String,
    job_path: String,
    #[serde(default)]
    parameters: Option<BTreeMap<String, Value>>,
}

#[derive(Debug)]
struct TriggerBuildTool {
    manager: JenkinsManager,
}

impl TriggerBuildTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }

    fn normalize_agent_parameters(
        raw: Option<&BTreeMap<String, Value>>,
    ) -> Result<BTreeMap<String, String>, ToolRefusal> {
        let Some(map) = raw else {
            return Ok(BTreeMap::new());
        };

        if map.len() > MAX_BUILD_PARAMETERS {
            return Err(ToolRefusal::new(format!(
                "at most {MAX_BUILD_PARAMETERS} build parameters are allowed"
            )));
        }

        let mut out = BTreeMap::new();

        for (key, value) in map {
            if !is_valid_parameter_name(key) {
                return Err(ToolRefusal::new(format!("invalid parameter name {key:?}")));
            }

            let stringified = match value {
                Value::Null => String::new(),
                Value::String(text) => text.clone(),
                Value::Bool(flag) => flag.to_string(),
                Value::Number(num) => num.to_string(),
                Value::Array(_) | Value::Object(_) => {
                    return Err(ToolRefusal::new(format!(
                        "parameter {key:?} must be a string, boolean or number"
                    )));
                }
            };

            if !is_valid_parameter_value(&stringified) {
                return Err(ToolRefusal::new(format!(
                    "parameter {key:?} value exceeds length limit or contains NUL"
                )));
            }

            if looks_like_secret(key) && !stringified.is_empty() {
                return Err(error_refusal(&JenkinsError::PasswordParamRefused {
                    name: key.clone(),
                }));
            }

            out.insert(key.clone(), stringified);
        }

        Ok(out)
    }

    fn build_access(
        server: &ServerRecord,
        job_path: &str,
        params: &BTreeMap<String, String>,
    ) -> JenkinsJobAccess {
        let summary = if params.is_empty() {
            "Trigger build (no parameters)".to_owned()
        } else {
            json!({ "parameters": params }).to_string()
        };
        JenkinsJobAccess::new(
            server.id.clone(),
            server.name.clone(),
            server.base_url.clone(),
            server.transport_identity(),
            job_path.to_owned(),
            JenkinsJobScope::Build,
            "trigger_build".to_owned(),
            summary,
        )
    }
}

impl Tool for TriggerBuildTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_TRIGGER_BUILD,
            "Triggers a build of a Jenkins job (with or without parameters). Call `jenkins_get_job` first to see parameter definitions. Raw values for password/secret parameters are refused; omit them to use Jenkins defaults or ask the owner to trigger in the Jenkins activity.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path."
                    },
                    "parameters": {
                        "type": ["object", "null"],
                        "description": "Optional key-value map of non-secret build parameters (string, boolean or number values).",
                        "additionalProperties": true
                    }
                },
                "required": ["server", "jobPath", "parameters"],
                "additionalProperties": false
            }),
        )
        .with_loose_schema()
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: TriggerBuildArgs = parse_args(&call.arguments)?;
            let server = resolve_ready_server(&manager, &args.server)?;
            let job_path = normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?;
            let params = Self::normalize_agent_parameters(args.parameters.as_ref())?;
            let access = Self::build_access(&server, &job_path, &params);
            Ok(vec![ToolAccess::JenkinsJob(access)])
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: TriggerBuildArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
            };
            let server = match resolve_ready_server(&manager, &args.server) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail)
                        .with_failure(refusal.code.unwrap_or_else(|| "server_not_found".to_owned()));
                }
            };
            let job_path = match normalize_job_path(&args.job_path) {
                Ok(path) => path,
                Err(error) => return error_result(&error),
            };
            let params = match Self::normalize_agent_parameters(args.parameters.as_ref()) {
                Ok(p) => p,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail)
                        .with_failure(refusal.code.unwrap_or_else(|| "invalid_request".to_owned()));
                }
            };
            let expected = Self::build_access(&server, &job_path, &params);

            if let Some(mismatch) = verify_authorized_access(&execution.authorized, &expected) {
                return mismatch;
            }

            match manager
                .trigger_build_for_agent(&server, &job_path, &params)
                .await
            {
                Ok(PostOutcome::Confirmed(triggered)) => {
                    let details = match (triggered.build_number, triggered.queue_id) {
                        (Some(build), Some(queue)) => {
                            format!("started build #{build} (queue item #{queue})")
                        }
                        (Some(build), None) => format!("started build #{build}"),
                        (None, Some(queue)) => format!("queued as item #{queue}"),
                        (None, None) => "accepted by Jenkins".to_owned(),
                    };
                    ToolResult::new(format!(
                        "Triggered `{job_path}` on {}: {details}.",
                        server.name
                    ))
                    .with_data(json!({
                        "serverId": server.id,
                        "serverName": server.name,
                        "jobPath": job_path,
                        "queueId": triggered.queue_id,
                        "buildNumber": triggered.build_number,
                        "parameters": params
                    }))
                }
                Ok(PostOutcome::Uncertain(error)) => ToolResult::new(format!(
                    "The connection failed after sending the build trigger for `{job_path}` on {} ({error}). The build may have started; check `jenkins_get_job` before retrying.",
                    server.name
                ))
                .with_failure(error.tool_code())
                .with_lost_answer(),
                Err(error) => error_result(&error),
            }
        }
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// 7. jenkins_stop_build (side-effect, scope: Stop)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StopBuildArgs {
    server: String,
    job_path: String,
    build_number: u32,
    #[serde(default)]
    mode: Option<StopMode>,
}

#[derive(Debug)]
struct StopBuildTool {
    manager: JenkinsManager,
}

impl StopBuildTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }

    fn build_access(
        server: &ServerRecord,
        job_path: &str,
        build_number: u32,
        mode: StopMode,
    ) -> JenkinsJobAccess {
        JenkinsJobAccess::new(
            server.id.clone(),
            server.name.clone(),
            server.base_url.clone(),
            server.transport_identity(),
            job_path.to_owned(),
            JenkinsJobScope::Stop,
            "stop_build".to_owned(),
            format!("Stop build #{build_number} (mode: {})", mode.as_str()),
        )
    }
}

impl Tool for StopBuildTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_STOP_BUILD,
            "Stops or aborts a running Jenkins build (`stop` graceful abort by default, or `term` / `kill`).",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path."
                    },
                    "buildNumber": {
                        "type": "integer",
                        "description": "Positive build number to stop."
                    },
                    "mode": {
                        "anyOf": [
                            { "type": "string", "enum": ["stop", "term", "kill"] },
                            { "type": "null" }
                        ],
                        "description": "Stop mode: `stop` (default), `term`, or `kill`, or null for default."
                    }
                },
                "required": ["server", "jobPath", "buildNumber", "mode"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: StopBuildArgs = parse_args(&call.arguments)?;

            if args.build_number == 0 {
                return Err(ToolRefusal::new("buildNumber must be a positive integer"));
            }

            let server = resolve_ready_server(&manager, &args.server)?;
            let job_path = normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?;
            let access = Self::build_access(
                &server,
                &job_path,
                args.build_number,
                args.mode.unwrap_or_default(),
            );
            Ok(vec![ToolAccess::JenkinsJob(access)])
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: StopBuildArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
            };
            let server = match resolve_ready_server(&manager, &args.server) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail)
                        .with_failure(refusal.code.unwrap_or_else(|| "server_not_found".to_owned()));
                }
            };
            let job_path = match normalize_job_path(&args.job_path) {
                Ok(path) => path,
                Err(error) => return error_result(&error),
            };
            let mode = args.mode.unwrap_or_default();
            let expected = Self::build_access(&server, &job_path, args.build_number, mode);

            if let Some(mismatch) = verify_authorized_access(&execution.authorized, &expected) {
                return mismatch;
            }

            match manager
                .stop_build(&server, &job_path, args.build_number, mode)
                .await
            {
                Ok(PostOutcome::Confirmed(())) => ToolResult::new(format!(
                    "Requested {} on build #{} of `{job_path}` on {}.",
                    mode.as_str(),
                    args.build_number,
                    server.name
                ))
                .with_data(json!({
                    "serverId": server.id,
                    "serverName": server.name,
                    "jobPath": job_path,
                    "buildNumber": args.build_number,
                    "mode": mode.as_str()
                })),
                Ok(PostOutcome::Uncertain(error)) => ToolResult::new(format!(
                    "The connection failed after requesting stop on build #{} of `{job_path}` on {} ({error}). Check `jenkins_get_build` to verify whether it stopped.",
                    args.build_number, server.name
                ))
                .with_failure(error.tool_code())
                .with_lost_answer(),
                Err(error) => error_result(&error),
            }
        }
        .boxed()
    }
}

// ---------------------------------------------------------------------------
// 8. jenkins_cancel_queue (side-effect, scope: Stop)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CancelQueueArgs {
    server: String,
    job_path: String,
    queue_id: u32,
}

#[derive(Debug)]
struct CancelQueueTool {
    manager: JenkinsManager,
}

impl CancelQueueTool {
    fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }

    fn build_access(server: &ServerRecord, job_path: &str, queue_id: u32) -> JenkinsJobAccess {
        JenkinsJobAccess::new(
            server.id.clone(),
            server.name.clone(),
            server.base_url.clone(),
            server.transport_identity(),
            job_path.to_owned(),
            JenkinsJobScope::Stop,
            "cancel_queue".to_owned(),
            format!("Cancel queued item #{queue_id}"),
        )
    }
}

impl Tool for CancelQueueTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            TOOL_CANCEL_QUEUE,
            "Cancels a queued Jenkins build item after verifying that it belongs to `jobPath`.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Jenkins server name or ID."
                    },
                    "jobPath": {
                        "type": "string",
                        "description": "Canonical Jenkins job full path that owns the queued item."
                    },
                    "queueId": {
                        "type": "integer",
                        "description": "Positive Jenkins queue item ID to cancel."
                    }
                },
                "required": ["server", "jobPath", "queueId"],
                "additionalProperties": false
            }),
        )
    }

    fn prepare(&self, call: ToolCall) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
        let manager = self.manager.clone();
        async move {
            let args: CancelQueueArgs = parse_args(&call.arguments)?;

            if args.queue_id == 0 {
                return Err(ToolRefusal::new("queueId must be a positive integer"));
            }

            let server = resolve_ready_server(&manager, &args.server)?;
            let job_path = normalize_job_path(&args.job_path).map_err(|e| error_refusal(&e))?;
            let access = Self::build_access(&server, &job_path, args.queue_id);
            Ok(vec![ToolAccess::JenkinsJob(access)])
        }
        .boxed()
    }

    fn execute(&self, execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
        let manager = self.manager.clone();
        async move {
            let args: CancelQueueArgs = match parse_args(&execution.arguments) {
                Ok(parsed) => parsed,
                Err(refusal) => return ToolResult::new(refusal.detail).with_failure("invalid_request"),
            };
            let server = match resolve_ready_server(&manager, &args.server) {
                Ok(found) => found,
                Err(refusal) => {
                    return ToolResult::new(refusal.detail)
                        .with_failure(refusal.code.unwrap_or_else(|| "server_not_found".to_owned()));
                }
            };
            let job_path = match normalize_job_path(&args.job_path) {
                Ok(path) => path,
                Err(error) => return error_result(&error),
            };
            let expected = Self::build_access(&server, &job_path, args.queue_id);

            if let Some(mismatch) = verify_authorized_access(&execution.authorized, &expected) {
                return mismatch;
            }

            match manager
                .cancel_queue_item(&server, &job_path, args.queue_id)
                .await
            {
                Ok(PostOutcome::Confirmed(())) => ToolResult::new(format!(
                    "Canceled queue item #{} for `{job_path}` on {}.",
                    args.queue_id, server.name
                ))
                .with_data(json!({
                    "serverId": server.id,
                    "serverName": server.name,
                    "jobPath": job_path,
                    "queueId": args.queue_id
                })),
                Ok(PostOutcome::Uncertain(error)) => ToolResult::new(format!(
                    "The connection failed after requesting cancellation of queue item #{} for `{job_path}` on {} ({error}). Check `jenkins_get_build` with `queueId` to verify.",
                    args.queue_id, server.name
                ))
                .with_failure(error.tool_code())
                .with_lost_answer(),
                Err(error) => error_result(&error),
            }
        }
        .boxed()
    }
}
