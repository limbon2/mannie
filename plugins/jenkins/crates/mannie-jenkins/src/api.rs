//! Jenkins REST API client over `reqwest` + `rustls` (ADR-0084):
//! - OS certificate trust or explicit SHA-256 leaf pinning (`tls.rs`)
//! - HTTP Basic authentication for `api_token` servers; optional CSRF crumb
//!   with session cookie forwarding for anonymous servers
//! - Automatic HTTP redirects disabled (`Policy::none()`)
//! - Bounded JSON response downloads (4 MiB) and progressive console output
//!   (`logText/progressiveText?start=<offset>`)
//! - Strict `/job/<percent-encoded-segment>` URL construction preventing path
//!   traversal
//! - Secret scrubbing (raw API token, URL-encoded token and Basic auth base64)
//!   across console logs and error details.

use std::collections::HashMap;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mannie_plugin_sdk::contracts::{Secret, UtcMillis, looks_like_secret};
use reqwest::StatusCode;
use reqwest::header::{
    AUTHORIZATION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, SET_COOKIE,
};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::build_form::{
    dedup_preserving_order, is_core_static_choice, is_file_parameter_type, parse_build_form_html,
    parse_fill_items_json, resolve_same_origin_fill_url,
};
use crate::model::{
    AuthMode, BuildDetail, BuildLogChunk, BuildParameterValue, BuildSelector, BuildStatus,
    BuildSummary, JenkinsError, JobDetail, JobKind, JobSummary, ParameterDefinition, ParameterKind,
    QueueItemDetail, ServerRecord, StopMode, TestConnectionResult, normalize_job_path,
};
use crate::tls::{build_tls_config, classify_error_chain};

/// Maximum JSON response body downloaded from Jenkins API endpoints (4 MiB).
pub(crate) const MAX_API_JSON_BYTES: usize = 4 * 1024 * 1024;

/// Maximum HTML response body downloaded from Jenkins's read-only build form (2 MiB).
const MAX_BUILD_FORM_HTML_BYTES: usize = 2 * 1024 * 1024;

/// Maximum JSON response body downloaded from one `fill*Items` form endpoint (512 KiB).
const MAX_FILL_URL_BYTES: usize = 512 * 1024;

/// Maximum number of same-origin `fill*Items` requests issued for one `get_job` call.
const MAX_FILL_URL_REQUESTS: usize = 10;

/// Maximum console log bytes downloaded in one progressive read (4 MiB).
pub(crate) const MAX_LOG_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Default connect timeout for Jenkins HTTP requests.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Default per-request timeout for Jenkins REST calls.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Replacement token used when scrubbing secrets from logs and outputs.
pub(crate) const REDACTED: &str = "[redacted]";

/// Tree projection for listing top-level or nested jobs.
const JOBS_TREE: &str =
    "jobs[_class,name,fullName,displayName,buildable,color,url,lastBuild[number]]";

/// Tree projection for server connection test.
const SERVER_INFO_TREE: &str = "mode,jobs[name]";

/// Tree projection for detailed job inspection (parameters, recent builds and child jobs).
fn job_detail_tree(builds_limit: u32) -> String {
    let limit = builds_limit.clamp(1, 100);
    let param_fields = "_class,name,type,description,choices,choiceList,\
        choiceListProvider[choiceList,choiceListText,defaultChoice],\
        value,multiSelectDelimiter,delimiter,defaultParameterValue[value]";
    format!(
        "_class,name,fullName,displayName,description,buildable,inQueue,color,url,\
        property[_class,parameterDefinitions[{param_fields}]],\
        actions[_class,parameterDefinitions[{param_fields}]],\
        builds[number,displayName,result,building,timestamp,duration,estimatedDuration,url,actions[_class,causes[shortDescription]]]{{0,{limit}}},\
        jobs[_class,name,fullName,displayName,buildable,color,url,lastBuild[number]]"
    )
}

/// Tree projection for detailed build inspection.
const BUILD_DETAIL_TREE: &str = "number,displayName,description,result,building,timestamp,duration,\
    estimatedDuration,queueId,url,actions[_class,causes[shortDescription],parameters[_class,name,value]]";

/// Tree projection for queue item inspection.
const QUEUE_ITEM_TREE: &str =
    "id,why,blocked,buildable,cancelled,task[name,fullName,url],executable[number,url]";

/// Outcome of a state-changing POST when network transport might drop after
/// sending the request (signaling `uncertain = true` to the agent runtime).
#[derive(Debug)]
pub(crate) enum PostOutcome<T> {
    /// Jenkins answered cleanly.
    Confirmed(T),
    /// The HTTP request failed after being sent (connection reset or read timeout),
    /// so Jenkins may have acted.
    Uncertain(JenkinsError),
}

/// Prepared Jenkins HTTP client bound to one server's endpoint, TLS trust and
/// optional API token.
#[derive(Debug)]
pub(crate) struct JenkinsClient {
    base_url: String,
    http: reqwest::Client,
    auth_header: Option<Zeroizing<String>>,
    scrub_values: Vec<Zeroizing<String>>,
    is_anonymous: bool,
}

