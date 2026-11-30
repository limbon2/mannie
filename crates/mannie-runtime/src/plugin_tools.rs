//! The plugins' tools in the core's tool loop (ADR-0034, decision 6): the
//! check of their names and schemas when their plugin starts, the agents
//! that a tool's selector offers it to, and the adapter through which the
//! core runs the SDK's tool as one of its own. The adapter goes through the
//! same lifecycle as the core's tools (ADR-0013): the call is prepared, the
//! policy decides on its accesses, the call is journaled, and only then does
//! it execute, until it ends or the owner stops the reply.
//!
//! A tool with side effects returns the accesses on which the policy
//! decides, such as a command on a remote host (ADR-0036), a path or a run
//! of an installed program (ADR-0038); a tool that reads the owner's files
//! returns its reads. The adapter turns them into the core's accesses with
//! the plugin's ID, adds the path that the core found and the arguments that
//! the manifest fixes to a program's run, so a plugin never speaks for
//! another, and refuses what breaks the SDK's rules before anything runs.
//!
//! The adapter also decides where a tool is offered, from its offering and
//! the conversation's workspace or attachments, passes a tool offered where
//! its plugin's attachments are their keys (ADR-0052), and keeps the data
//! and the failure code of a result for the call's card, which the model
//! never reads (ADR-0039).
//!
//! A call whose authorized accesses hold a remote command in the background
//! gets a ticket in its execution, which lets it hand the core that one
//! command while it executes (ADR-0041, decision 11).
//!
//! A statement on a registered database names the database by its key. The
//! adapter takes the database's name and identity from the registry, reads
//! the statement's class from SQLite itself, refuses a write to a database
//! that the owner marked read-only, and gives a call whose accesses hold
//! writes a ticket, through which the service writes exactly those
//! statements (ADR-0056, decisions 5 and 6).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use mannie_plugin_sdk::contributions::{Contributions, ExtensionPoint};
use mannie_plugin_sdk::host::{
    ContributionRefusal, ID_NOT_OWNED, ID_TAKEN, INVALID_NAME, RESERVED_ARGUMENT,
};
use mannie_plugin_sdk::ids::{FeatureId, PluginId, owned_by};
use mannie_plugin_sdk::points::executors::Executors;
use mannie_plugin_sdk::points::tool_sources::{MAX_SOURCE_TOOLS, check_published};
use mannie_plugin_sdk::points::tools::{
    AgentSelector, BrowserAccess, BrowserAction, BrowserAuthorization, BrowserControlAccess,
    DatabaseAccess, ExternalToolAccess, JenkinsJobAccess, MAX_FAILURE_CODE_CHARS,
    MAX_TOOL_ARCHIVE_BYTES, MAX_TOOL_ARCHIVES, MAX_TOOL_DATA_BYTES, NetworkRequestAccess,
    PathAccess, PluginTool, ProgramAccess, ProxmoxVmAccess, RemoteCommandAccess,
    TerminalCommandAccess, Tool as SdkTool, ToolAccess, ToolArchive, ToolCall, ToolEffect,
    ToolExecution, ToolOffering, ToolSpec, Tools, is_tool_name,
};
use mannie_plugin_sdk::services::sqlite_files::{SqliteFilesError, Statement, WorkerDatabase};
use mannie_plugin_sdk::services::terminals::{ExpectedHost, TerminalHostRef};
use mannie_store::dbfiles::{self, EngineError, RegistryError};
use mannie_tools::{
    ArchivedOutput, Availability, BrowserContinuation, Done, Execution, FolderError,
    PermissionClass, PrepareError, Prepared, Tool, ToolContext, ToolRegistry, plugin_path_access,
    stopped, takes_activity, workspace_folder,
};
use mannie_types::ceiling::CeilingMode;
use mannie_types::context::Attachment;
use mannie_types::ids::{ArchiveId, DatabaseKey};
use mannie_types::tools::{
    Access, AccessMode, DatabaseHome, MAX_ARGUMENTS_BYTES, MAX_EFFECT_ITEMS,
    MAX_VIEW_PARAMETER_CHARS, MAX_VIEW_PARAMETERS, ProgramEffect, StatementClass, TerminalHost,
    ToolFailure, ToolHint, ToolOutcome, ToolServerEndpoint, looks_like_secret,
};
use tokio::sync::mpsc;
use url::Url;

use crate::Runtime;
use crate::agents::{AgentDefinition, Requester};
use crate::attachments;
use crate::plans::SAVE_PLAN;
use crate::plugins::Snapshot;
use crate::questions::ASK_OWNER;
use crate::self_management::SELF_MANAGEMENT_TOOLS;
use crate::sqlite_files::{
    checked_worker_database, engine_error, engine_values, parameters_digest,
};
use crate::tasks::TASK_TOOLS;
use crate::texts;

/// The most accesses that one call of a plugin's tool may return.
const MAX_ACCESSES: usize = 16;

/// The most characters of a remote host's key, its name, its endpoint and
/// its identity, and of an archive's name.
const MAX_TARGET_CHARS: usize = 128;
const MAX_LABEL_CHARS: usize = 128;
const MAX_ENDPOINT_CHARS: usize = 512;
const MAX_IDENTITY_CHARS: usize = 512;
const MAX_ARCHIVE_NAME_CHARS: usize = 64;

/// The most characters of the state that a plugin read of a path.
const MAX_STATE_CHARS: usize = 1024;

/// The most bytes of a command that a plugin's tool types into a terminal,
/// and the most characters of a shell's name (ADR-0053).
const MAX_TERMINAL_COMMAND_BYTES: usize = 16 * 1024;
const MAX_SHELL_NAME_CHARS: usize = 64;

/// The most arguments of a run of an installed program, and their most bytes
/// in all, which the longest command line of Windows holds.
const MAX_PROGRAM_ARGUMENTS: usize = 256;
const MAX_PROGRAM_ARGUMENT_BYTES: usize = 32 * 1024;

/// The most effects of one run, and the most characters of an effect's
/// texts, such as a hook's source or a discarded file.
const MAX_EFFECTS: usize = 32;
const MAX_EFFECT_TEXT_CHARS: usize = 1024;

/// The most characters of a tool server's tool name and of a tool's title,
/// and of a server's program and the bytes of its URL.
const MAX_EXTERNAL_TOOL_CHARS: usize = 128;
const MAX_EXTERNAL_TITLE_CHARS: usize = 256;
const MAX_SERVER_PROGRAM_CHARS: usize = 1024;
const MAX_SERVER_URL_BYTES: usize = 8 * 1024;

/// The limits of a network request access's protocol, method and canonical
/// origin (ADR-0075, decision 2).
const MAX_PROTOCOL_CHARS: usize = 32;
const MAX_METHOD_CHARS: usize = 32;
const MAX_ORIGIN_BYTES: usize = 512;

/// The limits of a Proxmox VM access's node name and action identifier
/// (ADR-0080, decision 5).
const MAX_PROXMOX_NODE_CHARS: usize = 64;
const MAX_PROXMOX_ACTION_CHARS: usize = 32;

/// The most characters of the entry whose presence offers a tool.
const MAX_MARKER_CHARS: usize = 64;

/// How many folders, the workspace included, the search for a marker
/// climbs. A repository's root is rarely farther above a project's folder.
const MAX_MARKER_DEPTH: usize = 32;

/// The failure code that stands in for a code that breaks the SDK's rules,
/// so the call's card still shows that the call failed.
const FAILED: &str = "failed";

/// A plugin's tool that a run is offered, with the start of its plugin that
/// offered it, so a call runs only while that start is on (ADR-0030,
/// decision 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfferedPluginTool {
    /// The tool's name.
    pub(crate) name: String,
    /// The plugin's ID.
    pub(crate) plugin: String,
    /// The plugin's feature whose start offered the tool, or `None` for a
    /// tool of the plugin itself (ADR-0055, decision 6).
    pub(crate) feature: Option<String>,
    /// The generation of the start of the plugin or of its feature.
    pub(crate) generation: u64,
    /// Whether a source of the plugin published the tool while the plugin
    /// ran (ADR-0043, decision 2), so a run that has no room for every tool
    /// leaves it out first.
    pub(crate) published: bool,
}

impl OfferedPluginTool {
    /// The key of the tool's contributor, which the executions of the
    /// plugin's tools are counted by: the plugin's ID, or the plugin's ID, a
    /// slash and the feature's ID.
    pub(crate) fn contributor_key(&self) -> String {
        match &self.feature {
            None => self.plugin.clone(),
            Some(feature) => format!("{}/{feature}", self.plugin),
        }
    }
}

/// The plugins' tools of a snapshot that runs of `agent` are offered, those
/// whose selectors name the agent, each with the adapter that the tool loop
/// runs: the static tools first, then the tools that the plugins' sources
/// published. A published tool whose name another tool took since the core
/// kept it, such as a static tool of a plugin that started later, gives way
/// (ADR-0043, decision 2). The adapters find the installed programs of
/// `runtime`.
pub(crate) fn offered_tools(
    snapshot: &Snapshot,
    agent: &AgentDefinition,
    runtime: &Runtime,
) -> Vec<(OfferedPluginTool, Arc<dyn Tool>)> {
    let mut offered = Vec::new();
    let desktop = runtime.machine().assigned_agent.is_none();
    let can_offer =
        |entry: &PluginTool| (desktop || !browser_effect(entry.effect)) && offers(entry, agent);

    for registered in snapshot.items::<Tools>() {
        let enabled = agent.gets_plugin(registered.plugin.as_str());

        if enabled && can_offer(&registered.entry) {
            offered.push(adapted(
                registered.plugin.as_str(),
                registered.feature.as_ref().map(FeatureId::as_str),
                registered.generation,
                &registered.entry,
                false,
                runtime,
            ));
        }
    }
    let fixed = fixed_names(&runtime.inner.tools.registry, snapshot);
    let mut seen: HashSet<&str> = HashSet::new();

    for set in snapshot.published() {
        for tool in set.tools.iter() {
            let name = tool.spec.name.as_str();

            if fixed.contains(name) || !seen.insert(name) {
                continue;
            }

            let enabled = agent.gets_plugin(set.plugin.as_str());

            if enabled && can_offer(tool) {
                offered.push(adapted(
                    set.plugin.as_str(),
                    set.feature.as_ref().map(FeatureId::as_str),
                    set.generation,
                    tool,
                    true,
                    runtime,
                ));
            }
        }
    }
    offered
}

/// A plugin's tool as a run is offered it, with the adapter that the tool
/// loop runs.
fn adapted(
    plugin: &str,
    feature: Option<&str>,
    generation: u64,
    entry: &PluginTool,
    published: bool,
    runtime: &Runtime,
) -> (OfferedPluginTool, Arc<dyn Tool>) {
    let offered = OfferedPluginTool {
        name: entry.spec.name.clone(),
        plugin: plugin.to_owned(),
        feature: feature.map(str::to_owned),
        generation,
        published,
    };
    let adapter: Arc<dyn Tool> = Arc::new(PluginToolAdapter {
        plugin: plugin.to_owned(),
        feature: feature.map(str::to_owned),
        tool: Arc::clone(&entry.tool),
        spec: entry.spec.clone(),
        effect: entry.effect,
        offering: entry.offering.clone(),
        markers: Mutex::new(HashMap::new()),
        runtime: runtime.clone(),
    });
    (offered, adapter)
}

/// The names that a published tool gives way to: the core's tools, the task
/// tools, `ask_owner`, the tools that the executors offer now, and the plugins'
/// static tools.
fn fixed_names(registry: &ToolRegistry, snapshot: &Snapshot) -> HashSet<String> {
    let core = registry.tools().iter().map(|tool| tool.name().to_owned());
    let tasks = TASK_TOOLS
        .iter()
        .chain([&ASK_OWNER, &SAVE_PLAN])
        .chain(SELF_MANAGEMENT_TOOLS.iter())
        .map(|name| (*name).to_owned());
    let executors = snapshot
        .items::<Executors>()
        .iter()
        .filter_map(|registered| registered.entry.tool())
        .map(|spec| spec.name);
    let statics = snapshot
        .items::<Tools>()
        .iter()
        .map(|registered| registered.entry.spec.name.clone());
    core.chain(tasks).chain(executors).chain(statics).collect()
}

/// The tools of a set that the source `source` of `plugin` published that
/// the core keeps (ADR-0043, decision 2): each keeps the SDK's rules for a
/// published tool, offers itself where a marker lies only by the name of one
/// entry, and has a name that no fixed tool, tool of another source or
/// earlier tool of the set has; a source keeps at most [`MAX_SOURCE_TOOLS`].
/// The rest are left out, which the log records.
pub(crate) fn kept_published(
    registry: &ToolRegistry,
    snapshot: &Snapshot,
    plugin: &PluginId,
    source: &str,
    tools: Vec<PluginTool>,
) -> Vec<PluginTool> {
    let mut taken = fixed_names(registry, snapshot);

    for set in snapshot.published() {
        let different_source = set.plugin != *plugin || set.source != source;

        if different_source {
            taken.extend(set.tools.iter().map(|tool| tool.spec.name.clone()));
        }
    }
    let mut kept: Vec<PluginTool> = Vec::new();

    for tool in tools {
        let name = tool.spec.name.clone();
        let marker_breaks = matches!(
            &tool.offering,
            ToolOffering::WhereWorkspaceHolds(marker) if !is_valid_marker(marker)
        );
        let reason = if let Err(refusal) = check_published(plugin, &tool.spec) {
            Some(refusal.to_string())
        } else if marker_breaks {
            Some("its marker is not the name of one entry".to_owned())
        } else if !offering_is_owned(plugin.as_str(), &tool.offering) {
            Some("it is offered where another plugin's attachments are".to_owned())
        } else if taken.contains(&name) {
            Some("another tool has its name".to_owned())
        } else if kept.len() >= MAX_SOURCE_TOOLS {
            Some(format!("the source keeps {MAX_SOURCE_TOOLS} tools already"))
        } else {
            None
        };

        if let Some(reason) = reason {
            tracing::warn!(
                plugin = %plugin,
                source,
                tool = %name,
                reason,
                "left out a tool that a plugin's source published"
            );
        } else {
            taken.insert(name);
            kept.push(tool);
        }
    }
    kept
}

/// Whether a plugin's tool is offered to the runs of `agent`: its selector
/// names the agent, and a tool with side effects never reaches an agent that
/// only reads, whatever the selector says.
fn offers(entry: &PluginTool, agent: &AgentDefinition) -> bool {
    let browser = browser_effect(entry.effect);
    let acts = entry.effect == ToolEffect::SideEffects || browser;
    let owner = agent.requester == Requester::Owner;
    offered_to(&entry.offered_to, agent) && !(agent.read_only && acts) && (!browser || owner)
}

fn browser_effect(effect: ToolEffect) -> bool {
    matches!(
        effect,
        ToolEffect::ReadsBrowser | ToolEffect::BrowserActions
    )
}

/// Whether a tool's selector offers it to the runs of `agent`.
pub(crate) fn offered_to(selector: &AgentSelector, agent: &AgentDefinition) -> bool {
    match selector {
        AgentSelector::Conversations => agent.requester == Requester::Owner,
        AgentSelector::ChildAgents => agent.requester == Requester::Agent,
        AgentSelector::Every => true,
        // A custom agent is offered what its base is (ADR-0059, decision 3).
        AgentSelector::Agents(names) => names.iter().any(|name| name == agent.base),
    }
}

