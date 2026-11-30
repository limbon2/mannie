//! A tool call: the document of a `tool_call` part, which is the journal record
//! of its operation, and the view the UI shows
//! (docs/features/system-tools/tool-calls.md, the transcript part).

use serde::{Deserialize, Deserializer, Serialize};
use specta::Type;

use crate::clock::UtcMillis;

use super::access::Access;
use super::approval::{ApprovalRequest, Decision};
use super::outcome::{ArchiveRef, CitedItemView, ToolImageRef, ToolOutcome, ToolResult};
use super::question::Question;

/// The largest arguments of one tool call, in bytes: the size of one event of
/// a provider's stream.
pub const MAX_ARGUMENTS_BYTES: usize = 1024 * 1024;

/// The most bytes of a call's arguments that the UI receives, and of the
/// arguments of a call of a tool server's tool in its accesses. Longer
/// arguments arrive cut, which the view says.
pub const MAX_VIEW_ARGUMENTS_BYTES: usize = 16 * 1024;

/// Where a tool call is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    /// The model is writing the call.
    Receiving,
    /// The call is complete and waits for its turn, its preparation or the
    /// policy.
    Pending,
    /// The owner decides.
    AwaitingApproval,
    /// A call of `ask_owner` waits for the owner's reply (ADR-0058).
    AwaitingAnswer,
    /// An operation with side effects runs. This status was stored before the
    /// operation started.
    Executing,
    /// A read-only tool runs.
    Running,
    /// The tool finished, successfully or with a failure.
    Completed,
    /// The owner denied it.
    Denied,
    /// It did not run, because the reply stopped or Mannie ended first.
    Canceled,
    /// Mannie ended while the operation was executing, so it may have taken
    /// effect. Nothing repeats it automatically.
    Uncertain,
    /// It was never started; the document says why.
    NotRun,
}

impl ToolCallStatus {
    /// Every status.
    pub const ALL: [Self; 11] = [
        Self::Receiving,
        Self::Pending,
        Self::AwaitingApproval,
        Self::AwaitingAnswer,
        Self::Executing,
        Self::Running,
        Self::Completed,
        Self::Denied,
        Self::Canceled,
        Self::Uncertain,
        Self::NotRun,
    ];

    /// Whether the call has ended.
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Denied | Self::Canceled | Self::Uncertain | Self::NotRun
        )
    }

    /// The status of a call whose run ended before the call did: an operation
    /// that was executing may have taken effect, and every other call did not
    /// run (docs/features/system-tools/operations-and-approvals.md, recovery).
    #[must_use]
    pub fn after_interruption(self) -> Self {
        match self {
            Self::Executing => Self::Uncertain,
            status if status.is_final() => status,
            _ => Self::Canceled,
        }
    }
}

/// Why a tool call was never started.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(
    tag = "reason",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum NotRunReason {
    /// The model called a tool that does not exist, or that its agent may not
    /// use.
    UnknownTool,
    /// The arguments are not valid for the tool.
    InvalidArguments {
        /// What is wrong, as the parser said it.
        detail: String,
    },
    /// The output limit cut the call off before its arguments were complete.
    CutOff,
    /// The owner denied an earlier call of the same step.
    EarlierCallDenied,
    /// It came after a question in the same step, so the model wrote it
    /// before it saw the answer (ADR-0058, decision 6).
    AfterQuestion,
    /// A retired tool-call limit refused it. Kept for old transcripts (ADR-0072).
    OverBudget,
    /// The provider profile does not use tools.
    ToolsOff,
    /// The policy forbids the operation, for example under a worker's
    /// ceiling or because the owner declined a browser site.
    Refused {
        /// Why the policy refuses the operation.
        refusal: Refusal,
    },
    /// The owner turned off the plugin of the tool, or of the agent that the
    /// call gives a task to, after the reply started (ADR-0030, decision 8),
    /// or the plugin's optional feature that the tool belongs to (ADR-0055,
    /// decision 7).
    PluginOff {
        /// The plugin's ID.
        plugin: String,
        /// The feature's ID, when the owner turned off the tool's feature and
        /// the plugin stays on. Records before features have none.
        #[serde(default)]
        feature: Option<String>,
    },
}

