//! Tinkers' API for other Sunrise mods, in Rust. A mod names `tconstruct` under `[dependencies]` in its
//! `sunrise-mod.toml` (`tconstruct = { version = "^3.12.4", optional = true }`) and calls these inside
//! `mod_api::if_installed!(host, tconstruct, { ... })`; the launcher links the two crates, so the calls reach this
//! crate's statics.
//!
//! - Fluids: [`register_fluid_temperature`] (FluidType.getTemperature, which melting, the melter's and smeltery's fuel
//!   and the fluid effects read).
//! - Materials: [`register_material`] with the three 1.20 data files (`tinkering/materials/definition`, `stats`,
//!   `traits`) as JSON text and the material's colour.
//! - Modifiers: [`register_modifier`] with the 1.20 modifier JSON (its `modules` work as Tinkers' own do) and, for
//!   logic no module covers, a [`ModifierHooks`] (afterMeleeHit, processLoot on harvested blocks).
//! - Tool queries: [`is_tinker_tool`], [`is_broken`], [`modifier_level`].
//!
//! Registering works at any time; a registration after the tables were first read rebuilds them on their next read
//! (the old copy stays in memory, so register everything in one go, best from the mod's first hook).
//!
//! ```rust,ignore
//! mod_api::if_installed!(host, tconstruct, {
//!     tconstruct::api::register_fluid_temperature("enderio:dark_steel", 1813);
//!     tconstruct::api::register_material("enderio:dark_steel", DEF, STATS, TRAITS, 0x4D4D4D).unwrap();
//!     tconstruct::api::register_modifier("enderio:enderport", MODIFIER, Some(Box::new(Enderport))).unwrap();
//! });
//! ```