impl Runtime {
    /// Refuses a plugin's tools whose names the core, its task tools,
    /// another plugin or an executor has, the registered executors and the
    /// plugin's own (the rule `Global`), and the tools that
    /// [`check_plugin_tools`] refuses for their names and schemas.
    pub(crate) fn check_tools(
        &self,
        snapshot: &Snapshot,
        plugin: &PluginId,
        contributions: &Contributions,
    ) -> Result<(), ContributionRefusal> {
        let plugin_tools: Vec<&str> = snapshot
            .items::<Tools>()
            .iter()
            .map(|registered| registered.entry.spec.name.as_str())
            .collect();
        // An executor's tool joins the task tools of a run, so a plugin's
        // tool of its name would give the model two definitions of one name.
        // An executor that offers no tool now may offer one later, which the
        // run's setup checks again.
        let executor_tools: Vec<String> = snapshot
            .items::<Executors>()
            .iter()
            .map(|registered| &registered.entry)
            .chain(contributions.entries::<Executors>())
            .filter_map(|executor| executor.tool())
            .map(|spec| spec.name)
            .collect();
        let executor_tools: Vec<&str> = executor_tools.iter().map(String::as_str).collect();
        check_plugin_tools(
            &self.inner.tools.registry,
            plugin.as_str(),
            &plugin_tools,
            &executor_tools,
            contributions.entries::<Tools>(),
        )
    }
}

/// Refuses a plugin's tools before any of them is registered: a name that is
/// not lower-case snake case of at most 64 characters, a name of the core's
/// tools or task tools, of `plugin_tools` (the tools of the plugins that are
/// on), of `executor_tools` (the tools that the executors offer, the
/// plugin's own executor included) or of another of the plugin's own tools
/// (the rule `Global`), a schema with the argument that every call carries
/// for the owner, which the registry refuses for the core's tools, a marker
/// that is not one entry's name, and an offering where the attachments of a
/// context provider that `plugin` does not own are (ADR-0052).
pub(crate) fn check_plugin_tools<'a>(
    registry: &ToolRegistry,
    plugin: &str,
    plugin_tools: &[&str],
    executor_tools: &[&str],
    tools: impl IntoIterator<Item = &'a PluginTool>,
) -> Result<(), ContributionRefusal> {
    let mut names: Vec<&str> = Vec::new();

    for entry in tools {
        let name = entry.spec.name.as_str();

        if !is_tool_name(name) {
            return Err(ContributionRefusal::new(
                Tools::NAME,
                INVALID_NAME,
                format!(
                    "the tool name {name:?} is not lower-case snake case of at most 64 characters"
                ),
            ));
        }

        let taken = registry.get(name).is_some()
            || TASK_TOOLS.contains(&name)
            || name == ASK_OWNER
            || name == SAVE_PLAN
            || SELF_MANAGEMENT_TOOLS.contains(&name)
            || plugin_tools.contains(&name)
            || executor_tools.contains(&name)
            || names.contains(&name);

        if taken {
            return Err(ContributionRefusal::new(
                Tools::NAME,
                ID_TAKEN,
                format!("a tool named {name} is registered already"),
            ));
        }
        if takes_activity(&entry.spec.parameters) {
            return Err(ContributionRefusal::new(
                Tools::NAME,
                RESERVED_ARGUMENT,
                format!(
                    "the tool {name} has an argument named activity, which every call carries for the owner"
                ),
            ));
        }
        if let ToolOffering::WhereWorkspaceHolds(marker) = &entry.offering
            && !is_valid_marker(marker)
        {
            return Err(ContributionRefusal::new(
                Tools::NAME,
                INVALID_NAME,
                format!(
                    "the tool {name} is offered where the workspace holds {marker:?}, which is not the name of one entry"
                ),
            ));
        }
        if let ToolOffering::WhereAttached(provider) = &entry.offering
            && !owned_by(plugin, provider)
        {
            return Err(ContributionRefusal::new(
                Tools::NAME,
                ID_NOT_OWNED,
                format!(
                    "the tool {name} is offered where the attachments of {provider:?} are, a context provider that the plugin {plugin} does not own"
                ),
            ));
        }

        names.push(name);
    }
    Ok(())
}

/// Whether an offering names only what `plugin` owns: a tool is offered
/// where its own plugin's attachments are, never another's (ADR-0052).
fn offering_is_owned(plugin: &str, offering: &ToolOffering) -> bool {
    match offering {
        ToolOffering::WhereAttached(provider) => owned_by(plugin, provider),
        ToolOffering::Always | ToolOffering::InWorkspace | ToolOffering::WhereWorkspaceHolds(_) => {
            true
        }
    }
}

/// The keys that a call of a tool with `offering` reaches: those of the
/// attachments of its provider, in the order of attaching, or none for a
/// tool offered another way (ADR-0052).
fn reached_keys(offering: &ToolOffering, attachments: &[Attachment]) -> Vec<String> {
    match offering {
        ToolOffering::WhereAttached(provider) => attachments
            .iter()
            .filter(|attachment| attachment.provider == *provider)
            .map(|attachment| attachment.key.clone())
            .collect(),
        ToolOffering::Always | ToolOffering::InWorkspace | ToolOffering::WhereWorkspaceHolds(_) => {
            Vec::new()
        }
    }
}

fn bounded_plain_text(text: &str, max_chars: usize) -> bool {
    let fits = !text.is_empty() && text.chars().count() <= max_chars;

    if !fits {
        return false;
    }

    !text.chars().any(char::is_control)
}

/// Whether a marker names one entry of a folder: 1 to 64 characters without
/// a separator, a colon or a control character, and neither `.` nor `..`, so
/// the search for it never leaves the folders that it climbs.
fn is_valid_marker(marker: &str) -> bool {
    let valid_name = !marker.is_empty()
        && marker.chars().count() <= MAX_MARKER_CHARS
        && marker != "."
        && marker != "..";

    if !valid_name {
        return false;
    }

    !marker
        .chars()
        .any(|character| matches!(character, '/' | '\\' | ':') || character.is_control())
}

/// Whether a tool with `offering` is offered where `availability` says: a
/// conversation's workspace is its project's folder (ADR-0038, decision 2),
/// and its attachments are a child's parent's for a child (ADR-0052).
/// `markers` keeps what a run found for each workspace.
fn is_offered(
    offering: &ToolOffering,
    markers: &Mutex<HashMap<String, bool>>,
    availability: &Availability<'_>,
) -> bool {
    match offering {
        ToolOffering::Always => true,
        ToolOffering::InWorkspace => availability.project.is_some(),
        ToolOffering::WhereAttached(provider) => availability
            .attachments
            .iter()
            .any(|attachment| attachment.provider == *provider),
        ToolOffering::WhereWorkspaceHolds(marker) => {
            let Some(project) = availability.project else {
                return false;
            };
            let mut markers = markers.lock().unwrap_or_else(PoisonError::into_inner);
            *markers
                .entry(project.folder.clone())
                .or_insert_with(|| holds_marker(Path::new(&project.folder), marker))
        }
    }
}

/// Whether `workspace`, or one of the folders above it, holds an entry named
/// `marker`. Links are not followed: a `.git` that is a link counts as
/// present, and nothing outside the folders is read.
fn holds_marker(workspace: &Path, marker: &str) -> bool {
    workspace
        .ancestors()
        .take(MAX_MARKER_DEPTH)
        .any(|folder| std::fs::symlink_metadata(folder.join(marker)).is_ok())
}

/// Whether a failure code keeps the SDK's rules: 1 to 64 lower-case letters
/// and underscores.
fn is_valid_code(code: &str) -> bool {
    let fits = !code.is_empty() && code.chars().count() <= MAX_FAILURE_CODE_CHARS;

    if !fits {
        return false;
    }

    code.chars().all(|character| {
        let underscore = character == '_';
        character.is_ascii_lowercase() || underscore
    })
}

/// An output within `limit` bytes. A longer one is cut at a character and
/// ends with a note that tells the model so.
fn within_limit(mut output: String, limit: usize) -> String {
    if output.len() <= limit {
        return output;
    }

    let note = texts::plugin_output_cut(output.len());
    // The cut output, a line break and the note fit in the limit.
    let end = output.floor_char_boundary(limit.saturating_sub(note.len() + 1));
    output.truncate(end);
    output.push('\n');
    output.push_str(&note);
    output
}

/// A plugin's tool as the core's tool loop runs it.
#[derive(Debug)]
struct PluginToolAdapter {
    /// The plugin's ID, which the call's outcome and accesses name.
    plugin: String,
    /// The plugin's feature that offered the tool, whose background commands
    /// end when the feature goes off.
    feature: Option<String>,
    /// The plugin's tool.
    tool: Arc<dyn SdkTool>,
    /// What the model is told of the tool, as the plugin's entry read it.
    spec: ToolSpec,
    /// What the tool does beyond reading its plugin's own data.
    effect: ToolEffect,
    /// Where the tool is offered.
    offering: ToolOffering,
    /// Whether each workspace holds the offering's marker, as this run found
    /// it. The run asks for every model call, so the file system is asked
    /// once for each workspace.
    markers: Mutex<HashMap<String, bool>>,
    /// The runtime whose installed programs a program access names.
    runtime: Runtime,
}

impl Tool for PluginToolAdapter {
    fn name(&self) -> &str {
        &self.spec.name
    }

    fn description(&self) -> &str {
        &self.spec.description
    }

    fn parameters(&self) -> &serde_json::Value {
        &self.spec.parameters
    }

    fn strict(&self) -> bool {
        self.spec.strict
    }

    /// A tool that reads only its plugin's own data, or the owner's files,
    /// never performs an operation (ADR-0034, decision 6; ADR-0038); a tool
    /// with side effects performs one in every call, which the journal
    /// records (ADR-0036).
    fn class(&self) -> PermissionClass {
        match self.effect {
            ToolEffect::ReadsOwnData
            | ToolEffect::ReadsFiles
            | ToolEffect::ReadsDatabases
            | ToolEffect::ReadsBrowser => PermissionClass::ReadOnly,
            ToolEffect::SideEffects | ToolEffect::BrowserActions => PermissionClass::SideEffects,
        }
    }

    fn has_side_effects(&self, accesses: &[Access]) -> bool {
        match self.effect {
            ToolEffect::BrowserActions => !accesses.is_empty(),
            ToolEffect::ReadsBrowser => accesses.iter().any(Access::changes),
            ToolEffect::SideEffects => true,
            _ => false,
        }
    }

    fn offered(&self, availability: &Availability<'_>) -> bool {
        is_offered(&self.offering, &self.markers, availability)
    }

    fn prepare(
        &self,
        context: ToolContext,
        arguments: String,
    ) -> BoxFuture<'static, Result<Prepared, PrepareError>> {
        let preparing = self.tool.prepare(
            ToolCall::new(arguments, context.conversation_id)
                .with_run(context.run_id.filter(|_| browser_effect(self.effect)))
                .with_workspace(context.workspace)
                .with_attachments(reached_keys(&self.offering, &context.attachments)),
        );
        let plugin = self.plugin.clone();
        let effect = self.effect;
        let limit = context.result_limit;
        let runtime = self.runtime.clone();
        async move {
            let accesses = match preparing.await {
                Ok(accesses) => accesses,
                Err(refusal) => return Err(refused(&plugin, refusal.detail, refusal.code, limit)),
            };
            let programs = resolved_programs(&runtime, &plugin, &accesses).await?;
            let terminals = resolved_terminal_hosts(&runtime, &accesses).await?;
            let databases = resolved_databases(&runtime, &plugin, effect, &accesses, limit).await?;
            // Paths are resolved against the file system, which blocks.
            tokio::task::spawn_blocking(move || {
                core_accesses(&plugin, effect, accesses, &programs, &terminals, &databases)
                    .map(|accesses| Prepared { accesses })
            })
            .await
            .unwrap_or_else(|_join_error| {
                Err(PrepareError::Failed(ToolFailure::IoError {
                    kind: "the preparation of the call was cut off".to_owned(),
                }))
            })
        }
        .boxed()
    }

    fn execute(&self, execution: Execution) -> BoxFuture<'static, Done> {
        let Execution {
            context,
            arguments,
            accesses,
            stop,
            part_id,
            activity,
            decision,
            browser,
            ..
        } = execution;
        let limit = context.result_limit;
        let reserved: Vec<ArchiveId> = (0..MAX_TOOL_ARCHIVES)
            .map(|_| (context.archive_ids)())
            .collect();
        let origin = part_id
            .clone()
            .map(|part| (context.conversation_id.clone(), part));
        let ticket = part_id.and_then(|part_id| {
            self.runtime.issue_background_ticket(
                &self.plugin,
                self.feature.as_deref(),
                &context.conversation_id,
                &part_id,
                activity.as_deref(),
                &accesses,
            )
        });
        let database_ticket = self.runtime.issue_database_ticket(
            &self.plugin,
            self.feature.as_deref(),
            &accesses,
            decision,
            origin,
        );
        let authorized = sdk_accesses(&accesses);
        let browser = browser.and_then(|continuations| {
            issue_browser_ticket(&self.plugin, &context, &authorized, continuations)
        });
        let mut tool_execution = ToolExecution::new(arguments, context.conversation_id)
            .with_authorized(authorized)
            .with_result_limit(u32::try_from(limit).unwrap_or(u32::MAX))
            .with_archive_ids(reserved.clone())
            .with_workspace(context.workspace)
            .with_attachments(reached_keys(&self.offering, &context.attachments));

        if let Some(guard) = &ticket {
            tool_execution = tool_execution.with_background(guard.ticket());
        }
        if let Some(guard) = &database_ticket {
            tool_execution = tool_execution.with_database(guard.ticket());
        }
        if let Some(browser) = browser {
            tool_execution = tool_execution.with_browser(browser);
        }

        let running = self.tool.execute(tool_execution);
        let plugin = self.plugin.clone();
        let side_effects = self.has_side_effects(&accesses);
        async move {
            // The tickets are good while the call executes.
            let _ticket = ticket;
            let _database_ticket = database_ticket;
            tokio::select! {
                // A result that is ready wins over a stop that arrives at the
                // same moment, so an operation that finished keeps its result.
                biased;
                result = running => {
                    let archives = kept_archives(&plugin, &reserved, result.archives);
                    let data = card_data(&plugin, result.data);
                    let failure = result.failure.map(|code| kept_code(&plugin, code));
                    // Only an operation can have taken effect without its
                    // answer; a read that lost its answer just failed.
                    let uncertain = side_effects && result.uncertain;
                    // The run checks and cleans the images when it completes
                    // the call, as it does every tool's (ADR-0044).
                    let images = result.images.into_iter().map(|image| image.data).collect();
                    let cited = attachments::kept_cited(&plugin, result.cited);
                    Done {
                        outcome: ToolOutcome::Plugin {
                            plugin,
                            data,
                            failure,
                            uncertain,
                        },
                        output: within_limit(result.output, limit),
                        archives,
                        images,
                        cited,
                    }
                }
                // The SDK cancels a call by dropping its future (ADR-0034,
                // decision 3), so Stop and Shutdown end the plugin's work
                // here, and the run waits for nothing that may never end. A
                // run makes such a call with side effects uncertain.
                () = stop.stopped() => Done::failed(stopped()),
            }
        }
        .boxed()
    }
}

