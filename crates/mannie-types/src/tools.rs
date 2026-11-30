//! The system tools feature's contracts (docs/features/system-tools/): the
//! document of a tool call part and its view, the accesses an operation
//! needs, approval requests and decisions, results and their failure codes,
//! the `tools` settings section, and the arguments, results and errors of the
//! feature's commands.
//!
//! A tool call is one part of the transcript. Its document is the journal
//! record of the operation it performs (ADR-0013): each change of its status
//! is stored in the same transaction as the event that publishes it.

mod access;
mod approval;
mod background;
mod call;
mod commands;
mod database;
mod external;
mod file_change;
mod outcome;
mod program;
mod question;
mod settings;
mod terminal;

pub use access::{
    Access, AccessMode, BrowserAccess, BrowserAction, BrowserControlAccess,
    BrowserCredentialAccess, ConfigFieldPreview, ConfigSecretField, EntryCount, JenkinsJobScope,
    ProxmoxVmScope,
};
pub use approval::{
    ApprovalChoice, ApprovalReason, ApprovalRequest, DecideApproval, DecideConfigApproval,
    Decision, GrantScope, RemoteTarget, RuleProposal,
};
pub use background::{
    BackgroundCommandDocument, BackgroundCommandView, BackgroundEnding, BackgroundLimit,
    BackgroundSource, CommandEndView, CommandNoteView, MAX_COMMANDS_PER_CONVERSATION,
    MAX_COMMANDS_PER_MACHINE, MAX_VIEW_COMMAND_CHARS,
};
pub use call::{
    Interruption, MAX_ARGUMENTS_BYTES, MAX_VIEW_ARGUMENTS_BYTES, NotRunReason, ProcessRecord,
    Refusal, ToolCallDocument, ToolCallStatus, ToolCallView,
};
pub use commands::{
    CommandOutputUpdate, CommandRule, ConversationGrant, GrantRef, MAX_OUTPUT_PAGE_LINES,
    MAX_OUTPUT_VIEW_LINES, ProgramRule, ProgramRuleRef, ReadToolImage, ReadToolOutput,
    RemoteCommandRule, RemoteRuleRef, RuleRef, SetFullAccess, SharedGrant, SharedGrantRef,
    StopBackgroundCommand, SubscribeCommandOutput, ToolOutputPage, ToolsError,
};
pub use database::{
    DatabaseHome, HostDatabaseRefusal, MAX_VIEW_PARAMETER_CHARS, MAX_VIEW_PARAMETERS,
    StatementClass, WriteAuthority, WriteOrigin,
};
pub use external::{ToolHint, ToolServerEndpoint};
pub use file_change::{FileChange, FileChangeHunk, FileChangeLine, FileChangeLineKind};
pub use outcome::{
    ArchiveRef, CitedItemView, CommandEnding, EntryKind, MAX_TOOL_IMAGE_BYTES, MAX_TOOL_IMAGE_SIDE,
    MAX_TOOL_IMAGES, PathRefusal, SkillFileRefusal, ToolFailure, ToolImageRef, ToolOutcome,
    ToolResult,
};
pub use program::{
    DiscardedWork, MAX_EFFECT_ITEMS, ProgramEffect, ProgramEffectKey, ProgramTarget, effect_keys,
};
pub use question::{
    AnswerQuestion, MAX_OPTION_DESCRIPTION_CHARS, MAX_OPTION_LABEL_CHARS, MAX_OPTIONS,
    MAX_OWN_WORDS_BYTES, MAX_QUESTION_CHARS, MAX_QUESTIONS, MIN_OPTIONS, Question, QuestionAnswer,
    QuestionOption, QuestionReply,
};
pub use settings::{
    EnvName, LOADER_NAME_PREFIXES, MAX_ENVIRONMENT_NAMES, SECRET_NAME_PARTS, ToolsSettings,
    UpdateToolsSettings, is_loader_name, looks_like_secret,
};
pub use terminal::{TerminalCommandRule, TerminalHost, TerminalRuleRef, TerminalTarget};