impl JenkinsClient {
    /// Constructs a client for `server` and its optional API token.
    pub(crate) fn new(server: &ServerRecord, token: Option<&Secret>) -> Result<Self, JenkinsError> {
        let parsed = server.parsed_url()?;
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("Mannie/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT);

        if parsed.is_https() {
            let tls_config = build_tls_config(
                server.pinned_cert_sha256.as_deref(),
                vec![b"h2".to_vec(), b"http/1.1".to_vec()],
            )?;
            builder = builder.tls_backend_preconfigured(tls_config);
        }

        let http = builder
            .build()
            .map_err(|error| JenkinsError::ConnectionFailed {
                detail: format!("could not build HTTP client: {error}"),
            })?;

        let mut scrub_values = Vec::new();
        let (auth_header, is_anonymous) = match server.auth_mode {
            AuthMode::Anonymous => (None, true),
            AuthMode::ApiToken => {
                let secret = token.ok_or(JenkinsError::TokenMissing)?;
                let raw_token = secret.expose();
                let basic_raw = Zeroizing::new(format!("{}:{raw_token}", server.username));
                let encoded = Zeroizing::new(STANDARD.encode(basic_raw.as_bytes()));
                let header = Zeroizing::new(format!("Basic {}", encoded.as_str()));

                if raw_token.len() >= 8 {
                    scrub_values.push(Zeroizing::new(raw_token.to_owned()));

                    let url_encoded = percent_encode_component(raw_token);

                    if url_encoded != raw_token {
                        scrub_values.push(Zeroizing::new(url_encoded));
                    }
                }
                if encoded.len() >= 8 {
                    scrub_values.push(encoded);
                }

                (Some(header), false)
            }
        };

        Ok(Self {
            base_url: parsed.canonical,
            http,
            auth_header,
            scrub_values,
            is_anonymous,
        })
    }

    /// Scrubs the server's API token (raw, URL-encoded and Basic base64) plus
    /// any extra secrets from `text`.
    pub(crate) fn scrub(&self, text: &str, extra_secrets: &[&str]) -> String {
        let mut cleaned = text.to_owned();

        for secret in &self.scrub_values {
            if !secret.is_empty() && cleaned.contains(secret.as_str()) {
                cleaned = cleaned.replace(secret.as_str(), REDACTED);
            }
        }

        for extra in extra_secrets {
            if extra.len() >= 8 && cleaned.contains(extra) {
                cleaned = cleaned.replace(extra, REDACTED);
            }
        }

        cleaned
    }

    /// Tests connectivity, authentication and top-level job visibility.
    pub(crate) async fn test_connection(&self) -> Result<TestConnectionResult, JenkinsError> {
        let url = format!("{}/api/json?tree={}", self.base_url, SERVER_INFO_TREE);
        let (headers, body) = self.get_json_with_headers(&url).await?;
        let jenkins_version = headers
            .get("x-jenkins")
            .and_then(|value| value.to_str().ok())
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        let mode = body.get("mode").and_then(Value::as_str).map(str::to_owned);
        let job_count = body
            .get("jobs")
            .and_then(Value::as_array)
            .map_or(0, |jobs| u32::try_from(jobs.len()).unwrap_or(u32::MAX));

        Ok(TestConnectionResult {
            jenkins_version,
            mode,
            job_count,
        })
    }

    /// Lists jobs and folders at the server root or inside `folder_path`.
    pub(crate) async fn list_jobs(
        &self,
        folder_path: Option<&str>,
    ) -> Result<Vec<JobSummary>, JenkinsError> {
        let prefix = match folder_path {
            Some(path) => build_job_url(&self.base_url, path)?,
            None => self.base_url.clone(),
        };
        let url = format!("{prefix}/api/json?tree={JOBS_TREE}");
        let body = self.get_json(&url).await?;
        let parent_prefix = folder_path.unwrap_or("");
        let jobs = body
            .get("jobs")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| parse_job_summary(&self.base_url, parent_prefix, item))
                    .collect()
            })
            .unwrap_or_default();

        Ok(jobs)
    }

    /// Fetches detailed job metadata, parameter definitions, recent build history
    /// and (for folders/multibranch) child jobs.
    pub(crate) async fn get_job(
        &self,
        server_id: &str,
        job_path: &str,
        builds_limit: u32,
    ) -> Result<JobDetail, JenkinsError> {
        let canonical_path = normalize_job_path(job_path)?;
        let job_url = build_job_url(&self.base_url, &canonical_path)?;
        let tree = job_detail_tree(builds_limit);
        let url = format!("{job_url}/api/json?tree={tree}");
        let body = self.get_json_for_job(&url).await?;
        let mut detail =
            parse_job_detail(&self.base_url, server_id, &canonical_path, &job_url, &body);

        if should_fetch_build_form_options(&detail) {
            self.enrich_parameters_from_build_form(&job_url, &mut detail.parameters)
                .await;
        }

        Ok(detail)
    }

    /// Best-effort read-only fallback to Jenkins's "Build with Parameters" HTML
    /// page (`GET <job_url>/build?delay=0sec`) and same-origin `fill*Items`
    /// endpoints for dynamic choice parameter plugins that omit choices from
    /// `/api/json`. Errors degrade silently so `get_job` never fails.
    async fn enrich_parameters_from_build_form(
        &self,
        job_url: &str,
        parameters: &mut [ParameterDefinition],
    ) {
        let form_url = format!("{job_url}/build?delay=0sec");
        let Ok(response) = self.send_get(&form_url).await else {
            return;
        };

        if !response.status().is_success() {
            return;
        }

        let Ok((bytes, _truncated)) = read_bounded_bytes(response, MAX_BUILD_FORM_HTML_BYTES).await
        else {
            return;
        };
        let html = String::from_utf8_lossy(&bytes);
        let parsed = parse_build_form_html(&html);
        let mut fill_requests = 0usize;

        for param in parameters {
            if !param_needs_form_options(param) {
                continue;
            }

            let Some(entry) = parsed.get(&param.name) else {
                continue;
            };
            let mut choices = entry.choices.clone();
            let mut selected = entry.selected_default.clone();

            if choices.is_empty()
                && fill_requests < MAX_FILL_URL_REQUESTS
                && let Some(raw_fill_url) = entry.fill_url.as_deref()
                && let Some(resolved_url) = resolve_same_origin_fill_url(
                    &self.base_url,
                    job_url,
                    raw_fill_url,
                    entry.fill_depends_on.as_deref(),
                    &param.name,
                )
            {
                fill_requests += 1;

                if let Some((fill_choices, fill_selected)) =
                    self.fetch_fill_url_options(&resolved_url).await
                {
                    choices = fill_choices;
                    selected = fill_selected.or(selected);
                }
            }

            let deduped = dedup_preserving_order(choices);

            if deduped.is_empty() {
                continue;
            }

            if param.choices.is_empty() || deduped.len() > param.choices.len() {
                param.choices = deduped;
            }

            param.kind = ParameterKind::Choice;

            if param.default_value.is_none() {
                let fallback_default = selected.or_else(|| param.choices.first().cloned());

                if let Some(val) = fallback_default {
                    param.has_default = !val.is_empty();
                    param.default_value = Some(val);
                }
            }
        }
    }

    async fn fetch_fill_url_options(
        &self,
        resolved_url: &str,
    ) -> Option<(Vec<String>, Option<String>)> {
        let initial = self.send_get(resolved_url).await.ok()?;
        let response = if initial.status() == StatusCode::METHOD_NOT_ALLOWED {
            // Modern Jenkins form-fill descriptors such as GitParameterDefinition
            // annotate read-only `doFill*Items` with `@POST` for CSRF protection.
            self.send_post(resolved_url, Some(""), &[]).await.ok()?
        } else {
            initial
        };

        if !response.status().is_success() {
            return None;
        }

        let (bytes, truncated) = read_bounded_bytes(response, MAX_FILL_URL_BYTES)
            .await
            .ok()?;

        if truncated {
            return None;
        }

        let body = serde_json::from_slice::<Value>(&bytes).ok()?;
        let (choices, selected) = parse_fill_items_json(&body);
        (!choices.is_empty()).then_some((choices, selected))
    }

    /// Fetches detailed metadata and parameters of a single build.
    pub(crate) async fn get_build(
        &self,
        server_id: &str,
        job_path: &str,
        selector: &BuildSelector,
    ) -> Result<BuildDetail, JenkinsError> {
        let canonical_path = normalize_job_path(job_path)?;
        let job_url = build_job_url(&self.base_url, &canonical_path)?;
        let seg = selector.as_path_segment();
        let url = format!("{job_url}/{seg}/api/json?tree={BUILD_DETAIL_TREE}");
        let body = self.get_json_for_build(&url).await?;
        parse_build_detail(server_id, &canonical_path, &job_url, &body)
    }

    /// Fetches status of one Jenkins build queue item.
    pub(crate) async fn get_queue_item(
        &self,
        queue_id: u32,
    ) -> Result<QueueItemDetail, JenkinsError> {
        let url = format!(
            "{}/queue/item/{queue_id}/api/json?tree={QUEUE_ITEM_TREE}",
            self.base_url
        );
        let response = self.send_get(&url).await?;
        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Err(JenkinsError::QueueItemNotFound);
        }

        let body = self.parse_json_response(response).await?;
        Ok(parse_queue_item(&self.base_url, queue_id, &body))
    }

    /// Reads progressive console output starting at `start_offset`.
    pub(crate) async fn read_build_log(
        &self,
        job_path: &str,
        selector: &BuildSelector,
        start_offset: u32,
        max_bytes: usize,
    ) -> Result<BuildLogChunk, JenkinsError> {
        let canonical_path = normalize_job_path(job_path)?;
        let job_url = build_job_url(&self.base_url, &canonical_path)?;
        let seg = selector.as_path_segment();
        let url = format!("{job_url}/{seg}/logText/progressiveText?start={start_offset}");
        let response = self.send_get(&url).await?;
        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Err(JenkinsError::BuildNotFound);
        }

        self.check_http_status(status, None)?;

        let has_more = response
            .headers()
            .get("x-more-data")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let header_next = response
            .headers()
            .get("x-text-size")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u32>().ok());

        let cap = max_bytes.clamp(1024, MAX_LOG_CHUNK_BYTES);
        let (raw_bytes, truncated) = read_bounded_bytes(response, cap).await?;
        let next_offset = if truncated {
            start_offset.saturating_add(u32::try_from(raw_bytes.len()).unwrap_or(u32::MAX))
        } else {
            header_next.unwrap_or_else(|| {
                start_offset.saturating_add(u32::try_from(raw_bytes.len()).unwrap_or(u32::MAX))
            })
        };
        let lossy = String::from_utf8_lossy(&raw_bytes);
        let scrubbed = self.scrub(&lossy, &[]);

        Ok(BuildLogChunk {
            text: scrubbed,
            start_offset,
            next_offset,
            has_more,
            truncated,
        })
    }

    /// Triggers a build of `job_path`. Uses `/buildWithParameters` with
    /// `application/x-www-form-urlencoded` body when `parameterized` is true,
    /// or `/build` otherwise. Returns the queue item ID from `Location` if
    /// Jenkins provided one.
    pub(crate) async fn trigger_build(
        &self,
        job_path: &str,
        parameterized: bool,
        form_pairs: &[(String, String)],
        extra_secrets: &[&str],
    ) -> Result<PostOutcome<Option<u32>>, JenkinsError> {
        let canonical_path = normalize_job_path(job_path)?;
        let job_url = build_job_url(&self.base_url, &canonical_path)?;
        let url = if parameterized {
            format!("{job_url}/buildWithParameters")
        } else {
            format!("{job_url}/build")
        };

        let encoded_body = if parameterized {
            Some(encode_form_urlencoded(form_pairs))
        } else {
            None
        };

        let response = match self
            .send_post(&url, encoded_body.as_deref(), extra_secrets)
            .await
        {
            Ok(resp) => resp,
            Err(PostSendError::BeforeSend(error)) => return Err(error),
            Err(PostSendError::AfterSend(error)) => return Ok(PostOutcome::Uncertain(error)),
        };

        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Err(JenkinsError::JobNotFound);
        }

        if status == StatusCode::CREATED || status.is_success() || status.is_redirection() {
            let queue_id = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_queue_id_from_location);
            return Ok(PostOutcome::Confirmed(queue_id));
        }

        let body_snippet = read_error_snippet(response).await;
        let scrubbed = self.scrub(&body_snippet, extra_secrets);
        self.check_http_status(status, Some(&scrubbed))?;
        Ok(PostOutcome::Confirmed(None))
    }

    /// Stops a running build using `/stop`, `/term` or `/kill`.
    pub(crate) async fn stop_build(
        &self,
        job_path: &str,
        build_number: u32,
        mode: StopMode,
    ) -> Result<PostOutcome<()>, JenkinsError> {
        let canonical_path = normalize_job_path(job_path)?;
        let job_url = build_job_url(&self.base_url, &canonical_path)?;
        let suffix = mode.endpoint_suffix();
        let url = format!("{job_url}/{build_number}/{suffix}");

        let response = match self.send_post(&url, None, &[]).await {
            Ok(resp) => resp,
            Err(PostSendError::BeforeSend(error)) => return Err(error),
            Err(PostSendError::AfterSend(error)) => return Ok(PostOutcome::Uncertain(error)),
        };

        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Err(JenkinsError::BuildNotFound);
        }

        // Jenkins commonly responds 302 Found after accepting /stop, /term or /kill.
        if status.is_success() || status.is_redirection() {
            return Ok(PostOutcome::Confirmed(()));
        }

        let body_snippet = read_error_snippet(response).await;
        let scrubbed = self.scrub(&body_snippet, &[]);
        self.check_http_status(status, Some(&scrubbed))?;
        Ok(PostOutcome::Confirmed(()))
    }

    /// Cancels a queued build item via `POST /queue/cancelItem?id=<queue_id>`.
    pub(crate) async fn cancel_queue_item(
        &self,
        queue_id: u32,
    ) -> Result<PostOutcome<()>, JenkinsError> {
        let url = format!("{}/queue/cancelItem?id={queue_id}", self.base_url);

        let response = match self.send_post(&url, None, &[]).await {
            Ok(resp) => resp,
            Err(PostSendError::BeforeSend(error)) => return Err(error),
            Err(PostSendError::AfterSend(error)) => return Ok(PostOutcome::Uncertain(error)),
        };

        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Err(JenkinsError::QueueItemNotFound);
        }

        // Jenkins responds 204 No Content or 302 Found on cancelItem.
        if status.is_success() || status.is_redirection() {
            return Ok(PostOutcome::Confirmed(()));
        }

        let body_snippet = read_error_snippet(response).await;
        let scrubbed = self.scrub(&body_snippet, &[]);
        self.check_http_status(status, Some(&scrubbed))?;
        Ok(PostOutcome::Confirmed(()))
    }

    async fn send_get(&self, url: &str) -> Result<reqwest::Response, JenkinsError> {
        let mut req = self.http.get(url);

        if let Some(auth) = &self.auth_header {
            req = req.header(AUTHORIZATION, auth.as_str());
        }

        req.send()
            .await
            .map_err(|error| self.map_reqwest_error(&error, &[]))
    }

    async fn get_json(&self, url: &str) -> Result<Value, JenkinsError> {
        let (_headers, body) = self.get_json_with_headers(url).await?;
        Ok(body)
    }

    async fn get_json_for_job(&self, url: &str) -> Result<Value, JenkinsError> {
        let response = self.send_get(url).await?;

        if response.status() == StatusCode::NOT_FOUND {
            return Err(JenkinsError::JobNotFound);
        }

        self.parse_json_response(response).await
    }

    async fn get_json_for_build(&self, url: &str) -> Result<Value, JenkinsError> {
        let response = self.send_get(url).await?;

        if response.status() == StatusCode::NOT_FOUND {
            return Err(JenkinsError::BuildNotFound);
        }

        self.parse_json_response(response).await
    }

    async fn get_json_with_headers(&self, url: &str) -> Result<(HeaderMap, Value), JenkinsError> {
        let response = self.send_get(url).await?;
        let headers = response.headers().clone();
        let value = self.parse_json_response(response).await?;
        Ok((headers, value))
    }

    async fn parse_json_response(
        &self,
        response: reqwest::Response,
    ) -> Result<Value, JenkinsError> {
        let status = response.status();

        if !status.is_success() {
            let snippet = read_error_snippet(response).await;
            let scrubbed = self.scrub(&snippet, &[]);
            self.check_http_status(status, Some(&scrubbed))?;
            return Err(JenkinsError::ApiError {
                detail: format!("HTTP {}: {scrubbed}", status.as_u16()),
            });
        }

        let (bytes, truncated) = read_bounded_bytes(response, MAX_API_JSON_BYTES).await?;

        if truncated {
            return Err(JenkinsError::ApiError {
                detail: "Jenkins API response exceeded the 4 MiB safety limit".to_owned(),
            });
        }

        serde_json::from_slice(&bytes).map_err(|error| JenkinsError::ApiError {
            detail: self.scrub(&format!("invalid JSON from Jenkins: {error}"), &[]),
        })
    }

    async fn send_post(
        &self,
        url: &str,
        form_body: Option<&str>,
        extra_secrets: &[&str],
    ) -> Result<reqwest::Response, PostSendError> {
        let crumb = if self.is_anonymous {
            self.fetch_crumb().await.ok().flatten()
        } else {
            None
        };

        let response = self
            .execute_post_once(url, form_body, crumb.as_ref(), extra_secrets)
            .await?;

        // If an un-crumbed request received HTTP 403 mentioning a missing crumb,
        // fetch a crumb once and retry.
        if response.status() == StatusCode::FORBIDDEN && crumb.is_none() {
            let snippet = read_error_snippet(response).await;
            let lower = snippet.to_ascii_lowercase();

            if lower.contains("crumb") {
                let fetched = self
                    .fetch_crumb()
                    .await
                    .map_err(PostSendError::BeforeSend)?
                    .ok_or(PostSendError::BeforeSend(JenkinsError::CsrfFailed))?;
                return self
                    .execute_post_once(url, form_body, Some(&fetched), extra_secrets)
                    .await;
            }

            let scrubbed = self.scrub(&snippet, extra_secrets);
            return Err(PostSendError::BeforeSend(JenkinsError::PermissionDenied {
                detail: scrubbed,
            }));
        }

        Ok(response)
    }

    async fn execute_post_once(
        &self,
        url: &str,
        form_body: Option<&str>,
        crumb: Option<&CrumbData>,
        extra_secrets: &[&str],
    ) -> Result<reqwest::Response, PostSendError> {
        let mut req = self.http.post(url);

        if let Some(auth) = &self.auth_header {
            req = req.header(AUTHORIZATION, auth.as_str());
        }

        if let Some(crumb_data) = crumb {
            let header_name = HeaderName::from_bytes(crumb_data.field.as_bytes())
                .map_err(|_err| PostSendError::BeforeSend(JenkinsError::CsrfFailed))?;

            let header_value = HeaderValue::from_str(crumb_data.value.as_str())
                .map_err(|_err| PostSendError::BeforeSend(JenkinsError::CsrfFailed))?;

            req = req.header(header_name, header_value);

            if let Some(cookie) = &crumb_data.cookie {
                req = req.header(COOKIE, cookie.as_str());
            }
        }

        if let Some(body) = form_body {
            req = req
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body.to_owned());
        }

        req.send().await.map_err(|error| {
            let mapped = self.map_reqwest_error(&error, extra_secrets);

            if error.is_connect() || error.is_builder() {
                PostSendError::BeforeSend(mapped)
            } else {
                PostSendError::AfterSend(mapped)
            }
        })
    }

    async fn fetch_crumb(&self) -> Result<Option<CrumbData>, JenkinsError> {
        let url = format!("{}/crumbIssuer/api/json", self.base_url);
        let response = self.send_get(&url).await?;

        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        if !response.status().is_success() {
            return Ok(None);
        }

        let cookie = extract_cookie_header(response.headers());
        let (bytes, truncated) = read_bounded_bytes(response, 64 * 1024).await?;

        if truncated {
            return Ok(None);
        }

        let Ok(body) = serde_json::from_slice::<Value>(&bytes) else {
            return Ok(None);
        };
        let Some(field) = body.get("crumbRequestField").and_then(Value::as_str) else {
            return Ok(None);
        };
        let Some(value) = body.get("crumb").and_then(Value::as_str) else {
            return Ok(None);
        };

        Ok(Some(CrumbData {
            field: field.to_owned(),
            value: Zeroizing::new(value.to_owned()),
            cookie: cookie.map(Zeroizing::new),
        }))
    }

    fn check_http_status(
        &self,
        status: StatusCode,
        detail: Option<&str>,
    ) -> Result<(), JenkinsError> {
        if status.is_success() {
            return Ok(());
        }

        if status.is_redirection() {
            return Err(JenkinsError::RedirectRefused);
        }

        let clean_detail = detail
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map_or_else(|| format!("HTTP {}", status.as_u16()), str::to_owned);

        match status {
            StatusCode::UNAUTHORIZED => Err(JenkinsError::AuthenticationFailed),
            StatusCode::FORBIDDEN => {
                if clean_detail.to_ascii_lowercase().contains("crumb") {
                    Err(JenkinsError::CsrfFailed)
                } else {
                    Err(JenkinsError::PermissionDenied {
                        detail: clean_detail,
                    })
                }
            }
            StatusCode::NOT_FOUND => Err(JenkinsError::JobNotFound),
            _ => Err(JenkinsError::ApiError {
                detail: self.scrub(&clean_detail, &[]),
            }),
        }
    }

    fn map_reqwest_error(&self, error: &reqwest::Error, extra_secrets: &[&str]) -> JenkinsError {
        if let Some(cert_error) = classify_error_chain(error) {
            return cert_error;
        }

        if error.is_timeout() {
            return JenkinsError::Timeout;
        }

        let message = self.scrub(&error.to_string(), extra_secrets);
        JenkinsError::ConnectionFailed { detail: message }
    }
}