/// Issues a browser ticket limited to the policy-approved accesses of the live run.
fn issue_browser_ticket(
    plugin: &str,
    context: &ToolContext,
    authorized: &[ToolAccess],
    continuations: mpsc::Sender<BrowserContinuation>,
) -> Option<BrowserAuthorization> {
    let run = context.run_id.clone()?;
    let browser_accesses = authorized
        .iter()
        .filter_map(|access| match access {
            ToolAccess::BrowserAction(access) => Some(access.clone()),
            _ => None,
        })
        .collect();
    let control = authorized.iter().find_map(|access| match access {
        ToolAccess::BrowserControl(access) => Some(access.clone()),
        _ => None,
    });
    Some(BrowserAuthorization::issue(
        plugin.to_owned(),
        context.conversation_id.clone(),
        run,
        browser_accesses,
        control,
        continuations,
    ))
}

/// What the core adds to a run of an installed program: the program's
/// canonical path and the arguments that the plugin's manifest fixes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedProgram {
    path: String,
    fixed: Vec<String>,
}

/// The programs that a call's program accesses name, as the plugin's
/// manifest declares them and the core found them. A program that the
/// manifest does not declare breaks the SDK's rules, and one that the core
/// cannot find fails the call with what the model reads.
async fn resolved_programs(
    runtime: &Runtime,
    plugin: &str,
    accesses: &[ToolAccess],
) -> Result<HashMap<String, ResolvedProgram>, PrepareError> {
    let mut resolved = HashMap::new();

    for access in accesses {
        let ToolAccess::Program(run) = access else {
            continue;
        };

        if resolved.contains_key(&run.name) {
            continue;
        }

        let Some(section) = runtime.inner.programs.declared(plugin, &run.name) else {
            return Err(broken(plugin));
        };
        let not_found = || {
            PrepareError::Failed(ToolFailure::SpawnFailed {
                reason: format!("{} was not found on the PATH", run.name),
            })
        };
        let path = runtime
            .locate_program(&run.name)
            .await
            .map_err(|_not_found| not_found())?;

        let path = path.to_str().ok_or_else(not_found)?.to_owned();
        resolved.insert(
            run.name.clone(),
            ResolvedProgram {
                path,
                fixed: section.fixed,
            },
        );
    }
    Ok(resolved)
}

/// The core's accesses of a call of a plugin's tool, or the failure of a
/// plugin that broke the SDK's rules: a tool that reads its own data returns
/// no access, a tool that reads files returns 1 to 16 reads of paths, a tool
/// with side effects returns 1 to 16 accesses, and every access keeps its
/// limits (ADR-0036, ADR-0038). Nothing runs after such a failure. A path
/// that the core refuses, such as a UNC path, fails the call with the
/// refusal, which the model reads. It resolves paths, so it blocks.
fn core_accesses(
    plugin: &str,
    effect: ToolEffect,
    accesses: Vec<ToolAccess>,
    programs: &HashMap<String, ResolvedProgram>,
    terminals: &ResolvedTerminalHosts,
    databases: &ResolvedDatabases,
) -> Result<Vec<Access>, PrepareError> {
    let fits = match effect {
        ToolEffect::ReadsOwnData => accesses.is_empty(),
        ToolEffect::ReadsFiles => !accesses.is_empty()
            && accesses.len() <= MAX_ACCESSES
            && accesses.iter().all(
                |access| matches!(access, ToolAccess::Path(path) if path.mode == AccessMode::Read),
            ),
        ToolEffect::ReadsDatabases => {
            !accesses.is_empty()
                && accesses.len() <= MAX_ACCESSES
                && accesses
                    .iter()
                    .all(|access| matches!(access, ToolAccess::Database(_)))
        }
        ToolEffect::ReadsBrowser | ToolEffect::BrowserActions => {
            browser_accesses_fit(effect, &accesses)
        }
        ToolEffect::SideEffects => {
            !accesses.is_empty()
                && accesses.len() <= MAX_ACCESSES
                && accesses.iter().all(|access| {
                    !matches!(
                        access,
                        ToolAccess::BrowserAction(_) | ToolAccess::BrowserControl(_)
                    )
                })
        }
    };
    // A call hands the core at most one command in the background, the one
    // that its ticket names.
    let in_background = accesses
        .iter()
        .filter(|access| matches!(access, ToolAccess::RemoteCommand(remote) if remote.background))
        .count();
    let invalid_accesses = !fits || in_background > 1;

    if invalid_accesses {
        return Err(broken(plugin));
    }

    accesses
        .into_iter()
        .map(|access| match access {
            ToolAccess::RemoteCommand(remote) => {
                remote_access(plugin, remote).ok_or_else(|| broken(plugin))
            }
            ToolAccess::Path(path) => path_access(plugin, path),
            ToolAccess::Program(run) => program_access(plugin, run, programs),
            ToolAccess::ExternalTool(external) => {
                external_access(plugin, external).ok_or_else(|| broken(plugin))
            }
            ToolAccess::TerminalCommand(typed) => {
                terminal_access(plugin, typed, terminals).ok_or_else(|| broken(plugin))
            }
            ToolAccess::Database(database) => {
                database_access(plugin, database, databases).ok_or_else(|| broken(plugin))
            }
            ToolAccess::BrowserAction(access) => {
                if !access.is_canonical() {
                    return Err(broken(plugin));
                }

                Ok(Access::from_browser(plugin.to_owned(), access))
            }
            ToolAccess::BrowserControl(access) => {
                if !access.is_canonical() {
                    return Err(broken(plugin));
                }

                Ok(Access::from_browser_control(plugin.to_owned(), access))
            }
            ToolAccess::NetworkRequest(request) => {
                network_request_access(plugin, request).ok_or_else(|| broken(plugin))
            }
            ToolAccess::ProxmoxVm(vm) => {
                proxmox_vm_access(plugin, vm).ok_or_else(|| broken(plugin))
            }
            ToolAccess::JenkinsJob(job) => {
                jenkins_job_access(plugin, job).ok_or_else(|| broken(plugin))
            }
        })
        .collect()
}

fn browser_accesses_fit(effect: ToolEffect, accesses: &[ToolAccess]) -> bool {
    if matches!(accesses, [ToolAccess::BrowserControl(_)]) {
        return true;
    }

    let reads = effect == ToolEffect::ReadsBrowser;

    if accesses.len() > MAX_ACCESSES {
        return false;
    }

    accesses.iter().all(|access| {
        let ToolAccess::BrowserAction(action) = access else {
            return false;
        };

        match action.action {
            BrowserAction::ContinueNavigation => false,
            BrowserAction::Observe => reads,
            BrowserAction::FillCredential => {
                if reads {
                    return false;
                }

                accesses.iter().any(|access| {
                    matches!(access, ToolAccess::BrowserAction(site)
                    if site.action == BrowserAction::Interact
                        && site.origin == action.origin
                        && site.session == action.session
                        && site.revision == action.revision)
                })
            }
            _ => !reads,
        }
    })
}

/// What the core found for a statement of a call's database access: the
/// database's name and identity from the registry, the statement's class
/// from SQLite, and the parameters as an approval shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedDatabase {
    name: String,
    home: DatabaseHome,
    identity: String,
    class: StatementClass,
    parameters: Vec<String>,
    parameters_digest: String,
}

/// The resolved statements of a call's database accesses, by database and
/// statement.
type ResolvedDatabases = HashMap<(DatabaseKey, Statement), ResolvedDatabase>;

/// The result of a call that ends before it runs because of what the core
/// found of a database, with a failure code for the call's card.
fn database_refused(plugin: &str, code: &str, detail: String, limit: usize) -> PrepareError {
    refused(plugin, detail, Some(code.to_owned()), limit)
}

/// The statements of a call's database accesses, resolved against the
/// plugin's registrations and classified by SQLite (ADR-0056, decision 6):
/// a database that is not registered, a file that changed, a statement that
/// SQLite refuses, a write in a tool that reads, a read in a tool that
/// changes and a write to a database that the owner marked read-only end
/// the call with what the model reads. A statement on a worker's database
/// is resolved from what the worker reported ([`resolved_on_workers`]).
async fn resolved_databases(
    runtime: &Runtime,
    plugin: &str,
    effect: ToolEffect,
    accesses: &[ToolAccess],
    limit: usize,
) -> Result<ResolvedDatabases, PrepareError> {
    let mut resolved = resolved_on_workers(plugin, effect, accesses, limit).await?;

    for access in accesses {
        let ToolAccess::Database(database) = access else {
            continue;
        };
        let entry = (database.key.clone(), database.statement.clone());

        if database.worker.is_some() || resolved.contains_key(&entry) {
            continue;
        }

        let registration = match runtime.inner.store.db_file(plugin, &database.key).await {
            Ok(registration) => registration,
            Err(RegistryError::NotFound) => {
                return Err(database_refused(
                    plugin,
                    "database_not_registered",
                    texts::database_not_registered(database.key.as_str()),
                    limit,
                ));
            }
            Err(error) => {
                tracing::error!(
                    error.code = error.code(),
                    "the registry of SQLite files failed"
                );
                return Err(PrepareError::Failed(ToolFailure::IoError {
                    kind: "the registry of databases could not be read".to_owned(),
                }));
            }
        };

        if engine_values(&database.statement.parameters).is_err() {
            return Err(database_refused(
                plugin,
                "database_invalid_value",
                texts::DATABASE_INVALID_VALUE.to_owned(),
                limit,
            ));
        }

        let (path, identity, text) = (
            registration.path.clone(),
            registration.identity.clone(),
            database.statement.text.clone(),
        );
        let classified =
            dbfiles::run(move |_cancel| dbfiles::classify(&path, &identity, &text)).await;
        let class = match classified {
            Ok(class) => class,
            Err(error) => {
                let failure = engine_error(error);
                return Err(database_refused(
                    plugin,
                    "database_statement_refused",
                    texts::database_statement_refused(&failure),
                    limit,
                ));
            }
        };

        check_class(plugin, effect, class, registration.read_only, limit)?;

        let parameters = database
            .statement
            .parameters
            .iter()
            .take(MAX_VIEW_PARAMETERS)
            .map(|value| value.display(MAX_VIEW_PARAMETER_CHARS))
            .collect();
        resolved.insert(
            entry,
            ResolvedDatabase {
                name: registration.name,
                home: DatabaseHome::ThisComputer,
                identity: registration.identity,
                class,
                parameters,
                parameters_digest: parameters_digest(&database.statement.parameters),
            },
        );
    }
    Ok(resolved)
}

/// A database on a worker's host that a call names, with its statements
/// in their order, each once.
struct OnWorker {
    key: DatabaseKey,
    database: WorkerDatabase,
    statements: Vec<Statement>,
}

/// The statements of a call on workers' databases, resolved from what each
/// worker reported (ADR-0057, decision 6): each database's statements are
/// classified against the copy of its schema, made once (ADR-0056,
/// decision 6), and a write on a read-only host is refused, as the host
/// would refuse it, besides what [`check_class`] refuses. What a worker
/// reported that breaks the core's limits, a key that the call names both
/// on a worker and on this computer, and two accounts of one database end
/// the call.
async fn resolved_on_workers(
    plugin: &str,
    effect: ToolEffect,
    accesses: &[ToolAccess],
    limit: usize,
) -> Result<ResolvedDatabases, PrepareError> {
    let facts_refused = || {
        database_refused(
            plugin,
            "database_worker_facts",
            texts::DATABASE_WORKER_FACTS.to_owned(),
            limit,
        )
    };
    let mut groups: Vec<OnWorker> = Vec::new();

    for access in accesses {
        let ToolAccess::Database(access) = access else {
            continue;
        };
        let Some(database) = &access.worker else {
            continue;
        };

        match groups.iter_mut().find(|group| group.key == access.key) {
            Some(group) if group.database != *database => return Err(facts_refused()),
            Some(group) => {
                if !group.statements.contains(&access.statement) {
                    group.statements.push(access.statement.clone());
                }
            }
            None => groups.push(OnWorker {
                key: access.key.clone(),
                database: database.clone(),
                statements: vec![access.statement.clone()],
            }),
        }
    }
    let named_here = accesses.iter().any(|access| match access {
        ToolAccess::Database(access) => {
            if access.worker.is_some() {
                return false;
            }

            groups.iter().any(|group| group.key == access.key)
        }
        _other => false,
    });

    if named_here {
        return Err(facts_refused());
    }

    let mut resolved = HashMap::new();

    for group in groups {
        resolve_on_worker(plugin, effect, group, limit, &mut resolved).await?;
    }
    Ok(resolved)
}

/// Resolves the statements of one worker's database into `resolved`.
async fn resolve_on_worker(
    plugin: &str,
    effect: ToolEffect,
    group: OnWorker,
    limit: usize,
    resolved: &mut ResolvedDatabases,
) -> Result<(), PrepareError> {
    let OnWorker {
        key,
        database,
        statements,
    } = group;

    if let Err(failure) = checked_worker_database(&database) {
        let (code, detail) = match failure {
            SqliteFilesError::SchemaTooLarge => (
                "database_schema_too_large",
                texts::DATABASE_SCHEMA_TOO_LARGE,
            ),
            _other => ("database_worker_facts", texts::DATABASE_WORKER_FACTS),
        };
        return Err(database_refused(plugin, code, detail.to_owned(), limit));
    }
    if statements
        .iter()
        .any(|statement| engine_values(&statement.parameters).is_err())
    {
        return Err(database_refused(
            plugin,
            "database_invalid_value",
            texts::DATABASE_INVALID_VALUE.to_owned(),
            limit,
        ));
    }

    let schema = database.schema.clone();
    let texts: Vec<String> = statements
        .iter()
        .map(|statement| statement.text.clone())
        .collect();
    let statement_refused = |error: EngineError| {
        database_refused(
            plugin,
            "database_statement_refused",
            texts::database_statement_refused(&engine_error(error)),
            limit,
        )
    };
    let classes =
        dbfiles::run(move |_cancel| dbfiles::classify_all_on_schema(schema.statements(), &texts))
            .await
            .map_err(statement_refused)?;

    let home = DatabaseHome::Worker {
        worker: database.host.worker.clone(),
        name: database.host.name.clone(),
        mode: database.host.mode,
        accepts_full_access: database.host.accepts_full_access,
    };

    for (statement, class) in statements.into_iter().zip(classes) {
        let class = class.map_err(statement_refused)?;
        check_class(plugin, effect, class, database.read_only, limit)?;

        let writes_to_read_only_host =
            class != StatementClass::Read && database.host.mode == CeilingMode::ReadOnly;

        if writes_to_read_only_host {
            return Err(database_refused(
                plugin,
                "database_read_only_host",
                texts::DATABASE_READ_ONLY_HOST.to_owned(),
                limit,
            ));
        }

        let parameters = statement
            .parameters
            .iter()
            .take(MAX_VIEW_PARAMETERS)
            .map(|value| value.display(MAX_VIEW_PARAMETER_CHARS))
            .collect();
        resolved.insert(
            (key.clone(), statement.clone()),
            ResolvedDatabase {
                name: database.name.clone(),
                home: home.clone(),
                identity: database.identity.clone(),
                class,
                parameters,
                parameters_digest: parameters_digest(&statement.parameters),
            },
        );
    }
    Ok(())
}

