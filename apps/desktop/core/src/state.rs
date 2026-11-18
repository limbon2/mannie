//! The core's state, which the commands share, and how it starts and stops:
//! logging first, then the list of plugins with their manifests and the
//! store with the plugins' modules, then the runtime, which marks the
//! replies of a previous process as interrupted before any command runs,
//! then the plugin host, which starts the plugins that the owner turned on
//! with the services that their manifests declare (ADR-0030, ADR-0034).
//! Updates of the app are built beside them, and check and install only once
//! the store opened (ADR-0063).
//!
//! A store that does not open does not stop the app. The window opens, the
//! shell asks for the startup status, and it shows what failed and what the
//! owner can do, instead of the views.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use mannie_logging::{ErrorChain, LogConfig, LoggingGuard, Redactor};
use mannie_plugin_sdk::context::{HostInfo, HostProfile};
use mannie_plugin_sdk::host::ServiceProvider;
use mannie_plugin_sdk::plugin::PluginEntry;
use mannie_plugins::{PluginHost, PluginHostDeps, PluginList};
use mannie_provider::{HttpClient, ProviderRegistry};
use mannie_runtime::{
    AgentRegistry, AppRuntimeInfo, FileMentions, InstructionRegistry, MachineSettings,
    MentionRegistry, PlanMentions, Runtime, RuntimeConfig, RuntimeDeps, SkillCatalog,
    SkillMentions, ToolsDeps,
};
use mannie_store::{Store, StoreError, StoreOptions};
use mannie_tools::{MutationLock, SystemFacts, ToolRegistry};
use mannie_types::clock::{Clock, SystemClock};
use mannie_types::notifications::NotificationSettings;
use mannie_types::startup::StartupProblem;
use mannie_types::updates::UpdatesSettings;
use mannie_types::window::WindowSettings;
use tauri::{App, Manager};

use crate::browser::BrowserProvider;
use crate::credentials::{KeyringVault, SecretsProvider};
use crate::file_dialog::FileDialogProvider;
use crate::graphics::GraphicsProvider;
use crate::ipc::subscriptions::Subscriptions;
use crate::notifications::Notifications;
use crate::self_management::{DesktopAppHost, credential_store_description};
use crate::updates::{Automatic, Updates};
use crate::window::requests::WindowRequests;

/// The file name of the master's database in its data folder.
const DATABASE_FILE: &str = "mannie.sqlite";

/// The bundle identifier that `task dev` sets (`tauri.dev.conf.json`).
const DEV_IDENTIFIER: &str = "io.github.limbon2.mannie.dev";

/// The guard that keeps the log files written. The core closes the log
/// through it, and so does an install of an update that ends the process
/// (ADR-0063, decision 11).
type LogHandle = Arc<Mutex<Option<LoggingGuard>>>;

/// What runs once the store opened.
#[derive(Debug)]
struct Services {
    store: Store,
    runtime: Runtime,
    plugins: PluginHost,
    browser: Arc<BrowserProvider>,
    graphics: Arc<GraphicsProvider>,
}

#[derive(Debug)]
struct Inner {
    services: Result<Services, StartupProblem>,
    /// The window settings, kept in memory so that closing the window never
    /// waits for the database. Shared with [`DesktopAppHost`] (ADR-0081).
    window_settings: Arc<RwLock<WindowSettings>>,
    window_requests: WindowRequests,
    subscriptions: Subscriptions,
    /// Desktop notifications, unread finished conversations and tray badge
    /// state (ADR-0074).
    notifications: Notifications,
    /// Updates of the app. They exist without the store, and check and
    /// install only with it.
    updates: Updates,
    /// Keeps the log files written until Mannie closes the log as its last
    /// step.
    logging: LogHandle,
    /// The system's file dialog, whose next answer a validation build sets.
    /// It exists before the store opens, so a test can set the answer even
    /// when the store did not open.
    #[cfg(feature = "validation")]
    file_dialog: Arc<FileDialogProvider>,
    /// The links that validation builds record instead of opening.
    #[cfg(feature = "validation")]
    opened_links: Mutex<Vec<String>>,
    #[cfg(feature = "validation")]
    opened_file_links: Mutex<Vec<mannie_types::file_links::ResolvedFileLink>>,
    /// The answer that the next folder dialog of a validation build gives
    /// instead of opening.
    #[cfg(feature = "validation")]
    folder_choice: Mutex<Option<FolderChoice>>,
}

