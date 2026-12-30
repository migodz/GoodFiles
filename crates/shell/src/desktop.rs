//! What GoodFiles writes into Windows, and where.

use crate::native;
use crate::registry::UserKeys;
use std::path::PathBuf;

/// The program that Windows starts for GoodFiles: with Windows, for a folder, after a click on a
/// notification and from the taskbar. Everything that is written into Windows takes the path
/// from here. Once there is an installer, this has to be `goodfiles.exe` in the root of the
/// installation, which stays the same while updates replace the folder of the version.
pub fn launcher() -> PathBuf {
    native::plain(&std::env::current_exe().unwrap_or_default())
}

/// Everything that outlives the process. The tests have places of their own.
#[derive(Clone)]
pub struct Places {
    /// Folder for what this crate stores.
    pub data: PathBuf,
    pub keys: UserKeys,
    pub program: PathBuf,
    /// False in tests, which then change nothing that Windows shows.
    pub real: bool,
}

impl Places {
    pub fn real() -> Self {
        Self {
            data: gf_runtime::data_folder(),
            keys: UserKeys::real(),
            program: launcher(),
            real: true,
        }
    }

    /// Command line that starts the application. A path cannot contain quotation marks.
    pub fn command(&self, arguments: &str) -> String {
        format!("\"{}\" {arguments}", self.program.display())
    }
}