/// Refuses a statement that the tool may not run: a write in a tool that
/// reads, a read in a tool that changes, and a write to a database that the
/// owner marked read-only.
fn check_class(
    plugin: &str,
    effect: ToolEffect,
    class: StatementClass,
    read_only: bool,
    limit: usize,
) -> Result<(), PrepareError> {
    let is_write = class != StatementClass::Read;
    let expects_reads = effect == ToolEffect::ReadsDatabases;
    let expects_writes = effect == ToolEffect::SideEffects;
    let refusal = if expects_reads && is_write {
        Some(("database_not_a_read", texts::DATABASE_NOT_A_READ))
    } else if expects_writes && !is_write {
        Some(("database_read_in_change", texts::DATABASE_READ_IN_CHANGE))
    } else if is_write && read_only {
        Some(("database_read_only", texts::DATABASE_READ_ONLY))
    } else {
        None
    };

    match refusal {
        Some((code, detail)) => Err(database_refused(plugin, code, detail.to_owned(), limit)),
        None => Ok(()),
    }
}

/// The core's access of a statement on a registered database, with the
/// plugin's ID, the database's name and identity and the statement's class
/// as the core resolved them.
fn database_access(
    plugin: &str,
    database: DatabaseAccess,
    databases: &ResolvedDatabases,
) -> Option<Access> {
    let resolved = databases.get(&(database.key.clone(), database.statement.clone()))?;
    Some(Access::Database {
        plugin: plugin.to_owned(),
        key: database.key,
        name: resolved.name.clone(),
        home: resolved.home.clone(),
        identity: resolved.identity.clone(),
        statement: database.statement.text,
        statement_cut: false,
        parameters: resolved.parameters.clone(),
        parameter_count: u32::try_from(database.statement.parameters.len()).unwrap_or(u32::MAX),
        parameters_digest: resolved.parameters_digest.clone(),
        class: resolved.class,
    })
}

/// The hosts of a call's terminal commands, as the terminals' registry knows
/// them: this machine in a listed shell, or a plugin's host with its name,
/// endpoint and identity, and the identity of each.
type ResolvedTerminalHosts = HashMap<TerminalHostRef, (TerminalHost, String)>;

/// The hosts that a call's terminal commands name, resolved from the
/// terminals' registry, so a plugin never names another plugin's endpoint
/// (ADR-0053, decision 5). A host that left the registry since the tool
/// listed it fails the call with what the model reads.
async fn resolved_terminal_hosts(
    runtime: &Runtime,
    accesses: &[ToolAccess],
) -> Result<ResolvedTerminalHosts, PrepareError> {
    let mut resolved = HashMap::new();

    for access in accesses {
        let ToolAccess::TerminalCommand(typed) = access else {
            continue;
        };

        if resolved.contains_key(&typed.host) {
            continue;
        }

        let Some(host) = runtime.resolve_terminal_host(&typed.host).await else {
            return Err(PrepareError::Failed(match &typed.host {
                TerminalHostRef::ThisMachine { shell } => ToolFailure::ShellMissing {
                    path: shell.to_string_lossy().into_owned(),
                },
                TerminalHostRef::Plugin { .. } => ToolFailure::SpawnFailed {
                    reason: "the terminal's host is not offered now".to_owned(),
                },
            }));
        };
        resolved.insert(typed.host.clone(), host);
    }
    Ok(resolved)
}

/// The core's access of a command that a plugin's tool types into a
/// terminal, with the plugin's ID and the host as the registry resolved it,
/// or `None` when the command is empty, past its limit or holds a control
/// character, or when a name breaks its limits.
fn terminal_access(
    plugin: &str,
    typed: TerminalCommandAccess,
    terminals: &ResolvedTerminalHosts,
) -> Option<Access> {
    let (host, identity) = terminals.get(&typed.host)?.clone();
    let plain = bounded_plain_text;
    // A control character, a line break among them, would type more than
    // the command that the owner approved.
    let command_fits =
        plain(&typed.command, usize::MAX) && typed.command.len() <= MAX_TERMINAL_COMMAND_BYTES;
    let shell_fits = plain(&typed.shell, MAX_SHELL_NAME_CHARS);
    let state_fits = typed
        .state
        .as_deref()
        .is_none_or(|state| plain(state, MAX_STATE_CHARS));

    if !(command_fits && shell_fits && state_fits) {
        return None;
    }

    Some(Access::TerminalCommand {
        plugin: plugin.to_owned(),
        host,
        identity,
        terminal: typed.terminal,
        shell: typed.shell,
        state: typed.state,
        command: typed.command,
    })
}

/// The core's access of a call of a tool server's tool, with the plugin's
/// ID, or `None` when a text is empty, too long or holds a control
/// character, when the arguments are past their limit, or when the endpoint
/// could carry a credential: a URL with user information or with a query
/// parameter whose name looks like a secret's (ADR-0043, decision 7). The
/// hints come sorted and once each.
fn external_access(plugin: &str, external: ExternalToolAccess) -> Option<Access> {
    let fits = bounded_plain_text;
    let names_fit = fits(&external.target, MAX_TARGET_CHARS)
        && fits(&external.label, MAX_LABEL_CHARS)
        && fits(&external.tool, MAX_EXTERNAL_TOOL_CHARS)
        && external
            .title
            .as_deref()
            .is_none_or(|title| fits(title, MAX_EXTERNAL_TITLE_CHARS));
    let arguments_fit =
        external.arguments.len() <= MAX_ARGUMENTS_BYTES && !external.arguments.contains('\0');
    let endpoint_fits = match &external.endpoint {
        ToolServerEndpoint::Program { program, arguments } => {
            let argument_bytes: usize = arguments.iter().map(String::len).sum();
            fits(program, MAX_SERVER_PROGRAM_CHARS)
                && arguments.len() <= MAX_PROGRAM_ARGUMENTS
                && argument_bytes <= MAX_PROGRAM_ARGUMENT_BYTES
                && !arguments.iter().any(|argument| argument.contains('\0'))
        }
        ToolServerEndpoint::Url { url } => is_server_url(url),
    };

    if !(names_fit && arguments_fit && endpoint_fits) {
        return None;
    }

    let mut hints: Vec<ToolHint> = external.hints;
    hints.sort_unstable();
    hints.dedup();
    Some(Access::ExternalTool {
        plugin: plugin.to_owned(),
        target: external.target,
        label: external.label,
        endpoint: external.endpoint,
        tool: external.tool,
        title: external.title,
        arguments: external.arguments,
        arguments_cut: false,
        hints,
    })
}

/// The core's access of a network request from an owner-configured collection,
/// with the plugin's ID, or `None` when any identifier, label, protocol,
/// method, origin, target URL or summary breaks the SDK's rules (ADR-0075,
/// decision 2).
fn network_request_access(plugin: &str, request: NetworkRequestAccess) -> Option<Access> {
    let fits = bounded_plain_text;
    let names_fit = fits(&request.collection_id, MAX_TARGET_CHARS)
        && fits(&request.collection_label, MAX_LABEL_CHARS)
        && fits(&request.request_id, MAX_TARGET_CHARS)
        && fits(&request.request_label, MAX_LABEL_CHARS);
    let protocol_and_method_fit =
        is_protocol_name(&request.protocol) && is_method_name(&request.method);
    let endpoint_fits = is_canonical_origin(&request.origin)
        && is_network_target_url(&request.target_url, &request.origin);
    let summary_fits =
        request.summary.len() <= MAX_ARGUMENTS_BYTES && !request.summary.contains('\0');

    if !(names_fit && protocol_and_method_fit && endpoint_fits && summary_fits) {
        return None;
    }

    Some(Access::NetworkRequest {
        plugin: plugin.to_owned(),
        collection_id: request.collection_id,
        collection_label: request.collection_label,
        request_id: request.request_id,
        request_label: request.request_label,
        protocol: request.protocol,
        method: request.method,
        origin: request.origin,
        target_url: request.target_url,
        summary: request.summary,
        summary_cut: false,
    })
}

/// The core's access of a Proxmox QEMU VM operation, with the plugin's ID, or
/// `None` when any identifier, endpoint, TLS identity, node, VMID, action or
/// summary breaks the SDK's rules (ADR-0080, decision 5).
fn proxmox_vm_access(plugin: &str, vm: ProxmoxVmAccess) -> Option<Access> {
    let fits = bounded_plain_text;
    let names_fit = fits(&vm.server_id, MAX_TARGET_CHARS)
        && fits(&vm.server_label, MAX_LABEL_CHARS)
        && fits(&vm.vm_name, MAX_LABEL_CHARS);
    let target_fits = is_canonical_https_origin(&vm.endpoint)
        && is_proxmox_identity(&vm.identity)
        && is_proxmox_node(&vm.node)
        && vm.vmid > 0;
    let action_fits = is_proxmox_action(&vm.action);
    let summary_fits = vm.summary.len() <= MAX_ARGUMENTS_BYTES && !vm.summary.contains('\0');

    if !(names_fit && target_fits && action_fits && summary_fits) {
        return None;
    }

    Some(Access::ProxmoxVm {
        plugin: plugin.to_owned(),
        server_id: vm.server_id,
        server_label: vm.server_label,
        endpoint: vm.endpoint,
        identity: vm.identity,
        node: vm.node,
        vmid: vm.vmid,
        vm_name: vm.vm_name,
        scope: vm.scope,
        action: vm.action,
        summary: vm.summary,
        summary_cut: false,
    })
}

/// Maximum characters of a canonical Jenkins job path.
const MAX_JENKINS_JOB_PATH_CHARS: usize = 512;

/// Maximum folder nesting depth of a canonical Jenkins job path.
const MAX_JENKINS_JOB_DEPTH: usize = 16;

/// The core's access of a Jenkins job operation, with the plugin's ID, or
/// `None` when any identifier, endpoint, trust identity, job path, action or
/// summary breaks the SDK's rules (ADR-0084, decision 2).
fn jenkins_job_access(plugin: &str, job: JenkinsJobAccess) -> Option<Access> {
    let fits = bounded_plain_text;
    let names_fit =
        fits(&job.server_id, MAX_TARGET_CHARS) && fits(&job.server_label, MAX_LABEL_CHARS);
    let target_fits = is_canonical_jenkins_endpoint_and_identity(&job.endpoint, &job.identity)
        && is_canonical_jenkins_job_path(&job.job_path);
    let action_fits = is_proxmox_action(&job.action);
    let summary_fits = job.summary.len() <= MAX_ARGUMENTS_BYTES && !job.summary.contains('\0');

    if !(names_fit && target_fits && action_fits && summary_fits) {
        return None;
    }

    Some(Access::JenkinsJob {
        plugin: plugin.to_owned(),
        server_id: job.server_id,
        server_label: job.server_label,
        endpoint: job.endpoint,
        identity: job.identity,
        job_path: job.job_path,
        scope: job.scope,
        action: job.action,
        summary: job.summary,
        summary_cut: false,
    })
}

/// Whether `endpoint` is a canonical `http` or `https` base URL (optional
/// reverse-proxy path prefix, no userinfo, query, fragment, trailing slash or
/// traversal segments) and `identity` matches its transport trust mode.
fn is_canonical_jenkins_endpoint_and_identity(endpoint: &str, identity: &str) -> bool {
    let clean = !endpoint.is_empty()
        && endpoint.len() <= MAX_ENDPOINT_CHARS
        && !endpoint.ends_with('/')
        && !endpoint
            .chars()
            .any(|character| character.is_control() || character.is_whitespace());

    if !clean {
        return false;
    }

    let Ok(parsed) = Url::parse(endpoint) else {
        return false;
    };
    let no_extras = parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none();

    if !no_extras {
        return false;
    }

    let path = parsed.path().trim_end_matches('/');
    let path_valid = path.is_empty()
        || path.split('/').skip(1).all(|segment| {
            let not_traversal = segment != "." && segment != "..";
            !segment.is_empty() && not_traversal
        });
    let canonical = format!("{}{path}", parsed.origin().ascii_serialization());
    let matches_canonical = path_valid && canonical == endpoint;

    if !matches_canonical {
        return false;
    }

    match parsed.scheme() {
        "https" => is_proxmox_identity(identity),
        "http" => {
            let local_identity = identity == "http_local";
            local_identity && mannie_types::transport::credential_transport_allowed(&parsed)
        }
        _ => false,
    }
}

/// Whether `job_path` is a canonical Jenkins job path: 1 to 16 non-empty
/// `/`-separated segments, no `.` or `..`, no control characters, `?`, `#`
/// or `\`, and at most [`MAX_JENKINS_JOB_PATH_CHARS`] characters.
fn is_canonical_jenkins_job_path(job_path: &str) -> bool {
    let fits = !job_path.is_empty()
        && job_path.chars().count() <= MAX_JENKINS_JOB_PATH_CHARS
        && !job_path.starts_with('/')
        && !job_path.ends_with('/');

    if !fits {
        return false;
    }

    let mut depth = 0usize;

    for segment in job_path.split('/') {
        depth += 1;
        let segment_bad = segment.is_empty()
            || segment == "."
            || segment == ".."
            || depth > MAX_JENKINS_JOB_DEPTH
            || segment
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '?' | '#' | '\\'));

        if segment_bad {
            return false;
        }
    }

    true
}

/// Whether an endpoint is a canonical `https` origin within its byte limit,
/// without user information, path, query, fragment or control characters.
fn is_canonical_https_origin(endpoint: &str) -> bool {
    let clean = !endpoint.is_empty()
        && endpoint.len() <= MAX_ENDPOINT_CHARS
        && !endpoint
            .chars()
            .any(|character| character.is_control() || character.is_whitespace());

    if !clean {
        return false;
    }

    Url::parse(endpoint).is_ok_and(|parsed| {
        let https_scheme = parsed.scheme() == "https";
        let exact_origin = parsed.origin().ascii_serialization() == endpoint;
        https_scheme && exact_origin
    })
}

/// Whether a Proxmox server TLS identity is `"os_trust"` or
/// `"sha256:<64 lower-case hex digits>"`.
fn is_proxmox_identity(identity: &str) -> bool {
    if identity == "os_trust" {
        return true;
    }

    let Some(digest) = identity.strip_prefix("sha256:") else {
        return false;
    };
    let expected_len = digest.len() == 64;
    let lower_hex = digest
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'));
    expected_len && lower_hex
}

/// Whether a Proxmox node name is 1 to 64 ASCII letters, digits, hyphens,
/// underscores or dots, starting with an ASCII letter or digit.
fn is_proxmox_node(node: &str) -> bool {
    let mut bytes = node.bytes();
    let starts_alnum = bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric());
    let fits = starts_alnum && node.len() <= MAX_PROXMOX_NODE_CHARS;

    if !fits {
        return false;
    }

    bytes.all(|byte| {
        let separator = matches!(byte, b'-' | b'_' | b'.');
        byte.is_ascii_alphanumeric() || separator
    })
}