/// What the next folder dialog of a validation build answers.
#[cfg(feature = "validation")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FolderChoice {
    /// The owner closed the dialog.
    Closed,
    /// The owner chose this folder.
    Folder(String),
}

/// The core's state, shared by the commands. Cloning is cheap; every clone
/// shares the same state.
#[derive(Debug, Clone)]
pub(crate) struct Core {
    inner: Arc<Inner>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Core {
    /// Records a validated local action instead of launching a file manager.
    #[cfg(feature = "validation")]
    pub(crate) fn record_opened_file_link(&self, link: mannie_types::file_links::ResolvedFileLink) {
        lock(&self.inner.opened_file_links).push(link);
    }

    /// The local actions recorded by the validation build.
    #[cfg(feature = "validation")]
    pub(crate) fn opened_file_links(&self) -> Vec<mannie_types::file_links::ResolvedFileLink> {
        lock(&self.inner.opened_file_links).clone()
    }

    /// The store, unless it did not open.
    pub(crate) fn store(&self) -> Option<&Store> {
        self.inner
            .services
            .as_ref()
            .ok()
            .map(|services| &services.store)
    }

    /// The runtime, unless the core did not start.
    pub(crate) fn runtime(&self) -> Option<&Runtime> {
        self.inner
            .services
            .as_ref()
            .ok()
            .map(|services| &services.runtime)
    }

    /// The plugin host, unless the core did not start.
    pub(crate) fn plugins(&self) -> Option<&PluginHost> {
        self.inner
            .services
            .as_ref()
            .ok()
            .map(|services| &services.plugins)
    }

    /// The Browser provider, for the validation commands (V13).
    #[cfg(feature = "validation")]
    pub(crate) fn browser(&self) -> Option<&BrowserProvider> {
        self.inner
            .services
            .as_ref()
            .ok()
            .map(|services| services.browser.as_ref())
    }

    #[cfg(feature = "validation")]
    pub(crate) fn graphics(&self) -> Option<&GraphicsProvider> {
        self.inner
            .services
            .as_ref()
            .ok()
            .map(|services| services.graphics.as_ref())
    }

    /// Releases conversation-scoped sessions in host services and running
    /// plugins when conversations are deleted (ADR-0080, decision 6).
    pub(crate) async fn conversations_deleted(
        &self,
        conversations: &[mannie_types::ids::ConversationId],
    ) {
        if conversations.is_empty() {
            return;
        }

        if let Ok(services) = &self.inner.services {
            for conversation in conversations {
                services.browser.deleted(conversation).await;
            }
            services.plugins.conversations_deleted(conversations).await;
        }
    }

    /// Why the core did not start, if it did not.
    pub(crate) fn problem(&self) -> Option<&StartupProblem> {
        self.inner.services.as_ref().err()
    }

    /// Whether the store and the runtime run.
    pub(crate) fn is_started(&self) -> bool {
        self.inner.services.is_ok()
    }

    /// How many replies are active.
    pub(crate) fn active_run_count(&self) -> u32 {
        self.runtime().map_or(0, Runtime::active_run_count)
    }

    /// How many background commands run, which quitting ends (ADR-0041).
    pub(crate) fn background_command_count(&self) -> u32 {
        self.runtime().map_or(0, Runtime::running_background_count)
    }

    /// How many terminals run a command, which quitting would end
    /// (ADR-0053, decision 9).
    pub(crate) fn running_terminal_count(&self) -> u32 {
        self.runtime().map_or(0, Runtime::running_terminal_count)
    }

    /// The window settings in memory.
    pub(crate) fn window_settings(&self) -> WindowSettings {
        self.inner
            .window_settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Replaces the window settings in memory, after they were saved.
    pub(crate) fn set_window_settings(&self, settings: WindowSettings) {
        *self
            .inner
            .window_settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = settings;
    }

    /// The questions to the window.
    pub(crate) fn window_requests(&self) -> &WindowRequests {
        &self.inner.window_requests
    }

    /// The UI's subscriptions.
    pub(crate) fn subscriptions(&self) -> &Subscriptions {
        &self.inner.subscriptions
    }

    /// Updates of the app.
    pub(crate) fn updates(&self) -> &Updates {
        &self.inner.updates
    }

    /// Desktop notifications, unread finished conversations and tray badge
    /// state (ADR-0074).
    pub(crate) fn notifications(&self) -> &Notifications {
        &self.inner.notifications
    }

    /// The window's page loads, for the first time or again: the old page's
    /// subscriptions end, and the new page subscribes again.
    pub(crate) fn page_loaded(&self) {
        self.inner.subscriptions.cancel_all();
        self.inner.window_requests.unsubscribe();
        self.inner.notifications.page_loaded();
        // The Browser pane's pages float over the app; the old page's panes
        // are gone, so no page may stay (ADR-0064, decision 5).
        if let Ok(services) = &self.inner.services {
            services.browser.page_loaded();
            services.graphics.page_loaded();
        }
    }

    /// Releases the native graphics children before the main event loop ends.
    pub(crate) fn close_graphics(&self) {
        if let Ok(services) = &self.inner.services {
            services.graphics.page_loaded();
        }
    }

    /// Records a link that a validation build would have opened.
    #[cfg(feature = "validation")]
    pub(crate) fn record_opened_link(&self, url: String) {
        lock(&self.inner.opened_links).push(url);
    }

    /// The links that a validation build would have opened, in order.
    #[cfg(feature = "validation")]
    pub(crate) fn opened_links(&self) -> Vec<String> {
        lock(&self.inner.opened_links).clone()
    }

    /// Sets the answer of the next folder dialog of a validation build.
    #[cfg(feature = "validation")]
    pub(crate) fn set_folder_choice(&self, choice: FolderChoice) {
        *lock(&self.inner.folder_choice) = Some(choice);
    }

    /// Takes the answer of the next folder dialog, if a test set one.
    #[cfg(feature = "validation")]
    pub(crate) fn take_folder_choice(&self) -> Option<FolderChoice> {
        lock(&self.inner.folder_choice).take()
    }

    /// Sets the files that the next file dialog of a validation build gives.
    #[cfg(feature = "validation")]
    pub(crate) fn set_file_choice(&self, files: Vec<String>) {
        self.inner.file_dialog.set_choice(files);
    }

    /// Stops the core: update checks and Browser sessions end. The runtime
    /// marks active replies as interrupted and waits for them, and lets the
    /// tasks of plugins' executors run on. The plugins that are on stop and
    /// keep the owner's choices, and the store makes everything durable. The
    /// log stays open for the install of an update. [`Core::close_log`] closes
    /// it afterwards.
    pub(crate) async fn shutdown(&self) {
        self.inner.subscriptions.cancel_all();
        self.inner.notifications.stop();
        self.inner.updates.stop();
        // Browser sessions end first, their processes before their folders,
        // so that no request of theirs outlives Mannie (ADR-0064, decision 4).
        if let Ok(services) = &self.inner.services {
            services.browser.shutdown().await;
        }
        if let Some(runtime) = self.runtime() {
            runtime.shutdown().await;
        }
        if let Some(plugins) = self.plugins() {
            plugins.shutdown().await;
        }
        tracing::info!("Mannie stopped");
    }

    /// Writes the log out and closes it, as the last step before Mannie
    /// quits (ADR-0063, decision 11). Nothing is logged afterwards.
    pub(crate) fn close_log(&self) {
        drop(lock(&self.inner.logging).take());
    }
}

/// Starts logging, opens the store with the modules of `plugins` and starts
/// the runtime and the plugin host. Failures are recorded for the UI instead
/// of stopping the app.
pub(crate) fn start(app: &App, plugins: Vec<PluginEntry>) -> Core {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let redactor = Redactor::new();
    let logging: LogHandle = Arc::new(Mutex::new(start_logging(app, &redactor, &clock)));
    // The install checks of the release workflow read the kind of the
    // installation in this line (ADR-0063, decision 5).
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        installation = %crate::updates::bundle_mark(),
        "Mannie is starting"
    );
    let updates = build_updates(app, &clock, &logging);
    let notifications = Notifications::default();
    let file_dialog = Arc::new(FileDialogProvider::new(app.handle().clone()));
    let services = open_store(app, Arc::clone(&clock), plugins).and_then(
        |(store, plugins, data_directory)| {
            let dialog = Arc::clone(&file_dialog);
            start_runtime(
                app,
                store,
                plugins,
                &data_directory,
                &redactor,
                dialog,
                clock,
            )
        },
    );
    let window_settings = Arc::new(RwLock::new(
        services
            .as_ref()
            .map(|services| load_window_settings(&services.store))
            .unwrap_or_default(),
    ));
    match &services {
        Ok(services) => {
            start_updates(&updates, &services.store);
            start_notifications(app, &notifications, &services.store, &services.runtime);
            let info = app_runtime_info(app, &services.store);
            let host = DesktopAppHost::new(
                app.handle().clone(),
                services.store.clone(),
                services.plugins.clone(),
                Arc::clone(&services.browser),
                updates.clone(),
                notifications.clone(),
                Arc::clone(&window_settings),
                info,
            );
            services.runtime.attach_app_host(Arc::new(host));
        }
        Err(problem) => tracing::error!(?problem, "Mannie started without its database"),
    }
    Core {
        inner: Arc::new(Inner {
            services,
            window_settings,
            window_requests: WindowRequests::default(),
            subscriptions: Subscriptions::default(),
            notifications,
            updates,
            logging,
            #[cfg(feature = "validation")]
            file_dialog,
            #[cfg(feature = "validation")]
            opened_links: Mutex::default(),
            #[cfg(feature = "validation")]
            opened_file_links: Mutex::default(),
            #[cfg(feature = "validation")]
            folder_choice: Mutex::default(),
        }),
    }
}

/// Builds canonical runtime facts reported to conversation agents through
/// `mannie_inspect` and the `mannie-state` prompt section (ADR-0081).
fn app_runtime_info(app: &App, store: &Store) -> AppRuntimeInfo {
    let database_path = store.path().to_path_buf();
    let data_dir = app.path().app_local_data_dir().map_or_else(
        |_| {
            database_path
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
        },
        |folder| protected_folder(&folder),
    );
    let log_dir = app.path().app_log_dir().map_or_else(
        |_| data_dir.join("logs"),
        |folder| protected_folder(&folder),
    );
    let build_profile = match host_profile() {
        HostProfile::Development => "development",
        HostProfile::Validation => "validation",
        HostProfile::Release | _ => "release",
    }
    .to_owned();
    AppRuntimeInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build_profile,
        bundle_identifier: app.config().identifier.clone(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        backups_dir: data_dir.join("backups"),
        browser_data_dir: Some(data_dir.join("browser")),
        data_dir,
        database_path,
        log_dir,
        skills_dir: computer_skills(app),
        credential_store: credential_store_description(),
    }
}

/// Logging goes to the platform's log folder for Mannie. When it cannot
/// start, Mannie still runs; development builds report why on the console.
fn start_logging(app: &App, redactor: &Redactor, clock: &Arc<dyn Clock>) -> Option<LoggingGuard> {
    let started = app
        .path()
        .app_log_dir()
        .map_err(|error| error.to_string())
        .and_then(|directory| {
            let config = LogConfig::new(directory, "mannie", cfg!(debug_assertions));
            mannie_logging::init(&config, redactor, Arc::clone(clock))
                .map_err(|error| ErrorChain(&error).to_string())
        });
    match started {
        Ok(guard) => Some(guard),
        Err(error) => {
            #[cfg(debug_assertions)]
            #[expect(
                clippy::print_stderr,
                reason = "without a logger, the console is the only place to report this"
            )]
            {
                eprintln!("logging could not start: {error}");
            }
            drop(error);
            None
        }
    }
}

