//! Requests of applications and what the user decided. Every change of the state goes through
//! [`Desk::change`], which also tells the interface, so that the news arrive in the order in
//! which things happened.

use crate::changes::Proposal;
use crate::clients::{Clients, Who, place};
use crate::reach::{Reach, chosen};
use crate::reads::Searches;
use crate::service::Service;
use crate::words::reason;
use crate::{Limits, Setup, lock};
use gf_contracts::Empty;
use gf_contracts::ai::ChangePlan;
use gf_contracts::mcp::{
    McpAccess, McpAnswer, McpApproval, McpApprovalClosed, McpClosing, McpDecision, McpStatus,
};
use gf_contracts::ops::{
    ItemsChanged, OperationState, OperationStatus, OperationStep, Origin, PathChange, Start,
    StartOperation,
};
use gf_contracts::path::path_from_text;
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{ErrorCode, ErrorInfo, TaskId, TimestampMs};
use gf_mcp_server::pipe::Address;
use gf_runtime::{CancelToken, Context, Result, WeakContext};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TICK: Duration = Duration::from_millis(100);
/// Requests of one application that are kept after they ended, so that it can ask for their
/// outcome.
const KEPT: usize = 50;
const PENDING: usize = 20;
const PENDING_PER_CLIENT: usize = 3;
/// Applications that ask to connect. One that wants to can take several places, by starting
/// copies of itself, so this is more than a user ever needs.
const PENDING_CONNECT: usize = 10;
/// Applications that run in the same program, such as `node.exe`, are told apart by the names
/// they give. A program can make up names, so all of them together have a limit as well.
const PENDING_CONNECT_PER_PROGRAM: usize = 3;
/// The last places are for programs that have none yet.
const PENDING_CONNECT_SHARED: usize = 7;
/// What a request to connect that led to nothing counts, and how much of that is too much for
/// one application and for all in its program. Applications that give up early did nothing
/// wrong, but may not go on for ever.
const REFUSED: u32 = 3;
const LEFT: u32 = 1;
const TOO_MUCH: u32 = 9;
const TOO_MUCH_PER_PROGRAM: u32 = 18;
/// The time of the last use is written and shown in steps of this.
const USED_EVERY: TimestampMs = 60_000;
const ENABLED: &str = "mcp.enabled";

pub struct Desk {
    pub setup: Setup,
    state: Mutex<State>,
    /// Something in the state changed.
    changed: Condvar,
    /// Held while the state changes and until the interface was told. Before `state`.
    telling: Mutex<()>,
    /// Held while the pipe opens or closes. Before all others.
    switching: Mutex<()>,
    ctx: OnceLock<WeakContext>,
    pub searches: Searches,
}

pub struct State {
    /// The setting `mcp.enabled`. Nobody gets in without it, whatever else still runs.
    wanted: bool,
    /// Counts changes of the setting, those that were heard of and those that were followed.
    heard: u64,
    followed: u64,
    error: Option<ErrorInfo>,
    service: Option<Service>,
    clients: Clients,
    /// Excluded folders as they were last heard of.
    excluded: Option<Vec<String>>,
    /// The folders of the applications are to be compared with these.
    compare: bool,
    stopping: bool,
    requests: VecDeque<Request>,
    strikes: Vec<Strike>,
    /// What tasks did before it was known whose they are.
    early: Vec<ItemsChanged>,
    next: u64,
}

/// A request to connect that led to nothing.
struct Strike {
    who: String,
    /// For all applications in the same program.
    program: Option<String>,
    /// The user said no, so this application cannot ask again.
    declined: bool,
    weight: u32,
    until: Instant,
}

struct Request {
    who: String,
    approval: McpApproval,
    /// `None` for a request to connect.
    wish: Option<Wish>,
    stage: Stage,
    /// Calls that wait for the decision right now.
    waiting: Vec<Waiter>,
    /// The application was told that it can ask for the outcome later.
    handed_over: bool,
}

#[derive(Debug, Clone)]
struct Waiter {
    call: u64,
    connection: u64,
    cancel: CancelToken,
}

struct Wish {
    tool: String,
    arguments: Value,
    proposal: Proposal,
    accepted: Vec<u32>,
    task: Option<TaskId>,
    moved: HashSet<String>,
    failures: Vec<ErrorInfo>,
    failed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// For the user.
    Waiting,
    /// The answer of the user is checked. A second one comes too late.
    Checking,
    Declined,
    Expired,
    Withdrawn,
    Connected,
    Running,
    Ended(OperationState),
}

impl Request {
    /// Drops what is not needed any more. An application could fill the memory with it.
    fn end(&mut self, stage: Stage) {
        self.stage = stage;
        self.approval.plan = None;
        if let Some(wish) = &mut self.wish {
            wish.arguments = Value::Null;
            if !matches!(stage, Stage::Ended(_)) {
                wish.proposal = Proposal::default();
            }
        }
    }
}

impl Request {
    /// An open request to connect.
    fn connects(&self) -> bool {
        self.stage.is_open() && self.wish.is_none()
    }

    /// Nobody would learn of a decision. A cancelled call may still be about to leave.
    fn is_abandoned(&self) -> bool {
        let gone = |waiter: &Waiter| waiter.cancel.is_cancelled();
        self.waiting.iter().all(gone) && !self.handed_over
    }