/// Whether a Proxmox action identifier is 1 to 32 lower-case ASCII letters,
/// digits or underscores, starting with a lower-case letter.
fn is_proxmox_action(action: &str) -> bool {
    let mut bytes = action.bytes();
    let starts_lower = bytes.next().is_some_and(|byte| byte.is_ascii_lowercase());
    let fits = starts_lower && action.len() <= MAX_PROXMOX_ACTION_CHARS;

    if !fits {
        return false;
    }

    bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Whether a protocol identifier is 1 to 32 lower-case ASCII letters, digits,
/// hyphens or underscores, starting with a lower-case letter.
fn is_protocol_name(protocol: &str) -> bool {
    let mut bytes = protocol.bytes();
    let starts_lower = bytes.next().is_some_and(|byte| byte.is_ascii_lowercase());
    let fits = starts_lower && protocol.len() <= MAX_PROTOCOL_CHARS;

    if !fits {
        return false;
    }

    bytes.all(|byte| {
        let separator = matches!(byte, b'-' | b'_');
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || separator
    })
}

/// Whether an operation method is 1 to 32 upper-case ASCII letters, digits,
/// hyphens or underscores, starting with an upper-case letter.
fn is_method_name(method: &str) -> bool {
    let mut bytes = method.bytes();
    let starts_upper = bytes.next().is_some_and(|byte| byte.is_ascii_uppercase());
    let fits = starts_upper && method.len() <= MAX_METHOD_CHARS;

    if !fits {
        return false;
    }

    bytes.all(|byte| {
        let separator = matches!(byte, b'-' | b'_');
        byte.is_ascii_uppercase() || byte.is_ascii_digit() || separator
    })
}

/// Whether an origin is a canonical `http` or `https` origin within its byte
/// limit, without user information, path, query, fragment or control chars.
fn is_canonical_origin(origin: &str) -> bool {
    let clean = !origin.is_empty()
        && origin.len() <= MAX_ORIGIN_BYTES
        && !origin
            .chars()
            .any(|character| character.is_control() || character.is_whitespace());

    if !clean {
        return false;
    }

    Url::parse(origin).is_ok_and(|parsed| {
        let http_scheme = matches!(parsed.scheme(), "http" | "https");
        let exact_origin = parsed.origin().ascii_serialization() == origin;
        http_scheme && exact_origin
    })
}

/// Whether a resolved target URL matches the canonical `origin`, carries no
/// user information, fragment, whitespace or control characters, and replaces
/// any query parameter whose name looks like a secret with `[redacted]` or an
/// empty value so no real secret reaches an approval, journal or grant.
fn is_network_target_url(url: &str, origin: &str) -> bool {
    let clean = url.len() <= MAX_SERVER_URL_BYTES
        && !url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace());
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let valid_authority = parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.fragment().is_none();
    let same_origin = parsed.origin().ascii_serialization() == origin;
    let secret_unredacted = parsed.query_pairs().any(|(name, value)| {
        let secret_name = looks_like_secret(&camel_case_apart(&name));
        let redacted = value.is_empty() || value == "[redacted]";
        secret_name && !redacted
    });
    clean
        && matches!(parsed.scheme(), "http" | "https")
        && valid_authority
        && same_origin
        && !secret_unredacted
}

/// Whether a tool server's URL is one that an access may name: http or https
/// within its limit, without white space or control characters, with a host,
/// without user information, without a fragment, which no request sends, and
/// without a query parameter whose name looks like a secret's. The URL is
/// read as HTTP clients read it, with its query decoded, so no credential
/// reaches an approval, the journal or a grant however the URL spells it.
fn is_server_url(url: &str) -> bool {
    let clean = url.len() <= MAX_SERVER_URL_BYTES
        && !url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace());
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let secret_in_query = parsed
        .query_pairs()
        .any(|(name, _value)| looks_like_secret(&camel_case_apart(&name)));
    let valid_authority = parsed.host().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.fragment().is_none();
    clean && matches!(parsed.scheme(), "http" | "https") && valid_authority && !secret_in_query
}

/// A name with its camel-case words apart, such as `access_Token` for
/// `accessToken`, so that a secret's word inside it stands alone.
fn camel_case_apart(name: &str) -> String {
    let mut apart = String::with_capacity(name.len() + 4);
    let mut after_lower = false;

    for character in name.chars() {
        if after_lower && character.is_ascii_uppercase() {
            apart.push('_');
        }

        after_lower = character.is_ascii_lowercase() || character.is_ascii_digit();
        apart.push(character);
    }
    apart
}

/// The core's access of a run of an installed program, with the plugin, the
/// program's path and the fixed arguments that the core adds, in the
/// canonical working directory. Arguments past their limits or with NUL,
/// more than 32 effects, an effect past its limits, a state that is empty,
/// too long or holds NUL, and a working directory that is not absolute or
/// not Unicode break the SDK's rules. A working directory that the core
/// refuses, such as a UNC path, or that is no folder, fails the call.
fn program_access(
    plugin: &str,
    run: ProgramAccess,
    programs: &HashMap<String, ResolvedProgram>,
) -> Result<Access, PrepareError> {
    let Some(resolved) = programs.get(&run.name) else {
        return Err(broken(plugin));
    };
    let argument_bytes: usize = run.arguments.iter().map(String::len).sum();
    let arguments_fit = run.arguments.len() <= MAX_PROGRAM_ARGUMENTS
        && argument_bytes <= MAX_PROGRAM_ARGUMENT_BYTES
        && !run.arguments.iter().any(|argument| argument.contains('\0'));
    let effects_fit = run.effects.len() <= MAX_EFFECTS && run.effects.iter().all(effect_fits);
    let state_fits = run.state.as_ref().is_none_or(|state| {
        let fits = !state.is_empty() && state.chars().count() <= MAX_STATE_CHARS;
        fits && !state.contains('\0')
    });
    let Some(directory) = run.working_directory.to_str() else {
        return Err(broken(plugin));
    };
    let fits = arguments_fit && effects_fit && state_fits && run.working_directory.is_absolute();

    if !fits {
        return Err(broken(plugin));
    }

    let working_directory =
        workspace_folder(directory).map_err(|error| folder_failure(directory, error))?;
    Ok(Access::Program {
        plugin: plugin.to_owned(),
        name: run.name,
        program: resolved.path.clone(),
        fixed: resolved.fixed.clone(),
        arguments: run.arguments,
        working_directory,
        effects: run.effects,
        state: run.state,
    })
}

/// The failure of a call whose program's working directory the core refused
/// or could not use.
fn folder_failure(directory: &str, error: FolderError) -> PrepareError {
    let path = directory.to_owned();
    PrepareError::Failed(match error {
        FolderError::Refused { reason } => ToolFailure::PathRefused { reason },
        FolderError::NotFound => ToolFailure::NotFound { path },
        FolderError::NotAFolder => ToolFailure::NotAFolder { path },
        FolderError::Unreadable { kind } => ToolFailure::IoError { kind },
    })
}

/// Whether an effect keeps its limits: texts that are not empty, within
/// their lengths and without control characters, at most
/// [`MAX_EFFECT_ITEMS`] items or places with a count of at least as many,
/// and an endpoint without a password, which never reaches an approval or
/// the journal (T-47).
fn effect_fits(effect: &ProgramEffect) -> bool {
    let fits = bounded_plain_text;
    let list_fits = |count: u32, items: &[String]| {
        let fits_capacity = items.len() <= MAX_EFFECT_ITEMS
            && usize::try_from(count).is_ok_and(|count| count >= items.len());

        if !fits_capacity {
            return false;
        }

        items.iter().all(|item| fits(item, MAX_EFFECT_TEXT_CHARS))
    };

    match effect {
        ProgramEffect::Network { endpoint } => {
            fits(endpoint, MAX_ENDPOINT_CHARS) && !holds_password(endpoint)
        }
        ProgramEffect::RunsFolderCode { name, source } => {
            fits(name, MAX_LABEL_CHARS) && fits(source, MAX_EFFECT_TEXT_CHARS)
        }
        ProgramEffect::DiscardsWork { count, items, .. } => list_fits(*count, items),
        ProgramEffect::RewritesPublished { count, places } => list_fits(*count, places),
    }
}

/// Whether a URL names a password before its host, as in
/// `https://user:token@host/`. A user alone, as in `ssh://git@host/`, is no
/// secret.
fn holds_password(endpoint: &str) -> bool {
    let Some((_scheme, rest)) = endpoint.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .is_some_and(|(user_information, _host)| user_information.contains(':'))
}

/// The failure of a call whose plugin broke the SDK's rules, which the log
/// records.
fn broken(plugin: &str) -> PrepareError {
    tracing::error!(
        plugin,
        "a plugin's tool returned accesses that break the SDK's rules"
    );
    PrepareError::Failed(ToolFailure::PluginInvalid {
        plugin: plugin.to_owned(),
    })
}

/// The core's access of a path, in its canonical place, with the state that
/// the plugin read of it. A path that is not absolute or not Unicode, and a
/// state that is empty, too long or holds NUL, break the SDK's rules.
fn path_access(plugin: &str, path: PathAccess) -> Result<Access, PrepareError> {
    let state_fits = path.state.as_ref().is_none_or(|state| {
        let fits = !state.is_empty() && state.chars().count() <= MAX_STATE_CHARS;
        fits && !state.contains('\0')
    });
    let Some(text) = path.path.to_str() else {
        return Err(broken(plugin));
    };

    if !state_fits || !path.path.is_absolute() {
        return Err(broken(plugin));
    }

    plugin_path_access(text, path.mode, path.state).map_err(PrepareError::Failed)
}

/// The end of a call whose arguments a plugin refused. A refusal with a code
/// ends the call completed with that failure, for the call's card, and the
/// model reads the detail as the result (ADR-0039); any other refusal keeps
/// the call from running for its arguments.
fn refused(plugin: &str, detail: String, code: Option<String>, limit: usize) -> PrepareError {
    match code {
        Some(code) if is_valid_code(&code) => PrepareError::Ended(Box::new(Done {
            outcome: ToolOutcome::Plugin {
                plugin: plugin.to_owned(),
                data: None,
                failure: Some(code),
                uncertain: false,
            },
            output: within_limit(detail, limit),
            archives: Vec::new(),
            images: Vec::new(),
            cited: Vec::new(),
        })),
        Some(_) => {
            tracing::error!(
                plugin,
                "a plugin's refusal carries a code that breaks the SDK's rules"
            );
            PrepareError::InvalidArguments { detail }
        }
        None => PrepareError::InvalidArguments { detail },
    }
}

/// The data of a call's card as JSON text, when it is an object within the
/// limit; other data is left out, which the log records, so broken data
/// never costs a call its result.
fn card_data(plugin: &str, data: Option<serde_json::Value>) -> Option<String> {
    let data = data?;
    let text = data
        .is_object()
        .then(|| serde_json::to_string(&data).ok())
        .flatten();

    match text {
        Some(text) if text.len() <= MAX_TOOL_DATA_BYTES => Some(text),
        _ => {
            tracing::error!(
                plugin,
                "left out the data of a plugin's card that breaks the SDK's rules"
            );
            None
        }
    }
}

/// A result's failure code, or [`FAILED`] in place of one that breaks the
/// SDK's rules, so the card still shows that the call failed.
fn kept_code(plugin: &str, code: String) -> String {
    if is_valid_code(&code) {
        code
    } else {
        tracing::error!(
            plugin,
            "a plugin's result carries a failure code that breaks the SDK's rules"
        );
        FAILED.to_owned()
    }
}

/// The core's access of a command on a remote host, with the plugin's ID,
/// or `None` when a text is empty, too long or holds a control character.
/// The command may span lines, which only keeps it from a grant or a rule.
fn remote_access(plugin: &str, remote: RemoteCommandAccess) -> Option<Access> {
    let fits = bounded_plain_text;
    let command_fits = !remote.command.trim().is_empty()
        && remote.command.len() <= MAX_ARGUMENTS_BYTES
        && !remote.command.contains('\0');
    let names_fit = fits(&remote.target, MAX_TARGET_CHARS)
        && fits(&remote.label, MAX_LABEL_CHARS)
        && fits(&remote.endpoint, MAX_ENDPOINT_CHARS)
        && fits(&remote.identity, MAX_IDENTITY_CHARS);
    (command_fits && names_fit).then(|| Access::RemoteCommand {
        plugin: plugin.to_owned(),
        target: remote.target,
        label: remote.label,
        endpoint: remote.endpoint,
        identity: remote.identity,
        command: remote.command,
        background: remote.background,
    })
}

/// The authorized accesses of a call as its plugin's tool knows them. A
/// statement on a database is left out: the call's ticket holds it, with the
/// digest of its parameters, which the service checks.
fn sdk_accesses(accesses: &[Access]) -> Vec<ToolAccess> {
    accesses.iter().filter_map(sdk_access).collect()
}

fn sdk_access(access: &Access) -> Option<ToolAccess> {
    match access {
        Access::RemoteCommand {
            target,
            label,
            endpoint,
            identity,
            command,
            background,
            ..
        } => {
            let access = RemoteCommandAccess::new(
                target.clone(),
                label.clone(),
                endpoint.clone(),
                identity.clone(),
                command.clone(),
            );
            Some(ToolAccess::RemoteCommand(if *background {
                access.in_background()
            } else {
                access
            }))
        }
        Access::Path {
            path, mode, state, ..
        } => {
            let access = PathAccess::new(path.clone(), *mode);
            Some(ToolAccess::Path(match state {
                Some(state) => access.with_state(state.clone()),
                None => access,
            }))
        }
        Access::Program {
            name,
            arguments,
            working_directory,
            effects,
            state,
            ..
        } => {
            let mut access =
                ProgramAccess::new(name.clone(), working_directory.clone(), arguments.clone());

            for effect in effects {
                access = access.with_effect(effect.clone());
            }
            Some(ToolAccess::Program(match state {
                Some(state) => access.with_state(state.clone()),
                None => access,
            }))
        }
        Access::ExternalTool { .. } => sdk_external_tool(access).map(ToolAccess::ExternalTool),
        Access::TerminalCommand { .. } => {
            sdk_terminal_command(access).map(ToolAccess::TerminalCommand)
        }
        Access::BrowserAction {
            origin,
            session,
            revision,
            action,
            credential,
            ..
        } => {
            let mut access =
                BrowserAccess::new(origin.clone(), session.clone(), revision.clone(), *action);
            access.credential.clone_from(credential);
            Some(ToolAccess::BrowserAction(access))
        }
        Access::BrowserControl {
            session, revision, ..
        } => Some(ToolAccess::BrowserControl(BrowserControlAccess::new(
            session.clone(),
            revision.clone(),
        ))),
        Access::NetworkRequest { .. } => {
            sdk_network_request(access).map(ToolAccess::NetworkRequest)
        }
        Access::ProxmoxVm { .. } => sdk_proxmox_vm(access).map(ToolAccess::ProxmoxVm),
        Access::JenkinsJob { .. } => sdk_jenkins_job(access).map(ToolAccess::JenkinsJob),
        Access::Command { .. }
        | Access::Project { .. }
        | Access::Database { .. }
        | Access::AppConfig { .. } => None,
    }
}

fn sdk_external_tool(access: &Access) -> Option<ExternalToolAccess> {
    let Access::ExternalTool {
        target,
        label,
        endpoint,
        tool,
        title,
        arguments,
        hints,
        ..
    } = access
    else {
        return None;
    };
    let access = ExternalToolAccess::new(
        target.clone(),
        label.clone(),
        endpoint.clone(),
        tool.clone(),
        arguments.clone(),
    )
    .with_hints(hints.clone());
    Some(match title {
        Some(title) => access.with_title(title.clone()),
        None => access,
    })
}

