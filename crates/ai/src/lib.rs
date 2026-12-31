//! Optional AI features. Contract: `gf_contracts::ai`.

pub mod address;
pub mod asking;
pub mod clock;
pub mod cloud;
mod consent;
pub mod credential;
pub mod documents;
#[cfg(not(windows))]
mod elsewhere;
pub mod find;
pub mod http;
pub mod interpret;
pub mod job;
pub mod local;
pub mod model;
mod office;
pub mod plans;
pub mod reading;
mod save;
pub mod schema;
pub mod searches;
pub mod setup;
pub mod sse;
mod tasks;
#[cfg(test)]
pub mod testing;
#[cfg(test)]
mod tests;
mod transcribe;
mod transcripts;
#[cfg(windows)]
mod winhttp;

#[cfg(not(windows))]
pub use elsewhere::{CredentialManager, WinHttp};
#[cfg(windows)]
pub use {credential::CredentialManager, winhttp::WinHttp};

use consent::{Settings, Withdrawal, Withdrawals};
use credential::Vault;
use gf_access::Folders;
use gf_contracts::ai::*;
use gf_contracts::ops::OperationStatus;
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::search::{GetIndexStatus, IndexStatus};
use gf_contracts::settings::SettingsChanged;
use gf_contracts::{Empty, ErrorCode, ErrorInfo, FileKind, ItemRef};
use gf_runtime::{
    Builder, CancelToken, Context, Module, Result, WeakContext, WindowId, data_folder,
};
use http::{Gate, Http};
use job::Job;
use local::catalog::QWEN;
use local::{Installer, LocalChat, Server};
use model::Model;
use plans::Plans;
use save::{Gathered, Saves};
use searches::Searches;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use tasks::{Basis, Listed, Report, Tasks};
use transcripts::{Recording, Transcripts};

/// Changes of the model wait for each other.
const LANE: &str = "ai";

/// Reads and starts nothing until it is asked for something.
pub struct Ai {
    /// Everything that reaches a network goes through here.
    gate: Gate,
    vault: Box<dyn Vault>,
    /// As it is in the vault, once it was read.
    cloud: Mutex<Option<Option<CloudSetup>>>,
    models: PathBuf,
    local: OnceLock<LocalChat>,
    tasks: Arc<Tasks>,
    plans: Plans,
    saves: Saves,
    transcripts: Arc<Transcripts>,
    searches: Arc<Searches>,
    context: OnceLock<WeakContext>,
    /// Held from reading `ai.enabled` until it has its effect, so that an older value never
    /// wins.
    switching: Mutex<()>,
    /// How often AI was turned off. Whoever read the settings before that does not open the gate.
    turned_off: Mutex<u32>,
    /// The permissions that the user withdrew.
    withdrawn: Mutex<Withdrawals>,
    /// Held from reading the status until it is sent, for the same reason.
    telling: Mutex<()>,
}

impl Default for Ai {
    fn default() -> Self {
        Self::new(
            Arc::new(WinHttp::default()),
            Box::new(CredentialManager::default()),
            &data_folder(),
        )
    }
}

impl Ai {
    /// `folder` is the one for the data of the application.
    pub fn new(http: Arc<dyn Http>, vault: Box<dyn Vault>, folder: &Path) -> Self {
        Self {
            gate: Gate::new(http),
            vault,
            cloud: Mutex::default(),
            models: folder.join("models"),
            local: OnceLock::new(),
            tasks: Arc::default(),
            plans: Plans::default(),
            saves: Saves::new(folder.join("saving")),
            transcripts: Arc::new(Transcripts::new(folder.join("transcripts"))),
            searches: Arc::default(),
            context: OnceLock::new(),
            switching: Mutex::default(),
            turned_off: Mutex::default(),
            withdrawn: Mutex::default(),
            telling: Mutex::default(),
        }
    }

    fn local(self: &Arc<Self>) -> &LocalChat {
        self.local.get_or_init(|| {
            let http: Arc<dyn Http> = Arc::new(self.gate.clone());
            let this = Arc::downgrade(self);
            let changed = move |_| {
                if let Some(this) = this.upgrade() {
                    this.tell();
                }
            };
            LocalChat {
                installer: Arc::new(Installer::new(http.clone(), QWEN, &self.models, changed)),
                server: Arc::new(Server::new(http.clone())),
                http,
            }
        })
    }

