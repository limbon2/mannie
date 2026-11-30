//! SQLite persistence for the Jenkins plugin (`jenkins_servers` and
//! `jenkins_recent_jobs`). API tokens never live in SQLite (ADR-0010,
//! ADR-0084). Deleted rows erase freed database pages (`erase = true`,
//! ADR-0048).

use std::collections::HashMap;
use std::sync::Arc;

use mannie_plugin_sdk::contracts::UtcMillis;
use mannie_plugin_sdk::services::store::{
    Constraint, Durability, Expect, Migration, ModuleStoreApi, Row, Statement, StoreError,
    StoreModule, WriteBatch,
};

use crate::model::{
    AuthMode, JobKind, MAX_RECENT_JOBS_PER_SERVER, RecentJobRecord, ServerRecord, ServerState,
};

/// Prefix of all tables owned by the Jenkins plugin.
pub(crate) const PREFIX: &str = "jenkins";

/// Constraint error code returned when inserting or renaming to a taken server name.
pub(crate) const NAME_TAKEN: &str = "name_taken";

const MIGRATIONS: &[Migration] = &[Migration::new(
    1,
    "create jenkins_servers and jenkins_recent_jobs",
    "CREATE TABLE jenkins_servers (
        id TEXT PRIMARY KEY NOT NULL,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE,
        base_url TEXT NOT NULL,
        auth_mode TEXT NOT NULL CHECK (auth_mode IN ('api_token', 'anonymous')),
        username TEXT NOT NULL,
        token_set INTEGER NOT NULL CHECK (token_set IN (0, 1)),
        pinned_cert_sha256 TEXT,
        pinned_cert_subject TEXT,
        pinned_cert_at INTEGER,
        note TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        CONSTRAINT jenkins_servers_pin_complete CHECK (
            (pinned_cert_sha256 IS NULL) = (pinned_cert_subject IS NULL)
            AND (pinned_cert_subject IS NULL) = (pinned_cert_at IS NULL)
        )
    ) STRICT;

    CREATE TABLE jenkins_recent_jobs (
        server_id TEXT NOT NULL REFERENCES jenkins_servers(id) ON DELETE CASCADE,
        job_path TEXT NOT NULL,
        display_name TEXT NOT NULL,
        kind TEXT NOT NULL,
        last_seen_at INTEGER NOT NULL,
        PRIMARY KEY (server_id, job_path)
    ) STRICT;",
)];

const SELECT_SERVERS: &str = "SELECT id, name, base_url, auth_mode, username, token_set, \
    pinned_cert_sha256, pinned_cert_subject, pinned_cert_at, note \
    FROM jenkins_servers ORDER BY name COLLATE NOCASE, id";

const SELECT_RECENT_JOBS: &str = "SELECT server_id, job_path, display_name, kind, last_seen_at \
    FROM jenkins_recent_jobs ORDER BY server_id, last_seen_at DESC, job_path";

const INSERT_SERVER: &str = "INSERT INTO jenkins_servers \
    (id, name, base_url, auth_mode, username, token_set, note, created_at, updated_at) \
    VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?7)";

const SET_TOKEN_SET: &str =
    "UPDATE jenkins_servers SET token_set = ?2, updated_at = ?3 WHERE id = ?1";

const UPDATE_SERVER: &str = "UPDATE jenkins_servers \
    SET name = ?2, base_url = ?3, auth_mode = ?4, username = ?5, note = ?6, updated_at = ?7 \
    WHERE id = ?1";

const SET_PINNED_CERT: &str = "UPDATE jenkins_servers \
    SET pinned_cert_sha256 = ?2, pinned_cert_subject = ?3, pinned_cert_at = ?4, updated_at = ?4 \
    WHERE id = ?1";

const CLEAR_PINNED_CERT: &str = "UPDATE jenkins_servers \
    SET pinned_cert_sha256 = NULL, pinned_cert_subject = NULL, pinned_cert_at = NULL, \
    updated_at = ?2 WHERE id = ?1";

const DELETE_SERVER: &str = "DELETE FROM jenkins_servers WHERE id = ?1";

const DELETE_RECENT_JOBS_FOR_SERVER: &str = "DELETE FROM jenkins_recent_jobs WHERE server_id = ?1";

