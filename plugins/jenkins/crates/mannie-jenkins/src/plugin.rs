//! Jenkins plugin entry point and lifecycle (`Plugin` + `Instance`, ADR-0084).

use std::sync::Arc;

use mannie_plugin_sdk::BoxFuture;
use mannie_plugin_sdk::context::StartContext;
use mannie_plugin_sdk::contracts::WorkItem;
use mannie_plugin_sdk::contributions::Contributions;
use mannie_plugin_sdk::error::StartFailure;
use mannie_plugin_sdk::ipc::{Interface, PluginError as _};
use mannie_plugin_sdk::plugin::{Instance, Plugin, Started};
use mannie_plugin_sdk::points::management::{Management, PluginManagement};
use mannie_plugin_sdk::points::mentions::{MentionProvider, Mentions};
use mannie_plugin_sdk::points::sections::{Section, SectionBody, Sections};
use mannie_plugin_sdk::points::tools::Tools;
use mannie_plugin_sdk::services::secrets::Secrets;
use mannie_plugin_sdk::services::store::{Store, StoreModule};

use crate::commands::{handlers, interface};
use crate::management::JenkinsManagement;
use crate::mentions::JenkinsMentions;
use crate::model::JENKINS;
use crate::section::{JenkinsSection, SECTION_ID, SECTION_POSITION};
use crate::state::JenkinsManager;
use crate::store::MODULE;
use crate::tools::all_tools;

/// Start failure code when SQLite state cannot be read.
pub const STORAGE_FAILED: &str = "storage_failed";

/// Work item code reported by `Instance::work()` for active live log streams.
pub const WORK_LOG_STREAMS: &str = "log_streams";

/// The Jenkins plugin (off by default on new installations per D28).
#[derive(Debug, Clone, Copy, Default)]
pub struct JenkinsPlugin;

impl JenkinsPlugin {
    /// Creates the Jenkins plugin.
    pub fn new() -> Self {
        Self
    }

    async fn start_now(context: StartContext) -> Result<Started, StartFailure> {
        let store = context.service::<Store>()?;
        let secrets = context.service::<Secrets>()?;
        let manager = JenkinsManager::load(store, secrets, context.clock())
            .await
            .map_err(|error| {
                tracing::error!(
                    error.code = error.code(),
                    "the Jenkins plugin could not read its servers"
                );
                StartFailure::new(STORAGE_FAILED)
            })?;

        let mut contributions = Contributions::new();

        for tool in all_tools(&manager) {
            contributions = contributions.add::<Tools>(tool);
        }

        let section = Section::new(
            SECTION_ID,
            SECTION_POSITION,
            SectionBody::Source(Arc::new(JenkinsSection::new(manager.clone()))),
        );
        let mentions: Arc<dyn MentionProvider> = Arc::new(JenkinsMentions::new(manager.clone()));
        let management =
            PluginManagement::new(JENKINS, Arc::new(JenkinsManagement::new(manager.clone())));
        contributions = contributions
            .add::<Sections>(section)
            .add::<Mentions>(mentions)
            .add::<Management>(management);

        let ipc_handlers = handlers(&manager);

        tracing::info!("the Jenkins plugin started");
        Ok(Started::new(JenkinsInstance { manager })
            .with_contributions(contributions)
            .with_handlers(ipc_handlers))
    }
}

impl Plugin for JenkinsPlugin {
    fn interface(&self) -> Interface {
        interface()
    }

    fn store_module(&self) -> Option<StoreModule> {
        Some(MODULE)
    }

    fn start(&self, context: StartContext) -> BoxFuture<'static, Result<Started, StartFailure>> {
        Box::pin(Self::start_now(context))
    }
}

#[derive(Debug)]
struct JenkinsInstance {
    manager: JenkinsManager,
}

impl Instance for JenkinsInstance {
    fn work(&self) -> BoxFuture<'static, Vec<WorkItem>> {
        let count = self.manager.active_stream_count();
        let items = if count > 0 {
            vec![WorkItem::new(WORK_LOG_STREAMS, count)]
        } else {
            Vec::new()
        };
        Box::pin(std::future::ready(items))
    }

    fn stop(self: Box<Self>) -> BoxFuture<'static, ()> {
        self.manager.shutdown();
        tracing::info!("the Jenkins plugin stopped");
        Box::pin(std::future::ready(()))
    }
}