/// The updates of this build (ADR-0063, decision 5). An install that ends
/// the process closes the log through the handle that the core closes it
/// through.
fn build_updates(app: &App, clock: &Arc<dyn Clock>, logging: &LogHandle) -> Updates {
    let log = Arc::clone(logging);
    let close_log: Arc<dyn Fn() + Send + Sync> = Arc::new(move || drop(lock(&log).take()));
    Updates::for_app(app.handle(), host_profile(), Arc::clone(clock), close_log)
}

/// What updates do once the store opened: the installs that the journal
/// still shows as running are settled, the setting says whether Mannie
/// checks on its own, and the schedule starts. A validation build keeps no
/// schedule, so only its tests start a check.
fn start_updates(updates: &Updates, store: &Store) {
    tauri::async_runtime::block_on(updates.settle(store));
    let settings = tauri::async_runtime::block_on(store.load_settings::<UpdatesSettings>());
    let automatic = match settings {
        Ok(settings) if settings.check_automatically => Automatic::On,
        Ok(_) => Automatic::Off,
        Err(error) => {
            tracing::warn!(
                error = %ErrorChain(&error),
                error.code = error.code(),
                "could not read the updates settings; Mannie makes no automatic check"
            );
            Automatic::Unread
        }
    };
    updates.follow_setting(automatic);
    if host_profile() != HostProfile::Validation {
        updates.start_schedule();
    }
}

