//! Mannie's system tools (docs/features/system-tools/README.md): the tool
//! contract and registry, the file and command tools, the policy that
//! authorizes their operations, and the file safety and process containment
//! that they rely on.
//!
//! A tool prepares an operation first. Preparing has no side effects: it
//! checks the arguments, resolves paths and computes the operation's
//! accesses, on which the policy decides ([`decide`]). The runtime drives the
//! lifecycle around it: it stores each step in the tool call's part, asks the
//! owner when the policy says so, prepares again right before the execution,
//! and executes (ADR-0013).
//!
//! Only the platform modules of the process supervisor use `unsafe`
//! (ADR-0014).

mod activity;
mod background;
pub mod browser;
mod ceiling;
mod digest;
mod environment;
mod file_changes;
mod identity;
mod lock;
mod mentions;
mod mutate;
mod output;
mod paths;
mod policy;
mod programs;
mod projects;
mod registry;
mod results;
mod rules;
mod schema;
mod shells;
mod skills;
mod stop;
mod supervisor;
mod system;
mod text;
mod texts;
mod tool;
mod tools;

pub use activity::{
    ACTIVITY_ARGUMENT, MAX_ACTIVITY_CHARS, SplitArguments, clean_label, split_activity,
    with_activity,
};
pub use background::{
    BackgroundCommands, CommandRead, CommandStop, MAX_WAIT_SECONDS, ReadRequest, StartRequest,
    Started, no_background_commands,
};
pub use ceiling::{Ceiling, DatabaseRequest, HostDecision, HostWrite, decide_database_request};
pub use digest::{WrittenStatement, digest, skill_digest, write_digest};
pub use environment::{CommandEnvironment, ProgramEnvironmentError};
pub use lock::MutationLock;
pub use mentions::{
    FileMention, FolderMention, IndexMatch, IndexMatches, MAX_FOLDER_ENTRIES, MAX_INDEX_ENTRIES,
    MentionIndex, MentionPage, MentionPathError, MentionReadFailure, MentionTarget, PageShows,
    may_hold_secrets, resolve_mention,
};
pub use output::output_page;
pub use paths::{FolderError, canonical_folder, is_inside as path_is_inside, workspace_folder};
pub use policy::{
    BrowserSiteConsent, Grants, PolicyInputs, SavedRule, Verdict, decide, saved_rule,
};
pub use programs::{
    MAX_PROGRAM_INPUT_BYTES, MAX_PROGRAM_OUTPUT_BYTES, MAX_PROGRAM_TIMEOUT, PROGRAM_ERROR_BYTES,
    ProgramEnding, ProgramNotFound, ProgramOutput, ProgramRun, ServerProgram, ServerProgramError,
    find_program, find_server_program, run_program,
};
pub use projects::{Availability, MoveFailure, ProjectFacts, ProjectMoves};
pub use registry::{RegisterError, ToolRegistry, takes_activity};
pub use results::{MIN_RESULT_LIMIT_BYTES, RESULT_LIMIT_BYTES, result_limit};
pub use rules::{command_words, remote_command_words, terminal_command_words};
pub use schema::check_strict_schema;
pub use shells::{
    LocalShell, MAX_SETUP_BYTES, SetupRefused, ShellKind, ShellStart, local_shells, shell_start,
};
pub use skills::{
    FoundSkill, MAX_PLACE_ENTRIES, MAX_PLACE_SKILLS, MAX_SKILL_HEAD_BYTES, PlaceBounds, PlaceScan,
    ShelvedSkill, SkillInstructions, SkillShelf, read_skill_instructions, scan_place,
    skills_folder_in,
};
pub use stop::{StopReason, StopSignal};
pub use supervisor::{
    ArchivedLog, BackgroundProcess, BackgroundSpec, LiveLog, LogLines, LogMark, MAX_LINE_BYTES,
    ServerInput, ServerProcess, ServerSpec, ServerStream, TerminalInput, TerminalLaunch,
    TerminalProcess, end_leftover_command,
};
pub use system::{ShellFacts, SystemFacts};
pub use tool::{
    ArchivedOutput, BrowserContinuation, Done, Execution, PermissionClass, PrepareError, Prepared,
    Tool, ToolContext,
};
pub use tools::{plugin_path_access, read_skill_tool, spawn_failure, stopped};
