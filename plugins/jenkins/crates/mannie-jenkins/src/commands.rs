//! IPC command and channel specifications and handlers for the Jenkins plugin
//! (ADR-0034, decision 8; ADR-0084).

use futures_util::{StreamExt as _, stream};
use mannie_plugin_sdk::ipc::{ChannelSpec, CommandSpec, Handlers, Interface, PluginStream};
use tokio::sync::watch;

use crate::api::MAX_LOG_CHUNK_BYTES;
use crate::model::{
    AddServer, BuildDetail, BuildLogChunk, BuildLogUpdate, CancelQueueItemInput, CertificateInfo,
    FollowBuildLogInput, GetBuildInput, GetJobInput, GetQueueItemInput, JenkinsError, JobDetail,
    JobSummary, ListJobsInput, MAX_NAME_CHARS, MAX_NOTE_CHARS, MAX_URL_CHARS, MAX_USERNAME_CHARS,
    PinCertificate, QueueItemDetail, ReadBuildLogInput, ServerListUpdate, ServerRef, ServerState,
    ServerView, StopBuildInput, TestConnectionResult, TriggerBuildInput, TriggerBuildResult,
    UpdateServer,
};
use crate::state::JenkinsManager;

/// Lists registered Jenkins servers.
#[derive(Debug)]
pub struct ListServersCommand;
impl CommandSpec for ListServersCommand {
    const NAME: &'static str = "list_servers";
    const DOCS: &'static str = "Lists all registered Jenkins servers without secrets.";
    type Input = ();
    type Output = Vec<ServerView>;
    type Error = JenkinsError;
}

/// Adds a Jenkins server and stores its API token in the OS credential store.
#[derive(Debug)]
pub struct AddServerCommand;
impl CommandSpec for AddServerCommand {
    const NAME: &'static str = "add_server";
    const DOCS: &'static str = "Registers a Jenkins server and stores its API token (when using API token auth) in the OS credential store.";
    type Input = AddServer;
    type Output = ServerView;
    type Error = JenkinsError;
}

/// Updates a registered Jenkins server.
#[derive(Debug)]
pub struct UpdateServerCommand;
impl CommandSpec for UpdateServerCommand {
    const NAME: &'static str = "update_server";
    const DOCS: &'static str = "Updates a registered Jenkins server. Changing scheme, host or port clears its pinned certificate.";
    type Input = UpdateServer;
    type Output = ServerView;
    type Error = JenkinsError;
}

/// Removes a registered Jenkins server and deletes its stored API token.
#[derive(Debug)]
pub struct RemoveServerCommand;
impl CommandSpec for RemoveServerCommand {
    const NAME: &'static str = "remove_server";
    const DOCS: &'static str =
        "Removes a Jenkins server, deletes its stored API token and erases its database rows.";
    type Input = ServerRef;
    type Output = ();
    type Error = JenkinsError;
}

/// Inspects an HTTPS server's leaf TLS certificate without sending credentials.
#[derive(Debug)]
pub struct InspectCertificateCommand;
impl CommandSpec for InspectCertificateCommand {
    const NAME: &'static str = "inspect_certificate";
    const DOCS: &'static str = "Inspects a Jenkins server's presented leaf TLS certificate over a TLS-only handshake without sending credentials.";
    type Input = ServerRef;
    type Output = CertificateInfo;
    type Error = JenkinsError;
}

/// Pins a verified leaf certificate SHA-256 fingerprint on an HTTPS server.
#[derive(Debug)]
pub struct PinCertificateCommand;
impl CommandSpec for PinCertificateCommand {
    const NAME: &'static str = "pin_certificate";
    const DOCS: &'static str = "Pins a Jenkins server's leaf certificate SHA-256 fingerprint after verifying it matches a live TLS handshake.";
    type Input = PinCertificate;
    type Output = ServerView;
    type Error = JenkinsError;
}

/// Clears a server's pinned certificate, returning to OS trust verification.
#[derive(Debug)]
pub struct ClearCertificatePinCommand;
impl CommandSpec for ClearCertificatePinCommand {
    const NAME: &'static str = "clear_certificate_pin";
    const DOCS: &'static str = "Clears a server's pinned leaf certificate so connections verify against the system trust store.";
    type Input = ServerRef;
    type Output = ServerView;
    type Error = JenkinsError;
}