/// How this build was made, as the plugins learn it (ADR-0034, decision 5):
/// validation builds drive the end-to-end tests, which see a stopped worker
/// come back sooner, debug builds are development builds, and every other
/// build is a release.
fn host_profile() -> HostProfile {
    if cfg!(feature = "validation") {
        HostProfile::Validation
    } else if cfg!(debug_assertions) {
        HostProfile::Development
    } else {
        HostProfile::Release
    }
}

/// Whether this build uses schema-scoped development databases instead of the
/// single `mannie.sqlite` file. Only `task dev` (development profile with the
/// `.dev` bundle identifier) opts in; release, validation and production bundle
/// runs enforce ADR-0009 strictly.
fn uses_development_store(profile: HostProfile, identifier: &str) -> bool {
    let is_dev_profile = profile == HostProfile::Development;
    let is_dev_identifier = identifier == DEV_IDENTIFIER;
    is_dev_profile && is_dev_identifier
}

/// Opens the master's database in the platform's local data folder, with
/// the modules of the plugins, whose migrations run whether or not the
/// plugins are on (ADR-0030, decision 5).
fn open_store(
    app: &App,
    clock: Arc<dyn Clock>,
    plugins: Vec<PluginEntry>,
) -> Result<(Store, PluginList, PathBuf), StartupProblem> {
    let data_directory = app.path().app_local_data_dir().map_err(|error| {
        tracing::error!(%error, "could not determine the data folder");
        StartupProblem::DataDirectoryUnavailable
    })?;
    let database = data_directory.join(DATABASE_FILE);
    let backups = data_directory.join("backups");
    // A list that the host refuses is a fault of the build, which the test
    // of the bundled plugins catches, so it stops the store as a host error
    // does (the plugin SDK's step 1, D20).
    let plugins = PluginList::new(plugins).map_err(|error| {
        tracing::error!(error = %ErrorChain(&error), "could not take the list of plugins");
        StartupProblem::DatabaseUnavailable {
            path: database.display().to_string(),
        }
    })?;
    create_private_directory(&data_directory).map_err(|error| {
        tracing::error!(error = %ErrorChain(&error), directory = %data_directory.display(), "could not create the data folder");
        StartupProblem::DatabaseUnavailable { path: database.display().to_string() }
    })?;
    let options =
        StoreOptions::new(backups.clone(), clock).with_plugin_modules(plugins.store_modules());
    let opened = if uses_development_store(host_profile(), &app.config().identifier) {
        Store::open_development(&data_directory, &options)
    } else {
        Store::open(&database, &options)
    };
    let store = opened.map_err(|error| {
        tracing::error!(error = %ErrorChain(&error), error.code = error.code(), "could not open the database");
        startup_problem(&error, &database, &backups)
    })?;
    Ok((store, plugins, data_directory))
}