    fn strike(&self, weight: u32, silence: Duration) -> Strike {
        Strike {
            who: self.who.clone(),
            program: self.approval.client.program.clone(),
            declined: self.stage == Stage::Declined,
            weight,
            until: Instant::now() + silence,
        }
    }
}

impl Stage {
    fn is_open(self) -> bool {
        matches!(self, Self::Waiting | Self::Checking)
    }
}

pub enum News {
    Status,
    Asked(Box<McpApproval>),
    Closed(String, McpClosing),
}

/// What an application may do in one call.
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub id: String,
    pub name: String,
    pub access: McpAccess,
    pub folders: Vec<String>,
}

/// One call on its way through.
pub struct Caller<'a> {
    pub connection: u64,
    /// Unique across the connections.
    pub call: u64,
    pub cancel: &'a CancelToken,
    /// Tells the application that it has to wait.
    pub waiting: &'a dyn Fn(&str),
}

impl Caller<'_> {
    fn waiter(&self) -> Waiter {
        Waiter {
            call: self.call,
            connection: self.connection,
            cancel: self.cancel.clone(),
        }
    }
}

enum Decided {
    Stage(Stage),
    /// The user takes longer than a call should.
    Late,
    Cancelled,
}

pub fn now() -> TimestampMs {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as TimestampMs)
}

fn after(limit: Duration) -> TimestampMs {
    now().saturating_add(limit.as_millis() as TimestampMs)
}

const OFF: &str = "The MCP server of GoodFiles is turned off. The user can turn it on in \
    GoodFiles under Settings > MCP server.";
pub const BROKEN: &str = "GoodFiles cannot check now what the user has allowed. Try again later.";
const CLOSED: &str = "The user has not given this application access. They can change this in \
    GoodFiles under Settings > MCP server.";
const UNDECIDED: &str = "The user has not decided yet. Ask them to answer the request in \
    GoodFiles, then try again.";
const BUSY: &str = "Too many requests are waiting for the user. Try again when they are answered.";
const BUSY_PROGRAM: &str = "Too many requests are waiting for the user from applications that run \
    in the same program as this one. Try again when they are answered.";
const DECLINED: &str = "The user declined to give this application access, so GoodFiles does not \
    ask them again for some minutes.";
const TIRED: &str = "This application asked for access several times and got no answer, so \
    GoodFiles does not ask the user again for some minutes.";
const TIRED_PROGRAM: &str = "Applications that run in the same program as this one asked for \
    access too often without getting it, so GoodFiles does not ask the user about any of them \
    for some minutes.";

impl Desk {
    pub fn new(setup: Setup) -> Self {
        let clients = Clients::new(setup.data.join("mcp.json"));
        Self {
            setup,
            state: Mutex::new(State {
                wanted: false,
                heard: 1,
                followed: 0,
                error: None,
                service: None,
                clients,
                excluded: None,
                compare: true,
                stopping: false,
                requests: VecDeque::new(),
                strikes: vec![],
                early: vec![],
                next: 1,
            }),
            changed: Condvar::new(),
            telling: Mutex::default(),
            switching: Mutex::default(),
            ctx: OnceLock::new(),
            searches: Searches::default(),
        }
    }

    fn limits(&self) -> &Limits {
        &self.setup.limits
    }

