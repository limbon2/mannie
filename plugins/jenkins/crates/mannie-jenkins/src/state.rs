//! In-memory and persistent state manager for the Jenkins plugin (ADR-0084):
//! coordinates SQLite server and recent-job records, OS credential store API
//! tokens (`jenkins/server/<id>`), TLS inspection and pinning, live server list
//! broadcasts and progressive console output streams.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use futures_util::StreamExt as _;
use mannie_plugin_sdk::contracts::Clock;
use mannie_plugin_sdk::ipc::PluginStream;
use mannie_plugin_sdk::services::secrets::{SecretsApi, SecretsError};
use mannie_plugin_sdk::services::store::{ModuleStoreApi, StoreError};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

use crate::api::{JenkinsClient, MAX_LOG_CHUNK_BYTES, PostOutcome};
use crate::model::{
    AddServer, AuthMode, BuildDetail, BuildLogChunk, BuildLogUpdate, BuildSelector,
    CertificateInfo, FollowBuildLogInput, JenkinsError, JobDetail, JobKind, JobSummary,
    ParameterKind, PinCertificate, QueueItemDetail, RecentJobRecord, ServerRecord, ServerState,
    StopMode, TestConnectionResult, TriggerBuildInput, TriggerBuildResult, UpdateServer,
    normalize_job_path, normalize_optional_folder_path, normalize_sha256_hex, parse_base_url,
};
use crate::store::{JenkinsStore, NAME_TAKEN, ServerFields};
use crate::tls::probe_certificate;

/// Secret family name under `[secrets] keyed` in `plugin.toml`.
const SERVER_SECRET_FAMILY: &str = "server";

/// Timeout for TLS certificate inspection handshakes.
const CERT_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Polling interval while following a running build's live console log.
const LOG_FOLLOW_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Maximum brief queue poll duration after triggering a build.
const POST_TRIGGER_QUEUE_POLL_ATTEMPTS: usize = 3;

/// Delay between post-trigger queue checks.
const POST_TRIGGER_QUEUE_POLL_DELAY: Duration = Duration::from_millis(400);

/// Maximum total bytes streamed in one `follow_build_log` channel session (4 MiB).
const MAX_FOLLOW_STREAM_BYTES: usize = 4 * 1024 * 1024;

/// Shared manager coordinating all Jenkins state and active log streams.
#[derive(Debug, Clone)]
pub(crate) struct JenkinsManager {
    inner: Arc<ManagerInner>,
}

#[derive(Debug)]
struct ManagerInner {
    store: JenkinsStore,
    secrets: Arc<dyn SecretsApi>,
    clock: Arc<dyn Clock>,
    states: RwLock<Vec<ServerState>>,
    servers_tx: watch::Sender<Vec<ServerState>>,
    shutdown_tx: watch::Sender<bool>,
    active_streams: AtomicU32,
}