#[derive(Debug)]
enum PostSendError {
    BeforeSend(JenkinsError),
    AfterSend(JenkinsError),
}

#[derive(Debug)]
struct CrumbData {
    field: String,
    value: Zeroizing<String>,
    cookie: Option<Zeroizing<String>>,
}

/// Builds a canonical Jenkins job URL `/job/<seg1>/job/<seg2>...` from a
/// validated `base_url` and `job_path`, percent-encoding each path segment.
pub(crate) fn build_job_url(base_url: &str, job_path: &str) -> Result<String, JenkinsError> {
    let canonical = normalize_job_path(job_path)?;
    let mut url = base_url.to_owned();

    for segment in canonical.split('/') {
        url.push_str("/job/");
        url.push_str(&percent_encode_component(segment));
    }

    Ok(url)
}

/// Extracts a canonical job path from a Jenkins URL or `fullName`.
pub(crate) fn extract_job_path_from_task(base_url: &str, task: &Value) -> Option<String> {
    if let Some(full_name) = task.get("fullName").and_then(Value::as_str)
        && let Ok(normalized) = normalize_job_path(full_name)
    {
        return Some(normalized);
    }

    if let Some(raw_url) = task.get("url").and_then(Value::as_str)
        && let Some(parsed_path) = job_path_from_url(base_url, raw_url)
    {
        return Some(parsed_path);
    }

    task.get("name")
        .and_then(Value::as_str)
        .and_then(|name| normalize_job_path(name).ok())
}