fn sdk_network_request(access: &Access) -> Option<NetworkRequestAccess> {
    let Access::NetworkRequest {
        collection_id,
        collection_label,
        request_id,
        request_label,
        protocol,
        method,
        origin,
        target_url,
        summary,
        ..
    } = access
    else {
        return None;
    };
    Some(NetworkRequestAccess::new(
        collection_id.clone(),
        collection_label.clone(),
        request_id.clone(),
        request_label.clone(),
        protocol.clone(),
        method.clone(),
        origin.clone(),
        target_url.clone(),
        summary.clone(),
    ))
}

fn sdk_proxmox_vm(access: &Access) -> Option<ProxmoxVmAccess> {
    let Access::ProxmoxVm {
        server_id,
        server_label,
        endpoint,
        identity,
        node,
        vmid,
        vm_name,
        scope,
        action,
        summary,
        ..
    } = access
    else {
        return None;
    };
    Some(ProxmoxVmAccess::new(
        server_id.clone(),
        server_label.clone(),
        endpoint.clone(),
        identity.clone(),
        node.clone(),
        *vmid,
        vm_name.clone(),
        *scope,
        action.clone(),
        summary.clone(),
    ))
}

fn sdk_jenkins_job(access: &Access) -> Option<JenkinsJobAccess> {
    let Access::JenkinsJob {
        server_id,
        server_label,
        endpoint,
        identity,
        job_path,
        scope,
        action,
        summary,
        ..
    } = access
    else {
        return None;
    };
    Some(JenkinsJobAccess::new(
        server_id.clone(),
        server_label.clone(),
        endpoint.clone(),
        identity.clone(),
        job_path.clone(),
        *scope,
        action.clone(),
        summary.clone(),
    ))
}

/// A command in a terminal as its plugin's tool knows it: the host as the
/// registry names it, and for a remote host the endpoint and identity that
/// the owner authorized.
fn sdk_terminal_command(access: &Access) -> Option<TerminalCommandAccess> {
    let Access::TerminalCommand {
        host,
        identity,
        terminal,
        shell,
        state,
        command,
        ..
    } = access
    else {
        return None;
    };
    let (reference, expect) = match host {
        TerminalHost::ThisMachine { shell: program } => (
            TerminalHostRef::ThisMachine {
                shell: program.into(),
            },
            None,
        ),
        TerminalHost::Remote {
            plugin,
            target,
            endpoint,
            ..
        } => (
            TerminalHostRef::Plugin {
                plugin: plugin.clone(),
                key: target.clone(),
            },
            Some(ExpectedHost {
                endpoint: endpoint.clone(),
                identity: identity.clone(),
            }),
        ),
    };
    let mut terminal_access =
        TerminalCommandAccess::new(reference, *terminal, shell.clone(), command.clone());

    if let Some(state) = state {
        terminal_access = terminal_access.with_state(state.clone());
    }
    if let Some(expect) = expect {
        terminal_access = terminal_access.expecting(expect);
    }

    Some(terminal_access)
}