    /// Runs `change` on the stored setup, which nobody else changes meanwhile.
    fn with_cloud<T>(
        &self,
        change: impl FnOnce(&mut Option<CloudSetup>) -> Result<T>,
    ) -> Result<T> {
        let mut cloud = lock(&self.cloud);
        if cloud.is_none() {
            *cloud = Some(self.vault.load()?);
        }
        change(cloud.get_or_insert_default())
    }

    fn cloud(&self) -> Result<Option<CloudSetup>> {
        self.with_cloud(|setup| Ok(setup.clone()))
    }

    /// Reads the settings and opens or closes the gate as they say. Every command that leads to
    /// a request does this first, so that a change that nobody told is noticed too.
    fn settings(&self, ctx: &Context) -> Result<Settings> {
        let _switching = lock(&self.switching);
        let settings = loop {
            let before = *lock(&self.turned_off);
            let settings = Settings::read(ctx)?;
            let now = lock(&self.turned_off);
            if *now == before {
                self.gate.set(settings.enabled);
                break settings;
            }
        };
        if !settings.enabled {
            self.end();
        }
        Ok(settings)
    }

    /// Ends everything that runs. The gate is closed before, so nothing new begins.
    fn end(&self) {
        self.tasks.cancel_all();
        if let Some(local) = self.local.get() {
            local.installer.pause();
            local.server.stop();
        }
    }

    fn enabled_settings(&self, ctx: &Context) -> Result<Settings> {
        let settings = self.settings(ctx)?;
        if settings.enabled {
            Ok(settings)
        } else {
            Err(ErrorCode::Unavailable.into())
        }
    }

    fn settings_changed(self: &Arc<Self>, ctx: &Context, change: &SettingsChanged) {
        let (concerned, off) = consent::concerns(change);
        if !concerned {
            return;
        }
        if off {
            let mut turned_off = lock(&self.turned_off);
            *turned_off += 1;
            self.gate.set(false);
            drop(turned_off);
            // Now, because AI may be on again before anyone reads the settings.
            self.end();
        }
        if let Some(withdrawal) = Withdrawal::of(change) {
            // In this order, so that `ask` finds out about it when its task is not in the list.
            lock(&self.withdrawn).add(&withdrawal);
            self.tasks
                .cancel_granted(|granted| withdrawal.takes(granted));
        }
        // If this fails, `ask` finds out.
        let _ = consent::follow(ctx, change, || setup::server(&self.cloud().ok()??));
        // The rest waits for the disk, and this is the thread of the one who made the change.
        let (this, context) = (self.clone(), ctx.clone());
        let follow = move || {
            let _ = this.settings(&context);
            this.tell();
        };
        let _ = std::thread::Builder::new()
            .name("ai settings".into())
            .spawn(follow);
    }

    fn status(self: &Arc<Self>, ctx: &Context) -> Result<AiStatus> {
        let settings = Settings::read(ctx)?;
        let cloud = self.cloud().unwrap_or_default();
        Ok(AiStatus {
            enabled: settings.enabled,
            place: settings.place,
            local: self.local().installer.state(),
            cloud: cloud.and_then(|setup| cloud::describe(&setup).ok()),
            providers: cloud::providers(),
        })
    }

    /// Sends the status to every window.
    fn tell(self: &Arc<Self>) {
        let Some(ctx) = self.context.get().and_then(WeakContext::upgrade) else {
            return;
        };
        let _telling = lock(&self.telling);
        if let Ok(status) = self.status(&ctx) {
            ctx.emit(status);
        }
    }

    fn told(self: &Arc<Self>, ctx: &Context) -> Result<AiStatus> {
        self.tell();
        self.status(ctx)
    }

    /// Fails when the window or the gate closed before the task was in the list, where nobody
    /// could find it.
    fn list(&self, ctx: &Context, basis: Arc<Basis>) -> Result<Listed> {
        let listed = self.tasks.list(ctx.window(), basis);
        if ctx.window_closed() {
            return Err(ErrorCode::Cancelled.into());
        }
        if !self.gate.is_open() {
            return Err(ErrorCode::Unavailable.into());
        }
        Ok(listed)
    }

    fn set_cloud(self: &Arc<Self>, ctx: &Context, setup: CloudSetup) -> Result<AiStatus> {
        self.with_cloud(|stored| {
            let setup = setup::check(setup, stored.as_ref())?;
            if !setup::same_server(stored.as_ref(), &setup) {
                consent::withdraw(ctx)?;
            }
            self.vault.save(&setup)?;
            *stored = Some(setup);
            Ok(())
        })?;
        self.told(ctx)
    }

