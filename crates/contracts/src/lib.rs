//! The only coupling between GoodFiles modules.
//!
//! Each module owns one file here. A module calls another one through these commands and
//! listens to these events; it never depends on another module's crate. TypeScript types are
//! generated from this crate (`pnpm contracts`), so both sides always agree.
//!
//! Changing a contract is its own pull request, merged before anything uses it.

pub mod ai;
pub mod app;
pub mod browse;
pub mod common;
pub mod library;
pub mod listing;
pub mod mcp;
pub mod media;
pub mod ops;
pub mod path;
pub mod search;
pub mod settings;
pub mod shell;

pub use common::*;
pub use path::{path_from_text, path_text};

use serde::{Serialize, de::DeserializeOwned};
use ts_rs::TS;

/// A request answered exactly once.
pub trait Command: 'static {
    /// Wire name, `<module>.<method>`.
    const NAME: &'static str;
    type Params: DeserializeOwned + Serialize + TS + Send + 'static;
    type Result: DeserializeOwned + Serialize + TS + Send + 'static;
}

/// A notification sent to the interface and to modules that subscribe to it.
pub trait Event: DeserializeOwned + Serialize + TS + Clone + Send + 'static {
    /// Wire name, `<module>.<event>`.
    const NAME: &'static str;
}

/// Visits every command and event of the contract, in declaration order.
pub trait ContractVisitor {
    fn command<C: Command>(&mut self);
    fn event<E: Event>(&mut self);
}

/// Declares the commands and events of one module.
#[macro_export]
macro_rules! contract {
    (
        commands { $( $(#[$cm:meta])* $command:ident = $cname:literal ($params:ty) -> $result:ty; )* }
        events { $( $event:ty = $ename:literal; )* }
    ) => {
        $(
            $(#[$cm])*
            pub enum $command {}
            impl $crate::Command for $command {
                const NAME: &'static str = $cname;
                type Params = $params;
                type Result = $result;
            }
        )*
        $( impl $crate::Event for $event { const NAME: &'static str = $ename; } )*

        /// Visits this module's part of the contract.
        pub fn visit(visitor: &mut impl $crate::ContractVisitor) {
            $( visitor.command::<$command>(); )*
            $( visitor.event::<$event>(); )*
        }
    };
}

/// Visits the whole contract.
pub fn visit_all(v: &mut impl ContractVisitor) {
    app::visit(v);
    settings::visit(v);
    browse::visit(v);
    ops::visit(v);
    search::visit(v);
    media::visit(v);
    library::visit(v);
    shell::visit(v);
    ai::visit(v);
    mcp::visit(v);
}
