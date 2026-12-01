//! The Jenkins plugin (`plugins/jenkins/`): inspects owner-configured Jenkins
//! servers, nested folders, multibranch pipelines, build history and live
//! progressive console logs, and triggers or stops builds under the master's
//! policy and journal (ADR-0084).

mod api;
mod build_form;
pub mod commands;
mod management;
mod mentions;
pub mod model;
mod plugin;
mod section;
mod state;
pub mod store;
mod tls;
mod tools;

pub use model::JENKINS;
pub use plugin::{JenkinsPlugin, STORAGE_FAILED, WORK_LOG_STREAMS};
pub use store::MODULE;
pub use tools::{
    TOOL_CANCEL_QUEUE, TOOL_GET_BUILD, TOOL_GET_JOB, TOOL_LIST_JOBS, TOOL_READ_BUILD_LOG,
    TOOL_STOP_BUILD, TOOL_TRIGGER_BUILD, TOOL_WAIT_FOR_BUILD,
};

mannie_plugin_sdk::export_plugin!(JenkinsPlugin::new);