    fn test_cloud(&self, ctx: &Context, setup: CloudSetup) -> Result<CloudModels> {
        self.enabled_settings(ctx)?;
        let setup = setup::check(setup, self.cloud()?.as_ref())?;
        let listed = self.list(ctx, Basis::new(ModelPlace::Cloud, vec![]))?;
        let models = cloud::list_models(&setup, &self.gate, &listed.cancel);
        listed.cancel.check()?;
        let models = models.map_err(|error| match error.code {
            // Nothing there speaks the interface. For the user, the service cannot be reached;
            // `notFound` speaks of files.
            ErrorCode::NotFound => ErrorCode::Network.into(),
            _ => error,
        })?;
        Ok(CloudModels { models })
    }

    fn remove_cloud(self: &Arc<Self>, ctx: &Context) -> Result<AiStatus> {
        self.with_cloud(|stored| {
            if stored.is_some() {
                consent::withdraw(ctx)?;
            }
            self.vault.remove()?;
            *stored = None;
            Ok(())
        })?;
        self.tasks.cancel_place(ModelPlace::Cloud);
        self.told(ctx)
    }

    fn install_local(self: &Arc<Self>, ctx: &Context) -> Result<Empty> {
        self.enabled_settings(ctx)?;
        let installer = &self.local().installer;
        installer.install()?;
        // AI was turned off meanwhile, and the one who did that may have looked before it began.
        if !self.gate.is_open() {
            installer.pause();
            return Err(ErrorCode::Unavailable.into());
        }
        Ok(Empty {})
    }

    fn remove_local(self: &Arc<Self>) -> Result<Empty> {
        self.tasks.cancel_place(ModelPlace::Local);
        let local = self.local();
        local.server.stop();
        local.installer.remove()?;
        Ok(Empty {})
    }

    fn ask(self: &Arc<Self>, ctx: &Context, params: AskParams) -> Result<AiTask> {
        let AskParams {
            request,
            allowed: once,
            service,
            language,
        } = params;
        check(&request, &language)?;
        let before = *lock(&self.withdrawn);
        let mut settings = self.enabled_settings(ctx)?;
        let (server, model) = self.model(settings.place, service.as_deref())?;
        settings.use_for(ctx, server.as_deref());

        // A drive can take long to answer, so none is asked before this returns. The task looks
        // again and follows links; whatever it finds arrives as `AiUpdate::Failed`.
        let closed = Folders::closed_as_written(ctx)?;
        let source = item_of(&request).map(|item| ctx.path_of(item));
        let source = source.transpose()?;
        let folder = folder_of(&request).map(path_from_text);
        let items = items_of(&request).iter().map(|item| ctx.path_of(item));
        for path in source
            .clone()
            .into_iter()
            .chain(folder)
            .map(Ok)
            .chain(items)
        {
            let path = path?;
            if closed.contain(&path) {
                return Err(ErrorInfo::new(ErrorCode::Excluded).at(path_text(path)));
            }
        }
        let kind = source.as_ref().map(|path| {
            let extension = path.extension().unwrap_or_default();
            FileKind::of_extension(&extension.to_string_lossy())
        });
        // Before the user is asked for a permission that would not help.
        if matches!(request, AiRequest::Transcribe { .. }) && !model.hears() {
            return Err(ErrorCode::ModelUnsupported.into());
        }
        let granted = settings.grant(&consent::uses(&request, kind), &once)?;

        let allowed = granted.iter().map(|granted| granted.category).collect();
        let basis = Basis::new(settings.place, granted);
        let (this, seen, kept) = (self.clone(), basis.clone(), self.transcripts.clone());
        let of_job = language.clone();
        let work = move |ctx: &Context, cancel: &CancelToken, report: Report| {
            let close = move |ctx: &Context| {
                // Before the folders are looked up, so that none is closed unnoticed in between.
                let status = ctx.call::<GetIndexStatus>(Empty {})?;
                kept.close(&status.excluded);
                let _ = seen.excluded.set(status.excluded);
                Folders::closed(ctx)
            };
            let closed = job::wait(ctx, cancel, close, || {})?;
            let job = Job {
                ctx,
                report,
                model: &*model,
                task: cancel,
                cancel,
                allowed,
                language: of_job,
                closed,
                blind: Arc::default(),
                searches: &this.searches,
            };
            this.work(&job, request, settings.place)
        };
        let listed = self.list(ctx, basis.clone())?;
        // Withdrawn after the settings were read and before the task was in the list, where it
        // would have ended.
        let now = *lock(&self.withdrawn);
        let mut granted = basis.granted.iter();
        if granted.any(|granted| now.take_since(&before, granted)) {
            return Err(ErrorCode::ConsentRequired.into());
        }
        self.begin(ctx, listed, source, language, work)
    }