/// What the policy refuses outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The ceiling, or the task, lets the worker only read: every change and
    /// every command is refused.
    ReadOnlyHost,
    /// A worker has no projects to move a conversation into.
    NoProjectsOnHost,
    /// A worker runs no commands on remote hosts. Plugins do not run on a
    /// worker, so its tools never ask; the refusal keeps the ceiling's
    /// answer for every access (ADR-0036).
    NoRemoteCommands,
    /// A worker runs no plugin's installed programs, for the same reason
    /// (ADR-0038, decision 6).
    NoProgramsOnHost,
    /// A worker calls no tool server's tools, for the same reason (ADR-0043,
    /// decision 4).
    NoExternalTools,
    /// A worker types no commands into terminals, for the same reason
    /// (ADR-0053, decision 5).
    NoTerminals,
    /// A worker runs no plugin's statements on databases, for the same
    /// reason (ADR-0056).
    NoDatabases,
    /// Browser sessions belong to the desktop (ADR-0064).
    NoBrowser,
    /// The owner denied this browser site for the current run (ADR-0064).
    BrowserSiteDenied,
    /// A worker sends no plugin's network requests, for the same reason
    /// (ADR-0075, decision 3).
    NoNetworkRequests,
    /// A worker performs no Proxmox VM or VNC operations, for the same reason
    /// (ADR-0080, decision 5).
    NoProxmox,
    /// A worker performs no Jenkins job operations, for the same reason
    /// (ADR-0084, decision 2).
    NoJenkins,
    /// A worker cannot inspect or mutate Mannie's master configuration
    /// (ADR-0081).
    NoAppConfig,
}

/// Why an operation that was executing ended without its result while the
/// reply went on or ended, which makes it uncertain. A call without one was
/// interrupted because Mannie ended.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(
    tag = "reason",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Interruption {
    /// The owner stopped the reply while a plugin's operation ran, and the
    /// core let it go (ADR-0034, decision 3).
    Stopped,
    /// The owner turned off the operation's plugin while it ran, and it did
    /// not end in time (ADR-0034, decision 8), or the plugin's optional
    /// feature that the operation's tool belongs to (ADR-0055, decision 7).
    PluginOff {
        /// The plugin's ID.
        plugin: String,
        /// The feature's ID, when the owner turned off the tool's feature and
        /// the plugin stays on. Records before features have none.
        #[serde(default)]
        feature: Option<String>,
    },
    /// A plugin lost the answer of its operation, such as when the link to
    /// the worker that ran a write dropped before the worker answered
    /// (ADR-0057, decision 8). The machine that ran it knows how it ended.
    AnswerLost {
        /// The plugin's ID.
        plugin: String,
    },
}

/// The process of a running command, so that the recovery after a crash can
/// find what is left of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRecord {
    /// The process ID of the command's shell.
    pub pid: u32,
    /// The shell's start time as the operating system records it, which tells
    /// the shell apart from a later process with the same ID.
    pub start_time: String,
}

