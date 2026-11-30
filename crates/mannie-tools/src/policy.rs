//! The policy that authorizes operations (docs/features/system-tools/
//! operations-and-approvals.md, policy). It is a pure function of the
//! accesses and its inputs, which the runtime reads again for every call, so
//! a change of the project, the settings, a grant or a rule applies from the
//! next call.

use std::path::{Path, PathBuf};

use mannie_types::ceiling::CeilingMode;
use mannie_types::ids::{DatabaseKey, ProjectId};
use mannie_types::tools::{
    Access, AccessMode, ApprovalReason, ApprovalRequest, BrowserCredentialAccess, CommandRule,
    DatabaseHome, Decision, GrantScope, JenkinsJobScope, ProgramEffectKey, ProgramRule,
    ProgramTarget, ProxmoxVmScope, Refusal, RemoteCommandRule, RemoteTarget, RuleProposal,
    StatementClass, TerminalCommandRule, TerminalHost, TerminalTarget, ToolServerEndpoint,
    ToolsError, effect_keys,
};

use crate::ceiling::Ceiling;
use crate::digest::digest;
use crate::paths::{is_inside, is_same_path};
use crate::projects::names_project;
use crate::rules::{
    command_words, remote_command_words, starts_with_words, terminal_command_words,
};

/// The grants that apply to a conversation, by how far they reach.
#[derive(Debug, Clone, Copy, Default)]
pub struct Grants<'a> {
    /// The conversation's own grants.
    pub conversation: &'a [GrantScope],
    /// The grants for every conversation of its project.
    pub project: &'a [GrantScope],
    /// The grants for every conversation.
    pub always: &'a [GrantScope],
}

/// A site decision kept only by the run whose owner made it (ADR-0064).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserSiteConsent {
    plugin: String,
    session: String,
    origin: String,
    allowed: bool,
}

impl BrowserSiteConsent {
    /// Records the origin and session of a browser access.
    pub fn of(access: &Access, allowed: bool) -> Option<Self> {
        let Access::BrowserAction {
            plugin,
            session,
            origin,
            credential: None,
            ..
        } = access
        else {
            return None;
        };
        Some(Self {
            plugin: plugin.clone(),
            session: session.clone(),
            origin: origin.clone(),
            allowed,
        })
    }

    /// Whether this decision covers the access's exact site.
    pub fn covers(&self, access: &Access) -> bool {
        matches!(access, Access::BrowserAction { plugin, session, origin, credential: None, .. }
            if *plugin == self.plugin && *session == self.session && *origin == self.origin)
    }
}

/// What the policy decides on.
#[derive(Debug, Clone, Copy)]
pub struct PolicyInputs<'a> {
    /// The conversation's workspace, in canonical form.
    pub workspace: Option<&'a Path>,
    /// Whether changes inside the workspace run without asking.
    pub allow_changes_in_workspace: bool,
    /// Mannie's data and log folders, in canonical form. Every access inside
    /// them asks, so no grant or setting lets the model change the data that
    /// holds the policy (T-18).
    pub protected: &'a [PathBuf],
    /// The canonical folders of the skills that are on in the conversation's
    /// places, inside which reads run without asking (ADR-0061, decision 8).
    /// Empty on a worker, which offers no skills.
    pub skill_folders: &'a [PathBuf],
    /// The grants that apply to the conversation.
    pub grants: Grants<'a>,
    /// The command rules.
    pub rules: &'a [CommandRule],
    /// The rules for commands on remote hosts, each limited to its host
    /// (ADR-0036).
    pub remote_rules: &'a [RemoteCommandRule],
    /// The rules for runs of installed programs, each limited to its
    /// plugin's program and to the effects of the run that it was saved from
    /// (ADR-0038).
    pub program_rules: &'a [ProgramRule],
    /// The rules for commands that a plugin's tool types into terminals,
    /// each limited to its plugin and host (ADR-0053).
    pub terminal_rules: &'a [TerminalCommandRule],
    /// The conversation's project, which "Allow for this project" would
    /// cover.
    pub project: Option<&'a ProjectId>,
    /// The owner's message of the turn, while no tool call of the turn came
    /// before this one, so nothing the model read since can stand in for the
    /// owner's words (ADR-0023, decision 3). A move into a project that it
    /// names runs without a question.
    pub owner_request: Option<&'a str>,
    /// On a worker, its policy ceiling, which takes the place of the
    /// workspace and the rules and can refuse an operation outright
    /// (ADR-0028). `None` on the master.
    pub ceiling: Option<&'a Ceiling>,
    /// On a worker, its name, which an approval request shows.
    pub host: Option<&'a str>,
    /// On the master, whether the conversation is in full access, which the
    /// owner switched on (ADR-0029). Browser sites still ask (ADR-0064).
    /// On a worker, its ceiling's mode decides instead.
    pub full_access: bool,
    /// The browser site decisions of the current run. The runtime never
    /// saves them (ADR-0064).
    pub browser_sites: &'a [BrowserSiteConsent],
}

/// What the policy decided about an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The call touches nothing that needs authorization.
    Unrestricted,
    /// The policy allows the operation. The decision names what allowed it:
    /// the workspace, a grant or a rule.
    Allowed(Decision),
    /// The owner decides. The request is boxed because it is far larger than
    /// the other verdicts.
    Ask(Box<ApprovalRequest>),
    /// The policy forbids the operation.
    Refused(Refusal),
}

/// Decides about an operation. A conversation in full access allows every
/// operation, Mannie's own folders included (ADR-0029, decision 3), except a
/// write on a worker's database whose host does not take the master's full
/// access (ADR-0057, decision 6), unapproved browser sites and requests for
/// browser control (ADR-0064).
/// Otherwise it is allowed only when every
/// access is:
///
/// 1. an access inside Mannie's data or log folders asks;
/// 2. a read inside the workspace is allowed;
/// 3. a change inside the workspace is allowed when the settings say so;
/// 4. a read inside the folder of a skill that is on is allowed (ADR-0061,
///    decision 8);
/// 5. a grant of the conversation, of its project or for every conversation
///    allows what it covers;
/// 6. a rule allows a command it matches, a rule of a remote host a command
///    on that host, and a rule of an installed program a run of that
///    program with the effects that the rule covers;
/// 7. a move into a project that the owner's request names is allowed;
/// 8. a read of a registered database is allowed (ADR-0056, decision 7);
/// 9. everything else asks.
///
/// Commands, here or on a remote host, runs of installed programs and calls
/// of a tool server's tools are never allowed by the workspace, a command
/// with a metacharacter is never allowed by a grant or a rule, a call of a
/// tool server's tool is never allowed by a rule, a move is never
/// granted, and nothing but full access allows a change of a database's
/// schema. A write on a worker's database follows its host (ADR-0057,
/// decision 6): a read-only host refuses it, an ask host's asks and offers
/// only Allow once, and an autonomous host or one in full access takes a
/// grant.
///
/// On a worker, its ceiling decides in place of the workspace and the rules
/// ([`decide_under_ceiling`]): an access that the ceiling forbids refuses the
/// whole operation, and a request offers only "Allow once" and "Deny".
pub fn decide(accesses: &[Access], inputs: &PolicyInputs<'_>) -> Verdict {
    if accesses.is_empty() {
        return Verdict::Unrestricted;
    }

    let full_access = inputs.full_access && inputs.ceiling.is_none();
    let all_full_access = full_access && accesses.iter().all(takes_full_access);

    if all_full_access {
        return Verdict::Allowed(Decision::FullAccess);
    }

    let mut decision = if inputs.ceiling.is_some() {
        Decision::AllowedFolder
    } else {
        Decision::Workspace
    };
    let mut reasons: Vec<ApprovalReason> = Vec::new();
    let mut asking: Vec<&Access> = Vec::new();

    for access in accesses {
        let held = match inputs.ceiling {
            Some(ceiling) => decide_under_ceiling(access, ceiling, inputs),
            None if full_access && takes_full_access(access) => Ok(Decision::FullAccess),
            None => decide_on_master(access, inputs),
        };

        match held {
            Ok(source) => decision = stronger(decision, source),
            Err(Hold::Refuse(refusal)) => return Verdict::Refused(refusal),
            Err(Hold::Ask(reason)) => {
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }

                asking.push(access);
            }
        }
    }

    if asking.is_empty() {
        return Verdict::Allowed(decision);
    }
    if inputs.ceiling.is_some() {
        // A worker grants nothing for longer than once and saves no rule, so
        // nothing that the master sends widens its ceiling (ADR-0028).
        return Verdict::Ask(Box::new(ApprovalRequest {
            digest: digest(accesses),
            reasons,
            grants: Vec::new(),
            rule: None,
            project: None,
            host: inputs.host.map(str::to_owned),
        }));
    }

    let protected = reasons.contains(&ApprovalReason::MannieFolder);
    Verdict::Ask(Box::new(ApprovalRequest {
        digest: digest(accesses),
        grants: if protected {
            Vec::new()
        } else {
            grants_for(&asking)
        },
        rule: if protected { None } else { rule_for(accesses) },
        reasons,
        project: inputs.project.cloned(),
        host: None,
    }))
}