    /// Starts a task and keeps its result, when that is one that can be saved beside `source`.
    fn begin(
        self: &Arc<Self>,
        ctx: &Context,
        listed: Listed,
        source: Option<PathBuf>,
        language: String,
        work: impl FnOnce(&Context, &CancelToken, Report) -> Result<bool> + Send + 'static,
    ) -> Result<AiTask> {
        let gathered = Arc::new(Gathered::default());
        let gather = gathered.clone();
        let work = move |ctx: &Context, cancel: &CancelToken, report: Report| {
            let report = |update| {
                gather.add(&update);
                report(update);
            };
            work(ctx, cancel, &report)
        };
        let (this, window) = (self.clone(), ctx.clone());
        let finished = move |task| {
            if let Some(source) = source {
                let saves = &this.saves;
                saves.keep(&window, task, source, language, &gathered);
            }
        };
        let task = tasks::run(ctx, listed, work, finished)?;
        Ok(AiTask { task })
    }

    fn work(&self, job: &Job, request: AiRequest, place: ModelPlace) -> Result<bool> {
        match request {
            AiRequest::Rename {
                items,
                instruction,
                rules,
            } => self.plans.rename(job, &items, &instruction, rules),
            AiRequest::Organise {
                folder,
                items,
                instruction,
            } => self.plans.organise(job, &folder, &items, &instruction),
            AiRequest::SuggestNames { item } => self.plans.suggest_names(job, &item),
            AiRequest::Find {
                description,
                within,
                conditions,
            } => find::find(job, &description, within.as_deref(), conditions),
            AiRequest::FindSimilar { item, within } => find::similar(job, &item, within.as_deref()),
            AiRequest::Summarise { item } => documents::summarise(job, &item),
            AiRequest::Translate { item, target } => {
                documents::translate(job, &item, target.as_deref())
            }
            AiRequest::ExtractTables { item } => documents::tables(job, &item),
            AiRequest::Interpret { description, items } => {
                interpret::interpret(job, &description, &items)
            }
            AiRequest::Transcribe { item } => {
                transcribe::transcribe(job, &item, place, &self.transcripts)
            }
        }
    }

    /// The path of the item, and what is kept for it. Never of a file in a closed folder.
    fn transcript(&self, ctx: &Context, item: &ItemRef) -> Result<(PathBuf, Option<Transcript>)> {
        let path = ctx.path_of(item)?;
        let recording = Recording::at(&path, &Folders::closed(ctx)?);
        let recording = recording.map_err(|error| error.at(path_text(&path)))?;
        Ok((path, self.transcripts.get(&recording)))
    }

    /// The model that is chosen, when it is the one that the user saw, and the server that gets
    /// what it reads. `None` is this computer.
    fn model(
        self: &Arc<Self>,
        place: ModelPlace,
        seen: Option<&str>,
    ) -> Result<(Option<String>, Box<dyn Model>)> {
        match place {
            ModelPlace::Local => {
                if seen.is_some() {
                    return Err(ErrorCode::ModelChanged.into());
                }
                let local = self.local();
                if local.installer.files().is_none() {
                    return Err(ErrorCode::ModelMissing.into());
                }
                Ok((None, Box::new(local.clone())))
            }
            ModelPlace::Cloud => {
                let setup = self.cloud()?.ok_or(ErrorCode::ModelMissing)?;
                if seen != Some(&setup.base_url) {
                    return Err(ErrorCode::ModelChanged.into());
                }
                let http = Arc::new(self.gate.clone());
                let server = setup::server(&setup).ok_or(ErrorCode::ModelMissing)?;
                Ok((Some(server), Box::new(cloud::connect(&setup, http)?)))
            }
        }
    }
}

impl Module for Ai {
    fn name(&self) -> &'static str {
        "ai"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let ai = self.clone();
        builder.on(move |ctx, change: SettingsChanged| ai.settings_changed(ctx, &change));
        let ai = self.clone();
        builder.on(move |_, status: OperationStatus| ai.saves.operation_changed(&status));
        let ai = self.clone();
        builder.on(move |_, status: IndexStatus| {
            ai.tasks.close(&status.excluded);
            ai.transcripts.close(&status.excluded);
        });