/// The document of a `tool_call` part: the journal record of the call.
///
/// The call's arguments are the part's text. Fields that later versions add
/// are optional with a default, so older documents keep reading.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallDocument {
    /// The call's ID as the provider named it, or as Mannie generated it.
    pub call_id: String,
    /// The tool's name as the model wrote it.
    pub tool: String,
    /// The few words in which the model said what the call does, cleaned for
    /// display (docs/features/system-tools/tool-calls.md, the activity of a
    /// call). It is the model's claim: nothing that authorizes the call reads
    /// it.
    #[serde(default)]
    pub activity: Option<String>,
    /// Where the call is in its life.
    pub status: ToolCallStatus,
    /// What the operation touches, once it was prepared.
    #[serde(default)]
    pub accesses: Vec<Access>,
    /// The question to the owner, while the call waits for it, and afterwards
    /// as a record of what the owner saw.
    #[serde(default)]
    pub request: Option<ApprovalRequest>,
    /// What allowed or denied the call.
    #[serde(default)]
    pub decision: Option<Decision>,
    /// When the decision was made.
    #[serde(default)]
    pub decided_at: Option<UtcMillis>,
    /// When the tool started.
    #[serde(default)]
    pub started_at: Option<UtcMillis>,
    /// When the call ended.
    #[serde(default)]
    pub ended_at: Option<UtcMillis>,
    /// The result of a call that ran.
    #[serde(default, deserialize_with = "stored_result")]
    pub result: Option<ToolResult>,
    /// Why a call never started.
    #[serde(default)]
    pub not_run: Option<NotRunReason>,
    /// The process of a command, while it runs and after.
    #[serde(default)]
    pub process: Option<ProcessRecord>,
    /// Why an operation that was executing ended without its result, when
    /// the owner stopped it or turned off its plugin.
    #[serde(default)]
    pub interruption: Option<Interruption>,
    /// The plugin whose tool the call is, whose card describes it in the
    /// transcript (ADR-0039); none for the core's tools and older calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// The items that the result cites by their links, which the
    /// transcript's citations show (ADR-0054, decision 1); none for calls
    /// that cite nothing and older calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cited: Vec<CitedItemView>,
    /// The questions of a call of `ask_owner`, as the core checked and
    /// cleaned them, while the call waits and afterwards as a record of what
    /// the owner saw (ADR-0058, decision 2); none for other calls and older
    /// calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
}

/// Reads the result of a stored call. An outcome that this version cannot
/// read, such as one of a tool that a later version added, reads as
/// [`ToolOutcome::Unknown`], and the rest of the result stays: the outcome
/// only feeds the UI's summary, and the model reads the output.
///
/// The fallback lives here, in a document that the UI never receives. A
/// `#[serde(other)]` on the outcome would give every type that contains one a
/// second shape in the generated bindings, one for each direction.
fn stored_result<'de, D>(deserializer: D) -> Result<Option<ToolResult>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct StoredResult {
        outcome: StoredOutcome,
        output: String,
        #[serde(default)]
        archives: Vec<ArchiveRef>,
        #[serde(default)]
        images: Vec<ToolImageRef>,
    }

    // Serde tries the variants in order, so anything that is not an outcome
    // of this version lands in the second.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StoredOutcome {
        Known(ToolOutcome),
        Unreadable(serde::de::IgnoredAny),
    }

    let Some(stored) = Option::<StoredResult>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let outcome = match stored.outcome {
        StoredOutcome::Known(outcome) => outcome,
        StoredOutcome::Unreadable(_) => ToolOutcome::Unknown,
    };
    Ok(Some(ToolResult {
        outcome,
        output: stored.output,
        archives: stored.archives,
        images: stored.images,
    }))
}

impl ToolCallDocument {
    /// A call that the model started to write.
    pub fn receiving(call_id: String, tool: String) -> Self {
        Self {
            call_id,
            tool,
            activity: None,
            status: ToolCallStatus::Receiving,
            accesses: Vec::new(),
            request: None,
            decision: None,
            decided_at: None,
            started_at: None,
            ended_at: None,
            result: None,
            not_run: None,
            process: None,
            interruption: None,
            plugin: None,
            cited: Vec::new(),
            questions: Vec::new(),
        }
    }

    /// The view of the call for the UI, with its arguments, and those of a
    /// call of a tool server's tool in its accesses, cut to
    /// [`MAX_VIEW_ARGUMENTS_BYTES`]. The owner's decision names the digest
    /// that the core computed from the whole accesses, so a cut view never
    /// changes what an approval allows.
    pub fn view(&self, arguments: &str) -> ToolCallView {
        let (shown, cut) = cut_for_view(arguments);
        ToolCallView {
            tool: self.tool.clone(),
            activity: self.activity.clone(),
            arguments: shown.to_owned(),
            arguments_cut: cut,
            status: self.status,
            accesses: self.accesses.iter().map(view_access).collect(),
            request: self.request.clone(),
            decision: self.decision,
            started_at: self.started_at,
            ended_at: self.ended_at,
            result: self.result.clone(),
            not_run: self.not_run.clone(),
            interruption: self.interruption.clone(),
            plugin: self.plugin.clone(),
            cited: self.cited.clone(),
            questions: self.questions.clone(),
        }
    }
}