/// Whether the master's full access allows an access: every access but a
/// write or a change of a schema on a worker's database whose host does not
/// take it (ADR-0057, decision 6), browser actions (ADR-0064) and Mannie's own
/// configuration changes (ADR-0081).
fn takes_full_access(access: &Access) -> bool {
    match access {
        Access::BrowserAction { .. } | Access::BrowserControl { .. } | Access::AppConfig { .. } => {
            false
        }
        Access::Database { home, class, .. } => {
            let reads = *class == StatementClass::Read;
            reads || home.takes_full_access()
        }
        Access::Path { .. }
        | Access::Command { .. }
        | Access::Project { .. }
        | Access::RemoteCommand { .. }
        | Access::Program { .. }
        | Access::ExternalTool { .. }
        | Access::TerminalCommand { .. }
        | Access::NetworkRequest { .. }
        | Access::ProxmoxVm { .. }
        | Access::JenkinsJob { .. } => true,
    }
}

/// What allows one access on the master, why it asks, or why it is
/// refused: a write or a change of a schema on a read-only worker's
/// database is refused, as its host would refuse it (ADR-0057, decision 6).
fn decide_on_master(access: &Access, inputs: &PolicyInputs<'_>) -> Result<Decision, Hold> {
    if let Some(site) = inputs.browser_sites.iter().find(|site| site.covers(access)) {
        return if site.allowed {
            Ok(Decision::BrowserSite)
        } else {
            Err(Hold::Refuse(Refusal::BrowserSiteDenied))
        };
    }
    if let Access::Database {
        home:
            DatabaseHome::Worker {
                mode: CeilingMode::ReadOnly,
                ..
            },
        class,
        ..
    } = access
    {
        let writes = *class != StatementClass::Read;

        if writes {
            return Err(Hold::Refuse(Refusal::ReadOnlyHost));
        }
    }

    decide_access(access, inputs).map_err(Hold::Ask)
}

/// Why an access does not run without the owner.
enum Hold {
    /// The owner decides.
    Ask(ApprovalReason),
    /// Nobody can allow it.
    Refuse(Refusal),
}