const UPSERT_RECENT_JOB: &str = "INSERT INTO jenkins_recent_jobs \
    (server_id, job_path, display_name, kind, last_seen_at) \
    VALUES (?1, ?2, ?3, ?4, ?5) \
    ON CONFLICT(server_id, job_path) DO UPDATE SET \
        display_name = excluded.display_name, \
        kind = excluded.kind, \
        last_seen_at = excluded.last_seen_at";

const PRUNE_RECENT_JOBS: &str = "DELETE FROM jenkins_recent_jobs \
    WHERE server_id = ?1 AND job_path NOT IN ( \
        SELECT job_path FROM jenkins_recent_jobs \
        WHERE server_id = ?1 \
        ORDER BY last_seen_at DESC, job_path \
        LIMIT ?2 \
    )";

/// The plugin's store module registered with the core database.
pub const MODULE: StoreModule = StoreModule::new(
    PREFIX,
    MIGRATIONS,
    &[
        SELECT_SERVERS,
        SELECT_RECENT_JOBS,
        INSERT_SERVER,
        SET_TOKEN_SET,
        UPDATE_SERVER,
        SET_PINNED_CERT,
        CLEAR_PINNED_CERT,
        DELETE_SERVER,
        DELETE_RECENT_JOBS_FOR_SERVER,
        UPSERT_RECENT_JOB,
        PRUNE_RECENT_JOBS,
    ],
);

/// Editable fields for inserting or updating a Jenkins server row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerFields {
    pub(crate) name: String,
    pub(crate) base_url: String,
    pub(crate) auth_mode: AuthMode,
    pub(crate) username: String,
    pub(crate) note: String,
}

/// Typed wrapper over the plugin's `ModuleStoreApi`.
#[derive(Debug, Clone)]
pub(crate) struct JenkinsStore {
    store: Arc<dyn ModuleStoreApi>,
}

impl JenkinsStore {
    pub(crate) fn new(store: Arc<dyn ModuleStoreApi>) -> Self {
        Self { store }
    }

    /// Loads every server along with its cached recent jobs.
    pub(crate) async fn load_all(&self) -> Result<Vec<ServerState>, StoreError> {
        let server_rows = self.store.query(Statement::new(SELECT_SERVERS)).await?;
        let job_rows = self.store.query(Statement::new(SELECT_RECENT_JOBS)).await?;

        let mut jobs_by_server: HashMap<String, Vec<RecentJobRecord>> = HashMap::new();

        for row in &job_rows {
            let record = parse_recent_job(row)?;
            jobs_by_server
                .entry(record.server_id.clone())
                .or_default()
                .push(record);
        }

        let mut states = Vec::with_capacity(server_rows.len());

        for row in &server_rows {
            let server = parse_server(row)?;
            let recent_jobs = jobs_by_server.remove(&server.id).unwrap_or_default();
            states.push(ServerState {
                server,
                recent_jobs,
            });
        }

        Ok(states)
    }

    /// Inserts a new server with `token_set = 0`.
    pub(crate) async fn insert_server(
        &self,
        id: &str,
        fields: &ServerFields,
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        let insert = Statement::new(INSERT_SERVER)
            .bind(id)
            .bind(fields.name.as_str())
            .bind(fields.base_url.as_str())
            .bind(fields.auth_mode.as_str())
            .bind(fields.username.as_str())
            .bind(fields.note.as_str())
            .bind(now.as_millis());
        let batch = WriteBatch::new()
            .push(insert, Expect::Changes(1))
            .on_constraint(name_constraint(), NAME_TAKEN);

        self.write(batch, false).await
    }

    /// Updates the `token_set` boolean column for a server.
    pub(crate) async fn set_token_set(
        &self,
        id: &str,
        token_set: bool,
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        let update = Statement::new(SET_TOKEN_SET)
            .bind(id)
            .bind(token_set)
            .bind(now.as_millis());

        self.write(WriteBatch::new().push(update, Expect::Changes(1)), false)
            .await
    }