/// The start of a text within [`MAX_VIEW_ARGUMENTS_BYTES`], cut at a
/// character, and whether it was cut.
fn cut_for_view(text: &str) -> (&str, bool) {
    if text.len() <= MAX_VIEW_ARGUMENTS_BYTES {
        return (text, false);
    }

    let mut end = MAX_VIEW_ARGUMENTS_BYTES;

    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// An access as a call's view shows it: the arguments of a call of a tool
/// server's tool and the statement on a database, which reach up to
/// [`MAX_ARGUMENTS_BYTES`], cut as the call's own are (ADR-0043, decision 4;
/// ADR-0056, decision 7).
fn view_access(access: &Access) -> Access {
    let mut shown = access.clone();

    match &mut shown {
        Access::ExternalTool {
            arguments,
            arguments_cut,
            ..
        } => cut_text_for_view(arguments, arguments_cut),
        Access::Database {
            statement,
            statement_cut,
            ..
        } => cut_text_for_view(statement, statement_cut),
        Access::NetworkRequest {
            summary,
            summary_cut,
            ..
        }
        | Access::ProxmoxVm {
            summary,
            summary_cut,
            ..
        }
        | Access::JenkinsJob {
            summary,
            summary_cut,
            ..
        } => cut_text_for_view(summary, summary_cut),
        Access::AppConfig {
            payload,
            payload_cut,
            ..
        } => cut_text_for_view(payload, payload_cut),
        _uncut => {}
    }

    shown
}

/// Cuts a text of an access for the view, and marks the cut.
fn cut_text_for_view(text: &mut String, marked: &mut bool) {
    let (start, cut) = cut_for_view(text);

    if cut {
        *text = start.to_owned();
        *marked = true;
    }
}

/// A tool call as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallView {
    /// The tool's name as the model wrote it.
    pub tool: String,
    /// What the model said the call does, in a few words. The model wrote
    /// it, so it is content and never what will happen.
    pub activity: Option<String>,
    /// The arguments as the model wrote them, cut to
    /// [`MAX_VIEW_ARGUMENTS_BYTES`].
    pub arguments: String,
    /// Whether the arguments are cut.
    pub arguments_cut: bool,
    /// Where the call is in its life.
    pub status: ToolCallStatus,
    /// What the operation touches, once it was prepared.
    pub accesses: Vec<Access>,
    /// The question to the owner.
    pub request: Option<ApprovalRequest>,
    /// What allowed or denied the call.
    pub decision: Option<Decision>,
    /// When the tool started.
    pub started_at: Option<UtcMillis>,
    /// When the call ended.
    pub ended_at: Option<UtcMillis>,
    /// The result of a call that ran.
    pub result: Option<ToolResult>,
    /// Why a call never started.
    pub not_run: Option<NotRunReason>,
    /// Why an operation that was executing ended without its result, when
    /// the owner stopped it or turned off its plugin.
    #[serde(default)]
    pub interruption: Option<Interruption>,
    /// The plugin whose tool the call is, which the card of its tool kind
    /// describes (ADR-0039).
    #[serde(default)]
    pub plugin: Option<String>,
    /// The items that the result cites by their links (ADR-0054, decision
    /// 1).
    #[serde(default)]
    pub cited: Vec<CitedItemView>,
    /// The questions of a call of `ask_owner`, which the UI reads instead of
    /// the call's arguments (ADR-0058, decision 2). They are content, within
    /// limits that the core checked, so they are never cut.
    #[serde(default)]
    pub questions: Vec<Question>,
}