/// What allows one access on a worker, why it asks, or why it is refused
/// (plugins/workers/docs/host-and-ceiling.md, the ceiling). Reads inside the
/// allowed folders run; read-only refuses every change and command; ask asks
/// for them; autonomous runs changes inside the allowed folders and the
/// commands that a host rule matches; everything else asks. The worker's own
/// folders always ask, and a grant of the task's conversation allows what it
/// covers, as on the master. Full access runs every path and command, the
/// worker's own folders included (ADR-0029, decision 4); a host has no
/// projects in any mode.
fn decide_under_ceiling(
    access: &Access,
    ceiling: &Ceiling,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, Hold> {
    let read_only = ceiling.mode == CeilingMode::ReadOnly;
    let autonomous = ceiling.mode == CeilingMode::Autonomous;
    let full_access = ceiling.mode == CeilingMode::FullAccess;
    let runs_anything = matches!(access, Access::Path { .. } | Access::Command { .. });

    if full_access && runs_anything {
        return Ok(Decision::HostFullAccess);
    }
    match access {
        Access::Path { path, mode, .. } => {
            let path = Path::new(path);

            if mode.changes() && read_only {
                return Err(Hold::Refuse(Refusal::ReadOnlyHost));
            }
            if is_protected(path, inputs) {
                return Err(Hold::Ask(ApprovalReason::MannieFolder));
            }

            let inside = ceiling
                .allowed_folders
                .iter()
                .any(|folder| is_inside(path, folder));

            if inside && (!mode.changes() || autonomous) {
                return Ok(Decision::AllowedFolder);
            }
            if let Some(decision) = granted(&inputs.grants, |grant| covers_path(grant, path, *mode))
            {
                return Ok(decision);
            }

            Err(Hold::Ask(if inside {
                ApprovalReason::HostAsks
            } else {
                ApprovalReason::OutsideAllowedFolders
            }))
        }
        Access::Command {
            command,
            working_directory,
            background,
            ..
        } => {
            if read_only {
                return Err(Hold::Refuse(Refusal::ReadOnlyHost));
            }

            let directory = Path::new(working_directory);

            if is_protected(directory, inputs) {
                return Err(Hold::Ask(ApprovalReason::MannieFolder));
            }

            let Some(words) = command_words(command) else {
                return Err(Hold::Ask(ApprovalReason::Command));
            };

            if let Some(decision) = granted(&inputs.grants, |grant| {
                covers_command(grant, command, directory, *background)
            }) {
                return Ok(decision);
            }

            // The host's rules come from its configuration, and a ceiling
            // that allows a command allows it in the background too, for as
            // long as its task runs (ADR-0041, decision 9).
            let ruled = autonomous
                && ceiling
                    .rules
                    .iter()
                    .any(|rule| rule_matches(rule, &words, directory));

            if ruled {
                return Ok(Decision::HostRule);
            }

            Err(Hold::Ask(ApprovalReason::Command))
        }
        Access::Project { .. } => Err(Hold::Refuse(Refusal::NoProjectsOnHost)),
        // A worker runs no plugins, so no tool of its own reaches a remote
        // host, runs a plugin's program or calls a tool server's tool; the
        // refusals keep every access answered (ADR-0036, ADR-0038,
        // ADR-0043).
        Access::RemoteCommand { .. } => Err(Hold::Refuse(Refusal::NoRemoteCommands)),
        Access::Program { .. } => Err(Hold::Refuse(Refusal::NoProgramsOnHost)),
        Access::ExternalTool { .. } => Err(Hold::Refuse(Refusal::NoExternalTools)),
        Access::TerminalCommand { .. } => Err(Hold::Refuse(Refusal::NoTerminals)),
        Access::Database { .. } => Err(Hold::Refuse(Refusal::NoDatabases)),
        Access::BrowserAction { .. } | Access::BrowserControl { .. } => {
            Err(Hold::Refuse(Refusal::NoBrowser))
        }
        Access::NetworkRequest { .. } => Err(Hold::Refuse(Refusal::NoNetworkRequests)),
        Access::ProxmoxVm { .. } => Err(Hold::Refuse(Refusal::NoProxmox)),
        Access::JenkinsJob { .. } => Err(Hold::Refuse(Refusal::NoJenkins)),
        Access::AppConfig { .. } => Err(Hold::Refuse(Refusal::NoAppConfig)),
    }
}

/// What allows an access of a path on the master, or why it asks.
fn decide_path(
    path: &str,
    mode: AccessMode,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let path = Path::new(path);

    if is_protected(path, inputs) {
        return Err(ApprovalReason::MannieFolder);
    }

    let in_workspace = inputs
        .workspace
        .is_some_and(|workspace| is_inside(path, workspace));

    if in_workspace && (!mode.changes() || inputs.allow_changes_in_workspace) {
        return Ok(Decision::Workspace);
    }

    // The owner installed or turned on the skill, and only reads pass: a
    // change in a skill's folder asks as any other change does.
    let in_skill = inputs
        .skill_folders
        .iter()
        .any(|folder| is_inside(path, folder));

    if in_skill && !mode.changes() {
        return Ok(Decision::Skill);
    }
    if let Some(decision) = granted(&inputs.grants, |grant| covers_path(grant, path, mode)) {
        return Ok(decision);
    }

    Err(match (inputs.workspace, in_workspace) {
        (None, _) => ApprovalReason::NoWorkspace,
        (Some(_), true) => ApprovalReason::ChangeInWorkspace,
        (Some(_), false) => ApprovalReason::OutsideWorkspace,
    })
}

/// What allows one access, or why it asks.
fn decide_access(access: &Access, inputs: &PolicyInputs<'_>) -> Result<Decision, ApprovalReason> {
    match access {
        Access::Path { path, mode, .. } => decide_path(path, *mode, inputs),
        Access::Command {
            command,
            working_directory,
            background,
            ..
        } => {
            let directory = Path::new(working_directory);

            if is_protected(directory, inputs) {
                return Err(ApprovalReason::MannieFolder);
            }

            let Some(words) = command_words(command) else {
                return Err(ApprovalReason::Command);
            };

            if let Some(decision) = granted(&inputs.grants, |grant| {
                covers_command(grant, command, directory, *background)
            }) {
                return Ok(decision);
            }

            let ruled = inputs.rules.iter().any(|rule| {
                covers_mode(rule.background, *background) && rule_matches(rule, &words, directory)
            });

            if ruled {
                return Ok(Decision::Rule);
            }

            Err(ApprovalReason::Command)
        }
        Access::Project { name, folder, .. } => {
            let named = inputs
                .owner_request
                .is_some_and(|request| names_project(request, name, folder));

            if named {
                Ok(Decision::OwnerNamedProject)
            } else {
                Err(ApprovalReason::MoveToProject)
            }
        }
        // The workspace and Mannie's own folders are this machine's, so
        // neither applies on a remote host (ADR-0036).
        Access::RemoteCommand {
            plugin,
            target,
            endpoint,
            command,
            background,
            ..
        } => {
            let Some(words) = remote_command_words(command) else {
                return Err(ApprovalReason::RemoteCommand);
            };
            let host = HostKey {
                plugin,
                target,
                endpoint,
            };

            if let Some(decision) = granted(&inputs.grants, |grant| {
                covers_remote_command(grant, &host, command, *background)
            }) {
                return Ok(decision);
            }

            let ruled = inputs.remote_rules.iter().any(|rule| {
                covers_mode(rule.background, *background)
                    && host.is(&rule.target)
                    && starts_with_words(&words, &rule.words)
            });

            if ruled {
                return Ok(Decision::Rule);
            }

            Err(ApprovalReason::RemoteCommand)
        }
        Access::Program { .. } => decide_program(access, inputs),
        Access::ExternalTool { .. } => decide_external_tool(access, inputs),
        Access::TerminalCommand { .. } => decide_terminal_command(access, inputs),
        Access::Database { .. } => decide_database(access, inputs),
        Access::BrowserAction {
            plugin,
            origin,
            credential,
            ..
        } => decide_browser_access(
            plugin,
            origin,
            credential.as_ref(),
            inputs.grants.conversation,
        ),
        Access::BrowserControl { .. } => Err(ApprovalReason::BrowserControl),
        Access::NetworkRequest { .. } => decide_network_request(access, inputs),
        Access::ProxmoxVm { .. } => decide_proxmox_vm(access, inputs),
        Access::JenkinsJob { .. } => decide_jenkins_job(access, inputs),
        Access::AppConfig {
            security_sensitive, ..
        } => {
            if *security_sensitive {
                Err(ApprovalReason::AppConfigSecurity)
            } else {
                Err(ApprovalReason::AppConfig)
            }
        }
    }
}

/// Browser grants apply only to the exact site or saved credential in a conversation.
fn decide_browser_access(
    plugin: &str,
    origin: &str,
    credential: Option<&BrowserCredentialAccess>,
    grants: &[GrantScope],
) -> Result<Decision, ApprovalReason> {
    let allowed = grants.iter().any(|grant| match (grant, credential) {
        (
            GrantScope::BrowserCredential {
                plugin: allowed_plugin,
                origin: allowed_origin,
                reference,
                ..
            },
            Some(credential),
        ) => {
            let same_site = allowed_plugin == plugin && allowed_origin == origin;
            let same_credential = reference == &credential.reference;
            same_site && same_credential
        }
        (
            GrantScope::BrowserSite {
                plugin: allowed_plugin,
                origin: allowed_origin,
            },
            None,
        ) => {
            let same_plugin = allowed_plugin == plugin;
            let same_origin = allowed_origin == origin;
            same_plugin && same_origin
        }
        _ => false,
    });

    if allowed {
        Ok(Decision::Grant)
    } else if credential.is_some() {
        Err(ApprovalReason::BrowserCredential)
    } else {
        Err(ApprovalReason::BrowserSite)
    }
}

/// What allows a statement on a registered database, or why it asks
/// (ADR-0056, decision 7): a read runs in every conversation; a write runs
/// under a grant of the same statement on the same database, whatever its
/// parameters, where the database's home takes grants; a change of the
/// schema always asks, and no grant covers it. Full access, which [`decide`]
/// checks first, allows each where the home takes it. A database is where
/// the owner registered it, so the workspace does not apply, and the core
/// refuses to register a file in Mannie's own folders.
fn decide_database(access: &Access, inputs: &PolicyInputs<'_>) -> Result<Decision, ApprovalReason> {
    let Access::Database {
        plugin,
        key,
        home,
        statement,
        class,
        ..
    } = access
    else {
        return Err(ApprovalReason::DatabaseWrite);
    };

    match class {
        StatementClass::Read => Ok(Decision::RegisteredDatabase),
        StatementClass::Write if takes_grants(home) => granted(&inputs.grants, |grant| {
            covers_database(grant, plugin, key, statement)
        })
        .ok_or(ApprovalReason::DatabaseWrite),
        StatementClass::Write => Err(ApprovalReason::DatabaseWrite),
        StatementClass::Schema => Err(ApprovalReason::DatabaseSchema),
    }
}

/// Whether a grant of the master covers a write on a database here: on
/// this computer, and on a worker's host in autonomous mode or full access.
/// An ask host takes only the owner's action or Allow once, and a
/// read-only host no write at all (ADR-0057, decisions 5 and 6).
fn takes_grants(home: &DatabaseHome) -> bool {
    match home {
        DatabaseHome::ThisComputer => true,
        DatabaseHome::Worker { mode, .. } => match mode {
            CeilingMode::ReadOnly | CeilingMode::Ask => false,
            CeilingMode::Autonomous | CeilingMode::FullAccess => true,
        },
    }
}

/// Whether a grant covers a write to a registered database: the same
/// statement text on the same database of the same plugin, whatever its
/// parameters (ADR-0056, decision 7).
fn covers_database(grant: &GrantScope, plugin: &str, key: &DatabaseKey, statement: &str) -> bool {
    match grant {
        GrantScope::Database {
            plugin: granted_plugin,
            key: granted_key,
            statement: granted,
            ..
        } => {
            let same_database = granted_plugin == plugin && granted_key == key;
            let same_statement = granted == statement;
            same_database && same_statement
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// What allows a command that a plugin's tool types into a terminal, or why
/// it asks (ADR-0053, decision 5): a grant or a rule given or saved from a
/// terminal command's approval, for the same plugin and host. The workspace
/// never allows one, since the shell's folder is wherever earlier commands
/// left it, and a command with a metacharacter only asks.
fn decide_terminal_command(
    access: &Access,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let Access::TerminalCommand {
        plugin,
        host,
        command,
        ..
    } = access
    else {
        return Err(ApprovalReason::TerminalCommand);
    };
    let Some(words) = terminal_command_words(command, host) else {
        return Err(ApprovalReason::TerminalCommand);
    };

    if let Some(decision) = granted(&inputs.grants, |grant| {
        covers_terminal_command(grant, plugin, host, command)
    }) {
        return Ok(decision);
    }

    let ruled = inputs
        .terminal_rules
        .iter()
        .any(|rule| rule.target.covers(plugin, host) && starts_with_words(&words, &rule.words));

    if ruled {
        return Ok(Decision::Rule);
    }

    Err(ApprovalReason::TerminalCommand)
}

/// What allows a call of a tool server's tool, or why it asks: a grant that
/// covers the same tool of the same server with any arguments. A tool server
/// acts where it runs, so neither the workspace nor Mannie's own folders
/// apply (ADR-0043, decision 4).
fn decide_external_tool(
    access: &Access,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let Access::ExternalTool {
        plugin,
        target,
        endpoint,
        tool,
        ..
    } = access
    else {
        return Err(ApprovalReason::ExternalTool);
    };
    granted(&inputs.grants, |grant| {
        covers_external_tool(grant, plugin, target, endpoint, tool)
    })
    .ok_or(ApprovalReason::ExternalTool)
}

/// What allows a network request from an owner-configured collection, or why
/// it asks: a grant that covers the same saved request with the same protocol,
/// method and canonical origin, with any runtime parameters or body. Neither
/// the workspace nor saved rules apply (ADR-0075, decision 3).
fn decide_network_request(
    access: &Access,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let Some(endpoint) = NetworkEndpointKey::of(access) else {
        return Err(ApprovalReason::NetworkRequest);
    };
    granted(&inputs.grants, |grant| {
        covers_network_request(grant, &endpoint)
    })
    .ok_or(ApprovalReason::NetworkRequest)
}

/// The parts of a saved network request that a grant binds to: its plugin,
/// collection key, request key, protocol, operation method and canonical
/// origin, never display labels or runtime inputs (ADR-0075, decision 3).
struct NetworkEndpointKey<'a> {
    plugin: &'a str,
    collection_id: &'a str,
    request_id: &'a str,
    protocol: &'a str,
    method: &'a str,
    origin: &'a str,
}

impl<'a> NetworkEndpointKey<'a> {
    /// The key of a network request access, or `None` for another access.
    fn of(access: &'a Access) -> Option<Self> {
        let Access::NetworkRequest {
            plugin,
            collection_id,
            request_id,
            protocol,
            method,
            origin,
            ..
        } = access
        else {
            return None;
        };
        Some(Self {
            plugin,
            collection_id,
            request_id,
            protocol,
            method,
            origin,
        })
    }
}

/// What allows an operation on an allowed Proxmox VM, or why it asks: a grant
/// covering the same plugin, server, canonical endpoint, TLS trust identity,
/// VMID and scope. Neither the workspace nor saved rules apply (ADR-0080,
/// decision 5).
fn decide_proxmox_vm(
    access: &Access,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let Some(vm) = ProxmoxVmKey::of(access) else {
        return Err(ApprovalReason::ProxmoxVm);
    };
    let reason = if vm.scope == ProxmoxVmScope::Vnc {
        ApprovalReason::ProxmoxVnc
    } else {
        ApprovalReason::ProxmoxVm
    };
    granted(&inputs.grants, |grant| covers_proxmox_vm(grant, &vm)).ok_or(reason)
}

/// The parts of a Proxmox VM access that a grant binds to: plugin, server key,
/// canonical endpoint, TLS trust identity, VMID and scope, never display labels
/// or action arguments (ADR-0080, decision 5).
struct ProxmoxVmKey<'a> {
    plugin: &'a str,
    server_id: &'a str,
    endpoint: &'a str,
    identity: &'a str,
    vmid: u32,
    scope: ProxmoxVmScope,
}

impl<'a> ProxmoxVmKey<'a> {
    fn of(access: &'a Access) -> Option<Self> {
        let Access::ProxmoxVm {
            plugin,
            server_id,
            endpoint,
            identity,
            vmid,
            scope,
            ..
        } = access
        else {
            return None;
        };
        Some(Self {
            plugin,
            server_id,
            endpoint,
            identity,
            vmid: *vmid,
            scope: *scope,
        })
    }
}

/// What allows a side-effect operation on a Jenkins job, or why it asks: a
/// grant covering the same plugin, server, canonical endpoint, transport trust
/// identity, job path and scope. Neither the workspace nor saved rules apply
/// (ADR-0084, decision 2).
fn decide_jenkins_job(
    access: &Access,
    inputs: &PolicyInputs<'_>,
) -> Result<Decision, ApprovalReason> {
    let Some(job) = JenkinsJobKey::of(access) else {
        return Err(ApprovalReason::JenkinsJob);
    };
    granted(&inputs.grants, |grant| covers_jenkins_job(grant, &job))
        .ok_or(ApprovalReason::JenkinsJob)
}

/// The parts of a Jenkins job access that a grant binds to: plugin, server
/// key, canonical endpoint, transport trust identity, canonical job path and
/// scope, never display labels or action parameters (ADR-0084, decision 2).
struct JenkinsJobKey<'a> {
    plugin: &'a str,
    server_id: &'a str,
    endpoint: &'a str,
    identity: &'a str,
    job_path: &'a str,
    scope: JenkinsJobScope,
}

impl<'a> JenkinsJobKey<'a> {
    fn of(access: &'a Access) -> Option<Self> {
        let Access::JenkinsJob {
            plugin,
            server_id,
            endpoint,
            identity,
            job_path,
            scope,
            ..
        } = access
        else {
            return None;
        };
        Some(Self {
            plugin,
            server_id,
            endpoint,
            identity,
            job_path,
            scope: *scope,
        })
    }
}

/// What allows a run of an installed program, or why it asks: a grant or a
/// rule that covers it, never the workspace, and nothing in Mannie's own
/// folders, where it asks and offers no grant (T-18).
fn decide_program(access: &Access, inputs: &PolicyInputs<'_>) -> Result<Decision, ApprovalReason> {
    let Some(run) = RunKey::of(access) else {
        return Err(ApprovalReason::Program);
    };

    if is_protected(Path::new(run.working_directory), inputs) {
        return Err(ApprovalReason::MannieFolder);
    }
    if let Some(decision) = granted(&inputs.grants, |grant| covers_program(grant, &run)) {
        return Ok(decision);
    }
    if inputs
        .program_rules
        .iter()
        .any(|rule| program_rule_matches(rule, &run))
    {
        return Ok(Decision::Rule);
    }

    Err(ApprovalReason::Program)
}

/// The parts of a run of an installed program that decide what a grant or a
/// rule covers: its plugin, the program's name and path, the arguments, the
/// working directory and the keys of the effects. The effects' counts and
/// items and the run's state never count (ADR-0038, decision 6).
struct RunKey<'a> {
    plugin: &'a str,
    name: &'a str,
    program: &'a str,
    fixed: &'a [String],
    arguments: &'a [String],
    working_directory: &'a str,
    effects: Vec<ProgramEffectKey>,
}