/// The archives of a plugin's result that keep the SDK's rules: each under
/// an ID that the execution reserved, once, with a name and within the size
/// limit. The rest are left out, which the log records, so a broken archive
/// never costs a call that ran its result.
fn kept_archives(
    plugin: &str,
    reserved: &[ArchiveId],
    archives: Vec<ToolArchive>,
) -> Vec<ArchivedOutput> {
    let mut used: HashSet<ArchiveId> = HashSet::new();
    let mut kept = Vec::new();

    for archive in archives {
        let name_fits = !archive.name.is_empty()
            && archive.name.chars().count() <= MAX_ARCHIVE_NAME_CHARS
            && !archive.name.chars().any(char::is_control);
        let fits = reserved.contains(&archive.id)
            && !used.contains(&archive.id)
            && name_fits
            && archive.content.len() <= MAX_TOOL_ARCHIVE_BYTES;

        if !fits {
            tracing::error!(
                plugin,
                "left out an archive of a plugin's tool that breaks the SDK's rules"
            );
            continue;
        }

        used.insert(archive.id.clone());
        kept.push(ArchivedOutput {
            id: archive.id,
            name: archive.name,
            content: archive.content,
        });
    }
    kept
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use futures_util::FutureExt;
    use mannie_plugin_sdk::BoxFuture;
    use mannie_plugin_sdk::points::tools::{
        AgentSelector, ExternalToolAccess, JenkinsJobAccess, MAX_TOOL_ARCHIVE_BYTES,
        MAX_TOOL_DATA_BYTES, NetworkRequestAccess, PathAccess, PluginTool, ProgramAccess,
        ProxmoxVmAccess, RemoteCommandAccess, Tool, ToolAccess, ToolArchive, ToolCall, ToolEffect,
        ToolExecution, ToolOffering, ToolRefusal, ToolResult, ToolSpec,
    };
    use mannie_tools::{Availability, Done, PrepareError, ToolRegistry};
    use mannie_types::clock::UtcMillis;
    use mannie_types::context::Attachment;
    use mannie_types::ids::{ArchiveId, ProjectId};
    use mannie_types::projects::ProjectView;
    use mannie_types::tools::{
        Access, AccessMode, DiscardedWork, JenkinsJobScope, ProgramEffect, ProxmoxVmScope,
        ToolFailure, ToolHint, ToolOutcome, ToolServerEndpoint,
    };
    use serde_json::{Value, json};

    use mannie_plugin_sdk::host::{ID_NOT_OWNED, ID_TAKEN, INVALID_NAME, RESERVED_ARGUMENT};

    use super::{
        ResolvedProgram, card_data, check_plugin_tools, holds_marker, holds_password, is_offered,
        is_valid_marker, kept_archives, kept_code, offered_to, offering_is_owned, offers,
        reached_keys, refused, sdk_accesses, within_limit,
    };
    use std::borrow::Cow;

    use crate::agents::{AgentDefinition, CONVERSATION, EXPLORE, GENERAL};
    use crate::texts;

    /// A marker that no folder above a test's temporary folder holds.
    const MARKER: &str = "mannie-test-marker";

    /// The core's accesses of a call that runs no installed program.
    fn core_accesses(
        plugin: &str,
        effect: ToolEffect,
        accesses: Vec<ToolAccess>,
    ) -> Result<Vec<Access>, PrepareError> {
        super::core_accesses(
            plugin,
            effect,
            accesses,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
    }

    fn read(path: &Path) -> ToolAccess {
        ToolAccess::Path(PathAccess::new(path, AccessMode::Read))
    }

    fn write(path: &Path) -> ToolAccess {
        ToolAccess::Path(PathAccess::new(path, AccessMode::Write))
    }

    fn canonical(path: &Path) -> String {
        mannie_tools::canonical_folder(path).unwrap()
    }

    #[test]
    fn a_tool_that_reads_files_returns_reads_of_paths_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();

        let reads = core_accesses("shell", ToolEffect::ReadsFiles, vec![read(folder.path())]);

        let expected = canonical(folder.path());
        assert!(
            matches!(
                reads.as_deref(),
                Ok([Access::Path {
                    path,
                    mode: AccessMode::Read,
                    folder: true,
                    exists: true,
                    state: None,
                    ..
                }]) if *path == expected
            ),
            "{reads:?}"
        );
        let broken = [
            Vec::new(),
            vec![write(folder.path())],
            vec![remote("key-1", "box", "uptime")],
            (0..17).map(|_| read(folder.path())).collect(),
        ];

        for accesses in broken {
            assert_eq!(
                core_accesses("shell", ToolEffect::ReadsFiles, accesses.clone()),
                Err(invalid()),
                "{accesses:?}"
            );
        }
    }

    #[test]
    fn a_path_keeps_its_state_and_a_relative_path_or_a_broken_state_breaks_the_rules() {
        let folder = tempfile::tempdir().unwrap();
        let pinned = ToolAccess::Path(
            PathAccess::new(folder.path(), AccessMode::Write).with_state("HEAD 1a2b"),
        );

        let accesses = core_accesses("shell", ToolEffect::SideEffects, vec![pinned]).unwrap();

        assert!(
            matches!(
                accesses.as_slice(),
                [Access::Path { mode: AccessMode::Write, state: Some(state), .. }] if state == "HEAD 1a2b"
            ),
            "{accesses:?}"
        );
        let broken = [
            ToolAccess::Path(PathAccess::new("relative/folder", AccessMode::Read)),
            ToolAccess::Path(PathAccess::new(folder.path(), AccessMode::Read).with_state("")),
            ToolAccess::Path(
                PathAccess::new(folder.path(), AccessMode::Read).with_state("x".repeat(1025)),
            ),
            ToolAccess::Path(PathAccess::new(folder.path(), AccessMode::Read).with_state("a\0b")),
        ];

        for access in broken {
            assert_eq!(
                core_accesses("shell", ToolEffect::SideEffects, vec![access.clone()]),
                Err(invalid()),
                "{access:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_unc_path_is_refused_before_any_access_to_the_file_system() {
        let refused = core_accesses(
            "shell",
            ToolEffect::ReadsFiles,
            vec![read(Path::new(r"\\server\share\repository"))],
        );

        assert!(
            matches!(
                refused,
                Err(PrepareError::Failed(ToolFailure::PathRefused { .. }))
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn authorized_paths_return_to_the_plugin_with_their_state() {
        let accesses = [Access::Path {
            path: "/work/repository".to_owned(),
            mode: AccessMode::Write,
            folder: true,
            exists: true,
            identity: "1:1".to_owned(),
            entries: None,
            state: Some("HEAD 1a".to_owned()),
        }];

        assert_eq!(
            sdk_accesses(&accesses),
            vec![ToolAccess::Path(
                PathAccess::new("/work/repository", AccessMode::Write).with_state("HEAD 1a")
            )]
        );
    }

    /// The installed git as the core found it, with one fixed setting.
    fn found_git() -> HashMap<String, ResolvedProgram> {
        HashMap::from([(
            "git".to_owned(),
            ResolvedProgram {
                path: "/usr/bin/git".to_owned(),
                fixed: vec!["-c".to_owned(), "gc.auto=0".to_owned()],
            },
        )])
    }

    fn hook() -> ProgramEffect {
        ProgramEffect::RunsFolderCode {
            name: "pre-commit".to_owned(),
            source: ".git/hooks/pre-commit".to_owned(),
        }
    }

    fn git_run(folder: &Path, arguments: &[&str]) -> ProgramAccess {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect();
        ProgramAccess::new("git", folder, arguments)
    }

    #[test]
    fn a_program_run_gets_the_path_and_the_fixed_arguments_that_the_core_adds() {
        let folder = tempfile::tempdir().unwrap();
        let run = git_run(folder.path(), &["commit", "-F", "-"])
            .with_effect(hook())
            .with_state("HEAD 1a2b");

        let accesses = super::core_accesses(
            "git",
            ToolEffect::SideEffects,
            vec![ToolAccess::Program(run), write(folder.path())],
            &found_git(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();

        assert_eq!(
            accesses[0],
            Access::Program {
                plugin: "git".to_owned(),
                name: "git".to_owned(),
                program: "/usr/bin/git".to_owned(),
                fixed: vec!["-c".to_owned(), "gc.auto=0".to_owned()],
                arguments: vec!["commit".to_owned(), "-F".to_owned(), "-".to_owned()],
                working_directory: canonical(folder.path()),
                effects: vec![hook()],
                state: Some("HEAD 1a2b".to_owned()),
            }
        );
        assert!(matches!(accesses[1], Access::Path { .. }), "{accesses:?}");
        // The plugin learns the run as the core authorized it.
        assert_eq!(
            sdk_accesses(&accesses[..1]),
            vec![ToolAccess::Program(
                git_run(Path::new(&canonical(folder.path())), &["commit", "-F", "-"])
                    .with_effect(hook())
                    .with_state("HEAD 1a2b")
            )]
        );
    }

    #[test]
    fn a_program_run_that_breaks_the_sdk_s_rules_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let run = |arguments: &[&str]| git_run(folder.path(), arguments);
        let discards = |count: u32, items: usize| ProgramEffect::DiscardsWork {
            work: DiscardedWork::UncommittedChanges,
            count,
            items: (0..items).map(|item| format!("file-{item}")).collect(),
            snapshot: true,
        };
        let network = |endpoint: &str| ProgramEffect::Network {
            endpoint: endpoint.to_owned(),
        };
        let many: Vec<String> = (0..257).map(|number| number.to_string()).collect();
        let long = "x".repeat(32 * 1024 + 1);
        let broken = [
            ProgramAccess::new("pandoc", folder.path(), Vec::new()),
            run(&["commit", "a\0b"]),
            ProgramAccess::new("git", folder.path(), many),
            run(&[long.as_str()]),
            git_run(Path::new("relative"), &["status"]),
            run(&["status"]).with_state(""),
            run(&["push"]).with_effect(network("")),
            run(&["push"]).with_effect(network("https://user:token@example.com/repo.git")),
            run(&["reset"]).with_effect(discards(21, 21)),
            run(&["reset"]).with_effect(discards(1, 2)),
        ];

        for access in broken {
            assert_eq!(
                super::core_accesses(
                    "shell",
                    ToolEffect::SideEffects,
                    vec![ToolAccess::Program(access.clone())],
                    &found_git(),
                    &HashMap::new(),
                    &HashMap::new()
                ),
                Err(invalid()),
                "{access:?}"
            );
        }
        let mut too_many = run(&["commit"]);

        for _ in 0..33 {
            too_many = too_many.with_effect(hook());
        }
        assert_eq!(
            super::core_accesses(
                "shell",
                ToolEffect::SideEffects,
                vec![ToolAccess::Program(too_many)],
                &found_git(),
                &HashMap::new(),
                &HashMap::new()
            ),
            Err(invalid())
        );
        // A tool that only reads files never runs a program.
        assert_eq!(
            super::core_accesses(
                "shell",
                ToolEffect::ReadsFiles,
                vec![ToolAccess::Program(run(&["status"]))],
                &found_git(),
                &HashMap::new(),
                &HashMap::new()
            ),
            Err(invalid())
        );
        let missing = super::core_accesses(
            "shell",
            ToolEffect::SideEffects,
            vec![ToolAccess::Program(git_run(
                &folder.path().join("missing"),
                &["status"],
            ))],
            &found_git(),
            &HashMap::new(),
            &HashMap::new(),
        );
        assert!(
            matches!(
                missing,
                Err(PrepareError::Failed(ToolFailure::NotFound { .. }))
            ),
            "{missing:?}"
        );
    }

    #[test]
    fn only_a_password_before_the_host_counts_as_one() {
        for endpoint in [
            "https://user:token@example.com/repo.git",
            "https://:token@example.com",
            "ssh://git:secret@example.com:22/repo.git",
        ] {
            assert!(holds_password(endpoint), "{endpoint}");
        }
        for endpoint in [
            "https://example.com/repo.git",
            "ssh://git@example.com:22/repo.git",
            "git@example.com:owner/repo.git",
            "https://example.com/path:with@colon",
            "file:///srv/repo.git",
        ] {
            assert!(!holds_password(endpoint), "{endpoint}");
        }
    }

    #[test]
    fn a_marker_names_one_entry_of_a_folder() {
        for marker in [".git", "Cargo.toml", "x", &"m".repeat(64)] {
            assert!(is_valid_marker(marker), "{marker}");
        }
        for marker in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            "c:",
            "x\u{0}",
            &"m".repeat(65),
        ] {
            assert!(!is_valid_marker(marker), "{marker}");
        }
    }

    #[test]
    fn a_marker_in_the_workspace_or_a_folder_above_it_is_found() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repository");
        let project = repository.join("crates").join("app");
        let elsewhere = root.path().join("elsewhere");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        // A file counts as well as a folder, as `.git` is a file in a linked
        // worktree.
        fs::write(repository.join(MARKER), b"gitdir: elsewhere").unwrap();

        assert!(holds_marker(&repository, MARKER));
        assert!(holds_marker(&project, MARKER));
        assert!(!holds_marker(&elsewhere, MARKER));
    }

    fn project_at(folder: &Path) -> ProjectView {
        ProjectView {
            id: ProjectId::parse("0199e0f2-0000-7000-8000-000000000001").unwrap(),
            name: "app".to_owned(),
            folder: canonical(folder),
            created_at: UtcMillis::from_millis(0),
        }
    }

    #[test]
    fn each_offering_decides_from_the_conversation_s_workspace() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repository");
        let other = root.path().join("other");
        fs::create_dir_all(repository.join("app")).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::create_dir(repository.join(MARKER)).unwrap();

        let in_repository = project_at(&repository.join("app"));
        let outside = project_at(&other);
        let general = Availability::of_projects(None, &[]);
        let marked = ToolOffering::WhereWorkspaceHolds(MARKER.to_owned());
        // What one run found for each workspace.
        let found = Mutex::new(HashMap::new());
        let fresh = || Mutex::new(HashMap::new());

        assert!(is_offered(&ToolOffering::Always, &fresh(), &general));
        assert!(!is_offered(&ToolOffering::InWorkspace, &fresh(), &general));
        assert!(is_offered(
            &ToolOffering::InWorkspace,
            &fresh(),
            &Availability::of_projects(Some(&outside), &[])
        ));
        assert!(is_offered(
            &marked,
            &found,
            &Availability::of_projects(Some(&in_repository), &[])
        ));
        assert!(!is_offered(
            &marked,
            &found,
            &Availability::of_projects(Some(&outside), &[])
        ));
        assert!(!is_offered(&marked, &found, &general));
        // A run keeps what it found for a workspace; the next run looks again.
        fs::create_dir(other.join(MARKER)).unwrap();

        let in_other = Availability::of_projects(Some(&outside), &[]);
        assert!(!is_offered(&marked, &found, &in_other));
        assert!(is_offered(&marked, &fresh(), &in_other));
    }

    #[test]
    fn card_data_stays_as_an_object_within_its_limit_and_failure_codes_keep_the_rules() {
        assert_eq!(
            card_data("shell", Some(json!({ "files": 2 }))),
            Some(r#"{"files":2}"#.to_owned())
        );
        assert_eq!(card_data("shell", Some(json!([1, 2]))), None);
        assert_eq!(
            card_data(
                "shell",
                Some(json!({ "text": "x".repeat(MAX_TOOL_DATA_BYTES) }))
            ),
            None
        );
        assert_eq!(card_data("shell", None), None);
        assert_eq!(
            kept_code("shell", "merge_conflicts".to_owned()),
            "merge_conflicts"
        );
        assert_eq!(kept_code("shell", "Bad-Code".to_owned()), "failed");
    }

    #[test]
    fn a_refusal_with_a_code_ends_the_call_and_one_without_never_runs() {
        assert_eq!(
            refused(
                "shell",
                "This folder is not in a repository.".to_owned(),
                Some("not_a_repository".to_owned()),
                1000
            ),
            PrepareError::Ended(Box::new(Done {
                outcome: ToolOutcome::Plugin {
                    plugin: "shell".to_owned(),
                    data: None,
                    failure: Some("not_a_repository".to_owned()),
                    uncertain: false,
                },
                output: "This folder is not in a repository.".to_owned(),
                archives: Vec::new(),
                images: Vec::new(),
                cited: Vec::new(),
            }))
        );
        for code in [None, Some("Not Valid".to_owned())] {
            assert_eq!(
                refused("shell", "the path is empty".to_owned(), code, 1000),
                PrepareError::InvalidArguments {
                    detail: "the path is empty".to_owned()
                }
            );
        }
    }

    fn remote(target: &str, label: &str, command: &str) -> ToolAccess {
        ToolAccess::RemoteCommand(RemoteCommandAccess::new(
            target.to_owned(),
            label.to_owned(),
            "deploy@build-box.lan:22".to_owned(),
            "SHA256:x".to_owned(),
            command.to_owned(),
        ))
    }

    /// A remote command that runs in the background.
    fn background(target: &str, label: &str, command: &str) -> ToolAccess {
        ToolAccess::RemoteCommand(
            RemoteCommandAccess::new(
                target.to_owned(),
                label.to_owned(),
                "deploy@build-box.lan:22".to_owned(),
                "SHA256:x".to_owned(),
                command.to_owned(),
            )
            .in_background(),
        )
    }

    fn invalid() -> PrepareError {
        PrepareError::Failed(ToolFailure::PluginInvalid {
            plugin: "shell".to_owned(),
        })
    }

    #[test]
    fn a_tool_with_side_effects_never_reaches_the_explore_agent() {
        let reads = tool("notes_find");
        let reads_files = tool("git_log").with_file_reads();
        let acts = tool("run_on_host").with_side_effects();
        let offered = |entry: &PluginTool| -> Vec<&str> {
            [CONVERSATION, EXPLORE, GENERAL]
                .iter()
                .filter(|agent| offers(entry, agent))
                .map(|agent| agent.base)
                .collect()
        };

        assert_eq!(offered(&reads), ["conversation", "explore", "general"]);
        assert_eq!(
            offered(&reads_files),
            ["conversation", "explore", "general"]
        );
        assert_eq!(offered(&acts), ["conversation", "general"]);
    }

    #[test]
    fn a_remote_command_becomes_the_core_s_access_with_the_plugin_s_id() {
        let accesses = core_accesses(
            "shell",
            ToolEffect::SideEffects,
            vec![remote("key-1", "build-box", "uptime")],
        )
        .unwrap();

        assert_eq!(
            accesses,
            vec![Access::RemoteCommand {
                plugin: "shell".to_owned(),
                target: "key-1".to_owned(),
                label: "build-box".to_owned(),
                endpoint: "deploy@build-box.lan:22".to_owned(),
                identity: "SHA256:x".to_owned(),
                command: "uptime".to_owned(),
                background: false,
            }]
        );
    }

    #[test]
    fn a_remote_command_in_the_background_keeps_its_mode_both_ways() {
        let accesses = core_accesses(
            "shell",
            ToolEffect::SideEffects,
            vec![background("key-1", "build-box", "journalctl -f")],
        )
        .unwrap();

        assert!(matches!(
            &accesses[..],
            [Access::RemoteCommand {
                background: true,
                ..
            }]
        ));
        assert_eq!(
            sdk_accesses(&accesses),
            vec![background("key-1", "build-box", "journalctl -f")]
        );
    }

    #[test]
    fn accesses_that_break_the_sdk_s_rules_are_refused() {
        let cases = [
            (
                ToolEffect::ReadsOwnData,
                vec![remote("key-1", "box", "uptime")],
            ),
            (ToolEffect::SideEffects, Vec::new()),
            (ToolEffect::SideEffects, vec![remote("", "box", "uptime")]),
            (ToolEffect::SideEffects, vec![remote("key-1", "", "uptime")]),
            (
                ToolEffect::SideEffects,
                vec![remote("key-1", "box\u{7}", "uptime")],
            ),
            (ToolEffect::SideEffects, vec![remote("key-1", "box", "   ")]),
            (
                ToolEffect::SideEffects,
                vec![remote("key-1", "box", "up\0time")],
            ),
            (
                ToolEffect::SideEffects,
                vec![remote(&"k".repeat(129), "box", "uptime")],
            ),
            (
                ToolEffect::SideEffects,
                (0..17).map(|_| remote("key-1", "box", "uptime")).collect(),
            ),
            // A call hands the core one command in the background at most.
            (
                ToolEffect::SideEffects,
                vec![
                    background("key-1", "box", "journalctl -f"),
                    background("key-1", "box", "tail -f /var/log/syslog"),
                ],
            ),
        ];

        for (effect, accesses) in cases {
            assert_eq!(
                core_accesses("shell", effect, accesses.clone()),
                Err(invalid()),
                "{effect:?} {accesses:?}"
            );
        }
        // A command may span lines; it then only offers "Allow once".
        let multiline = core_accesses(
            "shell",
            ToolEffect::SideEffects,
            vec![remote("key-1", "box", "cd /srv\nmake")],
        );
        assert_eq!(multiline.map(|accesses| accesses.len()), Ok(1));
        assert_eq!(
            core_accesses("shell", ToolEffect::ReadsOwnData, Vec::new()),
            Ok(Vec::new())
        );
    }

    fn server_url(url: &str) -> ToolServerEndpoint {
        ToolServerEndpoint::Url {
            url: url.to_owned(),
        }
    }

    fn server_program(program: &str, arguments: &[&str]) -> ToolServerEndpoint {
        ToolServerEndpoint::Program {
            program: program.to_owned(),
            arguments: arguments
                .iter()
                .map(|argument| (*argument).to_owned())
                .collect(),
        }
    }

    /// A call of a tool server's tool, as a plugin prepares it.
    fn server_call(label: &str, endpoint: ToolServerEndpoint, tool: &str) -> ExternalToolAccess {
        ExternalToolAccess::new(
            "server-1".to_owned(),
            label.to_owned(),
            endpoint,
            tool.to_owned(),
            r#"{"title":"Crash"}"#.to_owned(),
        )
    }

    #[test]
    fn a_tool_servers_call_becomes_the_core_s_access_with_its_hints_sorted_once() {
        let call = server_call(
            "Issues",
            server_url("https://mcp.example.com/mcp"),
            "create_issue",
        )
        .with_title("Create an issue");
        let prepared = call.clone().with_hints(vec![
            ToolHint::OpenWorld,
            ToolHint::ReadOnly,
            ToolHint::OpenWorld,
        ]);

        let accesses = core_accesses(
            "shell",
            ToolEffect::SideEffects,
            vec![ToolAccess::ExternalTool(prepared)],
        )
        .unwrap();

        assert_eq!(
            accesses,
            vec![Access::ExternalTool {
                plugin: "shell".to_owned(),
                target: "server-1".to_owned(),
                label: "Issues".to_owned(),
                endpoint: server_url("https://mcp.example.com/mcp"),
                tool: "create_issue".to_owned(),
                title: Some("Create an issue".to_owned()),
                arguments: r#"{"title":"Crash"}"#.to_owned(),
                arguments_cut: false,
                hints: vec![ToolHint::ReadOnly, ToolHint::OpenWorld],
            }]
        );
        assert_eq!(
            sdk_accesses(&accesses),
            vec![ToolAccess::ExternalTool(
                call.with_hints(vec![ToolHint::ReadOnly, ToolHint::OpenWorld])
            )]
        );
    }

    #[test]
    fn a_tool_servers_call_that_breaks_the_rules_or_could_carry_a_credential_is_refused() {
        let url = server_url("https://mcp.example.com/mcp");
        let mut cut = server_call("Issues", url.clone(), "create_issue");
        cut.arguments = "{\"title\":\"\0\"}".to_owned();

        let calls = [
            server_call("", url.clone(), "create_issue"),
            server_call("Iss\u{7}ues", url.clone(), "create_issue"),
            server_call("Issues", url.clone(), ""),
            server_call("Issues", url.clone(), &"t".repeat(129)),
            server_call("Issues", url.clone(), "create_issue").with_title("t".repeat(257)),
            cut,
            server_call("Issues", server_program("", &[]), "create_issue"),
            server_call(
                "Issues",
                server_program("npx", &["-y", "a\0b"]),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("ftp://mcp.example.com/mcp"),
                "create_issue",
            ),
            server_call("Issues", server_url("file:///tmp/server"), "create_issue"),
            server_call("Issues", server_url("https://"), "create_issue"),
            server_call("Issues", server_url("mcp.example.com/mcp"), "create_issue"),
            server_call(
                "Issues",
                server_url("https://mcp.example.com/m cp"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://deploy:hunter2@mcp.example.com/mcp"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://deploy@mcp.example.com/mcp"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://mcp.example.com/mcp?api_key=abc"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://mcp.example.com/mcp?team=1&accessToken=abc"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://mcp.example.com/mcp?client%5Fsecret=abc"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url("https://mcp.example.com/mcp#token=abc"),
                "create_issue",
            ),
            server_call(
                "Issues",
                server_url(&format!("https://mcp.example.com/{}", "a".repeat(8 * 1024))),
                "create_issue",
            ),
        ];

        for call in calls {
            assert_eq!(
                core_accesses(
                    "shell",
                    ToolEffect::SideEffects,
                    vec![ToolAccess::ExternalTool(call.clone())]
                ),
                Err(invalid()),
                "{call:?}"
            );
        }
        // A tool that reads only its own data hands the core no access.
        assert_eq!(
            core_accesses(
                "shell",
                ToolEffect::ReadsOwnData,
                vec![ToolAccess::ExternalTool(server_call(
                    "Issues",
                    url,
                    "create_issue"
                ))]
            ),
            Err(invalid())
        );
    }

    #[test]
    fn a_tool_server_at_a_plain_url_or_a_program_is_accepted() {
        let endpoints = [
            server_url("https://mcp.example.com/mcp?version=2&keyboard=us"),
            server_url("http://127.0.0.1:3000/mcp"),
            server_url("https://[::1]:8443/mcp"),
            server_program("npx", &["-y", "@modelcontextprotocol/server-everything"]),
            server_program("C:\\Tools\\server.exe", &[]),
        ];

        for endpoint in endpoints {
            let accesses = core_accesses(
                "shell",
                ToolEffect::SideEffects,
                vec![ToolAccess::ExternalTool(server_call(
                    "Issues",
                    endpoint.clone(),
                    "create_issue",
                ))],
            );
            assert_eq!(
                accesses.map(|accesses| accesses.len()),
                Ok(1),
                "{endpoint:?}"
            );
        }
    }

    #[test]
    fn only_archives_under_reserved_ids_with_a_name_and_within_the_limit_are_kept() {
        let id = |number: u32| {
            ArchiveId::parse(&format!("0199e0f2-0000-7000-8000-{number:012}")).unwrap()
        };
        let reserved = [id(1), id(2)];
        let archives = vec![
            ToolArchive::new(id(1), "stdout", "out".to_owned()),
            // The same ID twice, an ID that was not reserved, no name and too
            // much content are left out.
            ToolArchive::new(id(1), "stdout", "again".to_owned()),
            ToolArchive::new(id(3), "stderr", "err".to_owned()),
            ToolArchive::new(id(2), "", "err".to_owned()),
            ToolArchive::new(id(2), "stderr", "x".repeat(MAX_TOOL_ARCHIVE_BYTES + 1)),
        ];

        let kept = kept_archives("shell", &reserved, archives);

        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, id(1));
        assert_eq!(kept[0].content, "out");
    }

    /// A tool with a name and a schema, which the checks read and nothing
    /// runs.
    #[derive(Debug)]
    struct Named {
        name: String,
        parameters: Value,
    }

    impl Tool for Named {
        fn spec(&self) -> ToolSpec {
            ToolSpec::new(self.name.clone(), "Does nothing.", self.parameters.clone())
        }

        fn prepare(
            &self,
            _call: ToolCall,
        ) -> BoxFuture<'static, Result<Vec<ToolAccess>, ToolRefusal>> {
            async { Err(ToolRefusal::new("nothing runs")) }.boxed()
        }

        fn execute(&self, _execution: ToolExecution) -> BoxFuture<'static, ToolResult> {
            async { ToolResult::new("Nothing ran.") }.boxed()
        }
    }

    fn tool(name: &str) -> PluginTool {
        with_schema(name, json!({ "type": "object", "properties": {} }))
    }

    fn with_schema(name: &str, parameters: Value) -> PluginTool {
        PluginTool::new(
            Arc::new(Named {
                name: name.to_owned(),
                parameters,
            }),
            AgentSelector::Every,
        )
    }

    /// A plugin's child agent, which the core does not know.
    const REVIEWER: AgentDefinition = AgentDefinition {
        name: Cow::Borrowed("reviewer"),
        base: "reviewer",
        ..EXPLORE
    };

    #[test]
    fn each_selector_offers_the_tool_to_its_agents() {
        let agents = [CONVERSATION, EXPLORE, GENERAL, REVIEWER];
        let offered = |selector: AgentSelector| -> Vec<&str> {
            agents
                .iter()
                .filter(|agent| offered_to(&selector, agent))
                .map(|agent| agent.base)
                .collect()
        };

        assert_eq!(offered(AgentSelector::Conversations), ["conversation"]);
        assert_eq!(
            offered(AgentSelector::ChildAgents),
            ["explore", "general", "reviewer"]
        );
        assert_eq!(
            offered(AgentSelector::Every),
            ["conversation", "explore", "general", "reviewer"]
        );
        assert_eq!(
            offered(AgentSelector::Agents(vec![
                "reviewer".to_owned(),
                "explore".to_owned(),
                "missing".to_owned(),
            ])),
            ["explore", "reviewer"]
        );
        assert_eq!(
            offered(AgentSelector::Agents(Vec::new())),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn the_check_refuses_core_task_executor_and_taken_names_invalid_names_and_the_activity() {
        let registry = ToolRegistry::with_system_tools();
        // The point and the code of the check's refusal, and whether its
        // detail names the refused tool.
        let check = |tools: &[PluginTool]| {
            check_plugin_tools(
                &registry,
                "notes",
                &["echo_text"],
                &["delegate_task"],
                tools,
            )
            .err()
            .map(|refusal| {
                let named = tools
                    .iter()
                    .any(|tool| refusal.detail.contains(tool.spec.name.as_str()));
                (refusal.point, refusal.code, named)
            })
        };
        let duplicate = |_name: &str| Some(("tools", ID_TAKEN, true));

        assert_eq!(check(&[tool("notes_find"), tool("notes_add")]), None);
        assert_eq!(check(&[tool("read_file")]), duplicate("read_file"));
        assert_eq!(check(&[tool("start_task")]), duplicate("start_task"));
        assert_eq!(
            check(&[tool("wait_for_tasks")]),
            duplicate("wait_for_tasks")
        );
        assert_eq!(check(&[tool("ask_owner")]), duplicate("ask_owner"));
        assert_eq!(check(&[tool("echo_text")]), duplicate("echo_text"));
        assert_eq!(check(&[tool("delegate_task")]), duplicate("delegate_task"));
        assert_eq!(
            check(&[tool("notes_find"), tool("notes_find")]),
            duplicate("notes_find")
        );
        assert_eq!(
            check(&[tool("notes_find"), tool("Notes-Add")]),
            Some(("tools", INVALID_NAME, true))
        );
        assert_eq!(
            check(&[with_schema(
                "notes_label",
                json!({
                    "type": "object",
                    "properties": { "activity": { "type": "string" } },
                }),
            )]),
            Some(("tools", RESERVED_ARGUMENT, true))
        );
        assert_eq!(
            check(&[tool("notes_find")
                .offered_where(ToolOffering::WhereWorkspaceHolds("../outside".to_owned()))]),
            Some(("tools", INVALID_NAME, true))
        );
        assert_eq!(
            check(&[tool("notes_find")
                .offered_where(ToolOffering::WhereWorkspaceHolds(".git".to_owned()))]),
            None
        );
        for own in ["notes", "notes.pages"] {
            assert_eq!(
                check(&[
                    tool("notes_find").offered_where(ToolOffering::WhereAttached(own.to_owned()))
                ]),
                None,
                "{own}"
            );
        }
        for foreign in ["wiki", "notesx", ""] {
            assert_eq!(
                check(&[tool("notes_find")
                    .offered_where(ToolOffering::WhereAttached(foreign.to_owned()))]),
                Some(("tools", ID_NOT_OWNED, true)),
                "{foreign}"
            );
        }
    }

    #[test]
    fn a_tool_where_attachments_are_is_offered_with_its_provider_s_keys_only() {
        let attachment = |provider: &str, key: &str| Attachment {
            provider: provider.to_owned(),
            key: key.to_owned(),
            label: key.to_uppercase(),
        };
        let attached = [
            attachment("notebooks", "n1"),
            attachment("wiki", "w1"),
            attachment("notebooks", "n2"),
        ];
        let offering = ToolOffering::WhereAttached("notebooks".to_owned());
        let with = Availability {
            attachments: &attached,
            ..Availability::of_projects(None, &[])
        };
        let without = Availability {
            attachments: &attached[1..2],
            ..Availability::of_projects(None, &[])
        };
        let markers = Mutex::new(HashMap::new());

        assert!(is_offered(&offering, &markers, &with));
        assert!(!is_offered(&offering, &markers, &without));
        assert!(!is_offered(
            &offering,
            &markers,
            &Availability::of_projects(None, &[])
        ));
        assert_eq!(reached_keys(&offering, &attached), ["n1", "n2"]);
        assert_eq!(
            reached_keys(&ToolOffering::Always, &attached),
            Vec::<String>::new()
        );
        assert!(offering_is_owned("notebooks", &offering));
        assert!(!offering_is_owned("wiki", &offering));
    }

    #[test]
    fn an_output_within_the_limit_stays_and_a_longer_one_is_cut_at_a_character_with_a_note() {
        let limit = 300;
        let short = "é".repeat(limit / 2);
        // An odd start puts every cut of the two-byte characters between
        // their bytes, unless the cut moves to a character.
        let long = format!("x{}", "é".repeat(limit));

        let kept = within_limit(short.clone(), limit);
        let cut = within_limit(long.clone(), limit);

        assert_eq!(kept, short);
        let note = format!("\n{}", texts::plugin_output_cut(long.len()));
        let head = cut
            .strip_suffix(&note)
            .expect("the output ends with the note");
        assert!(long.starts_with(head));
        // The head fills the room before the note, but for the byte of a
        // character that did not fit.
        let room = limit - note.len();
        assert!(
            head.len() == room || head.len() + 1 == room,
            "{}",
            head.len()
        );
        assert!(cut.len() <= limit, "{}", cut.len());
    }

    fn sample_network_request() -> NetworkRequestAccess {
        NetworkRequestAccess::new(
            "0199e0f2-0000-7000-8000-0000000000c1".to_owned(),
            "Billing API".to_owned(),
            "0199e0f2-0000-7000-8000-0000000000d1".to_owned(),
            "Create invoice".to_owned(),
            "http".to_owned(),
            "POST".to_owned(),
            "https://api.example.com".to_owned(),
            "https://api.example.com/v1/invoices?api_key=%5Bredacted%5D&limit=10".to_owned(),
            r#"{"headers":{"Authorization":"[redacted]"}}"#.to_owned(),
        )
    }

    #[test]
    fn a_valid_network_request_maps_to_core_access_and_back_and_rejects_broken_fields() {
        let prepared = sample_network_request();
        let core = super::core_accesses(
            "network",
            ToolEffect::SideEffects,
            vec![ToolAccess::NetworkRequest(prepared.clone())],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();

        assert_eq!(core.len(), 1);
        assert_eq!(
            sdk_accesses(&core),
            vec![ToolAccess::NetworkRequest(prepared.clone())]
        );

        let mut bad_protocol = prepared.clone();
        "HTTP".clone_into(&mut bad_protocol.protocol);

        let mut bad_method = prepared.clone();
        "post".clone_into(&mut bad_method.method);

        let mut bad_origin = prepared.clone();
        "https://api.example.com/v1".clone_into(&mut bad_origin.origin);

        let mut mismatched_origin = prepared.clone();
        "https://other.example.com/v1/invoices".clone_into(&mut mismatched_origin.target_url);

        let mut url_with_userinfo = prepared.clone();
        "https://user:pass@api.example.com/v1/invoices"
            .clone_into(&mut url_with_userinfo.target_url);

        let mut unredacted_secret_query = prepared.clone();
        "https://api.example.com/v1/invoices?api_key=sk_live_secret"
            .clone_into(&mut unredacted_secret_query.target_url);

        let mut bad_summary = prepared;
        bad_summary.summary.push('\0');

        for broken in [
            bad_protocol,
            bad_method,
            bad_origin,
            mismatched_origin,
            url_with_userinfo,
            unredacted_secret_query,
            bad_summary,
        ] {
            let result = super::core_accesses(
                "network",
                ToolEffect::SideEffects,
                vec![ToolAccess::NetworkRequest(broken.clone())],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            );
            assert!(
                matches!(
                    result,
                    Err(PrepareError::Failed(ToolFailure::PluginInvalid { .. }))
                ),
                "{broken:?} -> {result:?}"
            );
        }
    }

    fn sample_proxmox_vm() -> ProxmoxVmAccess {
        ProxmoxVmAccess::new(
            "0199e0f2-0000-7000-8000-0000000000p1".to_owned(),
            "Home Lab".to_owned(),
            "https://pve.lan:8006".to_owned(),
            format!("sha256:{}", "a".repeat(64)),
            "pve1".to_owned(),
            101,
            "debian-test".to_owned(),
            ProxmoxVmScope::Config,
            "attach_iso".to_owned(),
            "Attach local:iso/debian.iso to ide2".to_owned(),
        )
    }

    #[test]
    fn a_valid_proxmox_vm_access_maps_to_core_access_and_back_and_rejects_broken_fields() {
        let prepared = sample_proxmox_vm();
        let core = super::core_accesses(
            "proxmox",
            ToolEffect::SideEffects,
            vec![ToolAccess::ProxmoxVm(prepared.clone())],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();

        assert_eq!(core.len(), 1);
        assert_eq!(
            sdk_accesses(&core),
            vec![ToolAccess::ProxmoxVm(prepared.clone())]
        );

        let mut os_trust = prepared.clone();
        "os_trust".clone_into(&mut os_trust.identity);
        assert_eq!(
            super::core_accesses(
                "proxmox",
                ToolEffect::SideEffects,
                vec![ToolAccess::ProxmoxVm(os_trust)],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            )
            .unwrap()
            .len(),
            1
        );

        let mut http_endpoint = prepared.clone();
        "http://pve.lan:8006".clone_into(&mut http_endpoint.endpoint);

        let mut endpoint_with_path = prepared.clone();
        "https://pve.lan:8006/api2".clone_into(&mut endpoint_with_path.endpoint);

        let mut bad_identity = prepared.clone();
        "sha256:ABCDEF".clone_into(&mut bad_identity.identity);

        let mut bad_node = prepared.clone();
        "../pve1".clone_into(&mut bad_node.node);

        let mut zero_vmid = prepared.clone();
        zero_vmid.vmid = 0;

        let mut bad_action = prepared.clone();
        "AttachIso".clone_into(&mut bad_action.action);

        let mut bad_summary = prepared;
        bad_summary.summary.push('\0');

        for broken in [
            http_endpoint,
            endpoint_with_path,
            bad_identity,
            bad_node,
            zero_vmid,
            bad_action,
            bad_summary,
        ] {
            let result = super::core_accesses(
                "proxmox",
                ToolEffect::SideEffects,
                vec![ToolAccess::ProxmoxVm(broken.clone())],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            );
            assert!(
                matches!(
                    result,
                    Err(PrepareError::Failed(ToolFailure::PluginInvalid { .. }))
                ),
                "{broken:?} -> {result:?}"
            );
        }
    }

    fn sample_jenkins_job() -> JenkinsJobAccess {
        JenkinsJobAccess::new(
            "0199e0f2-0000-7000-8000-0000000000j1".to_owned(),
            "Corp CI".to_owned(),
            "https://ci.example.com/jenkins".to_owned(),
            format!("sha256:{}", "c".repeat(64)),
            "team-a/backend/main".to_owned(),
            JenkinsJobScope::Build,
            "trigger_build".to_owned(),
            r#"{"parameters":{"ENV":"staging"}}"#.to_owned(),
        )
    }

    #[test]
    fn a_valid_jenkins_job_access_maps_to_core_access_and_back_and_rejects_broken_fields() {
        let prepared = sample_jenkins_job();
        let core = super::core_accesses(
            "jenkins",
            ToolEffect::SideEffects,
            vec![ToolAccess::JenkinsJob(prepared.clone())],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        )
        .unwrap();

        assert_eq!(core.len(), 1);
        assert_eq!(
            sdk_accesses(&core),
            vec![ToolAccess::JenkinsJob(prepared.clone())]
        );

        let mut os_trust = prepared.clone();
        "os_trust".clone_into(&mut os_trust.identity);
        assert_eq!(
            super::core_accesses(
                "jenkins",
                ToolEffect::SideEffects,
                vec![ToolAccess::JenkinsJob(os_trust)],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            )
            .unwrap()
            .len(),
            1
        );

        let mut local_http = prepared.clone();
        "http://127.0.0.1:8080/jenkins".clone_into(&mut local_http.endpoint);
        "http_local".clone_into(&mut local_http.identity);
        assert_eq!(
            super::core_accesses(
                "jenkins",
                ToolEffect::SideEffects,
                vec![ToolAccess::JenkinsJob(local_http)],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            )
            .unwrap()
            .len(),
            1
        );

        let mut public_http = prepared.clone();
        "http://ci.example.com".clone_into(&mut public_http.endpoint);
        "http_local".clone_into(&mut public_http.identity);

        let mut trailing_slash = prepared.clone();
        "https://ci.example.com/jenkins/".clone_into(&mut trailing_slash.endpoint);

        let mut endpoint_userinfo = prepared.clone();
        "https://user:token@ci.example.com".clone_into(&mut endpoint_userinfo.endpoint);

        let mut https_with_http_identity = prepared.clone();
        "http_local".clone_into(&mut https_with_http_identity.identity);

        let mut traversal_job = prepared.clone();
        "team/../script".clone_into(&mut traversal_job.job_path);

        let mut query_job = prepared.clone();
        "team/api?token=1".clone_into(&mut query_job.job_path);

        let mut bad_action = prepared.clone();
        "TriggerBuild".clone_into(&mut bad_action.action);

        let mut bad_summary = prepared;
        bad_summary.summary.push('\0');

        for broken in [
            public_http,
            trailing_slash,
            endpoint_userinfo,
            https_with_http_identity,
            traversal_job,
            query_job,
            bad_action,
            bad_summary,
        ] {
            let result = super::core_accesses(
                "jenkins",
                ToolEffect::SideEffects,
                vec![ToolAccess::JenkinsJob(broken.clone())],
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            );
            assert!(
                matches!(
                    result,
                    Err(PrepareError::Failed(ToolFailure::PluginInvalid { .. }))
                ),
                "{broken:?} -> {result:?}"
            );
        }
    }
}