#[cfg(test)]
mod tests {
    use super::{
        Interruption, MAX_VIEW_ARGUMENTS_BYTES, NotRunReason, ToolCallDocument, ToolCallStatus,
    };
    use crate::ids::DatabaseKey;
    use crate::tools::access::Access;
    use crate::tools::database::{DatabaseHome, StatementClass};
    use crate::tools::external::ToolServerEndpoint;
    use crate::tools::outcome::ToolOutcome;
    use crate::tools::question::{Question, QuestionAnswer, QuestionOption};

    #[test]
    fn an_interruption_serializes_with_its_reason_and_older_documents_have_none() {
        assert_eq!(
            serde_json::to_value(Interruption::PluginOff {
                plugin: "ssh".to_owned(),
                feature: None,
            })
            .unwrap(),
            serde_json::json!({ "reason": "plugin_off", "plugin": "ssh", "feature": null })
        );
        assert_eq!(
            serde_json::to_value(Interruption::PluginOff {
                plugin: "workers".to_owned(),
                feature: Some("databases".to_owned()),
            })
            .unwrap(),
            serde_json::json!({ "reason": "plugin_off", "plugin": "workers", "feature": "databases" })
        );
        assert_eq!(
            serde_json::from_value::<Interruption>(
                serde_json::json!({ "reason": "plugin_off", "plugin": "ssh" })
            )
            .unwrap(),
            Interruption::PluginOff {
                plugin: "ssh".to_owned(),
                feature: None,
            }
        );
        assert_eq!(
            serde_json::to_value(Interruption::Stopped).unwrap(),
            serde_json::json!({ "reason": "stopped" })
        );
        let older: ToolCallDocument = serde_json::from_value(serde_json::json!({
            "callId": "call_1",
            "tool": "run_command",
            "status": "uncertain",
        }))
        .unwrap();
        assert_eq!(older.interruption, None);
    }

    #[test]
    fn an_interrupted_call_is_uncertain_only_when_it_was_executing() {
        let after: Vec<_> = ToolCallStatus::ALL
            .into_iter()
            .map(|status| (status, status.after_interruption()))
            .collect();

        for (before, now) in after {
            let expected = match before {
                ToolCallStatus::Executing => ToolCallStatus::Uncertain,
                status if status.is_final() => status,
                _ => ToolCallStatus::Canceled,
            };
            assert_eq!(now, expected, "{before:?}");
            assert!(now.is_final(), "{before:?}");
        }
    }

    #[test]
    fn the_view_cuts_long_arguments_at_a_character() {
        let document = ToolCallDocument::receiving("call_1".to_owned(), "write_file".to_owned());
        let long = "é".repeat(MAX_VIEW_ARGUMENTS_BYTES);

        let view = document.view(&long);
        let short = document.view("{}");

        assert!(view.arguments_cut);
        assert!(view.arguments.len() <= MAX_VIEW_ARGUMENTS_BYTES);
        assert!(!short.arguments_cut);
        assert_eq!(short.arguments, "{}");
    }

    fn external(arguments: String) -> Access {
        Access::ExternalTool {
            plugin: "mcp".to_owned(),
            target: "0199e0f2-0000-7000-8000-0000000000aa".to_owned(),
            label: "GitHub".to_owned(),
            endpoint: ToolServerEndpoint::Url {
                url: "https://api.githubcopilot.com/mcp/".to_owned(),
            },
            tool: "create_issue".to_owned(),
            title: None,
            arguments,
            arguments_cut: false,
            hints: Vec::new(),
        }
    }