/// Starts the runtime, which first marks the replies of a previous process
/// as interrupted, and the plugin host. The credential store opens on first
/// use, for a provider's credential or a plugin's entry.
fn start_runtime(
    app: &App,
    store: Store,
    plugins: PluginList,
    data_directory: &Path,
    redactor: &Redactor,
    file_dialog: Arc<FileDialogProvider>,
    clock: Arc<dyn Clock>,
) -> Result<Services, StartupProblem> {
    let client = HttpClient::new(Arc::clone(&clock)).map_err(|error| {
        tracing::error!(error = %ErrorChain(&error), "could not set up the HTTP client for model providers");
        StartupProblem::HttpClientUnavailable
    })?;
    let registry = ProviderRegistry::with_builtin(&client);
    let vault = Arc::new(KeyringVault::new(
        &app.config().identifier,
        redactor.clone(),
    ));
    let tools = tools(app);
    let skills = Arc::new(SkillCatalog::new(
        computer_skills(app),
        tools.protected.clone(),
    ));
    let deps = RuntimeDeps {
        store: store.clone(),
        client,
        registry,
        vault: Arc::<KeyringVault>::clone(&vault),
        clock: Arc::clone(&clock),
        agents: AgentRegistry::with_builtin(),
        instructions: InstructionRegistry::with_builtin(),
        tools,
        machine: MachineSettings::default(),
        mentions: mentions(&store, &skills),
        skills: Some(skills),
    };
    let runtime = tauri::async_runtime::block_on(Runtime::start(deps, RuntimeConfig::default()))
        .map_err(|error| {
            tracing::error!(error = %ErrorChain(&error), error.code = error.code(), "could not recover the replies of the last run");
            StartupProblem::DatabaseUnavailable {
                path: store.path().display().to_string(),
            }
        })?;
    // A failure leaves the app working without the starters, and the next start
    // tries again (ADR-0059, decision 14).
    if let Err(error) = tauri::async_runtime::block_on(runtime.write_starter_agents()) {
        tracing::warn!(
            error.code = error.code(),
            "could not write the starter agents"
        );
    }
    // Each plugin gets the services that its manifest declares and no other,
    // which these providers bind to it (ADR-0034, decision 5): the
    // runtime's executor host and credentials, the store's modules, the
    // plugin's own entries of the credential store, the file dialog, and the
    // owner's SQLite files, which the owner chooses in that dialog.
    let mut services: Vec<Arc<dyn ServiceProvider>> = runtime.service_providers();
    services.push(runtime.sqlite_files_provider(Some(file_dialog.database_chooser())));
    let browser = Arc::new(BrowserProvider::new(
        store.clone(),
        app.handle().clone(),
        data_directory.join("browser"),
        Arc::<KeyringVault>::clone(&vault),
    ));
    services.push(Arc::<BrowserProvider>::clone(&browser));
    let graphics = Arc::new(GraphicsProvider::new(app.handle().clone()));
    services.push(Arc::<GraphicsProvider>::clone(&graphics));
    let file_dialog: Arc<dyn ServiceProvider> = file_dialog;
    services.extend(mannie_store::service_providers(&store));
    services.push(Arc::new(SecretsProvider::new(vault)));
    services.push(file_dialog);
    let plugins = PluginHost::new(PluginHostDeps {
        store: store.clone(),
        plugins,
        providers: services,
        consumers: runtime.contribution_consumers(),
        clock,
        host: HostInfo::new(env!("CARGO_PKG_VERSION"), host_profile()),
    })
    .map_err(|error| {
        tracing::error!(error = %ErrorChain(&error), "could not take the list of plugins");
        StartupProblem::DatabaseUnavailable {
            path: store.path().display().to_string(),
        }
    })?;
    // The plugins start after the core's recovery, in the background, so the
    // window never waits for them; the Plugins page shows each one starting.
    let starting = plugins.clone();
    tauri::async_runtime::spawn(async move { starting.start_chosen().await });
    Ok(Services {
        store,
        runtime,
        plugins,
        browser,
        graphics,
    })
}