    /// Updates a server's metadata, optionally clearing its TLS pin and/or
    /// cached recent jobs when the server endpoint changed.
    pub(crate) async fn update_server(
        &self,
        id: &str,
        fields: &ServerFields,
        clear_pin: bool,
        clear_recent_jobs: bool,
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        let update = Statement::new(UPDATE_SERVER)
            .bind(id)
            .bind(fields.name.as_str())
            .bind(fields.base_url.as_str())
            .bind(fields.auth_mode.as_str())
            .bind(fields.username.as_str())
            .bind(fields.note.as_str())
            .bind(now.as_millis());
        let mut batch = WriteBatch::new()
            .push(update, Expect::Changes(1))
            .on_constraint(name_constraint(), NAME_TAKEN);

        if clear_pin {
            batch = batch.push(
                Statement::new(CLEAR_PINNED_CERT)
                    .bind(id)
                    .bind(now.as_millis()),
                Expect::Changes(1),
            );
        }

        if clear_recent_jobs {
            batch = batch.push(
                Statement::new(DELETE_RECENT_JOBS_FOR_SERVER).bind(id),
                Expect::Any,
            );
        }

        self.write(batch, clear_recent_jobs).await
    }

    /// Persists a pinned leaf certificate SHA-256 fingerprint for a server.
    pub(crate) async fn set_pinned_cert(
        &self,
        id: &str,
        sha256: &str,
        subject: &str,
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        let update = Statement::new(SET_PINNED_CERT)
            .bind(id)
            .bind(sha256)
            .bind(subject)
            .bind(now.as_millis());

        self.write(WriteBatch::new().push(update, Expect::Changes(1)), false)
            .await
    }

    /// Clears a server's pinned leaf certificate.
    pub(crate) async fn clear_pinned_cert(
        &self,
        id: &str,
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        let update = Statement::new(CLEAR_PINNED_CERT)
            .bind(id)
            .bind(now.as_millis());

        self.write(WriteBatch::new().push(update, Expect::Changes(1)), false)
            .await
    }

    /// Deletes a server and its cached recent jobs, truncating WAL (ADR-0048).
    pub(crate) async fn delete_server(&self, id: &str) -> Result<(), StoreError> {
        let delete = Statement::new(DELETE_SERVER).bind(id);

        self.write(WriteBatch::new().push(delete, Expect::Changes(1)), true)
            .await
    }

    /// Upserts recently observed jobs for `@` mention suggestions and prunes
    /// entries beyond [`MAX_RECENT_JOBS_PER_SERVER`].
    pub(crate) async fn record_recent_jobs(
        &self,
        server_id: &str,
        jobs: &[(String, String, JobKind)],
        now: UtcMillis,
    ) -> Result<(), StoreError> {
        if jobs.is_empty() {
            return Ok(());
        }

        let mut batch = WriteBatch::new();

        for (job_path, display_name, kind) in jobs.iter().take(MAX_RECENT_JOBS_PER_SERVER) {
            let upsert = Statement::new(UPSERT_RECENT_JOB)
                .bind(server_id)
                .bind(job_path.as_str())
                .bind(display_name.as_str())
                .bind(kind.as_str())
                .bind(now.as_millis());
            batch = batch.push(upsert, Expect::Any);
        }

        let limit = i64::try_from(MAX_RECENT_JOBS_PER_SERVER).unwrap_or(200);
        let prune = Statement::new(PRUNE_RECENT_JOBS)
            .bind(server_id)
            .bind(limit);
        batch = batch.push(prune, Expect::Any);

        self.store.write(batch, Durability::Normal).await.map(drop)
    }

    async fn write(&self, batch: WriteBatch, erase: bool) -> Result<(), StoreError> {
        let durability = if erase {
            Durability::Erase
        } else {
            Durability::Full
        };
        self.store.write(batch, durability).await.map(drop)
    }
}

fn name_constraint() -> Constraint {
    Constraint::Key {
        table: "jenkins_servers",
        columns: &["name"],
    }
}

fn parse_server(row: &Row) -> Result<ServerRecord, StoreError> {
    let auth_mode_raw: String = row.get(3)?;
    let auth_mode =
        AuthMode::parse(&auth_mode_raw).ok_or(StoreError::InvalidValue { column: 3 })?;

    Ok(ServerRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        base_url: row.get(2)?,
        auth_mode,
        username: row.get(4)?,
        token_set: row.get(5)?,
        pinned_cert_sha256: row.get(6)?,
        pinned_cert_subject: row.get(7)?,
        pinned_cert_at: row.get(8)?,
        note: row.get(9)?,
    })
}

fn parse_recent_job(row: &Row) -> Result<RecentJobRecord, StoreError> {
    let kind_raw: String = row.get(3)?;

    Ok(RecentJobRecord {
        server_id: row.get(0)?,
        job_path: row.get(1)?,
        display_name: row.get(2)?,
        kind: JobKind::parse(&kind_raw),
        last_seen_at: row.get(4)?,
    })
}