impl<'a> RunKey<'a> {
    /// The key of a program's run, or `None` for another access.
    fn of(access: &'a Access) -> Option<Self> {
        let Access::Program {
            plugin,
            name,
            program,
            fixed,
            arguments,
            working_directory,
            effects,
            ..
        } = access
        else {
            return None;
        };
        Some(Self {
            plugin,
            name,
            program,
            fixed,
            arguments,
            working_directory,
            effects: effect_keys(effects),
        })
    }

    /// The words that a rule matches: the program's name, then the plugin's
    /// arguments.
    fn words(&self) -> Vec<String> {
        let mut words = vec![self.name.to_owned()];
        words.extend(self.arguments.iter().cloned());
        words
    }
}

/// Whether every effect of `effects` is among `covered`.
fn covers_effects(covered: &[ProgramEffectKey], effects: &[ProgramEffectKey]) -> bool {
    effects.iter().all(|effect| covered.contains(effect))
}

/// Whether a rule allows a program's run: the same plugin and program,
/// words that the run's name and arguments start with, a working directory
/// inside the rule's folder, and only effects that the rule covers.
fn program_rule_matches(rule: &ProgramRule, run: &RunKey<'_>) -> bool {
    let target = &rule.target;
    let same_program =
        target.plugin == run.plugin && target.name == run.name && target.program == run.program;
    let in_folder = rule
        .folder
        .as_ref()
        .is_none_or(|folder| is_inside(Path::new(run.working_directory), Path::new(folder)));

    if !same_program || !in_folder {
        return false;
    }

    let words = run.words();
    starts_with_words(&words, &rule.words) && covers_effects(&target.effects, &run.effects)
}