/// The core's mention providers: the files and folders of a conversation's
/// project (ADR-0032, decision 9), the owner's plans (ADR-0060, decision 6),
/// and the skills (ADR-0061, decision 9).
fn mentions(store: &Store, skills: &Arc<SkillCatalog>) -> MentionRegistry {
    let mut mentions = MentionRegistry::new();
    // The registry starts empty and the IDs differ, so each ID is free.
    if let Err(error) = mentions.register(Arc::new(FileMentions::new())) {
        tracing::error!(%error, "could not register the mentions of files");
    }
    if let Err(error) = mentions.register(Arc::new(PlanMentions::new(store.clone()))) {
        tracing::error!(%error, "could not register the mentions of plans");
    }
    if let Err(error) = mentions.register(Arc::new(SkillMentions::new(Arc::clone(skills)))) {
        tracing::error!(%error, "could not register the mentions of skills");
    }
    mentions
}

/// The folder of this computer's skills, `~/.agents/skills`, where the
/// `skills` CLI installs with `--agent universal -g` (ADR-0061, decision 2).
/// A validation build reads none until a test names a folder, so the
/// end-to-end tests never read the owner's own skills.
fn computer_skills(app: &App) -> Option<PathBuf> {
    if cfg!(feature = "validation") {
        return None;
    }
    app.path()
        .home_dir()
        .inspect_err(|error| tracing::warn!(%error, "the home folder is unknown, so this computer has no skills"))
        .ok()
        .map(|home| mannie_tools::skills_folder_in(&home))
}

