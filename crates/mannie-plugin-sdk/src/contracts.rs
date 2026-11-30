//! The contract items of `mannie-types` that plugins use (types, limits and
//! helpers), re-exported one by one (ADR-0034, decision 1). A plugin names
//! them through this module and cannot tell whether the SDK or
//! `mannie-types` defines them, so an item can move into the SDK later
//! without a change in any plugin. Each re-export has this one path.

// The most that a host's tools may do, which a host reports and its tasks
// run under (ADR-0028).
pub use mannie_types::ceiling::CeilingMode;
// The clock of every timestamp, which a plugin's start receives, and the
// time that it tells.
pub use mannie_types::clock::{Clock, UtcMillis};
// The reads of a task conversation that an executor serves (ADR-0031,
// decision 4): their arguments, their results and their errors, which reach
// the UI as codes (decision 6).
pub use mannie_types::chat::{ChatError, CheckpointRef, EarlierTurns, LoadEarlierTurns};
// The IDs of the conversations, profiles, projects and tasks that a context,
// a task or a lend names, of the workers that a task's target names
// (ADR-0031), and of the archives that a tool's execution reserves
// (ADR-0036).
pub use mannie_types::ids::{ArchiveId, ConversationId, ProfileId, ProjectId, TaskId, WorkerId};
// The keys of the owner's SQLite files that a plugin registers, and the IDs
// of the owner operations on them (ADR-0056, decisions 2 and 8), plus owner
// operations of installed programs (ADR-0078, decision 1).
pub use mannie_types::ids::{DatabaseKey, DatabaseOperationId, ProgramOperationId, RunId};
// What a statement on a database does, which the core reads from SQLite
// (ADR-0056, decision 5), and what lets a write run on a worker's database,
// where it comes from and why the worker's ceiling refuses a request
// (ADR-0057, decisions 5 and 7).
pub use mannie_types::tools::{HostDatabaseRefusal, StatementClass, WriteAuthority, WriteOrigin};
// The envelopes of IPC (ADR-0007): an error as a command returns it, and the
// batches of a channel, which carry a plugin's channel messages (ADR-0034,
// decisions 8 and 9).
pub use mannie_types::ipc::{ChannelBatch, CommandError};
// Images (ADR-0033): the formats and limits of the images that a source
// gives, and the name that the core keeps.
pub use mannie_types::images::{
    ImageBytes, ImageFormat, MAX_IMAGE_BYTES, MAX_IMAGE_SIDE, MAX_THUMBNAIL_BYTES,
    MAX_THUMBNAIL_SIDE, clean_image_name,
};
// A short text that a model wrote for the owner, such as a task's title, as
// the owner reads it, cleaned as the core cleans its own.
pub use mannie_types::labels::clean_label;
// Where a credential may travel: over https, and over plain http only to
// this machine or a private address, the rule of provider profiles, which a
// plugin keeps for the secrets of the servers that it reaches (ADR-0043,
// decision 8).
pub use mannie_types::transport::{Url, credential_transport_allowed};
// Mentions (ADR-0032): an entry of the "@" list, and the summary of what the
// model got of a mention, which the UI words. A mention whose provider is
// also a context provider attaches what it names, and is sent with the
// variant and summary code of ADR-0050.
pub use mannie_types::mentions::{
    ATTACHED as ATTACHED_SUMMARY, ATTACHED_VARIANT, MentionEntry, MentionSummary,
};
// A plugin's work in progress, which turning it off lets go, as its
// instance reports it (ADR-0034, decision 4).
pub use mannie_types::plugins::WorkItem;
// A secret value, such as a provider credential that the core lends, which
// never shows when formatted and never serializes (security architecture,
// rules for handling secrets).
pub use mannie_types::secret::Secret;
// Task executors (ADR-0031, decision 4): a task's target, the profile that
// comes with it, the assignment that an executor hands on with its limits,
// the states that the executor publishes, with a call that waits for the
// owner, and the texts of the tools that start tasks, which an executor's own
// tools share with the core's.
pub use mannie_types::tasks::{
    AssignedTaskState, ChildApproval, MAX_INSTRUCTION_BYTES, MAX_TITLE_CHARS, ProfileSnapshot,
    TASK_TITLE_ARGUMENT, TaskAssignment, TaskExecutorRef, TaskState, task_still_running,
};
// The owner's decisions and the archived outputs of a task conversation that
// an executor serves, and their errors; how a plugin's tool uses a path
// (ADR-0038, decision 4); what a run of an installed program does beyond the
// workspace (decision 5); where a tool server runs and what it says of its
// tools (ADR-0043, decision 4); the limits of the images of a tool's result
// (ADR-0044, decision 1); and the rule that tells a secret's name, by which a
// plugin keeps such a variable or header of a tool server secret (ADR-0043,
// decision 6).
pub use mannie_types::tools::{
    AccessMode, ApprovalChoice, ConfigFieldPreview, ConfigSecretField, DecideApproval,
    DiscardedWork, JenkinsJobScope, MAX_EFFECT_ITEMS, MAX_TOOL_IMAGE_BYTES, MAX_TOOL_IMAGE_SIDE,
    MAX_TOOL_IMAGES, ProgramEffect, ProxmoxVmScope, ReadToolOutput, ToolHint, ToolOutputPage,
    ToolServerEndpoint, ToolsError, looks_like_secret,
};
// What a task conversation that an executor serves shows: its checkpoints and
// the updates of a subscription, and why the core ends a subscription, which
// also ends a plugin's channel (ADR-0034, decision 8), with the ID that the
// UI ends one with.
pub use mannie_types::transcript::{
    Checkpoint, ConversationUpdate, SubscriptionEnd, SubscriptionId,
};

// Attached context (ADR-0046): where an item that a context provider gives
// stands, the most items of a part and the longest key of an item that the
// core keeps.
pub use mannie_types::context::{ContextLocation, MAX_CONTEXT_ITEMS, MAX_ITEM_KEY_BYTES};

// Complete read-only conversation records for task executors (ADR-0040).
pub use mannie_types::export::{
    ConversationRecord, ExportError, ExportWarning, MAX_EXPORT_CHUNK_BYTES, RECORD_VERSION,
    RecordArchive, RecordImage, RecordPart, RecordTurn,
};