fn job_path_from_url(base_url: &str, raw_url: &str) -> Option<String> {
    let parsed_item = url::Url::parse(raw_url).ok()?;
    let parsed_base = url::Url::parse(base_url).ok()?;
    let base_path = parsed_base.path().trim_end_matches('/');
    let item_path = parsed_item.path();
    let relative = item_path.strip_prefix(base_path).unwrap_or(item_path);
    let parts: Vec<&str> = relative.split('/').filter(|s| !s.is_empty()).collect();
    let mut segments = Vec::new();
    let mut index = 0;

    while index + 1 < parts.len() {
        if parts[index] == "job" {
            let decoded = percent_decode_component(parts[index + 1]);
            segments.push(decoded);
            index += 2;
        } else {
            break;
        }
    }

    if segments.is_empty() {
        return None;
    }

    normalize_job_path(&segments.join("/")).ok()
}

/// Parses a Jenkins queue item ID from a `Location` header such as
/// `https://ci.example.com/jenkins/queue/item/1234/` or `/queue/item/1234/`.
pub(crate) fn parse_queue_id_from_location(location: &str) -> Option<u32> {
    let trimmed = location.trim().trim_end_matches('/');
    let (_, after) = trimmed.rsplit_once("/queue/item/")?;
    let id_part = after.split('/').next()?;
    let id = id_part.parse::<u32>().ok()?;
    (id > 0).then_some(id)
}