/// The system tools of the master. Mannie's data and log folders are
/// protected: every access inside them asks the owner, so no grant or setting
/// lets the model change the data that holds the policy (T-18). `read_skill`
/// is the master's alone, so a worker never offers it (ADR-0061, decision 1).
fn tools(app: &App) -> ToolsDeps {
    let folders = [app.path().app_local_data_dir(), app.path().app_log_dir()];
    let protected = folders
        .into_iter()
        .filter_map(|folder| {
            folder
                .inspect_err(|error| tracing::warn!(%error, "a folder of Mannie's own is unknown"))
                .ok()
        })
        .map(|folder| protected_folder(&folder))
        .collect();
    let mut registry = ToolRegistry::with_system_tools();
    if let Err(error) = registry.register(mannie_tools::read_skill_tool()) {
        tracing::error!(%error, "could not register read_skill");
    }
    ToolsDeps {
        registry,
        protected,
        mutations: MutationLock::new(),
        system: Arc::new(SystemFacts::detect()),
    }
}

/// A folder of Mannie's own, in the canonical form that the policy compares.
/// It is created first, so that it has one.
fn protected_folder(folder: &Path) -> PathBuf {
    if let Err(error) = create_private_directory(folder) {
        tracing::warn!(error = %ErrorChain(&error), "could not create a folder of Mannie's own");
    }
    match mannie_tools::canonical_folder(folder) {
        Ok(canonical) => PathBuf::from(canonical),
        Err(error) => {
            tracing::warn!(
                error.code = error.code(),
                "could not resolve a folder of Mannie's own; it is protected as it is named"
            );
            folder.to_path_buf()
        }
    }
}