use mod_api::serde_json::{self, Value};
use mod_api::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Why a registration was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApiError {
    /// The id isn't `namespace:path`.
    BadId(String),
    /// A JSON argument doesn't parse, or isn't an object: (which argument, the parser's message).
    BadJson(&'static str, String),
    /// Tinkers already has a material or modifier of that id (its own, or an earlier registration).
    Taken(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::BadId(id) => write!(f, "not a namespaced id: {id:?}"),
            ApiError::BadJson(what, e) => write!(f, "the {what} JSON is not an object: {e}"),
            ApiError::Taken(id) => write!(f, "{id} is already registered"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Code for a registered modifier (the hooks a 1.20 module can't express). Every method has a do-nothing default.
/// `level` is the modifier's level on the tool.
pub trait ModifierHooks: Send + Sync {
    /// MeleeHitModifierHook.afterMeleeHit: the tool (built, not broken) in `attacker`'s main hand hit entity `target`.
    fn after_melee_hit(&self, host: &mut dyn ServerHost, attacker: LivingRef, tool: &ItemStack, level: i32, target: u32) {
        let _ = (host, attacker, tool, level, target);
    }

    /// ProcessLootModifierHook.processLoot for a harvested block: `event.drops` are the block's drops, which the hook
    /// may change; `event.breaker` is the player.
    fn process_harvest_drops(&self, level: &dyn LevelHost, tool: &ItemStack, modifier_level: i32, event: &mut BlockDropsEvent<'_>) {
        let _ = (level, tool, modifier_level, event);
    }
}

#[derive(Default)]
pub(crate) struct Extra {
    /// (id, definition, stats, traits).
    pub materials: Vec<(String, Value, Value, Value)>,
    /// `colors` (material.<ns>.<path> -> RGB) and the render colours (id -> ARGB).
    pub text_colors: Vec<(String, u32)>,
    pub render_colors: Vec<(String, u32)>,
    pub modifiers: Vec<(String, Value)>,
}

static EXTRA: Mutex<Extra> = Mutex::new(Extra { materials: Vec::new(), text_colors: Vec::new(), render_colors: Vec::new(), modifiers: Vec::new() });
static DIRTY: AtomicBool = AtomicBool::new(false);
static TEMPS: Mutex<Option<HashMap<String, i32>>> = Mutex::new(None);
static HOOKS: Mutex<Option<HashMap<String, Arc<dyn ModifierHooks>>>> = Mutex::new(None);
static ANY_HOOKS: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn check_id(id: &str) -> Result<(), ApiError> {
    match crate::tools::data::parse_material(id) {
        Some((_, v)) if v.is_empty() && id.contains(':') => Ok(()),
        _ => Err(ApiError::BadId(id.to_owned())),
    }
}

fn object(what: &'static str, json: &str) -> Result<Value, ApiError> {
    let v: Value = serde_json::from_str(json).map_err(|e| ApiError::BadJson(what, e.to_string()))?;
    if v.is_object() { Ok(v) } else { Err(ApiError::BadJson(what, "not an object".to_owned())) }
}

/// FluidType.getTemperature for another mod's fluid, in kelvin (Tinkers' scale: lava 1300, water 300). Melting and
/// alloy recipes need the fluid hotter than the recipe's temperature to use it as fuel; the fluid effects and
/// tanks' looks read it too. Registering a fluid again replaces its temperature.
pub fn register_fluid_temperature(fluid: &str, kelvin: i32) {
    lock(&TEMPS).get_or_insert_with(HashMap::new).insert(fluid.to_owned(), kelvin);
}

/// A tool material: `definition` (craftable, hidden, tier, sortOrder: `tinkering/materials/definition/<path>.json`),
/// `stats` (`{"stats": {"tconstruct:head": {...}, ...}}`) and `traits` (`{"default": [...], "perStat": {...}}`), each
/// the 1.20 file's JSON text, and `colour` (0xRRGGBB) for its name and its parts' tint. Its recipes (material,
/// melting, casting) are ordinary data files in the registering mod. Its name is the lang key
/// `material.<namespace>.<path>`.
pub fn register_material(id: &str, definition: &str, stats: &str, traits: &str, colour: u32) -> Result<(), ApiError> {
    check_id(id)?;
    let (d, s, t) = (object("definition", definition)?, object("stats", stats)?, object("traits", traits)?);
    let mut g = lock(&EXTRA);
    if g.materials.iter().any(|m| m.0 == id) || builtin(&["definition"], id) {
        return Err(ApiError::Taken(id.to_owned()));
    }
    g.materials.push((id.to_owned(), d, s, t));
    let (ns, path) = id.split_once(':').unwrap_or_default();
    g.text_colors.push((format!("material.{ns}.{path}"), colour & 0xFF_FFFF));
    g.render_colors.push((id.to_owned(), 0xFF00_0000 | (colour & 0xFF_FFFF)));
    drop(g);
    DIRTY.store(true, Ordering::Release);
    Ok(())
}

/// A modifier: `definition` is the 1.20 modifier JSON text (`level_display`, `modules`, `priority`, ...); its modules
/// work as Tinkers' own. `hooks` adds code for what no module does. Its name is the lang key
/// `modifier.<namespace>.<path>`; recipes that add it are ordinary data files.
pub fn register_modifier(id: &str, definition: &str, hooks: Option<Box<dyn ModifierHooks>>) -> Result<(), ApiError> {
    check_id(id)?;
    let d = object("modifier", definition)?;
    let mut g = lock(&EXTRA);
    if g.modifiers.iter().any(|m| m.0 == id) || builtin(&["modifiers"], id) {
        return Err(ApiError::Taken(id.to_owned()));
    }
    g.modifiers.push((id.to_owned(), d));
    drop(g);
    if let Some(h) = hooks {
        lock(&HOOKS).get_or_insert_with(HashMap::new).insert(id.to_owned(), Arc::from(h));
        ANY_HOOKS.store(true, Ordering::Release);
    }
    DIRTY.store(true, Ordering::Release);
    Ok(())
}

/// Whether `stack` is a built Tinkers tool or armor piece (it has tool stats).
pub fn is_tinker_tool(stack: &ItemStack) -> bool {
    crate::tools::tool::tool_initialized(stack)
}

/// ToolStack.isBroken: the tool's damage reached its durability (it doesn't work until repaired).
pub fn is_broken(stack: &ItemStack) -> bool {
    crate::tools::tool::tool_broken(stack)
}

/// IToolStackView.getModifierLevel: the modifier's level on the tool (0 without it, or on any other item).
pub fn modifier_level(stack: &ItemStack, modifier: &str) -> i32 {
    crate::tools::modifier::modifier_level(stack, modifier)
}

// ---- Inside Tinkers

/// Whether Tinkers' own compiled table has `id` under `section`.
fn builtin(section: &[&str], id: &str) -> bool {
    static V: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let v = V.get_or_init(|| serde_json::from_str(crate::gen_tools::TOOLS_JSON).unwrap_or_default());
    section.iter().any(|s| v[*s].get(id).is_some())
}

/// Whether a registration came since the tables were last built; clears it.
pub(crate) fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::AcqRel)
}

pub(crate) fn is_dirty() -> bool {
    DIRTY.load(Ordering::Acquire)
}

/// Adds the registered materials and modifiers to the compiled table's JSON and colours.
pub(crate) fn merge_into(json: &mut Value, colors: &mut HashMap<String, u32>, render: &mut HashMap<String, u32>) {
    let g = lock(&EXTRA);
    for (id, d, s, t) in &g.materials {
        for (section, v) in [("definition", d), ("stats", s), ("traits", t)] {
            if let Some(o) = json[section].as_object_mut() {
                o.insert(id.clone(), v.clone());
            }
        }
    }
    for (id, m) in &g.modifiers {
        if let Some(o) = json["modifiers"].as_object_mut() {
            o.insert(id.clone(), m.clone());
        }
    }
    colors.extend(g.text_colors.iter().cloned());
    render.extend(g.render_colors.iter().cloned());
}

/// A registered fluid's temperature.
pub(crate) fn fluid_temperature(fluid: &str) -> Option<i32> {
    lock(&TEMPS).as_ref()?.get(fluid).copied()
}

/// The tool's modifiers that have registered hooks, with their levels.
fn hooked(stack: &ItemStack) -> Vec<(Arc<dyn ModifierHooks>, i32)> {
    if !ANY_HOOKS.load(Ordering::Acquire) {
        return Vec::new();
    }
    let mods = crate::tools::tool::tool_modifiers(stack);
    let g = lock(&HOOKS);
    let Some(hooks) = g.as_ref() else { return Vec::new() };
    mods.into_iter().filter_map(|(id, l)| Some((hooks.get(&id)?.clone(), l))).collect()
}

/// After Tinkers' own afterMeleeHit work (the tool is built and not broken).
pub(crate) fn after_melee_hit(host: &mut dyn ServerHost, attacker: LivingRef, tool: &ItemStack, target: u32) {
    for (h, level) in hooked(tool) {
        h.after_melee_hit(host, attacker, tool, level, target);
    }
}

/// A block broken by a player with a built, unbroken Tinkers tool.
pub(crate) fn block_drops(level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) {
    if !ANY_HOOKS.load(Ordering::Acquire) || event.breaker.is_none() {
        return;
    }
    let Some(tool) = event.tool.as_ref().and_then(|t| t.project()) else { return };
    if !is_tinker_tool(&tool) || is_broken(&tool) {
        return;
    }
    for (h, l) in hooked(&tool) {
        h.process_harvest_drops(level, &tool, l, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrations() {
        assert_eq!(register_material("nope", "{}", "{}", "{}", 0), Err(ApiError::BadId("nope".into())));
        assert!(matches!(register_material("t:x", "[]", "{}", "{}", 0), Err(ApiError::BadJson("definition", _))));
        assert_eq!(register_material("tconstruct:iron", "{}", "{}", "{}", 0), Err(ApiError::Taken("tconstruct:iron".into())));
        register_material("apitest:metal", r#"{"craftable":false,"hidden":false,"tier":2,"sortOrder":40}"#,
            r#"{"stats":{"tconstruct:head":{"durability":300,"melee_attack":2.0,"mining_speed":6.0,"tier":"minecraft:iron"}}}"#,
            r#"{"default":[{"name":"tconstruct:dense","level":1}]}"#, 0x123456).unwrap();
        assert_eq!(register_material("apitest:metal", "{}", "{}", "{}", 0), Err(ApiError::Taken("apitest:metal".into())));
        register_modifier("apitest:mod", r#"{"level_display":"tconstruct:default","modules":[]}"#, None).unwrap();
        let t = crate::tools::data::table();
        assert!(t.json["definition"].get("apitest:metal").is_some());
        assert!(t.json["stats"].get("apitest:metal").is_some());
        assert!(t.json["modifiers"].get("apitest:mod").is_some());
        assert_eq!(t.colors.get("material.apitest.metal"), Some(&0x123456));
        assert_eq!(t.render.get("apitest:metal"), Some(&0xFF12_3456));
        register_fluid_temperature("apitest:molten", 1234);
        assert_eq!(crate::smeltery::melting_gen::fluid_temperature("apitest:molten"), 1234);
        assert_eq!(crate::smeltery::melting_gen::fluid_temperature("tconstruct:molten_iron"), 1100);
    }
}