fn extract_cookie_header(headers: &HeaderMap) -> Option<String> {
    let mut pairs = Vec::new();

    for value in headers.get_all(SET_COOKIE) {
        if let Ok(text) = value.to_str()
            && let Some(pair) = text.split(';').next()
        {
            let trimmed = pair.trim();

            if !trimmed.is_empty() && trimmed.contains('=') {
                pairs.push(trimmed.to_owned());
            }
        }
    }

    (!pairs.is_empty()).then(|| pairs.join("; "))
}

/// Percent-encodes one URL path segment or form value (RFC 3986 unreserved).
pub(crate) fn percent_encode_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());

    for byte in input.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');

        if unreserved {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }

    out
}

fn percent_decode_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }

        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn encode_form_urlencoded(pairs: &[(String, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());

    for (key, value) in pairs {
        serializer.append_pair(key, value);
    }

    serializer.finish()
}

async fn read_bounded_bytes(
    mut response: reqwest::Response,
    cap: usize,
) -> Result<(Vec<u8>, bool), JenkinsError> {
    let mut buffer = Vec::new();
    let mut truncated = false;

    while let Some(chunk) = response.chunk().await.map_err(|error| {
        classify_error_chain(&error).unwrap_or_else(|| JenkinsError::ConnectionFailed {
            detail: error.to_string(),
        })
    })? {
        let remaining = cap.saturating_sub(buffer.len());

        if chunk.len() > remaining {
            buffer.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }

        buffer.extend_from_slice(&chunk);
    }

    Ok((buffer, truncated))
}

async fn read_error_snippet(response: reqwest::Response) -> String {
    let Ok((bytes, _)) = read_bounded_bytes(response, 4096).await else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let compact: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect();
    compact
}

fn parse_job_summary(base_url: &str, parent_prefix: &str, value: &Value) -> Option<JobSummary> {
    let name = value.get("name").and_then(Value::as_str)?.trim();

    if name.is_empty() {
        return None;
    }

    let raw_full = value
        .get("fullName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let candidate_path = match raw_full {
        Some(full) => full.to_owned(),
        None if parent_prefix.is_empty() => name.to_owned(),
        None => format!("{parent_prefix}/{name}"),
    };
    let full_path = normalize_job_path(&candidate_path).ok()?;
    let display_name = value
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(name)
        .to_owned();
    let kind = JobKind::from_jenkins_class(value.get("_class").and_then(Value::as_str));
    let buildable = value
        .get("buildable")
        .and_then(Value::as_bool)
        .unwrap_or(!kind.is_container());
    let status = BuildStatus::from_color(value.get("color").and_then(Value::as_str));
    let last_build_number = value
        .get("lastBuild")
        .and_then(|b| b.get("number"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0);
    let fallback_url = build_job_url(base_url, &full_path).unwrap_or_else(|_| base_url.to_owned());
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .map_or(fallback_url, str::to_owned);

    Some(JobSummary {
        name: name.to_owned(),
        full_path,
        display_name,
        kind,
        buildable,
        status,
        last_build_number,
        url,
    })
}

fn parse_job_detail(
    base_url: &str,
    server_id: &str,
    canonical_path: &str,
    fallback_url: &str,
    value: &Value,
) -> JobDetail {
    let display_name = value
        .get("displayName")
        .and_then(Value::as_str)
        .or_else(|| value.get("name").and_then(Value::as_str))
        .unwrap_or(canonical_path)
        .to_owned();
    let description = value
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let kind = JobKind::from_jenkins_class(value.get("_class").and_then(Value::as_str));
    let buildable = value
        .get("buildable")
        .and_then(Value::as_bool)
        .unwrap_or(!kind.is_container());
    let in_queue = value
        .get("inQueue")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let status = BuildStatus::from_color(value.get("color").and_then(Value::as_str));
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(fallback_url)
        .to_owned();

    let parameters = parse_parameter_definitions(value);
    let builds = value
        .get("builds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| parse_build_summary(fallback_url, item))
                .collect()
        })
        .unwrap_or_default();
    let child_jobs = value
        .get("jobs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| parse_job_summary(base_url, canonical_path, item))
                .collect()
        })
        .unwrap_or_default();

    JobDetail {
        server_id: server_id.to_owned(),
        full_path: canonical_path.to_owned(),
        display_name,
        description,
        kind,
        buildable,
        in_queue,
        status,
        parameters,
        builds,
        child_jobs,
        url,
    }
}