    #[test]
    fn the_view_cuts_the_long_arguments_of_a_tool_servers_call_and_keeps_the_document_whole() {
        let long = format!("{{\"body\":\"{}\"}}", "é".repeat(MAX_VIEW_ARGUMENTS_BYTES));
        let mut document =
            ToolCallDocument::receiving("call_1".to_owned(), "mcp_github".to_owned());
        document.accesses = vec![external(long.clone()), external("{}".to_owned())];

        let view = document.view("{}");

        let Access::ExternalTool {
            arguments,
            arguments_cut,
            ..
        } = &view.accesses[0]
        else {
            panic!("not a tool server's call: {:?}", view.accesses[0]);
        };
        assert!(*arguments_cut);
        assert!(arguments.len() <= MAX_VIEW_ARGUMENTS_BYTES);
        assert!(long.starts_with(arguments.as_str()));
        assert_eq!(view.accesses[1], external("{}".to_owned()));
        assert_eq!(document.accesses[0], external(long));
    }

    fn statement(text: String) -> Access {
        Access::Database {
            plugin: "workers".to_owned(),
            key: DatabaseKey::parse("0199e0f2-0000-7000-8000-0000000000ee").unwrap(),
            name: "Inventory".to_owned(),
            home: DatabaseHome::ThisComputer,
            identity: "7:42".to_owned(),
            statement: text,
            statement_cut: false,
            parameters: Vec::new(),
            parameter_count: 0,
            parameters_digest: "4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945"
                .to_owned(),
            class: StatementClass::Write,
        }
    }

    #[test]
    fn the_view_cuts_a_long_statement_on_a_database_and_keeps_the_document_whole() {
        let long = format!(
            "INSERT INTO notes (body) VALUES ('{}')",
            "é".repeat(MAX_VIEW_ARGUMENTS_BYTES)
        );
        let mut document =
            ToolCallDocument::receiving("call_1".to_owned(), "workers_change_database".to_owned());
        document.accesses = vec![
            statement(long.clone()),
            statement("DELETE FROM notes".to_owned()),
        ];

        let view = document.view("{}");

        let Access::Database {
            statement: shown,
            statement_cut,
            ..
        } = &view.accesses[0]
        else {
            panic!("not a statement on a database: {:?}", view.accesses[0]);
        };
        assert!(*statement_cut);
        assert!(shown.len() <= MAX_VIEW_ARGUMENTS_BYTES);
        assert!(long.starts_with(shown.as_str()));
        assert_eq!(view.accesses[1], statement("DELETE FROM notes".to_owned()));
        assert_eq!(document.accesses[0], statement(long));
    }

    fn network_request(summary: String) -> Access {
        Access::NetworkRequest {
            plugin: "network".to_owned(),
            collection_id: "0199e0f2-0000-7000-8000-0000000000aa".to_owned(),
            collection_label: "Billing API".to_owned(),
            request_id: "0199e0f2-0000-7000-8000-0000000000bb".to_owned(),
            request_label: "Create invoice".to_owned(),
            protocol: "http".to_owned(),
            method: "POST".to_owned(),
            origin: "https://api.example.com".to_owned(),
            target_url: "https://api.example.com/v1/invoices".to_owned(),
            summary,
            summary_cut: false,
        }
    }

    #[test]
    fn the_view_cuts_a_long_network_request_summary_and_keeps_the_document_whole() {
        let long = format!("{{\"body\":\"{}\"}}", "é".repeat(MAX_VIEW_ARGUMENTS_BYTES));
        let mut document =
            ToolCallDocument::receiving("call_1".to_owned(), "network_send_request".to_owned());
        document.accesses = vec![
            network_request(long.clone()),
            network_request("{}".to_owned()),
        ];

        let view = document.view("{}");

        let Access::NetworkRequest {
            summary: shown,
            summary_cut,
            ..
        } = &view.accesses[0]
        else {
            panic!("not a network request: {:?}", view.accesses[0]);
        };
        assert!(*summary_cut);
        assert!(shown.len() <= MAX_VIEW_ARGUMENTS_BYTES);
        assert!(long.starts_with(shown.as_str()));
        assert_eq!(view.accesses[1], network_request("{}".to_owned()));
        assert_eq!(document.accesses[0], network_request(long));
    }

