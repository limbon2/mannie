//! Mention provider `jenkins` (ADR-0032, ADR-0084): `@` in the message box
//! suggests registered Jenkins servers and recently browsed jobs without
//! network latency, and resolves server, job and build mentions (including
//! builds sent via "Mention in chat" from the Jenkins activity) into
//! secret-free summaries.

use std::collections::BTreeMap;

use mannie_plugin_sdk::BoxFuture;
use mannie_plugin_sdk::contracts::{MentionEntry, MentionSummary, clean_label};
use mannie_plugin_sdk::points::mentions::{
    MentionContent, MentionContext, MentionProvider, ProviderSuggestions, RenderedMention,
};

use crate::model::{
    AuthMode, JENKINS, MAX_NOTE_CHARS, RecentJobRecord, ServerRecord, ServerState, ServerStatus,
    normalize_job_path,
};
use crate::state::JenkinsManager;

/// Mention variant for a Jenkins server.
pub(crate) const SERVER_VARIANT: &str = "server";

/// Mention variant for a Jenkins job or folder.
pub(crate) const JOB_VARIANT: &str = "job";

/// Mention variant for a specific Jenkins build (inserted from the Jenkins activity).
pub(crate) const BUILD_VARIANT: &str = "build";

/// Summary codes formatted by the UI.
pub(crate) const SERVER_SUMMARY: &str = "server";
pub(crate) const JOB_SUMMARY: &str = "job";
pub(crate) const BUILD_SUMMARY: &str = "build";

/// Warning code for servers missing an API token.
pub(crate) const NOT_READY_WARNING: &str = "not_ready";

/// Refusal codes when a mentioned target is missing or invalid.
pub(crate) const SERVER_NOT_FOUND: &str = "server_not_found";
pub(crate) const INVALID_TARGET: &str = "invalid_target";

const SERVER_KEY_PREFIX: &str = "server:";
const JOB_KEY_PREFIX: &str = "job:";
const BUILD_KEY_PREFIX: &str = "build:";

/// Mention provider for Jenkins servers, jobs and builds.
#[derive(Debug)]
pub(crate) struct JenkinsMentions {
    manager: JenkinsManager,
}

impl JenkinsMentions {
    pub(crate) fn new(manager: JenkinsManager) -> Self {
        Self { manager }
    }
}

impl MentionProvider for JenkinsMentions {
    fn id(&self) -> &str {
        JENKINS
    }

    fn offered(&self, _context: &MentionContext) -> bool {
        true
    }

    fn suggest<'a>(
        &'a self,
        _context: &'a MentionContext,
        query: &'a str,
        limit: usize,
    ) -> BoxFuture<'a, Result<ProviderSuggestions, String>> {
        let states = self.manager.states();
        let out = build_suggestions(&states, query, limit);
        Box::pin(std::future::ready(Ok(out)))
    }

    fn resolve<'a>(
        &'a self,
        _context: &'a MentionContext,
        key: &'a str,
        _max_bytes: usize,
    ) -> BoxFuture<'a, Result<Box<dyn MentionContent>, String>> {
        let states = self.manager.states();
        let result = resolve_mention(&states, key);
        Box::pin(std::future::ready(result))
    }
}

fn build_suggestions(states: &[ServerState], query: &str, limit: usize) -> ProviderSuggestions {
    let needle = query.trim().to_ascii_lowercase();
    let mut candidates: Vec<(bool, String, MentionEntry)> = Vec::new();

    for state in states {
        let server_name = state.server.name.clone();
        let server_lower = server_name.to_ascii_lowercase();
        let server_starts = !needle.is_empty() && server_lower.starts_with(&needle);
        let warning =
            (state.server.status() != ServerStatus::Ready).then(|| NOT_READY_WARNING.to_owned());

        if needle.is_empty() || server_lower.contains(&needle) {
            candidates.push((
                server_starts,
                server_lower.clone(),
                MentionEntry {
                    key: format!("{SERVER_KEY_PREFIX}{}", state.server.id),
                    label: server_name.clone(),
                    token: format!("@{server_name}"),
                    variant: SERVER_VARIANT.to_owned(),
                    warning: warning.clone(),
                    expands: false,
                },
            ));
        }

        for job in &state.recent_jobs {
            let job_lower = job.job_path.to_ascii_lowercase();
            let display_lower = job.display_name.to_ascii_lowercase();
            let search = format!("{job_lower} {display_lower} {server_lower}");
            let starts = !needle.is_empty()
                && (job_lower.starts_with(&needle) || display_lower.starts_with(&needle));

            if needle.is_empty() || search.contains(&needle) {
                let label = format!("{} ({})", job.job_path, state.server.name);
                candidates.push((
                    starts,
                    format!("{job_lower}-{}", state.server.id),
                    MentionEntry {
                        key: format!("{JOB_KEY_PREFIX}{}:{}", state.server.id, job.job_path),
                        label,
                        token: format!("@{}:{}", state.server.name, job.job_path),
                        variant: JOB_VARIANT.to_owned(),
                        warning: warning.clone(),
                        expands: false,
                    },
                ));
            }
        }
    }

    candidates.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));

    let incomplete = candidates.len() > limit;
    let entries = candidates
        .into_iter()
        .take(limit)
        .map(|(_, _, entry)| entry)
        .collect();
    ProviderSuggestions::new(entries, incomplete)
}