/// The parts of a remote host that decide what a grant or a rule covers: its
/// plugin, the plugin's key for it and the endpoint, never its name.
struct HostKey<'a> {
    plugin: &'a str,
    target: &'a str,
    endpoint: &'a str,
}

impl HostKey<'_> {
    /// Whether a rule's or a proposal's target is this host.
    fn is(&self, target: &RemoteTarget) -> bool {
        let same_plugin = target.plugin == self.plugin;
        let same_target = target.target == self.target;
        let same_endpoint = target.endpoint == self.endpoint;
        same_plugin && same_target && same_endpoint
    }
}

/// The grant that covers an access, from the narrowest to the widest.
fn granted(grants: &Grants<'_>, covers: impl Fn(&GrantScope) -> bool) -> Option<Decision> {
    let held = [
        (grants.conversation, Decision::Grant),
        (grants.project, Decision::ProjectGrant),
        (grants.always, Decision::AlwaysGrant),
    ];
    held.into_iter()
        .find(|(scopes, _decision)| scopes.iter().any(&covers))
        .map(|(_scopes, decision)| decision)
}

/// Whether a path lies inside Mannie's data or log folders.
fn is_protected(path: &Path, inputs: &PolicyInputs<'_>) -> bool {
    inputs
        .protected
        .iter()
        .any(|folder| is_inside(path, folder))
}

/// The decision that names the source that reaches furthest: full access,
/// then a rule, then a grant for every conversation, of the project and of
/// the conversation, then the owner's request and the workspace.
fn stronger(current: Decision, source: Decision) -> Decision {
    let rank = |decision: Decision| match decision {
        Decision::FullAccess | Decision::HostFullAccess => 6,
        Decision::Rule | Decision::HostRule => 5,
        Decision::AlwaysGrant => 4,
        Decision::ProjectGrant => 3,
        Decision::Grant | Decision::BrowserSite => 2,
        Decision::OwnerNamedProject | Decision::RegisteredDatabase | Decision::Skill => 1,
        _ => 0,
    };

    if rank(source) > rank(current) {
        source
    } else {
        current
    }
}