/// Loads persisted notification settings and unread finished conversations,
/// then begins following the runtime's owner signal stream (ADR-0074).
fn start_notifications(app: &App, notifications: &Notifications, store: &Store, runtime: &Runtime) {
    let settings = tauri::async_runtime::block_on(store.load_settings::<NotificationSettings>())
        .unwrap_or_else(|error| {
            tracing::warn!(
                error = %ErrorChain(&error),
                error.code = error.code(),
                "could not read the notification settings; using defaults"
            );
            NotificationSettings::default()
        });
    let unread =
        tauri::async_runtime::block_on(store.load_unread_conversations()).unwrap_or_else(|error| {
            tracing::warn!(
                error = %ErrorChain(&error),
                error.code = error.code(),
                "could not read unread conversations; starting empty"
            );
            Vec::new()
        });
    notifications.start(
        app.handle().clone(),
        store.clone(),
        runtime,
        settings,
        unread,
    );
}

/// The stored window settings, or the defaults when they cannot be read.
fn load_window_settings(store: &Store) -> WindowSettings {
    tauri::async_runtime::block_on(store.load_settings::<WindowSettings>()).unwrap_or_else(|error| {
        tracing::warn!(error = %ErrorChain(&error), error.code = error.code(), "could not read the window settings; closing asks");
        WindowSettings::default()
    })
}

/// The data folder is readable only by the account that runs Mannie
/// (security architecture, local data).
fn create_private_directory(directory: &Path) -> std::io::Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn startup_problem(error: &StoreError, database: &Path, backups: &Path) -> StartupProblem {
    let path = error_database_path(error)
        .unwrap_or(database)
        .display()
        .to_string();

    match error {
        StoreError::SchemaTooNew {
            database: database_version,
            supported,
            ..
        }
        | StoreError::ModuleTooNew {
            database: database_version,
            supported,
            ..
        } => StartupProblem::DatabaseTooNew {
            path,
            database_version: *database_version,
            supported_version: *supported,
        },
        StoreError::Migration { version, .. } => StartupProblem::MigrationFailed {
            path,
            version: *version,
            backup_directory: backups.display().to_string(),
        },
        _ => StartupProblem::DatabaseUnavailable { path },
    }
}

fn error_database_path(error: &StoreError) -> Option<&Path> {
    match error {
        StoreError::SchemaTooNew { path, .. }
        | StoreError::ModuleTooNew { path, .. }
        | StoreError::Open { path, .. }
        | StoreError::Io { path, .. }
        | StoreError::WalUnavailable { path, .. } => Some(path.as_path()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use mannie_plugin_sdk::context::HostProfile;

    use super::{DEV_IDENTIFIER, uses_development_store};

    #[test]
    fn only_development_profile_with_dev_identifier_uses_schema_scoped_store() {
        assert!(uses_development_store(
            HostProfile::Development,
            DEV_IDENTIFIER
        ));
        assert!(!uses_development_store(
            HostProfile::Development,
            "io.github.limbon2.mannie"
        ));
        assert!(!uses_development_store(
            HostProfile::Release,
            DEV_IDENTIFIER
        ));
        assert!(!uses_development_store(
            HostProfile::Release,
            "io.github.limbon2.mannie"
        ));
        assert!(!uses_development_store(
            HostProfile::Validation,
            "io.github.limbon2.mannie.validation"
        ));
        assert!(!uses_development_store(
            HostProfile::Validation,
            DEV_IDENTIFIER
        ));
    }
}
