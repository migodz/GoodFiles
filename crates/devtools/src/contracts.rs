//! Writes `ui/packages/contracts/src/generated.ts` from the Rust contract.

use gf_contracts::{Command, ContractVisitor, Event, visit_all};
use std::collections::BTreeMap;
use std::path::Path;
use ts_rs::{Config, TS, TypeVisitor};

#[derive(Default)]
struct Collector {
    config: Config,
    types: BTreeMap<String, String>,
    commands: Vec<String>,
    events: Vec<String>,
}

impl TypeVisitor for Collector {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // Types without an output path are built in: strings, numbers, arrays.
        if T::output_path().is_none() || self.types.contains_key(&T::ident(&self.config)) {
            return;
        }
        let docs = T::docs().unwrap_or_default();
        self.types.insert(
            T::ident(&self.config),
            format!("{docs}export {}\n", T::decl(&self.config)),
        );
        T::visit_dependencies(self);
    }
}

impl ContractVisitor for Collector {
    fn command<C: Command>(&mut self) {
        self.visit::<C::Params>();
        self.visit::<C::Result>();
        self.commands.push(format!(
            "  \"{}\": {{ params: {}; result: {} }};\n",
            C::NAME,
            C::Params::name(&self.config),
            C::Result::name(&self.config)
        ));
    }

    fn event<E: Event>(&mut self) {
        self.visit::<E>();
        self.events
            .push(format!("  \"{}\": {};\n", E::NAME, E::name(&self.config)));
    }
}

fn generate() -> String {
    let mut collector = Collector {
        config: Config::new().with_large_int("number"),
        ..Collector::default()
    };
    visit_all(&mut collector);
    let types: Vec<String> = collector.types.into_values().collect();
    format!(
        "// Generated from crates/contracts by `pnpm contracts`. Do not edit.\n\n{}\n\
         export interface Commands {{\n{}}}\n\nexport interface Events {{\n{}}}\n",
        types.join("\n"),
        collector.commands.concat(),
        collector.events.concat()
    )
}

pub fn run(check: bool) -> Result<(), String> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/packages/contracts/src/generated.ts");
    let text = generate();
    if check {
        let current = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        return if current == text {
            Ok(())
        } else {
            Err("The generated contract is out of date. Run `pnpm contracts`.".to_owned())
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())
}
