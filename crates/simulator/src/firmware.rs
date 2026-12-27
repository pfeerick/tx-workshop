// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use wasmtime::{Cache, CacheConfig, Config, Engine, ExternType, Module, SharedMemory};

use crate::error::{AtPath, Error, Result};
use crate::exceptions;
use crate::host::{MODULE_STACK, NATIVE_STACK};

/// Functions without which the app can't run a module.
const REQUIRED: [&str; 14] = [
    "malloc",
    "free",
    "wasi_thread_start",
    "simuInit",
    "simuFatfsSetPaths",
    "simuCreateDefaults",
    "simuStart",
    "simuStop",
    "simuLcdGetWidth",
    "simuLcdGetHeight",
    "simuLcdGetDepth",
    "simuLcdCopy",
    "simuLcdFlushed",
    "simuCopyChannelOutputs",
];

/// A simulator module that has been checked and compiled, ready to be started
/// any number of times. Cloning it is cheap.
#[derive(Clone)]
pub struct Firmware {
    pub(crate) engine: Engine,
    pub(crate) module: Module,
}

impl Firmware {
    /// Compiles a module. This takes several seconds, so don't call it on the
    /// thread that draws the window. With a `cache` folder, loading the same
    /// module again is quick.
    pub fn load(bytes: &[u8], cache: Option<&Path>) -> Result<Self> {
        if !bytes.starts_with(b"\0asm") {
            return Err(Error::NotAModule("it isn't a WebAssembly file".into()));
        }
        let mut config = Config::new();
        config
            .wasm_threads(true)
            .shared_memory(true)
            .wasm_exceptions(true)
            .epoch_interruption(true)
            .async_stack_size(NATIVE_STACK)
            .max_wasm_stack(MODULE_STACK);
        if let Some(folder) = cache {
            // The folder may not exist yet, and has to be absolute.
            std::fs::create_dir_all(folder).at(folder)?;
            let folder = folder.canonicalize().at(folder)?;
            let mut settings = CacheConfig::new();
            settings.with_directory(folder);
            config.cache(Some(Cache::new(settings).map_err(not_a_module)?));
        }
        let engine = Engine::new(&config).map_err(not_a_module)?;
        let bytes = exceptions::convert(bytes).map_err(Error::NotAModule)?;
        let module = Module::from_binary(&engine, &bytes).map_err(not_a_module)?;
        for name in REQUIRED {
            if !matches!(module.get_export(name), Some(ExternType::Func(_))) {
                return Err(Error::MissingFunction(name.into()));
            }
        }
        let firmware = Self { engine, module };
        firmware.new_memory()?;
        Ok(firmware)
    }

    pub fn load_file(path: &Path, cache: Option<&Path>) -> Result<Self> {
        Self::load(&std::fs::read(path).at(path)?, cache)
    }

    /// Creates the memory that the module asks for.
    pub(crate) fn new_memory(&self) -> Result<SharedMemory> {
        let wanted = self
            .module
            .imports()
            .filter(|import| import.module() == "env" && import.name() == "memory")
            .find_map(|import| match import.ty() {
                ExternType::Memory(memory) if memory.is_shared() => Some(memory),
                _ => None,
            })
            .ok_or_else(|| Error::NotAModule("it doesn't use shared memory".into()))?;
        SharedMemory::new(&self.engine, wanted).map_err(not_a_module)
    }
}

fn not_a_module(error: wasmtime::Error) -> Error {
    Error::NotAModule(format!("{error:#}"))
}