/// Tests TLS trust, authentication and top-level job visibility for a server.
#[derive(Debug)]
pub struct TestConnectionCommand;
impl CommandSpec for TestConnectionCommand {
    const NAME: &'static str = "test_connection";
    const DOCS: &'static str = "Tests TLS trust, authentication and top-level job visibility for a registered Jenkins server.";
    type Input = ServerRef;
    type Output = TestConnectionResult;
    type Error = JenkinsError;
}

/// Lists jobs and folders at the root of a server or inside a folder path.
#[derive(Debug)]
pub struct ListJobsCommand;
impl CommandSpec for ListJobsCommand {
    const NAME: &'static str = "list_jobs";
    const DOCS: &'static str =
        "Lists jobs and folders at the server root or inside a folder or multibranch project.";
    type Input = ListJobsInput;
    type Output = Vec<JobSummary>;
    type Error = JenkinsError;
}

/// Fetches detailed job metadata, parameters and build history.
#[derive(Debug)]
pub struct GetJobCommand;
impl CommandSpec for GetJobCommand {
    const NAME: &'static str = "get_job";
    const DOCS: &'static str =
        "Fetches job metadata, parameter definitions, recent build history and child jobs.";
    type Input = GetJobInput;
    type Output = JobDetail;
    type Error = JenkinsError;
}

/// Fetches detailed metadata and recorded parameters of one build.
#[derive(Debug)]
pub struct GetBuildCommand;
impl CommandSpec for GetBuildCommand {
    const NAME: &'static str = "get_build";
    const DOCS: &'static str =
        "Fetches detailed status, trigger causes and sanitized parameters of one Jenkins build.";
    type Input = GetBuildInput;
    type Output = BuildDetail;
    type Error = JenkinsError;
}

/// Fetches status of one Jenkins build queue item.
#[derive(Debug)]
pub struct GetQueueItemCommand;
impl CommandSpec for GetQueueItemCommand {
    const NAME: &'static str = "get_queue_item";
    const DOCS: &'static str = "Fetches status of one Jenkins build queue item.";
    type Input = GetQueueItemInput;
    type Output = QueueItemDetail;
    type Error = JenkinsError;
}

/// Reads a bounded progressive console output chunk from a build.
#[derive(Debug)]
pub struct ReadBuildLogCommand;
impl CommandSpec for ReadBuildLogCommand {
    const NAME: &'static str = "read_build_log";
    const DOCS: &'static str =
        "Reads progressive console text for a build starting at a byte offset.";
    type Input = ReadBuildLogInput;
    type Output = BuildLogChunk;
    type Error = JenkinsError;
}

/// Triggers a build (with optional typed regular and secret parameters) from the UI.
#[derive(Debug)]
pub struct TriggerBuildCommand;
impl CommandSpec for TriggerBuildCommand {
    const NAME: &'static str = "trigger_build";
    const DOCS: &'static str = "Triggers a Jenkins build (with optional regular and secret parameters) on the owner's action.";
    type Input = TriggerBuildInput;
    type Output = TriggerBuildResult;
    type Error = JenkinsError;
}

/// Stops a running Jenkins build from the UI.
#[derive(Debug)]
pub struct StopBuildCommand;
impl CommandSpec for StopBuildCommand {
    const NAME: &'static str = "stop_build";
    const DOCS: &'static str = "Stops a running Jenkins build on the owner's action.";
    type Input = StopBuildInput;
    type Output = ();
    type Error = JenkinsError;
}

/// Cancels a queued Jenkins build item from the UI after verifying job ownership.
#[derive(Debug)]
pub struct CancelQueueItemCommand;
impl CommandSpec for CancelQueueItemCommand {
    const NAME: &'static str = "cancel_queue_item";
    const DOCS: &'static str =
        "Cancels a queued Jenkins build item on the owner's action after verifying job ownership.";
    type Input = CancelQueueItemInput;
    type Output = ();
    type Error = JenkinsError;
}

/// Streams registered Jenkins servers to the activity sidebar and Settings.
#[derive(Debug)]
pub struct FollowServersChannel;
impl ChannelSpec for FollowServersChannel {
    const NAME: &'static str = "follow_servers";
    const DOCS: &'static str = "Streams registered Jenkins servers as they change.";
    type Input = ();
    type Item = ServerListUpdate;
    type Error = JenkinsError;
}