impl JenkinsManager {
    /// Loads persisted Jenkins servers and cached recent jobs from SQLite.
    pub(crate) async fn load(
        store_api: Arc<dyn ModuleStoreApi>,
        secrets: Arc<dyn SecretsApi>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, JenkinsError> {
        let store = JenkinsStore::new(store_api);
        let states = store.load_all().await.map_err(map_store_error)?;
        let (servers_tx, _) = watch::channel(states.clone());
        let (shutdown_tx, _) = watch::channel(false);

        Ok(Self {
            inner: Arc::new(ManagerInner {
                store,
                secrets,
                clock,
                states: RwLock::new(states),
                servers_tx,
                shutdown_tx,
                active_streams: AtomicU32::new(0),
            }),
        })
    }

    /// Snapshot of every registered server and its cached recent jobs.
    pub(crate) fn states(&self) -> Vec<ServerState> {
        self.inner
            .states
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Subscribes to live server list updates.
    pub(crate) fn follow_servers(&self) -> watch::Receiver<Vec<ServerState>> {
        self.inner.servers_tx.subscribe()
    }

    /// Number of active live console log streams (reported via `Instance::work`).
    pub(crate) fn active_stream_count(&self) -> u32 {
        self.inner.active_streams.load(Ordering::SeqCst)
    }

    /// Signals all live console streams to stop cleanly on plugin shutdown.
    pub(crate) fn shutdown(&self) {
        let _sent = self.inner.shutdown_tx.send(true);
    }

    /// Resolves a server by ID or case-insensitive display name.
    pub(crate) fn resolve_server(&self, server_ref: &str) -> Result<ServerRecord, JenkinsError> {
        let needle = server_ref.trim();
        let guard = self
            .inner
            .states
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        guard
            .iter()
            .find(|state| {
                state.server.id == needle || state.server.name.eq_ignore_ascii_case(needle)
            })
            .map(|state| state.server.clone())
            .ok_or(JenkinsError::ServerNotFound)
    }

    /// Looks up a server strictly by ID.
    pub(crate) fn server_by_id(&self, server_id: &str) -> Result<ServerRecord, JenkinsError> {
        let guard = self
            .inner
            .states
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        guard
            .iter()
            .find(|state| state.server.id == server_id)
            .map(|state| state.server.clone())
            .ok_or(JenkinsError::ServerNotFound)
    }

    /// Adds a new Jenkins server and stores its API token in the OS keyring
    /// when `auth_mode == AuthMode::ApiToken`.
    pub(crate) async fn add_server(&self, input: AddServer) -> Result<ServerState, JenkinsError> {
        let parsed = parse_base_url(&input.base_url)?;
        let id = Uuid::now_v7().to_string();
        let now = self.inner.clock.now();
        let username = match input.auth_mode {
            AuthMode::ApiToken => input.username.trim().to_owned(),
            AuthMode::Anonymous => String::new(),
        };
        let fields = ServerFields {
            name: input.name.trim().to_owned(),
            base_url: parsed.canonical,
            auth_mode: input.auth_mode,
            username,
            note: input.note.trim().to_owned(),
        };

        self.inner
            .store
            .insert_server(&id, &fields, now)
            .await
            .map_err(map_store_error)?;

        if input.auth_mode == AuthMode::ApiToken {
            let Some(token) = input.api_token else {
                drop(self.inner.store.delete_server(&id).await);
                return Err(JenkinsError::TokenMissing);
            };
            let secret_key = server_secret_key(&id);

            if let Err(error) = self.inner.secrets.save(&secret_key, token).await {
                tracing::error!(%error, "could not save Jenkins API token in credential store");
                drop(self.inner.store.delete_server(&id).await);
                return Err(JenkinsError::CredentialsFailed);
            }

            if let Err(error) = self.inner.store.set_token_set(&id, true, now).await {
                let _deleted = self.inner.secrets.delete(&secret_key).await;
                drop(self.inner.store.delete_server(&id).await);
                return Err(map_store_error(error));
            }
        }

        self.reload_and_broadcast().await?;
        self.state_by_id(&id)
    }

    /// Updates an existing Jenkins server. Changing scheme, host or port clears
    /// any pinned TLS certificate; changing base URL clears cached recent jobs;
    /// switching to anonymous removes any stored token.
    pub(crate) async fn update_server(
        &self,
        input: UpdateServer,
    ) -> Result<ServerState, JenkinsError> {
        let existing = self.server_by_id(&input.server_id)?;
        let old_parsed = existing.parsed_url()?;
        let new_parsed = parse_base_url(&input.base_url)?;
        let clear_pin =
            old_parsed.tls_target_key() != new_parsed.tls_target_key() || !new_parsed.is_https();
        let clear_recent_jobs = existing.base_url != new_parsed.canonical;
        let now = self.inner.clock.now();
        let username = match input.auth_mode {
            AuthMode::ApiToken => input.username.trim().to_owned(),
            AuthMode::Anonymous => String::new(),
        };
        let fields = ServerFields {
            name: input.name.trim().to_owned(),
            base_url: new_parsed.canonical,
            auth_mode: input.auth_mode,
            username,
            note: input.note.trim().to_owned(),
        };

        self.inner
            .store
            .update_server(&input.server_id, &fields, clear_pin, clear_recent_jobs, now)
            .await
            .map_err(map_store_error)?;

        let secret_key = server_secret_key(&input.server_id);

        match input.auth_mode {
            AuthMode::Anonymous => {
                let _deleted = self.inner.secrets.delete(&secret_key).await;
                self.inner
                    .store
                    .set_token_set(&input.server_id, false, now)
                    .await
                    .map_err(map_store_error)?;
            }
            AuthMode::ApiToken => {
                if let Some(token) = input.api_token {
                    self.inner
                        .secrets
                        .save(&secret_key, token)
                        .await
                        .map_err(|error| {
                            tracing::error!(%error, "could not update Jenkins API token");
                            JenkinsError::CredentialsFailed
                        })?;
                    self.inner
                        .store
                        .set_token_set(&input.server_id, true, now)
                        .await
                        .map_err(map_store_error)?;
                }
            }
        }

        self.reload_and_broadcast().await?;
        self.state_by_id(&input.server_id)
    }

    /// Deletes a Jenkins server, its OS keyring token and its SQLite rows (WAL truncated).
    pub(crate) async fn remove_server(&self, server_id: &str) -> Result<(), JenkinsError> {
        let _existing = self.server_by_id(server_id)?;
        let secret_key = server_secret_key(server_id);
        let _deleted = self.inner.secrets.delete(&secret_key).await;
        self.inner
            .store
            .delete_server(server_id)
            .await
            .map_err(map_store_error)?;
        self.reload_and_broadcast().await
    }

    /// Inspects an HTTPS server's leaf TLS certificate without sending any
    /// HTTP request or credential.
    pub(crate) async fn inspect_certificate(
        &self,
        server_id: &str,
    ) -> Result<CertificateInfo, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let parsed = server.parsed_url()?;

        if !parsed.is_https() {
            return Err(JenkinsError::InvalidRequest {
                detail: "TLS certificate inspection applies only to HTTPS Jenkins servers"
                    .to_owned(),
            });
        }

        probe_certificate(
            &parsed.host,
            parsed.port,
            server.pinned_cert_sha256.as_deref(),
            self.inner.clock.now(),
            CERT_PROBE_TIMEOUT,
        )
        .await
    }

    /// Pins a verified leaf certificate SHA-256 fingerprint on an HTTPS server
    /// after confirming it matches a live TLS handshake.
    pub(crate) async fn pin_certificate(
        &self,
        input: PinCertificate,
    ) -> Result<ServerState, JenkinsError> {
        let expected =
            normalize_sha256_hex(&input.sha256).ok_or_else(|| JenkinsError::InvalidRequest {
                detail: "invalid SHA-256 fingerprint".to_owned(),
            })?;

        let live = self.inspect_certificate(&input.server_id).await?;

        if !live.valid_now {
            return Err(JenkinsError::CertificateExpired);
        }

        if live.sha256 != expected {
            return Err(JenkinsError::PinMismatch);
        }

        let now = self.inner.clock.now();
        self.inner
            .store
            .set_pinned_cert(&input.server_id, &live.sha256, &live.subject, now)
            .await
            .map_err(map_store_error)?;
        self.reload_and_broadcast().await?;
        self.state_by_id(&input.server_id)
    }

    /// Clears a server's pinned TLS certificate so connections verify against
    /// the operating system trust store.
    pub(crate) async fn clear_certificate_pin(
        &self,
        server_id: &str,
    ) -> Result<ServerState, JenkinsError> {
        let _existing = self.server_by_id(server_id)?;
        let now = self.inner.clock.now();
        self.inner
            .store
            .clear_pinned_cert(server_id, now)
            .await
            .map_err(map_store_error)?;
        self.reload_and_broadcast().await?;
        self.state_by_id(server_id)
    }

    /// Tests connectivity, TLS trust and authentication against a server.
    pub(crate) async fn test_connection(
        &self,
        server_id: &str,
    ) -> Result<TestConnectionResult, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let client = self.client_for(&server).await?;

        client.test_connection().await
    }