    pub fn ctx(&self) -> Option<Context> {
        self.ctx.get()?.upgrade()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// `edit` must not call other modules, and nobody who hears the news may call this one from
    /// the same thread.
    fn change<T>(&self, edit: impl FnOnce(&mut State, &mut Vec<News>) -> T) -> T {
        let _telling = lock(&self.telling);
        let mut news = vec![];
        let result = edit(&mut self.state(), &mut news);
        self.changed.notify_all();
        let Some(ctx) = self.ctx() else { return result };
        for news in news {
            match news {
                News::Status => {
                    if let Ok(status) = self.status() {
                        ctx.emit(status);
                    }
                }
                News::Asked(approval) => ctx.emit(*approval),
                News::Closed(id, reason) => ctx.emit(McpApprovalClosed { id, reason }),
            }
        }
        result
    }

    pub fn status(&self) -> Result<McpStatus> {
        let mut state = self.state();
        let mut clients = state.clients.all()?.clone();
        clients.sort_by_key(|client| std::cmp::Reverse(client.last_used_ms));
        Ok(McpStatus {
            enabled: state.wanted,
            error: state.error.clone().filter(|_| state.wanted),
            connect_command: format!("\"{}\"", self.setup.connector.display()),
            clients,
        })
    }

    pub fn approvals(&self) -> Vec<McpApproval> {
        let state = self.state();
        let open = state
            .requests
            .iter()
            .filter(|request| request.stage.is_open());
        open.map(|request| request.approval.clone()).collect()
    }

    // Life

    /// One thread follows the settings and the clock, so that nothing here holds up others.
    pub fn start(self: &Arc<Self>, ctx: &Context) {
        let _ = self.ctx.set(ctx.downgrade());
        let desk = self.clone();
        let run = move || {
            loop {
                let compare = {
                    let mut state = desk.state();
                    if state.heard == state.followed && !state.compare && !state.stopping {
                        // Whoever adds something to wait for holds the state meanwhile.
                        state = if state.waits() {
                            // The clock may be set and the computer may sleep, so no long waits.
                            let waited = desk.changed.wait_timeout(state, TICK * 5);
                            waited.unwrap_or_else(PoisonError::into_inner).0
                        } else {
                            let waited = desk.changed.wait(state);
                            waited.unwrap_or_else(PoisonError::into_inner)
                        };
                    }
                    if state.stopping {
                        return;
                    }
                    std::mem::take(&mut state.compare)
                };
                let Some(ctx) = desk.ctx() else { return };
                desk.switch(&ctx, false);
                if compare {
                    desk.close_folders(&ctx);
                }
                desk.expire();
            }
        };
        let thread = std::thread::Builder::new().name("mcp".into());
        if thread.spawn(run).is_err() {
            self.state().error = Some(ErrorCode::OutOfMemory.into());
        }
    }

    pub fn stop(&self) {
        let service = self.change(|state, news| {
            state.stopping = true;
            state.wanted = false;
            state.withdraw(|_| true, news);
            state.clients.save_times();
            state.service.take()
        });
        if let Some(service) = service {
            service.stop();
        }
    }

    pub fn settings_changed(&self, changed: &SettingsChanged) {
        let value = changed.values.get(ENABLED);
        if value.is_none() && !changed.reset.iter().any(|key| key == ENABLED) {
            return;
        }
        self.change(|state, news| {
            state.heard += 1;
            // At once, whatever the thread is doing. It closes the pipe afterwards.
            if value != Some(&Value::Bool(true)) {
                state.wanted = false;
                state.withdraw(|_| true, news);
                // Whoever turns it on again wants to start afresh.
                state.strikes.clear();
                if let Some(service) = &state.service {
                    service.close_all();
                }
            }
        });
    }

    pub fn index_changed(&self, excluded: Vec<String>) {
        let mut state = self.state();
        if state.excluded.as_ref() != Some(&excluded) {
            state.excluded = Some(excluded);
            state.compare = true;
            self.changed.notify_all();
        }
    }

    /// Opens or closes the pipe as the setting says. `again` closes an open one first.
    pub fn switch(self: &Arc<Self>, ctx: &Context, again: bool) {
        let _switching = lock(&self.switching);
        loop {
            let heard = {
                let state = self.state();
                if state.stopping || (state.heard == state.followed && !again) {
                    return;
                }
                state.heard
            };
            let settings = ctx.call::<GetSettings>(Empty {});
            let wanted = settings
                .is_ok_and(|settings| settings.values.get(ENABLED) == Some(&Value::Bool(true)));
            let old = self.change(|state, news| {
                if state.stopping || state.heard != heard {
                    return None;
                }
                state.followed = heard;
                state.wanted = wanted;
                state.error = None;
                if !wanted || again {
                    state.withdraw(|_| true, news);
                    return Some(state.service.take());
                }
                Some(None)
            });
            // It changed again meanwhile.
            let Some(old) = old else { continue };
            if let Some(old) = old {
                old.stop();
            }
            if wanted && self.state().service.is_none() {
                self.open();
            }
            self.change(|_, news| news.push(News::Status));
            return;
        }
    }

    fn open(self: &Arc<Self>) {
        let address = match &self.setup.address {
            Some(address) => Ok(address.clone()),
            None => Address::of_app(),
        };
        let service = address.and_then(|address| Service::start(self, &address));
        let unwanted = self.change(|state, _| match service {
            Ok(service) if state.wanted => {
                state.service = Some(service);
                None
            }
            Ok(service) => Some(service),
            Err(error) => {
                state.error = Some(ErrorInfo::from_io(&error));
                None
            }
        });
        if let Some(service) = unwanted {
            service.stop();
        }
    }

    /// Nobody can connect any more, until the user tries again.
    pub fn failed(&self, error: ErrorInfo) {
        self.change(|state, news| {
            state.error = Some(error);
            news.push(News::Status);
        });
    }

    // Calls

    /// Lets a call in when the user has let its application in, and asks the user when it is
    /// new.
    pub fn admit(&self, who: &Who, caller: &Caller) -> std::result::Result<Grant, String> {
        loop {
            let id = match self.change(|state, news| state.admit(who, caller, news, self.limits()))
            {
                Admitted::Yes(grant) => return Ok(grant),
                Admitted::No(message) => return Err(message),
                Admitted::Ask(id) => id,
            };
            let message = "Waiting for the user to give this application access in GoodFiles";
            match self.decision(&id, caller, message) {
                Decided::Stage(Stage::Connected) => {}
                Decided::Stage(Stage::Declined) => return Err(CLOSED.into()),
                Decided::Stage(_) => return Err(UNDECIDED.into()),
                Decided::Late => return Err(UNDECIDED.into()),
                Decided::Cancelled => return Err(CANCELLED.into()),
            }
        }
    }

    /// The same without asking the user.
    pub fn known(&self, who: &Who, caller: &Caller) -> std::result::Result<Grant, String> {
        let mut state = self.state();
        if state.is_declined(who, caller.connection) {
            return Err(DECLINED.into());
        }
        state.grant(&who.id).map_err(Into::into)
    }

    /// After a call that failed.
    pub fn forget(&self, call: u64) {
        self.change(|state, news| state.leave(call, self.limits().silence, news));
    }

    /// For the end of a call that read something, which may have taken long.
    pub fn still_grants(&self, grant: &Grant) -> bool {
        self.state().grant(&grant.id).is_ok_and(|now| now == *grant)
    }

    /// Asks the user for changes and waits for the outcome.
    pub fn propose(
        &self,
        who: &Who,
        grant: &Grant,
        caller: &Caller,
        (tool, arguments): (&str, &Value),
        proposal: impl FnOnce() -> std::result::Result<Proposal, String>,
    ) -> std::result::Result<Value, String> {
        let repeated = self.change(|state, _| state.join(who, tool, arguments, caller));
        let id = match repeated {
            Some(id) => id,
            None => {
                let proposal = proposal()?;
                let expires_ms = after(self.limits().change);
                self.change(|state, news| {
                    // The same call may have arrived twice at once.
                    if let Some(id) = state.join(who, tool, arguments, caller) {
                        return Ok(id);
                    }
                    let wish = Wish {
                        tool: tool.into(),
                        arguments: arguments.clone(),
                        proposal,
                        accepted: vec![],
                        task: None,
                        moved: HashSet::new(),
                        failures: vec![],
                        failed: 0,
                    };
                    state.ask_changes(who, grant, wish, caller, expires_ms, news)
                })?
            }
        };
        let message = "Waiting for the user to approve the changes in GoodFiles";
        match self.decision(&id, caller, message) {
            Decided::Cancelled => Err(CANCELLED.into()),
            Decided::Stage(Stage::Declined) => {
                Err("The user declined the changes. Nothing was changed.".into())
            }
            Decided::Stage(Stage::Expired) => {
                Err("The user did not answer in time. Nothing was changed.".into())
            }
            Decided::Stage(Stage::Withdrawn) => Err(WITHDRAWN.into()),
            Decided::Stage(_) | Decided::Late => self.outcome(&grant.id, &id),
        }
    }

    pub fn follow(
        &self,
        grant: &Grant,
        caller: &Caller,
        id: &str,
    ) -> std::result::Result<Value, String> {
        let known = self
            .state()
            .request(id)
            .is_some_and(|request| request.who == grant.id && request.wish.is_some());
        if !known {
            return Err(unknown(id));
        }
        let message = "Waiting for the user to approve the changes in GoodFiles";
        match self.decision(id, caller, message) {
            Decided::Cancelled => Err(CANCELLED.into()),
            _ => self.outcome(&grant.id, id),
        }
    }

    /// Waits until the request is decided and carried out, but not longer than a call may take.
    /// The call was entered in `waiting`, or only looks.
    fn decision(&self, id: &str, caller: &Caller, message: &str) -> Decided {
        let begun = Instant::now();
        let mut told: Option<Instant> = None;
        loop {
            let decided = {
                let mut state = self.state();
                let stage = state
                    .request(id)
                    .map_or(Stage::Withdrawn, |request| request.stage);
                let settled = !stage.is_open() && stage != Stage::Running;
                if caller.cancel.is_cancelled() {
                    Some(Decided::Cancelled)
                } else if settled {
                    Some(Decided::Stage(stage))
                } else if begun.elapsed() >= self.limits().hand_over {
                    if let Some(request) = state.request_mut(id) {
                        request.handed_over = true;
                    }
                    Some(Decided::Late)
                } else {
                    None
                }
            };
            if let Some(decided) = decided {
                self.change(|state, news| state.leave(caller.call, self.limits().silence, news));
                return decided;
            }
            if told.is_none_or(|told| told.elapsed() >= self.limits().remind) {
                told = Some(Instant::now());
                (caller.waiting)(message);
            }
            let state = self.state();
            let still = state
                .request(id)
                .is_some_and(|request| request.stage.is_open() || request.stage == Stage::Running);
            if still {
                let _ = self.changed.wait_timeout(state, TICK);
            }
        }
    }

    fn outcome(&self, who: &str, id: &str) -> std::result::Result<Value, String> {
        let state = self.state();
        let request = state.request(id).filter(|request| request.who == who);
        let (Some(request), Some(wish)) = (request, request.and_then(|r| r.wish.as_ref())) else {
            return Err(unknown(id));
        };
        let mut answer = json!({ "request_id": id });
        let status = match request.stage {
            Stage::Waiting | Stage::Checking => {
                answer["message"] = "Nothing has changed yet. The user has not decided. Call \
                    `get_change_status` with this `request_id` later."
                    .into();
                "awaiting_approval"
            }
            Stage::Declined => "declined",
            Stage::Expired => "expired",
            Stage::Withdrawn | Stage::Connected => "withdrawn",
            Stage::Running => "running",
            Stage::Ended(OperationState::Done) => "done",
            Stage::Ended(OperationState::Partial) => "partly_done",
            Stage::Ended(OperationState::Cancelled) => "cancelled",
            Stage::Ended(_) => "failed",
        };
        answer["status"] = status.into();
        if matches!(request.stage, Stage::Running | Stage::Ended(_)) {
            let (mut changed, mut unchanged) = (vec![], vec![]);
            for (from, to) in wish.proposal.paths(&wish.accepted) {
                match from {
                    Some(from) if wish.moved.contains(&folded(&from)) => {
                        changed.push(json!({ "path": from, "new_path": to }));
                    }
                    Some(from) => unchanged.push(from),
                    None => {}
                }
            }
            answer["approved"] = wish.accepted.len().into();
            answer["requested"] = wish.proposal.changes.len().into();
            answer["changed"] = changed.into();
            answer["unchanged"] = unchanged.into();
            let failures: Vec<Value> = wish
                .failures
                .iter()
                .map(|error| json!({ "path": error.path, "reason": reason(error.code) }))
                .collect();
            if !failures.is_empty() {
                answer["failed"] = wish.failed.max(failures.len() as u32).into();
                answer["failures"] = failures.into();
            }
        }
        Ok(answer)
    }

    // The user

    pub fn answer(&self, ctx: &Context, answer: McpAnswer) -> Result<()> {
        let id = answer.id;
        match answer.decision {
            McpDecision::Decline => {
                let silence = self.limits().silence;
                self.change(|state, news| state.decline(&id, silence, news))
            }
            McpDecision::Connect { access, folders } => self.connect(ctx, &id, access, &folders),
            McpDecision::Apply { changes } => self.apply(ctx, &id, changes),
        }
    }

    fn connect(
        &self,
        ctx: &Context,
        id: &str,
        access: McpAccess,
        folders: &[String],
    ) -> Result<()> {
        if folders.is_empty() && access != McpAccess::Disabled {
            return Err(ErrorCode::InvalidRequest.into());
        }
        self.change(|state, _| state.check(id, |wish| wish.is_none()))?;
        let folders = chosen(ctx, folders, &[]);
        self.change(|state, news| {
            let request = state.checked(id, news)?;
            // Until it worked: the user can correct the folders and answer again.
            request.stage = Stage::Waiting;
            let mut client = request.approval.client.clone();
            client.access = access;
            client.folders = folders?;
            state.clients.change(|clients| {
                clients.retain(|other| other.id != client.id);
                clients.push(client);
            })?;
            if let Some(request) = state.request_mut(id) {
                request.stage = Stage::Connected;
            }
            news.push(News::Closed(id.into(), McpClosing::Answered));
            news.push(News::Status);
            // It may have ended while the user was asked.
            state.forget_ended(news);
            Ok(())
        })
    }

    fn apply(&self, ctx: &Context, id: &str, ids: Vec<u32>) -> Result<()> {
        let (proposal, who) = self.change(|state, news| {
            state.check(id, |wish| {
                wish.is_some_and(|wish| wish.proposal.accepts(&ids))
            })?;
            let request = state.checked(id, news)?;
            let wish = request.wish.as_ref().ok_or(ErrorCode::Internal)?;
            Ok::<_, ErrorInfo>((wish.proposal.clone(), request.who.clone()))
        })?;
        let grant = self.state().grant(&who).ok();
        let fits = grant.as_ref().is_some_and(|grant| {
            Reach::new(ctx, &grant.folders).is_ok_and(|reach| proposal.still_fits(&reach, &ids))
        });
        let operation = proposal.operation(&ids);
        let origin = self.change(|state, news| {
            // The access may have changed while the files were looked at.
            let same = state.grant(&who).ok() == grant;
            let request = state.checked(id, news)?;
            let (stage, closing) = if fits && same && allows_changes(grant.as_ref()) {
                (Stage::Running, McpClosing::Answered)
            } else {
                (Stage::Withdrawn, McpClosing::Withdrawn)
            };
            let client = request.approval.client.name.clone();
            if let Some(wish) = &mut request.wish {
                wish.accepted = ids;
            }
            if stage == Stage::Withdrawn {
                request.end(stage);
            } else {
                request.stage = stage;
            }
            news.push(News::Closed(id.into(), closing));
            if stage == Stage::Withdrawn {
                return Err(ErrorInfo::new(ErrorCode::Changed));
            }
            let plan = id.to_owned();
            Ok(Origin::Mcp { client, plan })
        })?;
        let started = ctx.call::<Start>(StartOperation { operation, origin });
        self.change(|state, _| match started {
            Ok(started) => {
                state.runs_as(id, started.task);
                Ok(())
            }
            Err(error) => {
                if let Some(request) = state.request_mut(id) {
                    request.end(Stage::Ended(OperationState::Failed));
                    if let Some(wish) = &mut request.wish {
                        wish.failures = vec![error.clone()];
                    }
                }
                Err(error)
            }
        })
    }

    pub fn update_client(
        &self,
        ctx: &Context,
        id: &str,
        access: McpAccess,
        folders: &[String],
    ) -> Result<()> {
        if folders.is_empty() && access != McpAccess::Disabled {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let known = {
            let mut state = self.state();
            let client = state.clients.find(id)?.ok_or(ErrorCode::NotFound)?;
            client.folders.clone()
        };
        let folders = chosen(ctx, folders, &known)?;
        self.change(|state, news| {
            if state.clients.find(id)?.is_none() {
                return Err(ErrorCode::NotFound.into());
            }
            state.clients.change(|clients| {
                for client in clients.iter_mut().filter(|client| client.id == id) {
                    client.access = access;
                    client.folders.clone_from(&folders);
                }
            })?;
            state.withdraw(|who| who == id, news);
            news.push(News::Status);
            Ok(())
        })
    }

    pub fn remove_client(&self, id: &str) -> Result<()> {
        self.change(|state, news| {
            if state.clients.find(id)?.is_none() {
                return Err(ErrorCode::NotFound.into());
            }
            state
                .clients
                .change(|clients| clients.retain(|client| client.id != id))?;
            state.withdraw(|who| who == id, news);
            if let Some(service) = &state.service {
                service.close_client(id);
            }
            news.push(News::Status);
            Ok(())
        })
    }

    /// Takes folders away that the user has excluded since.
    fn close_folders(&self, ctx: &Context) {
        let folders: Vec<String> = match self.state().clients.all() {
            Ok(clients) => clients.iter().flat_map(|c| c.folders.clone()).collect(),
            Err(_) => return,
        };
        let Ok(reach) = Reach::new(ctx, &folders) else {
            return;
        };
        // They are stored as they really are.
        let closed: HashSet<&String> = folders
            .iter()
            .filter(|folder| reach.closed.contain(&path_from_text(folder)))
            .collect();
        if closed.is_empty() {
            return;
        }
        self.change(|state, news| {
            let removed = state.clients.change(|clients| {
                let mut touched = vec![];
                for client in clients {
                    let before = client.folders.len();
                    client.folders.retain(|folder| !closed.contains(folder));
                    if client.folders.len() < before {
                        touched.push(client.id.clone());
                    }
                }
                touched
            });
            if let Ok(touched) = removed {
                state.withdraw(|who| touched.iter().any(|id| id == who), news);
                news.push(News::Status);
            }
        });
    }

    // Other modules

    pub fn operation_changed(&self, status: OperationStatus) {
        let Origin::Mcp { plan, .. } = &status.operation.origin else {
            return;
        };
        if status.step != OperationStep::Do {
            return;
        }
        self.change(|state, _| {
            state.runs_as(plan, status.task);
            let Some(request) = state.request_mut(plan) else {
                return;
            };
            if request.stage != Stage::Running {
                return;
            }
            if let Some(wish) = &mut request.wish {
                wish.failures = status.failures;
                wish.failed = status.failed_items;
            }
            if matches!(
                status.state,
                OperationState::Done
                    | OperationState::Partial
                    | OperationState::Failed
                    | OperationState::Cancelled
            ) {
                request.end(Stage::Ended(status.state));
            }
        });
    }

    pub fn items_changed(&self, items: ItemsChanged) {
        let mut state = self.state();
        let mut nameless = false;
        for request in &mut state.requests {
            let running = request.stage == Stage::Running;
            let Some(wish) = &mut request.wish else {
                continue;
            };
            if wish.task == Some(items.task) {
                wish.moved
                    .extend(items.moved.iter().map(|change| folded(&change.from)));
                return;
            }
            nameless |= running && wish.task.is_none();
        }
        // Operations of the user are not meant for anyone here, and are forgotten soon.
        if nameless && state.early.len() < 64 {
            state.early.push(items);
        }
    }

    /// A connection has ended.
    pub fn disconnected(&self) {
        self.change(State::forget_ended);
    }

    /// A new connection is to be closed when it stays silent.
    pub fn connected(&self) {
        let _state = self.state();
        self.changed.notify_all();
    }

    /// Ends what took too long.
    fn expire(&self) {
        let late = |request: &Request| {
            request.stage == Stage::Waiting && request.approval.expires_ms <= now()
        };
        let due = {
            let state = self.state();
            if let Some(service) = &state.service {
                service.close_silent(self.limits().greeting);
            }
            state.requests.iter().any(late)
        };
        if due {
            self.change(|state, news| {
                for request in state.requests.iter_mut().filter(|request| late(request)) {
                    request.end(Stage::Expired);
                    if request.wish.is_none() {
                        let strike = request.strike(REFUSED, self.limits().silence);
                        state.strikes.push(strike);
                    }
                    news.push(News::Closed(
                        request.approval.id.clone(),
                        McpClosing::Expired,
                    ));
                }
            });
        }
    }
}

const CANCELLED: &str = "Cancelled.";

const WITHDRAWN: &str = "The request was withdrawn, because the access of this application or one \
    of the files changed. Nothing was changed by it.";

fn folded(path: &str) -> String {
    path.to_lowercase()
}

fn is_same_program(a: &Option<String>, b: &Option<String>) -> bool {
    a.as_deref().map(place) == b.as_deref().map(place)
}

fn unknown(id: &str) -> String {
    format!("There is no request {id:?} of this application.")
}

fn allows_changes(grant: Option<&Grant>) -> bool {
    grant.is_some_and(|grant| grant.access == McpAccess::ReadAndOrganise)
}

enum Admitted {
    Yes(Grant),
    No(String),
    /// Wait for the decision on this request.
    Ask(String),
}

impl State {
    /// Whether something ends with time.
    fn waits(&self) -> bool {
        self.requests
            .iter()
            .any(|request| request.stage == Stage::Waiting)
            || self.service.as_ref().is_some_and(Service::has_silent)
    }

    fn request(&self, id: &str) -> Option<&Request> {
        self.requests
            .iter()
            .find(|request| request.approval.id == id)
    }

    fn request_mut(&mut self, id: &str) -> Option<&mut Request> {
        self.requests
            .iter_mut()
            .find(|request| request.approval.id == id)
    }

    fn grant(&mut self, id: &str) -> std::result::Result<Grant, &'static str> {
        if !self.wanted {
            return Err(OFF);
        }
        let client = self.clients.find(id).map_err(|_| BROKEN)?.ok_or(CLOSED)?;
        if client.access == McpAccess::Disabled {
            return Err(CLOSED);
        }
        Ok(Grant {
            id: client.id.clone(),
            name: client.name.clone(),
            access: client.access,
            folders: client.folders.clone(),
        })
    }

    fn admit(
        &mut self,
        who: &Who,
        caller: &Caller,
        news: &mut Vec<News>,
        limits: &Limits,
    ) -> Admitted {
        if self.is_declined(who, caller.connection) {
            return Admitted::No(DECLINED.into());
        }
        match self.clients.find(&who.id) {
            Ok(Some(client)) => {
                let last = client.last_used_ms;
                return match self.grant(&who.id) {
                    Ok(grant) => {
                        if let Some(service) = &self.service {
                            service.belongs_to(caller.connection, &who.id);
                        }
                        let now = now();
                        if last.is_none_or(|last| (now - last).abs() >= USED_EVERY) {
                            self.clients.used(&who.id, who.program.clone(), now);
                            self.clients.save_times();
                            news.push(News::Status);
                        }
                        Admitted::Yes(grant)
                    }
                    Err(message) => Admitted::No(message.into()),
                };
            }
            Ok(None) if self.wanted => {}
            Ok(None) => return Admitted::No(OFF.into()),
            Err(_) => return Admitted::No(BROKEN.into()),
        }
        let same = |request: &&mut Request| request.connects() && request.who == who.id;
        if let Some(request) = self.requests.iter_mut().find(same) {
            request.waiting.push(caller.waiter());
            return Admitted::Ask(request.approval.id.clone());
        }
        // Also when the connection has ended. Nobody waits for the answer.
        if caller.cancel.is_cancelled() {
            return Admitted::No(CANCELLED.into());
        }
        if let Some(message) = self.silenced(who) {
            return Admitted::No(message.into());
        }
        let open = || self.requests.iter().filter(|request| request.connects());
        // Under whatever name.
        let of_connection = |request: &Request| {
            let mut waiting = request.waiting.iter();
            waiting.any(|waiter| waiter.connection == caller.connection)
        };
        if open().any(of_connection) || open().count() >= PENDING_CONNECT {
            return Admitted::No(BUSY.into());
        }
        let own =
            |request: &&Request| is_same_program(&request.approval.client.program, &who.program);
        let places = open().filter(own).count();
        if places >= PENDING_CONNECT_PER_PROGRAM
            || (places > 0 && open().count() >= PENDING_CONNECT_SHARED)
        {
            return Admitted::No(BUSY_PROGRAM.into());
        }
        let approval = McpApproval {
            id: self.new_id(),
            client: who.client(McpAccess::ReadOnly, vec![]),
            plan: None,
            expires_ms: after(limits.connect),
        };
        let id = approval.id.clone();
        self.push(who.id.clone(), approval, None, caller, news);
        Admitted::Ask(id)
    }

    /// What was given to a program without a path ends with its last connection.
    fn forget_ended(&mut self, news: &mut Vec<News>) {
        let service = self.service.as_ref();
        let is_there = |id: &str| service.is_some_and(|service| service.has_process_of(id));
        let ended = self.clients.forget_ended(is_there);
        if !ended.is_empty() {
            self.withdraw(|who| ended.iter().any(|id| id == who), news);
            news.push(News::Status);
        }
    }

    /// Whether the user said no to this program or on this connection.
    fn is_declined(&mut self, who: &Who, connection: u64) -> bool {
        self.strikes.retain(|strike| strike.until > Instant::now());
        // What the user let in is not meant by a refusal for another of the same name.
        let is_known = matches!(self.clients.find(&who.id), Ok(Some(_)));
        let is_meant = |strike: &str| strike == who.id || !is_known && who.is_refused_with(strike);
        let mut strikes = self.strikes.iter();
        let declined = strikes.any(|strike| strike.declined && is_meant(&strike.who));
        let service = self.service.as_ref();
        declined || service.is_some_and(|service| service.is_declined(connection))
    }

    /// Why the user is not asked about this application now.
    fn silenced(&self, who: &Who) -> Option<&'static str> {
        let of_program = || {
            let strikes = self.strikes.iter();
            strikes.filter(|strike| is_same_program(&strike.program, &who.program))
        };
        let own = || of_program().filter(|strike| who.is_refused_with(&strike.who));
        if own().map(|strike| strike.weight).sum::<u32>() >= TOO_MUCH {
            return Some(TIRED);
        }
        let all: u32 = of_program().map(|strike| strike.weight).sum();
        (all >= TOO_MUCH_PER_PROGRAM).then_some(TIRED_PROGRAM)
    }