/// Streams progressive console log output and status updates for a build.
#[derive(Debug)]
pub struct FollowBuildLogChannel;
impl ChannelSpec for FollowBuildLogChannel {
    const NAME: &'static str = "follow_build_log";
    const DOCS: &'static str =
        "Streams progressive console output chunks and build status updates for one build.";
    type Input = FollowBuildLogInput;
    type Item = BuildLogUpdate;
    type Error = JenkinsError;
}

/// Declares the plugin's full IPC interface for binding generation and grants.
pub fn interface() -> Interface {
    Interface::new()
        .command::<ListServersCommand>()
        .command::<AddServerCommand>()
        .command::<UpdateServerCommand>()
        .command::<RemoveServerCommand>()
        .command::<InspectCertificateCommand>()
        .command::<PinCertificateCommand>()
        .command::<ClearCertificatePinCommand>()
        .command::<TestConnectionCommand>()
        .command::<ListJobsCommand>()
        .command::<GetJobCommand>()
        .command::<GetBuildCommand>()
        .command::<GetQueueItemCommand>()
        .command::<ReadBuildLogCommand>()
        .command::<TriggerBuildCommand>()
        .command::<StopBuildCommand>()
        .command::<CancelQueueItemCommand>()
        .channel::<FollowServersChannel>()
        .channel::<FollowBuildLogChannel>()
        .constant(
            "MAX_NAME_CHARS",
            "Maximum characters of a Jenkins server display name.",
            u32::try_from(MAX_NAME_CHARS).unwrap_or(u32::MAX),
        )
        .constant(
            "MAX_URL_CHARS",
            "Maximum characters of a Jenkins server base URL.",
            u32::try_from(MAX_URL_CHARS).unwrap_or(u32::MAX),
        )
        .constant(
            "MAX_USERNAME_CHARS",
            "Maximum characters of a Jenkins username.",
            u32::try_from(MAX_USERNAME_CHARS).unwrap_or(u32::MAX),
        )
        .constant(
            "MAX_NOTE_CHARS",
            "Maximum characters of a Jenkins server owner note.",
            u32::try_from(MAX_NOTE_CHARS).unwrap_or(u32::MAX),
        )
}

/// Binds IPC handlers to a running `JenkinsManager`.
pub(crate) fn handlers(manager: &JenkinsManager) -> Handlers {
    let handlers = register_server_handlers(Handlers::new(), manager);
    let handlers = register_build_handlers(handlers, manager);
    register_channel_handlers(handlers, manager)
}

fn register_server_handlers(handlers: Handlers, manager: &JenkinsManager) -> Handlers {
    let m_list = manager.clone();
    let m_add = manager.clone();
    let m_update = manager.clone();
    let m_remove = manager.clone();
    let m_inspect = manager.clone();
    let m_pin = manager.clone();
    let m_clear_pin = manager.clone();
    let m_test = manager.clone();

    handlers
        .command::<ListServersCommand, _, _>(move |()| {
            let mgr = m_list.clone();
            async move {
                let views: Vec<ServerView> = mgr.states().iter().map(ServerState::view).collect();
                Ok::<_, JenkinsError>(views)
            }
        })
        .command::<AddServerCommand, _, _>(move |input: AddServer| {
            let mgr = m_add.clone();
            async move { mgr.add_server(input).await.map(|state| state.view()) }
        })
        .command::<UpdateServerCommand, _, _>(move |input: UpdateServer| {
            let mgr = m_update.clone();
            async move { mgr.update_server(input).await.map(|state| state.view()) }
        })
        .command::<RemoveServerCommand, _, _>(move |input: ServerRef| {
            let mgr = m_remove.clone();
            async move { mgr.remove_server(&input.server_id).await }
        })
        .command::<InspectCertificateCommand, _, _>(move |input: ServerRef| {
            let mgr = m_inspect.clone();
            async move { mgr.inspect_certificate(&input.server_id).await }
        })
        .command::<PinCertificateCommand, _, _>(move |input: PinCertificate| {
            let mgr = m_pin.clone();
            async move { mgr.pin_certificate(input).await.map(|state| state.view()) }
        })
        .command::<ClearCertificatePinCommand, _, _>(move |input: ServerRef| {
            let mgr = m_clear_pin.clone();
            async move {
                mgr.clear_certificate_pin(&input.server_id)
                    .await
                    .map(|state| state.view())
            }
        })
        .command::<TestConnectionCommand, _, _>(move |input: ServerRef| {
            let mgr = m_test.clone();
            async move { mgr.test_connection(&input.server_id).await }
        })
}