fn resolve_mention(states: &[ServerState], key: &str) -> Result<Box<dyn MentionContent>, String> {
    if let Some(server_id) = key.strip_prefix(SERVER_KEY_PREFIX) {
        let state = states
            .iter()
            .find(|s| s.server.id == server_id)
            .ok_or_else(|| SERVER_NOT_FOUND.to_owned())?;
        return Ok(Box::new(MentionedServer::of(
            &state.server,
            &state.recent_jobs,
        )));
    }

    if let Some(rest) = key.strip_prefix(JOB_KEY_PREFIX)
        && let Some((server_id, raw_job)) = rest.split_once(':')
    {
        let state = states
            .iter()
            .find(|s| s.server.id == server_id)
            .ok_or_else(|| SERVER_NOT_FOUND.to_owned())?;

        let job_path = normalize_job_path(raw_job).map_err(|_err| INVALID_TARGET.to_owned())?;
        return Ok(Box::new(MentionedJob::of(&state.server, job_path)));
    }

    if let Some(rest) = key.strip_prefix(BUILD_KEY_PREFIX)
        && let Some((server_id, after_server)) = rest.split_once(':')
        && let Some((raw_job, build_str)) = after_server.rsplit_once('#')
        && let Ok(build_number) = build_str.parse::<u32>()
        && build_number > 0
    {
        let state = states
            .iter()
            .find(|s| s.server.id == server_id)
            .ok_or_else(|| SERVER_NOT_FOUND.to_owned())?;

        let job_path = normalize_job_path(raw_job).map_err(|_err| INVALID_TARGET.to_owned())?;
        return Ok(Box::new(MentionedBuild::of(
            &state.server,
            job_path,
            build_number,
        )));
    }

    Err(INVALID_TARGET.to_owned())
}

#[derive(Debug)]
struct MentionedServer {
    name: String,
    base_url: String,
    auth_mode: AuthMode,
    note: String,
    recent_count: usize,
}

impl MentionedServer {
    fn of(server: &ServerRecord, recent_jobs: &[RecentJobRecord]) -> Self {
        Self {
            name: server.name.clone(),
            base_url: server.base_url.clone(),
            auth_mode: server.auth_mode,
            note: server.note.clone(),
            recent_count: recent_jobs.len(),
        }
    }
}

impl MentionContent for MentionedServer {
    fn render(&self, limit: usize) -> RenderedMention {
        let name = clean_label(&self.name, 128).unwrap_or_else(|| self.name.clone());
        let auth = match self.auth_mode {
            AuthMode::ApiToken => "API token",
            AuthMode::Anonymous => "anonymous",
        };
        let mut lines = vec![format!(
            "Jenkins server {name} ({}, {auth}). Use `jenkins_list_jobs`, `jenkins_get_job`, `jenkins_get_build` and `jenkins_read_build_log` to inspect it.",
            self.base_url
        )];

        if let Some(note) = clean_label(&self.note, MAX_NOTE_CHARS) {
            lines.push(format!("Owner note: {note}"));
        }

        let mut values = BTreeMap::new();
        values.insert(
            "jobs".to_owned(),
            u32::try_from(self.recent_count).unwrap_or(u32::MAX),
        );

        RenderedMention::new(
            cut(&lines.join("\n"), limit),
            name,
            SERVER_VARIANT.to_owned(),
            MentionSummary {
                code: SERVER_SUMMARY.to_owned(),
                values,
            },
        )
    }
}

#[derive(Debug)]
struct MentionedJob {
    server_name: String,
    base_url: String,
    job_path: String,
}

impl MentionedJob {
    fn of(server: &ServerRecord, job_path: String) -> Self {
        Self {
            server_name: server.name.clone(),
            base_url: server.base_url.clone(),
            job_path,
        }
    }
}

impl MentionContent for MentionedJob {
    fn render(&self, limit: usize) -> RenderedMention {
        let label = format!("{} ({})", self.job_path, self.server_name);
        let text = format!(
            "Jenkins job `{}` on server {} ({}). Use `jenkins_get_job`, `jenkins_get_build`, `jenkins_read_build_log` or `jenkins_trigger_build` with `server: {:?}` and `jobPath: {:?}`.",
            self.job_path, self.server_name, self.base_url, self.server_name, self.job_path
        );

        RenderedMention::new(
            cut(&text, limit),
            label,
            JOB_VARIANT.to_owned(),
            MentionSummary {
                code: JOB_SUMMARY.to_owned(),
                values: BTreeMap::new(),
            },
        )
    }
}

#[derive(Debug)]
struct MentionedBuild {
    server_name: String,
    base_url: String,
    job_path: String,
    build_number: u32,
}

impl MentionedBuild {
    fn of(server: &ServerRecord, job_path: String, build_number: u32) -> Self {
        Self {
            server_name: server.name.clone(),
            base_url: server.base_url.clone(),
            job_path,
            build_number,
        }
    }
}

impl MentionContent for MentionedBuild {
    fn render(&self, limit: usize) -> RenderedMention {
        let label = format!(
            "{} #{} ({})",
            self.job_path, self.build_number, self.server_name
        );
        let text = format!(
            "Jenkins build #{} of job `{}` on server {} ({}). Use `jenkins_get_build` or `jenkins_read_build_log` with `server: {:?}`, `jobPath: {:?}` and `build: {:?}`.",
            self.build_number,
            self.job_path,
            self.server_name,
            self.base_url,
            self.server_name,
            self.job_path,
            self.build_number.to_string()
        );
        let mut values = BTreeMap::new();
        values.insert("build".to_owned(), self.build_number);

        RenderedMention::new(
            cut(&text, limit),
            label,
            BUILD_VARIANT.to_owned(),
            MentionSummary {
                code: BUILD_SUMMARY.to_owned(),
                values,
            },
        )
    }
}

fn cut(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }

    let mut end = limit;

    while !text.is_char_boundary(end) {
        end -= 1;
    }

    text[..end].to_owned()
}