/// Whether a grant covers a path access.
fn covers_path(grant: &GrantScope, path: &Path, mode: AccessMode) -> bool {
    match grant {
        GrantScope::Path {
            mode: granted,
            folder,
        } => {
            let same_mode = *granted == mode;
            let folder = Path::new(folder);
            same_mode && is_inside(path, folder)
        }
        GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant or a rule of one mode covers a command of another: one
/// given or saved from a command in the background covers both modes, and
/// one from the foreground only the foreground (ADR-0041, D40).
fn covers_mode(granted_background: bool, background: bool) -> bool {
    granted_background || !background
}

/// Whether a grant covers a command in a working directory, in its mode.
fn covers_command(grant: &GrantScope, command: &str, directory: &Path, background: bool) -> bool {
    match grant {
        GrantScope::Command {
            command: granted,
            working_directory,
            background: granted_background,
        } => {
            let same_command = granted == command;
            let working_directory = Path::new(working_directory);
            same_command
                && is_same_path(directory, working_directory)
                && covers_mode(*granted_background, background)
        }
        GrantScope::Path { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers a command on a remote host: the same command text
/// on the same host at the same endpoint, in its mode.
fn covers_remote_command(
    grant: &GrantScope,
    host: &HostKey<'_>,
    command: &str,
    background: bool,
) -> bool {
    match grant {
        GrantScope::RemoteCommand {
            plugin,
            target,
            endpoint,
            command: granted,
            background: granted_background,
            ..
        } => {
            let same_host =
                plugin == host.plugin && target == host.target && endpoint == host.endpoint;
            let same_command = granted == command;
            same_host && same_command && covers_mode(*granted_background, background)
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers a command that a plugin's tool types into a
/// terminal: the same command text, typed by the same plugin, into any
/// terminal of the same host (ADR-0053, decision 5).
fn covers_terminal_command(
    grant: &GrantScope,
    plugin: &str,
    host: &TerminalHost,
    command: &str,
) -> bool {
    match grant {
        GrantScope::TerminalCommand {
            plugin: granted_plugin,
            host: granted_host,
            command: granted,
        } => {
            let same_plugin = granted_plugin == plugin;
            let same_command = granted == command;
            same_plugin && granted_host.same_as(host) && same_command
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers a call of a tool server's tool: the same tool of
/// the same server at the same endpoint, whatever the call's arguments
/// (ADR-0043, decision 4).
fn covers_external_tool(
    grant: &GrantScope,
    plugin: &str,
    target: &str,
    endpoint: &ToolServerEndpoint,
    tool: &str,
) -> bool {
    match grant {
        GrantScope::ExternalTool {
            plugin: granted_plugin,
            target: granted_target,
            endpoint: granted_endpoint,
            tool: granted_tool,
            ..
        } => {
            let same_server = granted_plugin == plugin
                && granted_target == target
                && granted_endpoint == endpoint;
            let same_tool = granted_tool == tool;
            same_server && same_tool
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers a saved network request: the same plugin,
/// collection, request, protocol, method and canonical origin, whatever the
/// runtime parameters or body (ADR-0075, decision 3).
fn covers_network_request(grant: &GrantScope, endpoint: &NetworkEndpointKey<'_>) -> bool {
    match grant {
        GrantScope::NetworkRequest {
            plugin,
            collection_id,
            request_id,
            protocol,
            method,
            origin,
            ..
        } => {
            let same_request = plugin == endpoint.plugin
                && collection_id == endpoint.collection_id
                && request_id == endpoint.request_id;
            let same_target = protocol == endpoint.protocol
                && method == endpoint.method
                && origin == endpoint.origin;
            same_request && same_target
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers an operation on an allowed Proxmox VM: the same
/// plugin, server, canonical endpoint, TLS trust identity, VMID and scope
/// (ADR-0080, decision 5).
fn covers_proxmox_vm(grant: &GrantScope, vm: &ProxmoxVmKey<'_>) -> bool {
    match grant {
        GrantScope::ProxmoxVm {
            plugin,
            server_id,
            endpoint,
            identity,
            vmid,
            scope,
            ..
        } => {
            let same_server = plugin == vm.plugin
                && server_id == vm.server_id
                && endpoint == vm.endpoint
                && identity == vm.identity;
            let same_vm = *vmid == vm.vmid && *scope == vm.scope;
            same_server && same_vm
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a grant covers a side-effect operation on a Jenkins job: the same
/// plugin, server, canonical endpoint, transport trust identity, job path and
/// scope (ADR-0084, decision 2).
fn covers_jenkins_job(grant: &GrantScope, job: &JenkinsJobKey<'_>) -> bool {
    match grant {
        GrantScope::JenkinsJob {
            plugin,
            server_id,
            endpoint,
            identity,
            job_path,
            scope,
            ..
        } => {
            let same_server = plugin == job.plugin
                && server_id == job.server_id
                && endpoint == job.endpoint
                && identity == job.identity;
            let same_job = job_path == job.job_path && *scope == job.scope;
            same_server && same_job
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::Program { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. } => false,
    }
}

/// Whether a grant covers a program's run: the same plugin, program,
/// arguments and working directory, and only effects that the grant covers.
fn covers_program(grant: &GrantScope, run: &RunKey<'_>) -> bool {
    match grant {
        GrantScope::Program {
            plugin,
            name,
            program,
            fixed,
            arguments,
            working_directory,
            effects,
        } => {
            let same_invocation = plugin == run.plugin
                && name == run.name
                && program == run.program
                && fixed.as_slice() == run.fixed
                && arguments.as_slice() == run.arguments;
            let requested_directory = Path::new(run.working_directory);
            let granted_directory = Path::new(working_directory);
            same_invocation
                && is_same_path(requested_directory, granted_directory)
                && covers_effects(effects, &run.effects)
        }
        GrantScope::Path { .. }
        | GrantScope::Command { .. }
        | GrantScope::RemoteCommand { .. }
        | GrantScope::ExternalTool { .. }
        | GrantScope::TerminalCommand { .. }
        | GrantScope::Database { .. }
        | GrantScope::BrowserSite { .. }
        | GrantScope::BrowserCredential { .. }
        | GrantScope::NetworkRequest { .. }
        | GrantScope::ProxmoxVm { .. }
        | GrantScope::JenkinsJob { .. } => false,
    }
}

/// Whether a rule allows a command.
fn rule_matches(rule: &CommandRule, words: &[String], directory: &Path) -> bool {
    if !starts_with_words(words, &rule.words) {
        return false;
    }

    rule.folder
        .as_ref()
        .is_none_or(|folder| is_inside(directory, Path::new(folder)))
}

/// What "Allow for" grants for the accesses that asked: nothing when one of
/// them cannot be granted.
fn grants_for(asking: &[&Access]) -> Vec<GrantScope> {
    let mut kept: Vec<GrantScope> = Vec::new();

    for access in asking {
        let Some(scope) = grant_scope(access) else {
            return Vec::new();
        };

        if kept.iter().any(|existing| scope_covers(existing, &scope)) {
            continue;
        }

        kept.retain(|existing| !scope_covers(&scope, existing));
        kept.push(scope);
    }
    kept
}

/// The grant that covers an access: its mode in the folder itself for a
/// folder, in the folder of a file; the same command in the same working
/// directory; the same command on the same remote host; the same run of an
/// installed program with its effects; the same statement on the same
/// database; or the same browser origin.
fn grant_scope(access: &Access) -> Option<GrantScope> {
    match access {
        Access::Path {
            path, mode, folder, ..
        } => {
            let folder = if *folder {
                path.clone()
            } else {
                Path::new(path).parent()?.to_str()?.to_owned()
            };
            Some(GrantScope::Path {
                mode: *mode,
                folder,
            })
        }
        Access::Command {
            command,
            working_directory,
            background,
            ..
        } => {
            command_words(command)?;
            Some(GrantScope::Command {
                command: command.clone(),
                working_directory: working_directory.clone(),
                background: *background,
            })
        }
        Access::Project { .. } | Access::BrowserControl { .. } | Access::AppConfig { .. } => None,
        Access::BrowserAction {
            plugin,
            origin,
            credential,
            ..
        } => Some(browser_grant_scope(plugin, origin, credential.as_ref())),
        Access::RemoteCommand {
            plugin,
            target,
            label,
            endpoint,
            command,
            background,
            ..
        } => {
            remote_command_words(command)?;
            Some(GrantScope::RemoteCommand {
                plugin: plugin.clone(),
                target: target.clone(),
                label: label.clone(),
                endpoint: endpoint.clone(),
                command: command.clone(),
                background: *background,
            })
        }
        Access::ExternalTool {
            plugin,
            target,
            label,
            endpoint,
            tool,
            ..
        } => Some(GrantScope::ExternalTool {
            plugin: plugin.clone(),
            target: target.clone(),
            label: label.clone(),
            endpoint: endpoint.clone(),
            tool: tool.clone(),
        }),
        Access::TerminalCommand {
            plugin,
            host,
            command,
            ..
        } => {
            terminal_command_words(command, host)?;
            Some(GrantScope::TerminalCommand {
                plugin: plugin.clone(),
                host: host.clone(),
                command: command.clone(),
            })
        }
        Access::Program { .. } => {
            let run = RunKey::of(access)?;
            Some(GrantScope::Program {
                plugin: run.plugin.to_owned(),
                name: run.name.to_owned(),
                program: run.program.to_owned(),
                fixed: run.fixed.to_vec(),
                arguments: run.arguments.to_vec(),
                working_directory: run.working_directory.to_owned(),
                effects: run.effects,
            })
        }
        Access::Database { .. } => database_grant(access),
        Access::NetworkRequest { .. } => network_request_grant(access),
        Access::ProxmoxVm { .. } => proxmox_vm_grant(access),
        Access::JenkinsJob { .. } => jenkins_job_grant(access),
    }
}

fn jenkins_job_grant(access: &Access) -> Option<GrantScope> {
    let Access::JenkinsJob {
        plugin,
        server_id,
        server_label,
        endpoint,
        identity,
        job_path,
        scope,
        ..
    } = access
    else {
        return None;
    };
    Some(GrantScope::JenkinsJob {
        plugin: plugin.clone(),
        server_id: server_id.clone(),
        server_label: server_label.clone(),
        endpoint: endpoint.clone(),
        identity: identity.clone(),
        job_path: job_path.clone(),
        scope: *scope,
    })
}

fn proxmox_vm_grant(access: &Access) -> Option<GrantScope> {
    let Access::ProxmoxVm {
        plugin,
        server_id,
        server_label,
        endpoint,
        identity,
        node,
        vmid,
        vm_name,
        scope,
        ..
    } = access
    else {
        return None;
    };
    Some(GrantScope::ProxmoxVm {
        plugin: plugin.clone(),
        server_id: server_id.clone(),
        server_label: server_label.clone(),
        endpoint: endpoint.clone(),
        identity: identity.clone(),
        node: node.clone(),
        vmid: *vmid,
        vm_name: vm_name.clone(),
        scope: *scope,
    })
}

fn network_request_grant(access: &Access) -> Option<GrantScope> {
    let Access::NetworkRequest {
        plugin,
        collection_id,
        collection_label,
        request_id,
        request_label,
        protocol,
        method,
        origin,
        ..
    } = access
    else {
        return None;
    };
    Some(GrantScope::NetworkRequest {
        plugin: plugin.clone(),
        collection_id: collection_id.clone(),
        collection_label: collection_label.clone(),
        request_id: request_id.clone(),
        request_label: request_label.clone(),
        protocol: protocol.clone(),
        method: method.clone(),
        origin: origin.clone(),
    })
}

fn browser_grant_scope(
    plugin: &str,
    origin: &str,
    credential: Option<&BrowserCredentialAccess>,
) -> GrantScope {
    match credential {
        Some(credential) => GrantScope::BrowserCredential {
            plugin: plugin.to_owned(),
            origin: origin.to_owned(),
            reference: credential.reference.clone(),
            label: credential.label.clone(),
        },
        None => GrantScope::BrowserSite {
            plugin: plugin.to_owned(),
            origin: origin.to_owned(),
        },
    }
}

/// The grant that covers a statement on a registered database. A grant
/// covers writes only: a schema change never gets one, a read never asks,
/// and a write on an ask host's database takes only Allow once (ADR-0057,
/// decision 6).
fn database_grant(access: &Access) -> Option<GrantScope> {
    let Access::Database {
        plugin,
        key,
        name,
        home,
        statement,
        class,
        ..
    } = access
    else {
        return None;
    };
    (*class == StatementClass::Write && takes_grants(home)).then(|| GrantScope::Database {
        plugin: plugin.clone(),
        key: key.clone(),
        name: name.clone(),
        statement: statement.clone(),
    })
}

/// Whether one grant covers everything another covers.
fn scope_covers(wider: &GrantScope, narrower: &GrantScope) -> bool {
    match (wider, narrower) {
        (GrantScope::BrowserSite { .. }, GrantScope::BrowserSite { .. })
        | (GrantScope::BrowserCredential { .. }, GrantScope::BrowserCredential { .. }) => {
            wider == narrower
        }
        (
            GrantScope::Path { mode, folder },
            GrantScope::Path {
                mode: narrower_mode,
                folder: narrower_folder,
            },
        ) => {
            let same_mode = mode == narrower_mode;
            let narrower_folder = Path::new(narrower_folder);
            let folder = Path::new(folder);
            same_mode && is_inside(narrower_folder, folder)
        }
        (
            GrantScope::Command {
                command,
                working_directory,
                background,
            },
            GrantScope::Command {
                command: narrower_command,
                working_directory: narrower_directory,
                background: narrower_background,
            },
        ) => {
            let same_command = command == narrower_command;
            let narrower_directory = Path::new(narrower_directory);
            let working_directory = Path::new(working_directory);
            same_command
                && is_same_path(narrower_directory, working_directory)
                && covers_mode(*background, *narrower_background)
        }
        _ => plugin_scope_covers(wider, narrower),
    }
}

/// Whether one grant of a plugin's access, such as a command on a remote
/// host, covers everything another covers.
fn plugin_scope_covers(wider: &GrantScope, narrower: &GrantScope) -> bool {
    match (wider, narrower) {
        (
            GrantScope::RemoteCommand {
                plugin,
                target,
                endpoint,
                command,
                background,
                ..
            },
            GrantScope::RemoteCommand {
                plugin: narrower_plugin,
                target: narrower_target,
                endpoint: narrower_endpoint,
                command: narrower_command,
                background: narrower_background,
                ..
            },
        ) => {
            let same_host = plugin == narrower_plugin
                && target == narrower_target
                && endpoint == narrower_endpoint;
            let same_command = command == narrower_command;
            same_host && same_command && covers_mode(*background, *narrower_background)
        }
        (
            GrantScope::Program {
                plugin,
                name,
                program,
                fixed,
                arguments,
                working_directory,
                effects,
            },
            GrantScope::Program {
                plugin: narrower_plugin,
                name: narrower_name,
                program: narrower_program,
                fixed: narrower_fixed,
                arguments: narrower_arguments,
                working_directory: narrower_directory,
                effects: narrower_effects,
            },
        ) => {
            let same_invocation = plugin == narrower_plugin
                && name == narrower_name
                && program == narrower_program
                && fixed == narrower_fixed
                && arguments == narrower_arguments;
            let narrower_directory = Path::new(narrower_directory);
            let working_directory = Path::new(working_directory);
            same_invocation
                && is_same_path(narrower_directory, working_directory)
                && covers_effects(effects, narrower_effects)
        }
        (
            GrantScope::ExternalTool { .. },
            GrantScope::ExternalTool {
                plugin,
                target,
                endpoint,
                tool,
                ..
            },
        ) => covers_external_tool(wider, plugin, target, endpoint, tool),
        (
            GrantScope::TerminalCommand { .. },
            GrantScope::TerminalCommand {
                plugin,
                host,
                command,
            },
        ) => covers_terminal_command(wider, plugin, host, command),
        (
            GrantScope::Database { .. },
            GrantScope::Database {
                plugin,
                key,
                statement,
                ..
            },
        ) => covers_database(wider, plugin, key, statement),
        (GrantScope::NetworkRequest { .. }, GrantScope::NetworkRequest { .. }) => {
            covers_network_scope(wider, narrower)
        }
        (GrantScope::ProxmoxVm { .. }, GrantScope::ProxmoxVm { .. }) => {
            covers_proxmox_scope(wider, narrower)
        }
        (GrantScope::JenkinsJob { .. }, GrantScope::JenkinsJob { .. }) => {
            covers_jenkins_scope(wider, narrower)
        }
        _ => false,
    }
}

fn covers_jenkins_scope(wider: &GrantScope, narrower: &GrantScope) -> bool {
    let GrantScope::JenkinsJob {
        plugin,
        server_id,
        endpoint,
        identity,
        job_path,
        scope,
        ..
    } = narrower
    else {
        return false;
    };
    covers_jenkins_job(
        wider,
        &JenkinsJobKey {
            plugin,
            server_id,
            endpoint,
            identity,
            job_path,
            scope: *scope,
        },
    )
}

fn covers_proxmox_scope(wider: &GrantScope, narrower: &GrantScope) -> bool {
    let GrantScope::ProxmoxVm {
        plugin,
        server_id,
        endpoint,
        identity,
        vmid,
        scope,
        ..
    } = narrower
    else {
        return false;
    };
    covers_proxmox_vm(
        wider,
        &ProxmoxVmKey {
            plugin,
            server_id,
            endpoint,
            identity,
            vmid: *vmid,
            scope: *scope,
        },
    )
}

fn covers_network_scope(wider: &GrantScope, narrower: &GrantScope) -> bool {
    let GrantScope::NetworkRequest {
        plugin,
        collection_id,
        request_id,
        protocol,
        method,
        origin,
        ..
    } = narrower
    else {
        return false;
    };
    covers_network_request(
        wider,
        &NetworkEndpointKey {
            plugin,
            collection_id,
            request_id,
            protocol,
            method,
            origin,
        },
    )
}

/// The rule that "Save rule" can make: for an operation that is one command
/// that a rule can cover, here or on a remote host, or one run of an
/// installed program.
fn rule_for(accesses: &[Access]) -> Option<RuleProposal> {
    match accesses {
        [
            Access::Command {
                command,
                working_directory,
                background,
                ..
            },
        ] => Some(RuleProposal {
            words: command_words(command)?,
            folder: working_directory.clone(),
            remote: None,
            program: None,
            background: *background,
            terminal: None,
        }),
        [
            Access::RemoteCommand {
                plugin,
                target,
                label,
                endpoint,
                command,
                background,
                ..
            },
        ] => Some(RuleProposal {
            words: remote_command_words(command)?,
            folder: String::new(),
            remote: Some(RemoteTarget {
                plugin: plugin.clone(),
                target: target.clone(),
                label: label.clone(),
                endpoint: endpoint.clone(),
            }),
            program: None,
            background: *background,
            terminal: None,
        }),
        [
            Access::TerminalCommand {
                plugin,
                host,
                command,
                ..
            },
        ] => Some(RuleProposal {
            words: terminal_command_words(command, host)?,
            folder: String::new(),
            remote: None,
            program: None,
            background: false,
            terminal: Some(TerminalTarget {
                plugin: plugin.clone(),
                host: host.clone(),
            }),
        }),
        _ => program_rule_for(accesses),
    }
}

/// The rule from an operation with one run of an installed program, beside
/// the paths that it reads or changes, which keep their own policy: the
/// run's words and folder, and the keys of its effects (ADR-0038, decision
/// 6).
fn program_rule_for(accesses: &[Access]) -> Option<RuleProposal> {
    let mut runs = accesses
        .iter()
        .filter(|access| matches!(access, Access::Program { .. }));
    let run = RunKey::of(runs.next()?)?;
    let is_alone = runs.next().is_none();
    let is_beside_paths = accesses
        .iter()
        .all(|access| matches!(access, Access::Path { .. } | Access::Program { .. }));

    if !(is_alone && is_beside_paths) {
        return None;
    }

    let words = run.words();
    Some(RuleProposal {
        words,
        folder: run.working_directory.to_owned(),
        remote: None,
        background: false,
        terminal: None,
        program: Some(ProgramTarget {
            plugin: run.plugin.to_owned(),
            name: run.name.to_owned(),
            program: run.program.to_owned(),
            effects: run.effects,
        }),
    })
}

/// The rule that "Save rule" makes from a request's proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedRule {
    /// A rule for commands on this machine.
    Local {
        /// The leading words a command must start with.
        words: Vec<String>,
        /// The folder the working directory must lie in, or `None` for
        /// anywhere.
        folder: Option<String>,
        /// Whether it also covers commands in the background (ADR-0041).
        background: bool,
    },
    /// A rule for commands on one remote host (ADR-0036).
    Remote {
        /// The host, which the rule is always limited to.
        target: RemoteTarget,
        /// The leading words a command must start with.
        words: Vec<String>,
        /// Whether it also covers commands in the background (ADR-0041).
        background: bool,
    },
    /// A rule for runs of one plugin's installed program, with the effects
    /// of the run that it was saved from (ADR-0038).
    Program {
        /// The program, with the effects that the rule covers.
        target: ProgramTarget,
        /// The leading words that a run's program name and arguments must
        /// start with.
        words: Vec<String>,
        /// The folder the working directory must lie in, or `None` for
        /// anywhere.
        folder: Option<String>,
    },
    /// A rule for commands that one plugin's tool types into the terminals
    /// of one host (ADR-0053).
    Terminal {
        /// The plugin and the host, which the rule is always limited to.
        target: TerminalTarget,
        /// The leading words a command must start with.
        words: Vec<String>,
    },
}

/// The rule that "Save rule" makes from a request's proposal, with the
/// leading words and the folder limit the owner chose. A rule for a remote
/// host is always limited to that host, so the folder limit does not apply.
/// The core builds the rule from the request it holds, so the UI cannot
/// widen it.
pub fn saved_rule(
    proposal: &RuleProposal,
    prefix_words: u32,
    limit_to_folder: bool,
) -> Result<SavedRule, ToolsError> {
    let count = usize::try_from(prefix_words).unwrap_or(usize::MAX);
    let invalid_prefix = count == 0 || count > proposal.words.len();

    if invalid_prefix {
        return Err(ToolsError::RulePrefixInvalid);
    }

    let words = proposal.words[..count].to_vec();

    if let Some(target) = &proposal.terminal {
        // A terminal's folder is wherever earlier commands left it, so the
        // rule is limited to its host and never to a folder.
        return Ok(SavedRule::Terminal {
            target: target.clone(),
            words,
        });
    }

    let folder = limit_to_folder.then(|| proposal.folder.clone());
    Ok(match (&proposal.remote, &proposal.program) {
        (Some(target), _) => SavedRule::Remote {
            target: target.clone(),
            words,
            background: proposal.background,
        },
        (None, Some(target)) => SavedRule::Program {
            target: target.clone(),
            words,
            folder,
        },
        (None, None) => SavedRule::Local {
            words,
            folder,
            background: proposal.background,
        },
    })
}

#[cfg(test)]
mod tests;