    /// Finds a request for the same changes that is still open.
    fn join(
        &mut self,
        who: &Who,
        tool: &str,
        arguments: &Value,
        caller: &Caller,
    ) -> Option<String> {
        let request = self.requests.iter_mut().find(|request| {
            let same = |wish: &Wish| wish.tool == tool && wish.arguments == *arguments;
            let open = request.stage.is_open() || request.stage == Stage::Running;
            open && request.who == who.id && request.wish.as_ref().is_some_and(same)
        })?;
        request.waiting.push(caller.waiter());
        Some(request.approval.id.clone())
    }

    fn ask_changes(
        &mut self,
        who: &Who,
        grant: &Grant,
        wish: Wish,
        caller: &Caller,
        expires_ms: TimestampMs,
        news: &mut Vec<News>,
    ) -> std::result::Result<String, String> {
        // It may have changed while the files were looked at.
        if self.grant(&grant.id).ok().as_ref() != Some(grant) {
            return Err(WITHDRAWN.into());
        }
        if caller.cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        let open = |request: &&Request| request.stage.is_open() && request.wish.is_some();
        let own = |request: &&Request| request.who == grant.id;
        if self.requests.iter().filter(open).count() >= PENDING
            || self.requests.iter().filter(open).filter(own).count() >= PENDING_PER_CLIENT
        {
            return Err(BUSY.into());
        }
        let client = self.clients.find(&grant.id).ok().flatten().cloned();
        let mut client = client.ok_or(CLOSED)?;
        client.program.clone_from(&who.program);
        let id = self.new_id();
        let approval = McpApproval {
            id: id.clone(),
            client,
            plan: Some(ChangePlan {
                id: id.clone(),
                model: grant.name.clone(),
                changes: wish.proposal.changes.clone(),
                rules: vec![],
                kept: vec![],
            }),
            expires_ms,
        };
        self.push(grant.id.clone(), approval, Some(wish), caller, news);
        Ok(id)
    }