fn should_fetch_build_form_options(detail: &JobDetail) -> bool {
    if !detail.buildable || detail.parameters.is_empty() {
        return false;
    }

    detail.parameters.iter().any(param_needs_form_options)
}

fn param_needs_form_options(param: &ParameterDefinition) -> bool {
    if param.kind == ParameterKind::Password || looks_like_secret(&param.name) {
        return false;
    }

    match param.kind {
        ParameterKind::Choice => {
            param.choices.is_empty()
                || (param.choices.len() == 1 && !is_core_static_choice(&param.raw_type))
        }
        ParameterKind::Other => !is_file_parameter_type(&param.raw_type),
        ParameterKind::String
        | ParameterKind::Text
        | ParameterKind::Boolean
        | ParameterKind::Password => false,
    }
}

fn parse_parameter_definitions(job_value: &Value) -> Vec<ParameterDefinition> {
    let mut params: Vec<ParameterDefinition> = Vec::new();
    let mut index_by_name: HashMap<String, usize> = HashMap::new();

    for container_key in ["property", "actions"] {
        let Some(entries) = job_value.get(container_key).and_then(Value::as_array) else {
            continue;
        };

        for entry in entries {
            let Some(defs) = entry.get("parameterDefinitions").and_then(Value::as_array) else {
                continue;
            };

            for def in defs {
                let Some(name) = def.get("name").and_then(Value::as_str) else {
                    continue;
                };

                if name.is_empty() {
                    continue;
                }

                let type_name = def.get("type").and_then(Value::as_str);
                let class_name = def.get("_class").and_then(Value::as_str);
                let mut kind = ParameterKind::from_jenkins_type(type_name, class_name);
                let raw_type = class_name
                    .or(type_name)
                    .unwrap_or("StringParameterDefinition")
                    .to_owned();
                let description = def
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let raw_default = def
                    .get("defaultParameterValue")
                    .and_then(|d| d.get("value"))
                    .and_then(json_scalar_to_string)
                    .or_else(|| {
                        def.get("choiceListProvider")
                            .and_then(|provider| provider.get("defaultChoice"))
                            .and_then(json_scalar_to_string)
                    });
                let is_secret = kind == ParameterKind::Password || looks_like_secret(name);
                let has_default = raw_default.as_deref().is_some_and(|text| !text.is_empty());
                let default_value = if is_secret { None } else { raw_default };
                let choices = if is_secret {
                    Vec::new()
                } else {
                    extract_json_choices(def, type_name, class_name)
                };

                if !choices.is_empty() && kind == ParameterKind::Other && !is_secret {
                    kind = ParameterKind::Choice;
                }

                if let Some(&idx) = index_by_name.get(name) {
                    merge_parameter_definition(
                        &mut params[idx],
                        description,
                        default_value,
                        has_default,
                        choices,
                    );
                    continue;
                }

                let idx = params.len();
                index_by_name.insert(name.to_owned(), idx);
                params.push(ParameterDefinition {
                    name: name.to_owned(),
                    kind,
                    raw_type,
                    description,
                    default_value,
                    has_default,
                    choices,
                });
            }
        }
    }

    params
}

fn merge_parameter_definition(
    existing: &mut ParameterDefinition,
    description: String,
    default_value: Option<String>,
    has_default: bool,
    choices: Vec<String>,
) {
    if existing.description.is_empty() && !description.is_empty() {
        existing.description = description;
    }

    if existing.kind == ParameterKind::Password || looks_like_secret(&existing.name) {
        return;
    }

    if existing.default_value.is_none() && default_value.is_some() {
        existing.default_value = default_value;
        existing.has_default = existing.has_default || has_default;
    }

    if choices.len() > existing.choices.len() {
        existing.choices = choices;
    }

    if !existing.choices.is_empty() && existing.kind == ParameterKind::Other {
        existing.kind = ParameterKind::Choice;
    }
}