fn register_build_handlers(handlers: Handlers, manager: &JenkinsManager) -> Handlers {
    let m_list_jobs = manager.clone();
    let m_get_job = manager.clone();
    let m_get_build = manager.clone();
    let m_get_queue = manager.clone();
    let m_read_log = manager.clone();
    let m_trigger = manager.clone();
    let m_stop = manager.clone();
    let m_cancel_queue = manager.clone();

    handlers
        .command::<ListJobsCommand, _, _>(move |input: ListJobsInput| {
            let mgr = m_list_jobs.clone();
            async move {
                mgr.list_jobs(&input.server_id, input.folder_path.as_deref())
                    .await
            }
        })
        .command::<GetJobCommand, _, _>(move |input: GetJobInput| {
            let mgr = m_get_job.clone();
            async move {
                mgr.get_job(
                    &input.server_id,
                    &input.job_path,
                    input.builds_limit.unwrap_or(25),
                )
                .await
            }
        })
        .command::<GetBuildCommand, _, _>(move |input: GetBuildInput| {
            let mgr = m_get_build.clone();
            async move {
                mgr.get_build(&input.server_id, &input.job_path, &input.build)
                    .await
            }
        })
        .command::<GetQueueItemCommand, _, _>(move |input: GetQueueItemInput| {
            let mgr = m_get_queue.clone();
            async move { mgr.get_queue_item(&input.server_id, input.queue_id).await }
        })
        .command::<ReadBuildLogCommand, _, _>(move |input: ReadBuildLogInput| {
            let mgr = m_read_log.clone();
            async move {
                mgr.read_build_log(
                    &input.server_id,
                    &input.job_path,
                    &input.build,
                    input.start_offset,
                    MAX_LOG_CHUNK_BYTES,
                )
                .await
            }
        })
        .command::<TriggerBuildCommand, _, _>(move |input: TriggerBuildInput| {
            let mgr = m_trigger.clone();
            async move { mgr.trigger_build_for_owner(input).await }
        })
        .command::<StopBuildCommand, _, _>(move |input: StopBuildInput| {
            let mgr = m_stop.clone();
            async move {
                let server = mgr.server_by_id(&input.server_id)?;

                match mgr
                    .stop_build(&server, &input.job_path, input.build_number, input.mode)
                    .await?
                {
                    crate::api::PostOutcome::Confirmed(()) => Ok(()),
                    crate::api::PostOutcome::Uncertain(error) => Err(error),
                }
            }
        })
        .command::<CancelQueueItemCommand, _, _>(move |input: CancelQueueItemInput| {
            let mgr = m_cancel_queue.clone();
            async move {
                let server = mgr.server_by_id(&input.server_id)?;

                match mgr
                    .cancel_queue_item(&server, &input.job_path, input.queue_id)
                    .await?
                {
                    crate::api::PostOutcome::Confirmed(()) => Ok(()),
                    crate::api::PostOutcome::Uncertain(error) => Err(error),
                }
            }
        })
}

fn register_channel_handlers(handlers: Handlers, manager: &JenkinsManager) -> Handlers {
    let m_follow_servers = manager.clone();
    let m_follow_log = manager.clone();

    handlers
        .channel::<FollowServersChannel, _, _>(move |()| {
            std::future::ready(Ok::<_, JenkinsError>(server_list_stream(
                m_follow_servers.follow_servers(),
            )))
        })
        .channel::<FollowBuildLogChannel, _, _>(move |input: FollowBuildLogInput| {
            let mgr = m_follow_log.clone();
            async move { mgr.follow_build_log(input).await }
        })
}

fn server_list_stream(rx: watch::Receiver<Vec<ServerState>>) -> PluginStream<ServerListUpdate> {
    stream::unfold((rx, true), |(mut rx, first)| async move {
        if !first && rx.changed().await.is_err() {
            return None;
        }

        let servers = rx
            .borrow_and_update()
            .iter()
            .map(ServerState::view)
            .collect();
        Some((ServerListUpdate::Servers { servers }, (rx, false)))
    })
    .boxed()
}