    /// Lists jobs at the server root or inside `folder_path`, updating the
    /// recent-jobs cache for `@` mentions.
    pub(crate) async fn list_jobs(
        &self,
        server_id: &str,
        folder_path: Option<&str>,
    ) -> Result<Vec<JobSummary>, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let normalized_folder = normalize_optional_folder_path(folder_path)?;
        let client = self.client_for(&server).await?;
        let jobs = client.list_jobs(normalized_folder.as_deref()).await?;

        self.record_seen_jobs(server_id, &jobs).await;
        Ok(jobs)
    }

    /// Fetches detailed job metadata, parameters and recent build history.
    pub(crate) async fn get_job(
        &self,
        server_id: &str,
        job_path: &str,
        builds_limit: u32,
    ) -> Result<JobDetail, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let client = self.client_for(&server).await?;
        let detail = client.get_job(&server.id, job_path, builds_limit).await?;
        let mut seen = vec![(
            detail.full_path.clone(),
            detail.display_name.clone(),
            detail.kind,
        )];

        for child in &detail.child_jobs {
            seen.push((
                child.full_path.clone(),
                child.display_name.clone(),
                child.kind,
            ));
        }

        self.record_seen_tuples(server_id, &seen).await;
        Ok(detail)
    }

    /// Fetches detailed metadata and parameters of one build.
    pub(crate) async fn get_build(
        &self,
        server_id: &str,
        job_path: &str,
        build: &str,
    ) -> Result<BuildDetail, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let selector = BuildSelector::parse(build)?;
        let client = self.client_for(&server).await?;

        client.get_build(&server.id, job_path, &selector).await
    }

    /// Fetches status of one Jenkins build queue item.
    pub(crate) async fn get_queue_item(
        &self,
        server_id: &str,
        queue_id: u32,
    ) -> Result<QueueItemDetail, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let client = self.client_for(&server).await?;

        client.get_queue_item(queue_id).await
    }

    /// Reads one progressive console log chunk starting at `start_offset`.
    pub(crate) async fn read_build_log(
        &self,
        server_id: &str,
        job_path: &str,
        build: &str,
        start_offset: u32,
        max_bytes: usize,
    ) -> Result<BuildLogChunk, JenkinsError> {
        let server = self.server_by_id(server_id)?;
        let selector = BuildSelector::parse(build)?;
        let client = self.client_for(&server).await?;

        client
            .read_build_log(job_path, &selector, start_offset, max_bytes)
            .await
    }

    /// Opens a live streaming channel following progressive console output for
    /// a build until it finishes, reaches the 4 MiB buffer cap, or the viewer
    /// disconnects / plugin stops.
    pub(crate) async fn follow_build_log(
        &self,
        input: FollowBuildLogInput,
    ) -> Result<PluginStream<BuildLogUpdate>, JenkinsError> {
        let server = self.server_by_id(&input.server_id)?;
        let job_path = normalize_job_path(&input.job_path)?;
        let client = self.client_for(&server).await?;
        let shutdown_rx = self.inner.shutdown_tx.subscribe();
        let (tx, rx) = mpsc::channel(32);
        let manager = self.clone();
        let server_id = server.id.clone();
        let build_number = input.build_number;

        self.inner.active_streams.fetch_add(1, Ordering::SeqCst);

        tokio::spawn(async move {
            let _guard = StreamCounterGuard(manager);

            run_build_log_stream(client, server_id, job_path, build_number, tx, shutdown_rx).await;
        });

        let stream = futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        })
        .boxed();

        Ok(stream)
    }

    /// Triggers a build on behalf of the owner in the Jenkins activity UI
    /// (accepting both regular parameters and `Secret` password parameters).
    pub(crate) async fn trigger_build_for_owner(
        &self,
        input: TriggerBuildInput,
    ) -> Result<TriggerBuildResult, JenkinsError> {
        let server = self.server_by_id(&input.server_id)?;
        let job_path = normalize_job_path(&input.job_path)?;
        let client = self.client_for(&server).await?;
        let job = client.get_job(&server.id, &job_path, 1).await?;
        let parameterized = !job.parameters.is_empty();

        if !parameterized && (!input.parameters.is_empty() || !input.secret_parameters.is_empty()) {
            return Err(JenkinsError::InvalidRequest {
                detail: "this job does not accept build parameters".to_owned(),
            });
        }

        let mut form_pairs: Vec<(String, String)> = Vec::new();
        let mut extra_secrets: Vec<&str> = Vec::new();

        for (key, value) in &input.parameters {
            if !input.secret_parameters.contains_key(key) {
                form_pairs.push((key.clone(), value.clone()));
            }
        }

        for (key, secret) in &input.secret_parameters {
            let exposed = secret.expose();

            if !exposed.is_empty() {
                form_pairs.push((key.clone(), exposed.to_owned()));
                extra_secrets.push(exposed);
            }
        }

        let queue_id = match client
            .trigger_build(&job_path, parameterized, &form_pairs, &extra_secrets)
            .await?
        {
            PostOutcome::Confirmed(id) => id,
            PostOutcome::Uncertain(error) => return Err(error),
        };
        let build_number = self.brief_queue_lookup(&client, queue_id).await;

        Ok(TriggerBuildResult {
            server_id: server.id,
            job_path,
            queue_id,
            build_number,
        })
    }

    /// Triggers a build on behalf of an authorized agent tool call. Refuses raw
    /// password parameters against live Jenkins `PasswordParameterDefinition`
    /// metadata and reports `PostOutcome::Uncertain` if the HTTP response drops.
    pub(crate) async fn trigger_build_for_agent(
        &self,
        server: &ServerRecord,
        job_path: &str,
        parameters: &BTreeMap<String, String>,
    ) -> Result<PostOutcome<TriggerBuildResult>, JenkinsError> {
        let canonical = normalize_job_path(job_path)?;
        let client = self.client_for(server).await?;
        let job = client.get_job(&server.id, &canonical, 1).await?;
        let parameterized = !job.parameters.is_empty();

        if !parameterized && !parameters.is_empty() {
            return Err(JenkinsError::InvalidRequest {
                detail: "this Jenkins job does not define build parameters".to_owned(),
            });
        }

        for def in &job.parameters {
            if def.kind == ParameterKind::Password
                && let Some(val) = parameters.get(&def.name)
                && !val.is_empty()
            {
                return Err(JenkinsError::PasswordParamRefused {
                    name: def.name.clone(),
                });
            }
        }

        let form_pairs: Vec<(String, String)> = parameters
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        match client
            .trigger_build(&canonical, parameterized, &form_pairs, &[])
            .await?
        {
            PostOutcome::Confirmed(queue_id) => {
                let build_number = self.brief_queue_lookup(&client, queue_id).await;
                Ok(PostOutcome::Confirmed(TriggerBuildResult {
                    server_id: server.id.clone(),
                    job_path: canonical,
                    queue_id,
                    build_number,
                }))
            }
            PostOutcome::Uncertain(error) => Ok(PostOutcome::Uncertain(error)),
        }
    }

    /// Stops a running build (used by both owner UI and authorized agent tools).
    pub(crate) async fn stop_build(
        &self,
        server: &ServerRecord,
        job_path: &str,
        build_number: u32,
        mode: StopMode,
    ) -> Result<PostOutcome<()>, JenkinsError> {
        let client = self.client_for(server).await?;

        client.stop_build(job_path, build_number, mode).await
    }

    /// Verifies that `queue_id` belongs to `job_path` and cancels it.
    pub(crate) async fn cancel_queue_item(
        &self,
        server: &ServerRecord,
        job_path: &str,
        queue_id: u32,
    ) -> Result<PostOutcome<()>, JenkinsError> {
        let canonical = normalize_job_path(job_path)?;
        let client = self.client_for(server).await?;
        let item = client.get_queue_item(queue_id).await?;

        if item.job_path.as_deref() != Some(canonical.as_str()) {
            return Err(JenkinsError::QueueJobMismatch);
        }

        client.cancel_queue_item(queue_id).await
    }

    /// Reads a complete console log up to `MAX_LOG_CHUNK_BYTES` for agent tools.
    pub(crate) async fn read_build_log_for_agent(
        &self,
        server: &ServerRecord,
        job_path: &str,
        selector: &BuildSelector,
        start_offset: u32,
    ) -> Result<BuildLogChunk, JenkinsError> {
        let client = self.client_for(server).await?;

        client
            .read_build_log(job_path, selector, start_offset, MAX_LOG_CHUNK_BYTES)
            .await
    }

    /// Builds a `JenkinsClient` with the server's credential from the OS keyring.
    pub(crate) async fn client_for(
        &self,
        server: &ServerRecord,
    ) -> Result<JenkinsClient, JenkinsError> {
        let token = match server.auth_mode {
            AuthMode::Anonymous => None,
            AuthMode::ApiToken => {
                let key = server_secret_key(&server.id);
                let found = self
                    .inner
                    .secrets
                    .load(&key)
                    .await
                    .map_err(map_secrets_error)?;
                Some(found.ok_or(JenkinsError::TokenMissing)?)
            }
        };

        JenkinsClient::new(server, token.as_ref())
    }

    async fn brief_queue_lookup(
        &self,
        client: &JenkinsClient,
        queue_id: Option<u32>,
    ) -> Option<u32> {
        let id = queue_id?;

        for attempt in 0..POST_TRIGGER_QUEUE_POLL_ATTEMPTS {
            if let Ok(item) = client.get_queue_item(id).await
                && let Some(number) = item.build_number
            {
                return Some(number);
            }

            if attempt + 1 < POST_TRIGGER_QUEUE_POLL_ATTEMPTS {
                tokio::time::sleep(POST_TRIGGER_QUEUE_POLL_DELAY).await;
            }
        }

        None
    }

    async fn record_seen_jobs(&self, server_id: &str, jobs: &[JobSummary]) {
        let tuples: Vec<(String, String, JobKind)> = jobs
            .iter()
            .map(|job| (job.full_path.clone(), job.display_name.clone(), job.kind))
            .collect();

        self.record_seen_tuples(server_id, &tuples).await;
    }

    async fn record_seen_tuples(&self, server_id: &str, jobs: &[(String, String, JobKind)]) {
        if jobs.is_empty() {
            return;
        }

        let now = self.inner.clock.now();

        if let Err(error) = self
            .inner
            .store
            .record_recent_jobs(server_id, jobs, now)
            .await
        {
            tracing::debug!(%error, "could not update jenkins_recent_jobs cache");
            return;
        }

        let mut guard = self
            .inner
            .states
            .write()
            .unwrap_or_else(PoisonError::into_inner);

        if let Some(state) = guard.iter_mut().find(|s| s.server.id == server_id) {
            for (job_path, display_name, kind) in jobs {
                if let Some(existing) = state
                    .recent_jobs
                    .iter_mut()
                    .find(|entry| entry.job_path == *job_path)
                {
                    existing.display_name.clone_from(display_name);
                    existing.kind = *kind;
                    existing.last_seen_at = now.as_millis();
                } else {
                    state.recent_jobs.push(RecentJobRecord {
                        server_id: server_id.to_owned(),
                        job_path: job_path.clone(),
                        display_name: display_name.clone(),
                        kind: *kind,
                        last_seen_at: now.as_millis(),
                    });
                }
            }

            state.recent_jobs.sort_by(|left, right| {
                right
                    .last_seen_at
                    .cmp(&left.last_seen_at)
                    .then_with(|| left.job_path.cmp(&right.job_path))
            });
            state
                .recent_jobs
                .truncate(crate::model::MAX_RECENT_JOBS_PER_SERVER);
        }
    }

    async fn reload_and_broadcast(&self) -> Result<(), JenkinsError> {
        let fresh = self.inner.store.load_all().await.map_err(map_store_error)?;
        {
            let mut guard = self
                .inner
                .states
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            guard.clone_from(&fresh);
        }
        drop(self.inner.servers_tx.send(fresh));
        Ok(())
    }

    fn state_by_id(&self, server_id: &str) -> Result<ServerState, JenkinsError> {
        let guard = self
            .inner
            .states
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        guard
            .iter()
            .find(|state| state.server.id == server_id)
            .cloned()
            .ok_or(JenkinsError::ServerNotFound)
    }
}