fn extract_json_choices(
    def: &Value,
    type_name: Option<&str>,
    class_name: Option<&str>,
) -> Vec<String> {
    let direct_candidates = [
        def.get("choices"),
        def.get("choiceList"),
        def.get("choiceListProvider")
            .and_then(|provider| provider.get("choiceList")),
        def.get("choiceListProvider")
            .and_then(|provider| provider.get("choiceListText")),
    ];

    for candidate in direct_candidates.into_iter().flatten() {
        let parsed = parse_choices_value(candidate);

        if !parsed.is_empty() {
            return dedup_preserving_order(parsed);
        }
    }

    if is_extended_choice(type_name, class_name)
        && !is_non_list_extended_type(type_name)
        && let Some(raw_value) = def.get("value").and_then(Value::as_str)
        && !raw_value.is_empty()
    {
        let delimiter = def
            .get("multiSelectDelimiter")
            .or_else(|| def.get("delimiter"))
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .unwrap_or(",");
        let items = raw_value.split(delimiter).map(str::to_owned).collect();
        return dedup_preserving_order(items);
    }

    Vec::new()
}

fn parse_choices_value(value: &Value) -> Vec<String> {
    match value {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|item| match item {
                Value::Object(obj) => obj
                    .get("value")
                    .or_else(|| obj.get("key"))
                    .or_else(|| obj.get("name"))
                    .and_then(json_scalar_to_string),
                other => json_scalar_to_string(other),
            })
            .collect(),
        Value::String(text) => {
            if text.is_empty() {
                return Vec::new();
            }

            let trimmed_trailing = text
                .strip_suffix("\r\n")
                .or_else(|| text.strip_suffix('\n'))
                .unwrap_or(text);
            trimmed_trailing
                .split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line).to_owned())
                .collect()
        }
        Value::Object(map) => map.keys().cloned().collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) => Vec::new(),
    }
}

fn is_extended_choice(type_name: Option<&str>, class_name: Option<&str>) -> bool {
    [class_name.unwrap_or(""), type_name.unwrap_or("")]
        .iter()
        .any(|candidate| {
            candidate.contains("ExtendedChoiceParameter")
                || matches!(
                    *candidate,
                    "PT_SINGLE_SELECT" | "PT_MULTI_SELECT" | "PT_RADIO" | "PT_CHECKBOX"
                )
        })
}

fn is_non_list_extended_type(type_name: Option<&str>) -> bool {
    matches!(type_name, Some("PT_JSON" | "PT_HIDDEN" | "PT_TEXTBOX"))
}

fn parse_build_summary(job_url: &str, value: &Value) -> Option<BuildSummary> {
    let number = value
        .get("number")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)?;

    let display_name = value
        .get("displayName")
        .and_then(Value::as_str)
        .map_or_else(|| format!("#{number}"), str::to_owned);
    let building = value
        .get("building")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = value.get("result").and_then(Value::as_str);
    let status = BuildStatus::from_build(building, result);
    let timestamp =
        UtcMillis::from_millis(value.get("timestamp").and_then(Value::as_i64).unwrap_or(0));
    let duration_ms = value
        .get("duration")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
    let estimated_duration_ms = value
        .get("estimatedDuration")
        .and_then(Value::as_i64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let causes = extract_causes(value);
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .map_or_else(|| format!("{job_url}/{number}/"), str::to_owned);

    Some(BuildSummary {
        number,
        display_name,
        status,
        building,
        timestamp,
        duration_ms,
        estimated_duration_ms,
        causes,
        url,
    })
}

fn parse_build_detail(
    server_id: &str,
    canonical_path: &str,
    job_url: &str,
    value: &Value,
) -> Result<BuildDetail, JenkinsError> {
    let number = value
        .get("number")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
        .ok_or(JenkinsError::BuildNotFound)?;

    let display_name = value
        .get("displayName")
        .and_then(Value::as_str)
        .map_or_else(|| format!("#{number}"), str::to_owned);
    let description = value
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let building = value
        .get("building")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let result = value.get("result").and_then(Value::as_str);
    let status = BuildStatus::from_build(building, result);
    let timestamp =
        UtcMillis::from_millis(value.get("timestamp").and_then(Value::as_i64).unwrap_or(0));
    let duration_ms = value
        .get("duration")
        .and_then(Value::as_u64)
        .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX));
    let estimated_duration_ms = value
        .get("estimatedDuration")
        .and_then(Value::as_i64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let queue_id = value
        .get("queueId")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok());
    let causes = extract_causes(value);
    let parameters = extract_build_parameters(value);
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .map_or_else(|| format!("{job_url}/{number}/"), str::to_owned);

    Ok(BuildDetail {
        server_id: server_id.to_owned(),
        job_path: canonical_path.to_owned(),
        number,
        display_name,
        description,
        status,
        building,
        timestamp,
        duration_ms,
        estimated_duration_ms,
        queue_id,
        causes,
        parameters,
        url,
    })
}