    fn new_id(&mut self) -> String {
        self.next += 1;
        // Different after a restart, so that an old number does not mean a new request.
        format!("{:x}-{}", now(), self.next)
    }

    fn push(
        &mut self,
        who: String,
        approval: McpApproval,
        wish: Option<Wish>,
        caller: &Caller,
        news: &mut Vec<News>,
    ) {
        news.push(News::Asked(approval.clone().into()));
        self.requests.push_back(Request {
            who: who.clone(),
            approval,
            wish,
            stage: Stage::Waiting,
            waiting: vec![caller.waiter()],
            handed_over: false,
        });
        let over = |request: &Request| {
            !request.stage.is_open()
                && request.stage != Stage::Running
                && request.waiting.is_empty()
        };
        self.requests
            .retain(|request| request.wish.is_some() || !over(request));
        let own = |request: &&Request| over(request) && request.who == who;
        if self.requests.iter().filter(own).count() > KEPT {
            let oldest = self.requests.iter().position(|request| own(&request));
            oldest.and_then(|oldest| self.requests.remove(oldest));
        }
    }

    /// A call no longer waits. When it was the last one, nobody would learn of the decision.
    fn leave(&mut self, call: u64, silence: Duration, news: &mut Vec<News>) {
        for request in &mut self.requests {
            let before = request.waiting.len();
            request.waiting.retain(|waiter| waiter.call != call);
            if request.waiting.len() == before || !request.is_abandoned() {
                continue;
            }
            // While an answer is checked, `checked` does this.
            if request.stage == Stage::Waiting {
                request.end(Stage::Withdrawn);
                news.push(News::Closed(
                    request.approval.id.clone(),
                    McpClosing::Withdrawn,
                ));
                if request.wish.is_none() {
                    self.strikes.push(request.strike(LEFT, silence));
                }
            }
        }
    }