    #[test]
    fn the_view_cuts_a_long_app_config_payload_and_keeps_the_document_whole() {
        let long = format!("{{\"note\":\"{}\"}}", "é".repeat(MAX_VIEW_ARGUMENTS_BYTES));
        let make = |payload: String| Access::AppConfig {
            owner: "core".to_owned(),
            domain: "chat".to_owned(),
            action: "update_settings".to_owned(),
            title: "Update chat settings".to_owned(),
            fields: Vec::new(),
            secret_fields: Vec::new(),
            security_sensitive: false,
            payload,
            payload_cut: false,
        };
        let mut document =
            ToolCallDocument::receiving("call_1".to_owned(), "mannie_configure".to_owned());
        document.accesses = vec![make(long.clone()), make("{}".to_owned())];

        let view = document.view("{}");

        let Access::AppConfig {
            payload: shown,
            payload_cut,
            ..
        } = &view.accesses[0]
        else {
            panic!("not an app config access: {:?}", view.accesses[0]);
        };
        assert!(*payload_cut);
        assert!(shown.len() <= MAX_VIEW_ARGUMENTS_BYTES);
        assert!(long.starts_with(shown.as_str()));
        assert_eq!(view.accesses[1], make("{}".to_owned()));
        assert_eq!(document.accesses[0], make(long));
    }

    #[test]
    fn a_document_without_later_fields_still_reads() {
        let document: ToolCallDocument = serde_json::from_value(serde_json::json!({
            "callId": "call_1",
            "tool": "read_file",
            "status": "pending",
        }))
        .unwrap();

        assert_eq!(document.status, ToolCallStatus::Pending);
        assert_eq!(document.activity, None);
        assert_eq!(document.accesses, Vec::new());
        assert_eq!(document.result, None);
        assert_eq!(document.questions, Vec::new());
    }

    #[test]
    fn a_call_without_questions_stores_none_and_its_view_lists_none() {
        let document = ToolCallDocument::receiving("call_1".to_owned(), "read_file".to_owned());

        let stored = serde_json::to_value(&document).unwrap();

        assert!(stored.get("questions").is_none(), "{stored}");
        assert_eq!(
            serde_json::to_value(document.view("{}")).unwrap()["questions"],
            serde_json::json!([])
        );
    }

    #[test]
    fn a_question_and_its_answers_round_trip_through_the_document() {
        let mut document = ToolCallDocument::receiving("call_1".to_owned(), "ask_owner".to_owned());
        document.status = ToolCallStatus::Completed;
        document.questions = vec![Question {
            text: "Which database?".to_owned(),
            multiple: false,
            options: vec![
                QuestionOption {
                    label: "PostgreSQL".to_owned(),
                    description: Some("It has the JSON queries.".to_owned()),
                },
                QuestionOption {
                    label: "SQLite".to_owned(),
                    description: None,
                },
            ],
        }];
        document.result = Some(super::ToolResult {
            outcome: ToolOutcome::QuestionAnswered {
                answers: vec![QuestionAnswer {
                    selected: vec![0],
                    own_words: None,
                }],
            },
            output: "The owner answered.".to_owned(),
            archives: Vec::new(),
            images: Vec::new(),
        });

        let text = serde_json::to_string(&document).unwrap();
        let read: ToolCallDocument = serde_json::from_str(&text).unwrap();

        assert_eq!(read, document);
        assert_eq!(document.view("{}").questions, document.questions);
    }

    #[test]
    fn a_call_that_waits_for_an_answer_ends_as_canceled_and_is_not_final_before() {
        assert!(ToolCallStatus::ALL.contains(&ToolCallStatus::AwaitingAnswer));
        assert!(!ToolCallStatus::AwaitingAnswer.is_final());
        assert_eq!(
            ToolCallStatus::AwaitingAnswer.after_interruption(),
            ToolCallStatus::Canceled
        );
        assert_eq!(
            serde_json::to_value(ToolCallStatus::AwaitingAnswer).unwrap(),
            serde_json::json!("awaiting_answer")
        );
    }

    #[test]
    fn a_call_after_a_question_names_its_reason() {
        assert_eq!(
            serde_json::to_value(NotRunReason::AfterQuestion).unwrap(),
            serde_json::json!({ "reason": "after_question" })
        );
    }

