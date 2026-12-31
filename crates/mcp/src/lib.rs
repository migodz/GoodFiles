//! Access for other AI applications. Contract: `gf_contracts::mcp`.
//!
//! `goodfiles-mcp.exe` brings their calls here through a pipe. Who may do what is decided for
//! every call: `desk` knows what the user allowed and asks about the rest, `reach` which
//! files that covers. Nothing here changes a file; what the user has approved goes to `ops`.

mod changes;
mod clients;
mod desk;
mod identity;
mod reach;
mod reads;
mod service;
#[cfg(test)]
mod tests;
mod words;

use desk::Desk;
use gf_contracts::Empty;
use gf_contracts::mcp::{
    AnswerMcp, ChangeMcpClient, GetMcpApprovals, GetMcpStatus, McpApprovals, RemoveMcpClient,
    RestartMcp,
};
use gf_contracts::ops::{ItemsChanged, OperationStatus};
use gf_contracts::search::{IndexStatus, SearchResults};
use gf_contracts::settings::SettingsChanged;
use gf_mcp_server::pipe::Address;
use gf_runtime::{Builder, Context, Module, data_folder};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Setup {
    /// `None` for the address that `goodfiles-mcp.exe` looks for.
    pub address: Option<Address>,
    /// Folder for the list of applications.
    pub data: PathBuf,
    /// The program that other applications start. In an installation it lies in the folder of
    /// one version, which is removed some time after an update, and the command that contains it
    /// ends with it. Only a copy whose path never changes, beside the launcher, could avoid this.
    pub connector: PathBuf,
    /// This application.
    pub program: PathBuf,
    pub limits: Limits,
    /// Who the next connections come from.
    #[cfg(test)]
    peer: Mutex<Option<gf_mcp_server::pipe::Peer>>,
}

#[cfg(test)]
impl Setup {
    fn peer(&self, real: gf_mcp_server::pipe::Peer) -> gf_mcp_server::pipe::Peer {
        lock(&self.peer).clone().unwrap_or(real)
    }
}

#[derive(Debug, Clone)]
pub struct Limits {
    /// How long a call waits for the user. Many applications give up after a minute.
    pub hand_over: Duration,
    /// Between messages to an application that waits.
    pub remind: Duration,
    /// How long the user has to answer a request to connect.
    pub connect: Duration,
    /// The same for changes.
    pub change: Duration,
    /// How long an application that was declined cannot ask again.
    pub silence: Duration,
    /// How long a new connection has to say what it is.
    pub greeting: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hand_over: Duration::from_secs(45),
            remind: Duration::from_secs(10),
            connect: Duration::from_secs(5 * 60),
            change: Duration::from_secs(15 * 60),
            silence: Duration::from_secs(10 * 60),
            greeting: Duration::from_secs(5),
        }
    }
}

pub struct Mcp {
    desk: Arc<Desk>,
}

impl Mcp {
    pub fn new(setup: Setup) -> Self {
        Self {
            desk: Arc::new(Desk::new(setup)),
        }
    }
}

impl Default for Mcp {
    fn default() -> Self {
        let program = std::env::current_exe().unwrap_or_default();
        Self::new(Setup {
            address: None,
            data: data_folder(),
            connector: program.with_file_name("goodfiles-mcp.exe"),
            program,
            limits: Limits::default(),
            #[cfg(test)]
            peer: Mutex::default(),
        })
    }
}

impl Module for Mcp {
    fn name(&self) -> &'static str {
        "mcp"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let desk = &self.desk;
        let own = || desk.clone();
        let desk = own();
        builder.command::<GetMcpStatus>(move |_, _| desk.status());
        let desk = own();
        builder.command::<RestartMcp>(move |ctx, _| {
            desk.switch(ctx, true);
            desk.status()
        });
        let desk = own();
        builder.command::<ChangeMcpClient>(move |ctx, client| {
            desk.update_client(ctx, &client.id, client.access, &client.folders)?;
            desk.status()
        });
        let desk = own();
        builder.command::<RemoveMcpClient>(move |_, client| {
            desk.remove_client(&client.id)?;
            desk.status()
        });
        let desk = own();
        builder.command::<GetMcpApprovals>(move |_, _| {
            Ok(McpApprovals {
                approvals: desk.approvals(),
            })
        });
        let desk = own();
        builder.command::<AnswerMcp>(move |ctx, answer| {
            desk.answer(ctx, answer)?;
            Ok(Empty {})
        });
        let desk = own();
        builder.on::<SettingsChanged>(move |_, changed| desk.settings_changed(&changed));
        let desk = own();
        builder.on::<IndexStatus>(move |_, status| desk.index_changed(status.excluded));
        let desk = own();
        builder.on::<SearchResults>(move |_, results| desk.searches.update(results));
        let desk = own();
        builder.on::<OperationStatus>(move |_, status| desk.operation_changed(status));
        let desk = own();
        builder.on::<ItemsChanged>(move |_, items| desk.items_changed(items));
    }

    fn start(&self, ctx: &Context) {
        self.desk.start(ctx);
    }

    fn stop(&self) {
        self.desk.stop();
    }
}