        self.searches.listen(builder);

        let ai = self.clone();
        builder.command::<GetStatus>(move |ctx, _| ai.status(ctx));
        let ai = self.clone();
        builder.ordered::<InstallLocalModel>(LANE, |_| 0, move |ctx, _| ai.install_local(ctx));
        let ai = self.clone();
        let pause = move |_: &Context, _| {
            ai.local().installer.pause();
            Ok(Empty {})
        };
        builder.ordered::<PauseLocalInstall>(LANE, |_| 0, pause);
        let ai = self.clone();
        let cancel = move |_: &Context, _| ai.local().installer.cancel().map(|()| Empty {});
        builder.ordered::<CancelLocalInstall>(LANE, |_| 0, cancel);
        let ai = self.clone();
        builder.ordered::<RemoveLocalModel>(LANE, |_| 0, move |_, _| ai.remove_local());
        let ai = self.clone();
        builder.ordered::<SetCloud>(LANE, |_| 0, move |ctx, setup| ai.set_cloud(ctx, setup));
        let ai = self.clone();
        builder.ordered::<RemoveCloud>(LANE, |_| 0, move |ctx, _| ai.remove_cloud(ctx));
        let ai = self.clone();
        builder.command::<TestCloud>(move |ctx, setup| ai.test_cloud(ctx, setup));

        let ai = self.clone();
        builder.command::<Ask>(move |ctx, params| ai.ask(ctx, params));
        let ai = self.clone();
        builder.command::<CancelAsk>(move |ctx, params| {
            ai.tasks.cancel(params.task, ctx.window());
            Ok(Empty {})
        });
        let ai = self.clone();
        builder.command::<Arrange>(move |ctx, params| ai.plans.arrange(ctx, params));
        let ai = self.clone();
        builder.command::<Apply>(move |ctx, params| ai.plans.apply(ctx, params));
        let ai = self.clone();
        builder.command::<SaveResult>(move |ctx, params| ai.saves.save(ctx, params.task));
        let ai = self.clone();
        builder.command::<GetTranscript>(move |ctx, AiItem { item }| {
            let (_, transcript) = ai.transcript(ctx, &item)?;
            Ok(StoredTranscript { transcript })
        });
        builder.command::<SaveTranscript>(move |ctx, AiItem { item }| {
            let (path, transcript) = self.transcript(ctx, &item)?;
            let transcript = transcript.ok_or(ErrorCode::NotFound)?;
            self.saves.save_transcript(ctx, &path, &transcript)
        });
    }

    fn start(&self, context: &Context) {
        let _ = self.context.set(context.downgrade());
    }

    fn window_closed(&self, window: WindowId) {
        self.tasks.cancel_window(window);
        self.saves.window_closed(window);
    }

    fn stop(&self) {
        self.gate.set(false);
        self.end();
        self.saves.stop();
    }
}

/// Refuses requests that make no sense for any model.
fn check(request: &AiRequest, language: &str) -> Result<()> {
    let valid = match request {
        AiRequest::Rename { items, .. } => !items.is_empty(),
        AiRequest::Translate { target, .. } => target
            .as_deref()
            .is_none_or(|tag| asking::language(tag).is_ok()),
        AiRequest::Find { description, .. } | AiRequest::Interpret { description, .. } => {
            !description.trim().is_empty()
        }
        _ => true,
    };
    if valid && asking::language(language).is_ok() {
        Ok(())
    } else {
        Err(ErrorCode::InvalidRequest.into())
    }
}

/// The one item that the request is about.
fn item_of(request: &AiRequest) -> Option<&ItemRef> {
    match request {
        AiRequest::FindSimilar { item, .. }
        | AiRequest::Summarise { item }
        | AiRequest::Translate { item, .. }
        | AiRequest::ExtractTables { item }
        | AiRequest::Transcribe { item }
        | AiRequest::SuggestNames { item } => Some(item),
        _ => None,
    }
}

fn items_of(request: &AiRequest) -> &[ItemRef] {
    match request {
        AiRequest::Rename { items, .. }
        | AiRequest::Organise { items, .. }
        | AiRequest::Interpret { items, .. } => items,
        _ => &[],
    }
}

fn folder_of(request: &AiRequest) -> Option<&str> {
    match request {
        AiRequest::Organise { folder, .. } => Some(folder),
        AiRequest::Find { within, .. } | AiRequest::FindSimilar { within, .. } => within.as_deref(),
        _ => None,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