    #[test]
    fn the_view_carries_the_activity() {
        let mut document = ToolCallDocument::receiving("call_1".to_owned(), "read_file".to_owned());
        document.activity = Some("Reading package.json".to_owned());

        let view = document.view(r#"{"activity":"Reading package.json","path":"package.json"}"#);

        assert_eq!(view.activity.as_deref(), Some("Reading package.json"));
    }

    #[test]
    fn a_result_with_an_outcome_of_an_unknown_tool_keeps_its_output() {
        let document: ToolCallDocument = serde_json::from_value(serde_json::json!({
            "callId": "call_1",
            "tool": "translate",
            "status": "completed",
            "result": {
                "outcome": { "kind": "translated", "language": "de" },
                "output": "Hallo",
            },
        }))
        .unwrap();

        let result = document.result.unwrap();
        assert_eq!(result.outcome, ToolOutcome::Unknown);
        assert_eq!(result.output, "Hallo");
        assert_eq!(result.archives, Vec::new());
    }

    #[test]
    fn a_plugin_tool_s_result_reads_back_and_one_without_its_plugin_reads_as_unknown() {
        let stored = |outcome: serde_json::Value| -> ToolCallDocument {
            serde_json::from_value(serde_json::json!({
                "callId": "call_1",
                "tool": "notes_find",
                "status": "completed",
                "result": { "outcome": outcome, "output": "2 notes." },
            }))
            .unwrap()
        };

        let complete = stored(serde_json::json!({ "kind": "plugin", "plugin": "notes" }));
        let without_plugin = stored(serde_json::json!({ "kind": "plugin" }));

        assert_eq!(
            complete.result.unwrap().outcome,
            ToolOutcome::Plugin {
                plugin: "notes".to_owned(),
                data: None,
                failure: None,
                uncertain: false,
            }
        );
        let result = without_plugin.result.unwrap();
        assert_eq!(result.outcome, ToolOutcome::Unknown);
        assert_eq!(result.output, "2 notes.");
    }

    #[test]
    fn a_plugin_s_call_names_its_plugin_and_a_core_call_stores_no_plugin() {
        let mut plugin_call =
            ToolCallDocument::receiving("call_1".to_owned(), "git_status".to_owned());
        plugin_call.plugin = Some("git".to_owned());

        let core_call = ToolCallDocument::receiving("call_2".to_owned(), "read_file".to_owned());

        assert_eq!(
            serde_json::to_value(&plugin_call).unwrap()["plugin"],
            serde_json::json!("git")
        );
        assert_eq!(plugin_call.view("{}").plugin.as_deref(), Some("git"));
        let stored = serde_json::to_value(&core_call).unwrap();
        assert!(stored.get("plugin").is_none(), "{stored}");
        let read: ToolCallDocument = serde_json::from_value(stored).unwrap();
        assert_eq!(read.plugin, None);
    }

    #[test]
    fn a_result_round_trips_through_the_document() {
        let mut document = ToolCallDocument::receiving("call_1".to_owned(), "edit_file".to_owned());
        document.activity = Some("Fixing the typo".to_owned());
        document.status = ToolCallStatus::Completed;
        document.result = Some(super::ToolResult {
            outcome: ToolOutcome::Edited {
                path: "notes.md".to_owned(),
                replacements: 1,
                change: Some(crate::tools::FileChange {
                    added: 1,
                    removed: 1,
                    hunks: Vec::new(),
                    truncated: true,
                }),
            },
            output: "Edited notes.md.".to_owned(),
            archives: Vec::new(),
            images: vec![crate::tools::outcome::ToolImageRef {
                position: 0,
                format: crate::images::ImageFormat::Jpeg,
                width: 640,
                height: 480,
                bytes: 30_000,
            }],
        });

        let text = serde_json::to_string(&document).unwrap();
        let read: ToolCallDocument = serde_json::from_str(&text).unwrap();

        assert_eq!(read, document);
    }
}