    fn withdraw(&mut self, whose: impl Fn(&str) -> bool, news: &mut Vec<News>) {
        for request in &mut self.requests {
            if request.stage.is_open() && whose(&request.who) {
                request.end(Stage::Withdrawn);
                news.push(News::Closed(
                    request.approval.id.clone(),
                    McpClosing::Withdrawn,
                ));
            }
        }
    }

    fn decline(&mut self, id: &str, silence: Duration, news: &mut Vec<News>) -> Result<()> {
        self.check(id, |_| true)?;
        let request = self.checked(id, news)?;
        request.end(Stage::Declined);
        if request.wish.is_none() {
            let waiting = request.waiting.clone();
            let strike = request.strike(REFUSED, silence);
            self.strikes.push(strike);
            if let Some(service) = &self.service {
                service.decline(waiting.iter().map(|waiter| waiter.connection));
            }
        }
        news.push(News::Closed(id.into(), McpClosing::Answered));
        Ok(())
    }

    /// Takes the request for the answer that is being given. It must suit the request.
    fn check(&mut self, id: &str, suits: impl FnOnce(Option<&Wish>) -> bool) -> Result<()> {
        let request = self
            .request_mut(id)
            .filter(|request| request.stage == Stage::Waiting)
            .filter(|request| request.approval.expires_ms > now())
            .ok_or(ErrorCode::NotFound)?;
        if !suits(request.wish.as_ref()) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        request.stage = Stage::Checking;
        Ok(())
    }