async fn run_build_log_stream(
    client: JenkinsClient,
    server_id: String,
    job_path: String,
    build_number: u32,
    tx: mpsc::Sender<BuildLogUpdate>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let selector = BuildSelector::Number(build_number);
    let mut offset = 0u32;
    let mut total_sent = 0usize;

    loop {
        if *shutdown_rx.borrow() || tx.is_closed() {
            break;
        }

        let remaining = MAX_FOLLOW_STREAM_BYTES.saturating_sub(total_sent);

        if remaining == 0 {
            drop(
                tx.send(BuildLogUpdate::Chunk {
                    text: String::new(),
                    next_offset: offset,
                    has_more: false,
                    truncated: true,
                })
                .await,
            );
            break;
        }

        let chunk = match client
            .read_build_log(&job_path, &selector, offset, remaining)
            .await
        {
            Ok(chunk) => chunk,
            Err(error) => {
                drop(tx.send(BuildLogUpdate::Error { error }).await);
                break;
            }
        };

        let advanced = chunk.next_offset > offset || !chunk.text.is_empty();
        offset = chunk.next_offset;
        total_sent = total_sent.saturating_add(chunk.text.len());

        let hit_cap = chunk.truncated || total_sent >= MAX_FOLLOW_STREAM_BYTES;

        if advanced || !chunk.has_more || hit_cap {
            let update = BuildLogUpdate::Chunk {
                text: chunk.text,
                next_offset: offset,
                has_more: chunk.has_more && !hit_cap,
                truncated: hit_cap,
            };

            if tx.send(update).await.is_err() {
                break;
            }
        }

        if !chunk.has_more || hit_cap {
            let (status, duration_ms) =
                match client.get_build(&server_id, &job_path, &selector).await {
                    Ok(detail) => (detail.status, detail.duration_ms),
                    Err(_) => (crate::model::BuildStatus::Unknown, 0),
                };

            drop(
                tx.send(BuildLogUpdate::Complete {
                    status,
                    duration_ms,
                })
                .await,
            );
            break;
        }

        if let Ok(detail) = client.get_build(&server_id, &job_path, &selector).await {
            let status_update = BuildLogUpdate::Status {
                status: detail.status,
                building: detail.building,
                duration_ms: detail.duration_ms,
            };

            if tx.send(status_update).await.is_err() {
                break;
            }
        }

        tokio::select! {
            () = tokio::time::sleep(LOG_FOLLOW_POLL_INTERVAL) => {}
            _ = shutdown_rx.changed() => break,
            () = tx.closed() => break,
        }
    }
}

struct StreamCounterGuard(JenkinsManager);

impl Drop for StreamCounterGuard {
    fn drop(&mut self) {
        self.0.inner.active_streams.fetch_sub(1, Ordering::SeqCst);
    }
}

fn server_secret_key(server_id: &str) -> String {
    format!("{SERVER_SECRET_FAMILY}/{server_id}")
}

fn map_store_error(error: StoreError) -> JenkinsError {
    match error {
        StoreError::Constraint { code } if code == NAME_TAKEN => JenkinsError::NameTaken,
        other => {
            tracing::error!(error = %other, "Jenkins store operation failed");
            JenkinsError::StorageFailed
        }
    }
}

fn map_secrets_error(error: SecretsError) -> JenkinsError {
    tracing::error!(%error, "Jenkins credential store operation failed");
    JenkinsError::CredentialsFailed
}
