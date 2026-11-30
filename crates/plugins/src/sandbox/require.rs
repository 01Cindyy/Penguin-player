//! `require(name)` for plugins: loads `<plugin folder>/<name with dots as folders>.lua`
//! and nothing else, cached per plugin like Lua's own `require`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mlua::chunk::ChunkMode;
use mlua::{Error, Lua, Table, Value};
use mp_core::files::read_limited;

use super::MAX_SCRIPT_BYTES;
use super::protected;
use crate::errors::error_at_caller;

const MAX_MODULE_NAME_LEN: usize = 200;

/// A plugin's modules: the Lua files in its folder.
struct Modules {
    /// The plugin folder, canonical.
    root: PathBuf,
}

impl Modules {
    /// The source of module `name` and its path inside the plugin folder.
    fn find(&self, name: &str) -> Result<(Vec<u8>, String), String> {
        let valid_segment = |segment: &str| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        };
        if name.len() > MAX_MODULE_NAME_LEN || !name.split('.').all(valid_segment) {
            return Err(format!(
                "invalid module name '{name}': use letters, digits, '_' and '-', with '.' between folders"
            ));
        }
        let relative = format!("{}.lua", name.replace('.', "/"));
        let path = module_path(&self.root, name, &relative)?;
        let source = read_limited(&path, MAX_SCRIPT_BYTES)
            .map_err(|err| format!("could not read module '{name}': {err}"))?;
        Ok((source, relative))
    }
}

/// Installs `require` for a plugin whose folder is `dir`.
pub(crate) fn install(lua: &Lua, globals: &Table, dir: &Path) -> mlua::Result<()> {
    let modules = Modules {
        root: dir.canonicalize().map_err(Error::external)?,
    };
    let cache = lua.create_table()?;
    let loading = RefCell::new(HashSet::new());
    let require = lua.create_function(move |lua, name: String| {
        let cached: Value = cache.raw_get(name.as_str())?;
        if !cached.is_nil() {
            return Ok(cached);
        }
        let (source, relative) = modules
            .find(&name)
            .map_err(|message| error_at_caller(lua, message))?;
        if !loading.borrow_mut().insert(name.clone()) {
            return Err(error_at_caller(
                lua,
                format!("module '{name}' requires itself"),
            ));
        }
        let result = load_module(lua, source, &relative, &name);
        loading.borrow_mut().remove(&name);
        let module = match result? {
            Value::Nil => Value::Boolean(true),
            module => module,
        };
        cache.raw_set(name.as_str(), module.clone())?;
        Ok(module)
    })?;
    globals.raw_set("require", require)
}

fn load_module(lua: &Lua, source: Vec<u8>, relative: &str, name: &str) -> mlua::Result<Value> {
    let module = lua
        .load(source)
        .set_name(format!("={relative}"))
        .set_mode(ChunkMode::Text)
        .into_function()?;
    protected::call(lua, &module, (name, relative))
}

/// The canonical path of module `name` (`relative` inside the plugin folder `root`).
fn module_path(root: &Path, name: &str, relative: &str) -> Result<PathBuf, String> {
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|_| format!("module '{name}' not found (looked for {relative})"))?;
    if !path.starts_with(root) {
        return Err(format!("module '{name}' is outside the plugin folder"));
    }
    if !path.is_file() {
        return Err(format!("module '{name}' is not a file ({relative})"));
    }
    Ok(path)
}