    /// The request, unless it was withdrawn since, or everybody who waited has gone.
    fn checked(&mut self, id: &str, news: &mut Vec<News>) -> Result<&mut Request> {
        let request = self
            .request_mut(id)
            .filter(|request| request.stage == Stage::Checking)
            .ok_or(ErrorCode::NotFound)?;
        if request.is_abandoned() {
            request.end(Stage::Withdrawn);
            news.push(News::Closed(id.into(), McpClosing::Withdrawn));
            return Err(ErrorCode::NotFound.into());
        }
        Ok(request)
    }

    fn runs_as(&mut self, id: &str, task: TaskId) {
        let early: Vec<PathChange> = {
            let own = self.early.extract_if(.., |items| items.task == task);
            own.flat_map(|items| items.moved).collect()
        };
        if let Some(wish) = self
            .request_mut(id)
            .and_then(|request| request.wish.as_mut())
        {
            wish.task = Some(task);
            wish.moved
                .extend(early.iter().map(|change| folded(&change.from)));
        }
        let nameless = |request: &Request| {
            request.stage == Stage::Running
                && request
                    .wish
                    .as_ref()
                    .is_some_and(|wish| wish.task.is_none())
        };
        if !self.requests.iter().any(nameless) {
            self.early.clear();
        }
    }
}
