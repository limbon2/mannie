//! The contract types that plugin tests build and read and that the SDK's
//! contracts leave out, because no plugin's code uses them: the inputs of
//! conversations, the clocks of tests, the IDs of runs, turns, parts and
//! rules, images as the transcript keeps them, the plugins' views, provider
//! profiles, runs, the documents of tasks and tool calls, the owner's
//! approvals with what they grant, the rules and full access of runs of
//! installed programs, the archives of tool calls, the items that tool
//! results cite and the hosts of terminal commands (ADR-0053, ADR-0054), the
//! transcript's parts, the suggestions and references of mentions, and the
//! attachments of conversations with what their providers gave (ADR-0046).

pub use mannie_types::chat::{
    SendMessage, StartConversation, StartedConversation, StopOutcome, SubscribeConversation,
};
pub use mannie_types::clock::{ManualClock, SystemClock};
pub use mannie_types::context::{Attachment, AttachmentRef, ChangeAttachment, ContextView};
pub use mannie_types::ids::{InvalidId, PartId, RuleId, RunId, TurnId};
pub use mannie_types::images::{ImageRef, ImageSize, ReadImage};
pub use mannie_types::mentions::{MentionPlace, MentionRef, MentionSuggestions, SuggestMentions};
pub use mannie_types::plugins::{FeatureView, PluginState, PluginView};
pub use mannie_types::provider::{
    ApiInterface, CreateProviderProfile, ProfileAccess, ProfileDraft, ProviderProfile,
    ReasoningEffort,
};
pub use mannie_types::run::{FinishReason, RunState};
pub use mannie_types::tasks::{TaskDocument, TaskPartDocument, TaskRefusal, TaskView};
pub use mannie_types::tools::{
    Access, ApprovalChoice, ApprovalReason, ApprovalRequest, BackgroundCommandView,
    BackgroundEnding, BackgroundSource, CitedItemView, CommandRule, ConfigFieldPreview,
    ConfigSecretField, DecideApproval, DecideConfigApproval, Decision, GrantScope, Interruption,
    JenkinsJobScope, ProgramEffectKey, ProgramRule, ProgramTarget, ProxmoxVmScope, ReadToolOutput,
    RemoteCommandRule, RemoteTarget, SetFullAccess, StopBackgroundCommand, TerminalCommandRule,
    TerminalHost, TerminalTarget, ToolCallDocument, ToolCallStatus, ToolCallView, ToolOutcome,
    UpdateToolsSettings,
};
pub use mannie_types::transcript::{PartContent, PartKind};