fn parse_queue_item(base_url: &str, queue_id: u32, value: &Value) -> QueueItemDetail {
    let job_path = value
        .get("task")
        .and_then(|task| extract_job_path_from_task(base_url, task));
    let why = value.get("why").and_then(Value::as_str).map(str::to_owned);
    let blocked = value
        .get("blocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let buildable = value
        .get("buildable")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let cancelled = value
        .get("cancelled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let build_number = value
        .get("executable")
        .and_then(|ex| ex.get("number"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0);
    let build_url = value
        .get("executable")
        .and_then(|ex| ex.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    QueueItemDetail {
        queue_id,
        job_path,
        why,
        blocked,
        buildable,
        cancelled,
        build_number,
        build_url,
    }
}

fn extract_causes(value: &Value) -> Vec<String> {
    let mut causes = Vec::new();
    let Some(actions) = value.get("actions").and_then(Value::as_array) else {
        return causes;
    };

    for action in actions {
        let Some(list) = action.get("causes").and_then(Value::as_array) else {
            continue;
        };

        for cause in list {
            if let Some(desc) = cause.get("shortDescription").and_then(Value::as_str) {
                let trimmed = desc.trim();

                if !trimmed.is_empty() && !causes.iter().any(|existing| existing == trimmed) {
                    causes.push(trimmed.to_owned());
                }
            }
        }
    }

    causes
}

fn extract_build_parameters(value: &Value) -> Vec<BuildParameterValue> {
    let mut params = Vec::new();
    let Some(actions) = value.get("actions").and_then(Value::as_array) else {
        return params;
    };

    for action in actions {
        let Some(list) = action.get("parameters").and_then(Value::as_array) else {
            continue;
        };

        for param in list {
            let Some(name) = param.get("name").and_then(Value::as_str) else {
                continue;
            };
            let class_name = param.get("_class").and_then(Value::as_str).unwrap_or("");
            let is_secret = class_name.contains("PasswordParameter") || looks_like_secret(name);

            if is_secret {
                params.push(BuildParameterValue {
                    name: name.to_owned(),
                    value: REDACTED.to_owned(),
                    redacted: true,
                });
            } else {
                let text = param
                    .get("value")
                    .and_then(json_scalar_to_string)
                    .unwrap_or_default();
                params.push(BuildParameterValue {
                    name: name.to_owned(),
                    value: text,
                    redacted: false,
                });
            }
        }
    }

    params
}

fn json_scalar_to_string(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(num) => Some(num.to_string()),
        Value::Array(_) | Value::Object(_) => Some(value.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        build_job_url, param_needs_form_options, parse_parameter_definitions,
        parse_queue_id_from_location,
    };
    use crate::model::ParameterKind;

    #[test]
    fn builds_percent_encoded_nested_job_urls() {
        assert_eq!(
            build_job_url(
                "https://ci.example.com/jenkins",
                "team a/my-app/feature%2F1"
            )
            .unwrap(),
            "https://ci.example.com/jenkins/job/team%20a/job/my-app/job/feature%252F1"
        );
        let _err = build_job_url("https://ci.example.com", "../script").unwrap_err();
    }

    #[test]
    fn parses_queue_ids_from_location_headers() {
        assert_eq!(
            parse_queue_id_from_location("https://ci.example.com/jenkins/queue/item/42/"),
            Some(42)
        );
        assert_eq!(parse_queue_id_from_location("/queue/item/7"), Some(7));
        assert_eq!(parse_queue_id_from_location("/queue/item/0/"), None);
        assert_eq!(
            parse_queue_id_from_location("https://ci.example.com/"),
            None
        );
    }

    #[test]
    fn preserves_parameter_order_and_parses_plugin_choice_shapes() {
        let job = json!({
            "property": [
                {
                    "_class": "hudson.model.ParametersDefinitionProperty",
                    "parameterDefinitions": [
                        {
                            "_class": "hudson.model.ChoiceParameterDefinition",
                            "name": "Z_FIRST",
                            "choices": "alpha\r\nbeta\r\nalpha\r\n",
                            "defaultParameterValue": { "value": "alpha" }
                        },
                        {
                            "_class": "com.cwctravel.hudson.plugins.extended_choice_parameter.ExtendedChoiceParameterDefinition",
                            "type": "PT_SINGLE_SELECT",
                            "name": "EXTENDED",
                            "value": "dev|staging|prod|dev",
                            "multiSelectDelimiter": "|",
                            "defaultParameterValue": { "value": "staging" }
                        },
                        {
                            "_class": "jp.ikedam.jenkins.plugins.extensible_choice_parameter.ExtensibleChoiceParameterDefinition",
                            "name": "EXTENSIBLE",
                            "choiceListProvider": {
                                "choiceListText": "canary\nblue\ngreen",
                                "defaultChoice": "blue"
                            }
                        },
                        {
                            "_class": "com.cwctravel.hudson.plugins.extended_choice_parameter.ExtendedChoiceParameterDefinition",
                            "type": "PT_JSON",
                            "name": "JSON_SPEC",
                            "value": "{\"type\":\"object\"}"
                        },
                        {
                            "_class": "org.biouno.unochoice.ChoiceParameter",
                            "name": "ACTIVE_CHOICE",
                            "defaultParameterValue": { "value": "only-default" }
                        },
                        {
                            "_class": "net.uaznia.lukanus.hudson.plugins.gitparameter.GitParameterDefinition",
                            "name": "GIT_BRANCH"
                        }
                    ]
                }
            ]
        });

        let params = parse_parameter_definitions(&job);
        let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Z_FIRST",
                "EXTENDED",
                "EXTENSIBLE",
                "JSON_SPEC",
                "ACTIVE_CHOICE",
                "GIT_BRANCH"
            ]
        );

        assert_eq!(params[0].kind, ParameterKind::Choice);
        assert_eq!(params[0].choices, vec!["alpha", "beta"]);
        assert!(!param_needs_form_options(&params[0]));

        assert_eq!(params[1].kind, ParameterKind::Choice);
        assert_eq!(params[1].choices, vec!["dev", "staging", "prod"]);
        assert!(!param_needs_form_options(&params[1]));

        assert_eq!(params[2].kind, ParameterKind::Choice);
        assert_eq!(params[2].choices, vec!["canary", "blue", "green"]);
        assert_eq!(params[2].default_value.as_deref(), Some("blue"));
        assert!(!param_needs_form_options(&params[2]));

        assert_eq!(params[3].choices, Vec::<String>::new());

        assert_eq!(params[4].kind, ParameterKind::Choice);
        assert_eq!(params[4].choices, Vec::<String>::new());
        assert!(param_needs_form_options(&params[4]));

        assert_eq!(params[5].kind, ParameterKind::Other);
        assert!(param_needs_form_options(&params[5]));
    }

    #[test]
    fn merges_property_and_actions_definitions_and_keeps_passwords_empty() {
        let job = json!({
            "property": [
                {
                    "_class": "hudson.model.ParametersDefinitionProperty",
                    "parameterDefinitions": [
                        {
                            "_class": "hudson.model.ChoiceParameterDefinition",
                            "name": "MERGED_CHOICE"
                        },
                        {
                            "_class": "hudson.model.PasswordParameterDefinition",
                            "name": "API_SECRET",
                            "choices": ["never-exposed"],
                            "defaultParameterValue": { "value": "hidden-default" }
                        }
                    ]
                }
            ],
            "actions": [
                {
                    "_class": "hudson.model.ParametersDefinitionProperty",
                    "parameterDefinitions": [
                        {
                            "_class": "hudson.model.ChoiceParameterDefinition",
                            "name": "MERGED_CHOICE",
                            "description": "From actions",
                            "choices": [{ "value": "one" }, { "value": "two" }],
                            "defaultParameterValue": { "value": "one" }
                        }
                    ]
                }
            ]
        });

        let params = parse_parameter_definitions(&job);
        assert_eq!(params.len(), 2);

        assert_eq!(params[0].description, "From actions");
        assert_eq!(params[0].choices, vec!["one", "two"]);
        assert_eq!(params[0].default_value.as_deref(), Some("one"));

        assert_eq!(params[1].kind, ParameterKind::Password);
        assert_eq!(params[1].choices, Vec::<String>::new());
        assert!(params[1].default_value.is_none());
        assert!(!param_needs_form_options(&params[1]));
    }
}
