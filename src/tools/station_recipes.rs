//! The tinker station's other recipes and the part builder's recycling (TConstruct 3.x `tables/recipe`,
//! `library/recipe/tinkerstation/building`, `tools/recipe`):
//! - material swapping: `tinker_station_part_swapping` (a part for the tool's part), `tool_material_swapping` (a
//!   material from a second tool of the same kind), `material_value_swapping` and `fixed_material_swapping` (an item
//!   for one material slot), all through MaterialSwappingRecipe.swapMaterial (the new material, a repair by the cost,
//!   the validation);
//! - `tinker_station_damaging` (lava, magma and venom wear the tool), `armor_dyeing_modifier` (vanilla's leather dye
//!   mix into the `tconstruct:dyed` persistent colour), `armor_trim_modifier` (a template and a trim material: the
//!   `tconstruct:trim_material`/`_pattern` persistent ids, and 26.3's `minecraft:trim` component), `banner_modifier`
//!   (a banner's layers on a shield);
//! - the part builder's `part_builder_recycling` (vanilla tools into their items) and `part_builder_tool_recycling`
//!   (a tool back into one of its parts, another at random as the leftover).
//!
//! Like the other station recipes they are computed on every settle and charged through the station's plan (`Use`).

use super::data::*;
use super::modifier::{self as md};
use super::modrecipe::{self as mr, Err as Fail, Outcome};
use super::station::Use;
use super::tool::*;
use crate::smeltery::casting_recipes::{item_output, tag_items};
use crate::smeltery::recipes::{chosen, ingredient_items};
use crate::smeltery::util::*;
use mod_api::serde_json::Value;
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The part builder's recycling buttons in the data slots: this plus the pattern's index in `Extra::patterns`
/// (the part builder's own recipes keep their recipe index, all below it).
pub(crate) const RECYCLE_BASE: i32 = 16384;

/// MaterialIndexSwappingRecipe's ways to name the material: an item of a material (`material_value_swapping`, its
/// material recipe's material, `cost` of it) or a fixed one for an ingredient (`fixed_material_swapping`).
enum SwapMaterial {
    Value { stat_type: Option<String>, cost: i32 },
    Fixed { items: HashSet<String>, amount: u32, material: MatId, repair: i32 },
}

enum Kind {
    /// TinkerStationPartSwapping.
    Parts,
    /// ToolMaterialSwappingRecipe.
    Tools,
    /// MaterialIndexSwappingRecipe: the slot (`indices[0]`, or the input's slot when it is one of the others).
    Index { indices: Vec<usize>, how: SwapMaterial },
    /// TinkerStationDamagingRecipe.
    Damaging { items: HashSet<String>, amount: i32 },
    Dyeing,
    Trim,
    /// BannerModifierRecipe with its `clear_input`.
    Banner { clear: HashSet<String> },
}

struct StationExtra {
    tools: HashSet<String>,
    max_stack: u32,
    kind: Kind,
}

/// PartBuilderRecycle: the tool, the pattern items, the result of each pattern and their total.
pub(crate) struct Recycle {
    tool: HashSet<String>,
    pattern_items: HashSet<String>,
    results: Vec<(String, (String, u32))>,
    total: i32,
}

/// PartBuilderToolRecycle: the tools (and how many), the pattern items, the parts override.
pub(crate) struct ToolRecycle {
    tools: HashSet<String>,
    amount: u32,
    pattern_items: HashSet<String>,
    parts: Option<Vec<String>>,
}

pub(crate) enum Recycler {
    Items(Recycle),
    Tool(ToolRecycle),
}

#[derive(Default)]
pub(crate) struct Extra {
    /// By recipe id (the station recipes' order).
    station: Vec<StationExtra>,
    pub(crate) recycle: Vec<Recycler>,
    /// Every pattern a recycling button can show, sorted (the data slots name them by index).
    pub(crate) patterns: Vec<String>,
    /// DyeColor.getColor: the dye items' colour index.
    dyes: HashMap<String, usize>,
    trim_tools: HashSet<String>,
    trim_no_pattern: HashSet<String>,
    templates: HashSet<String>,
    trim_materials: HashSet<String>,
    /// The smithing trim recipes' template item → pattern.
    trim_patterns: HashMap<String, String>,
    dyeable: HashSet<String>,
    banner_tools: HashSet<String>,
    durability: HashSet<String>,
}

const KINDS: [&str; 11] = [
    "tconstruct:tinker_station_part_swapping",
    "tconstruct:tool_material_swapping",
    "tconstruct:material_value_swapping",
    "tconstruct:fixed_material_swapping",
    "tconstruct:tinker_station_damaging",
    "tconstruct:armor_dyeing_modifier",
    "tconstruct:armor_trim_modifier",
    "tconstruct:banner_modifier",
    "tconstruct:part_builder_recycling",
    "tconstruct:part_builder_tool_recycling",
    "minecraft:smithing",
];

/// DyeColor in order, with 1.20's texture diffuse colours.
pub(crate) const DYES: [(&str, u32); 16] = [
    ("white", 0xF9FFFE),
    ("orange", 0xF9801D),
    ("magenta", 0xC74EBD),
    ("light_blue", 0x3AB3DA),
    ("yellow", 0xFED83D),
    ("lime", 0x80C71F),
    ("pink", 0xF38BAA),
    ("gray", 0x474F52),
    ("light_gray", 0x9D9D97),
    ("cyan", 0x169C9C),
    ("purple", 0x8932B8),
    ("blue", 0x3C44AA),
    ("brown", 0x835432),
    ("green", 0x5E7C16),
    ("red", 0xB02E26),
    ("black", 0x1D1D21),
];

/// A sized ingredient: `{ingredient, amount_needed}` or an ingredient with `amount_needed` beside it.
fn sized(host: &dyn Host, v: &Value) -> (HashSet<String>, u32) {
    let amount = v["amount_needed"].as_u64().unwrap_or(1).clamp(1, 64) as u32;
    let items = if v.get("ingredient").is_some() { mr::ing_items(host, &v["ingredient"]) } else { mr::ing_items(host, v) };
    (items, amount)
}

fn indices(v: &Value) -> Vec<usize> {
    match v {
        Value::Array(a) => a.iter().filter_map(|i| i.as_u64().map(|i| i as usize)).collect(),
        other => other.as_u64().map(|i| vec![i as usize]).unwrap_or_default(),
    }
}

fn station_recipe(host: &dyn Host, kind: &str, j: &Value) -> Option<StationExtra> {
    let tools = if j["tools"].is_null() { HashSet::new() } else { mr::ing_items(host, &j["tools"]) };
    let max_stack = j["max_stack_size"].as_u64().unwrap_or(16).clamp(1, 64) as u32;
    let kind = match kind {
        "tconstruct:tinker_station_part_swapping" => Kind::Parts,
        "tconstruct:tool_material_swapping" => Kind::Tools,
        "tconstruct:material_value_swapping" => {
            let stat_type = (j["material"]["type"].as_str() == Some("tconstruct:stat_type")).then(|| j["material"]["stat_type"].as_str().map(str::to_owned)).flatten();
            Kind::Index { indices: indices(&j["index"]), how: SwapMaterial::Value { stat_type, cost: j["cost"].as_i64().unwrap_or(1).max(1) as i32 } }
        }
        "tconstruct:fixed_material_swapping" => {
            let (items, amount) = sized(host, &j["ingredient"]);
            let material = parse_material(j["material"].as_str()?)?;
            Kind::Index { indices: indices(&j["index"]), how: SwapMaterial::Fixed { items, amount, material, repair: j["repair_value"].as_i64().unwrap_or(0).max(0) as i32 } }
        }
        "tconstruct:tinker_station_damaging" => Kind::Damaging { items: mr::ing_items(host, &j["ingredient"]), amount: j["damage_amount"].as_i64()?.max(1) as i32 },
        "tconstruct:armor_dyeing_modifier" => Kind::Dyeing,
        "tconstruct:armor_trim_modifier" => Kind::Trim,
        "tconstruct:banner_modifier" => Kind::Banner { clear: if j["clear_input"].is_null() { HashSet::new() } else { mr::ing_items(host, &j["clear_input"]) } },
        _ => return None,
    };
    if let Kind::Index { indices, .. } = &kind {
        indices.first()?;
    }
    Some(StationExtra { tools, max_stack, kind })
}

fn recycler(host: &dyn Host, kind: &str, j: &Value) -> Option<Recycler> {
    let pattern_items = mr::ing_items(host, &j["pattern"]);
    Some(match kind {
        "tconstruct:part_builder_recycling" => {
            let results: Vec<(String, (String, u32))> = j["results"].as_object()?.iter().filter_map(|(p, o)| Some((p.clone(), item_output(host, o)?))).collect();
            let total = results.iter().map(|(_, (_, n))| *n as i32).sum();
            Recycler::Items(Recycle { tool: mr::ing_items(host, &j["tool"]), pattern_items, results, total })
        }
        _ => {
            let (tools, amount) = sized(host, &j["tools"]);
            let parts = j["parts"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().or_else(|| p["item"].as_str()).map(str::to_owned)).collect());
            Recycler::Tool(ToolRecycle { tools, amount, pattern_items, parts })
        }
    })
}

static EXTRA: Mutex<Option<(Key, Arc<Extra>)>> = Mutex::new(None);

/// The recipes of this data load (both sides: the client draws the recycling buttons from `patterns`).
pub(crate) fn extra(host: &dyn Host) -> Arc<Extra> {
    ensure_ids(host);
    let key = recipes_key(host, &KINDS);
    if let Some(e) = EXTRA.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(k, _)| *k == key).map(|(_, e)| e.clone()) {
        return e;
    }
    let mut out = Extra::default();
    let mut station: Vec<(String, StationExtra)> = Vec::new();
    let mut recycle: Vec<(String, Recycler)> = Vec::new();
    for kind in &KINDS[..10] {
        for r in host.recipes_of_type(kind).iter() {
            let Some(j) = chosen(host, &r.json) else { continue };
            if kind.contains("recycling") {
                if let Some(x) = recycler(host, kind, j) {
                    recycle.push((r.id.clone(), x));
                }
            } else if let Some(x) = station_recipe(host, kind, j) {
                station.push((r.id.clone(), x));
            }
        }
    }
    station.sort_by(|a, b| a.0.cmp(&b.0));
    recycle.sort_by(|a, b| a.0.cmp(&b.0));
    out.station = station.into_iter().map(|(_, r)| r).collect();
    out.recycle = recycle.into_iter().map(|(_, r)| r).collect();
    // The patterns: the item recycling's result keys and every tool's parts (a tool recycles into its parts).
    let tools = tooling(host);
    let mut patterns: HashSet<String> = tools.defs.values().flat_map(|d| d.parts.iter().cloned()).collect();
    for r in &out.recycle {
        match r {
            Recycler::Items(x) => patterns.extend(x.results.iter().map(|(p, _)| p.clone())),
            Recycler::Tool(x) => patterns.extend(x.parts.iter().flatten().cloned()),
        }
    }
    out.patterns = patterns.into_iter().collect();
    out.patterns.sort();
    for (i, (color, _)) in DYES.iter().enumerate() {
        out.dyes.insert(format!("minecraft:{color}_dye"), i);
        for item in tag_items(host, &format!("c:dyes/{color}")) {
            out.dyes.entry(item).or_insert(i);
        }
    }
    out.trim_tools = tag_items(host, "tconstruct:modifiable/armor/trim");
    out.trim_no_pattern = tag_items(host, "tconstruct:modifiable/armor/trim/no_pattern");
    out.templates = tag_items(host, "minecraft:trim_templates");
    out.trim_materials = tag_items(host, "minecraft:trim_materials");
    for r in host.recipes_of_type("minecraft:smithing").iter() {
        if r.json["type"].as_str() != Some("minecraft:smithing_trim") {
            continue;
        }
        let Some(pattern) = r.json["pattern"].as_str() else { continue };
        for t in ingredient_items(host, &trim_template_json(&r.json["template"]), &mut Vec::new()) {
            out.trim_patterns.entry(t).or_insert_with(|| pattern.to_owned());
        }
    }
    out.dyeable = tag_items(host, "tconstruct:modifiable/dyeable");
    out.banner_tools = tag_items(host, "tconstruct:modifiable/banner");
    out.durability = tools.durability.clone();
    let out = Arc::new(out);
    *EXTRA.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, out.clone()));
    out
}

/// A 26.3 ingredient (`"id"`, `"#tag"`, a list of them) as the 1.20 form `ingredient_items` reads.
fn trim_template_json(v: &Value) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix('#') {
            Some(t) => mod_api::serde_json::json!({ "tag": t }),
            None => mod_api::serde_json::json!({ "item": s }),
        },
        Value::Array(a) => Value::Array(a.iter().map(trim_template_json).collect()),
        other => other.clone(),
    }
}

// ---- Material swapping (MaterialSwappingRecipe)

/// IRepairableMaterialStats.getDurability of the material's stats of `stat` (MaterialRepairModule.getDurability), 0
/// when the type isn't repairable or the material has none.
fn stat_durability(mats: &Materials, material: &str, stat: &str) -> i32 {
    if !STAT_TYPES.iter().any(|(id, _, r)| *r && *id == stat) {
        return 0;
    }
    match mats.stats(mats.resolve(material), stat) {
        Some(Stats::Head { durability, .. } | Stats::Limb { durability, .. } | Stats::Plating { durability, .. } | Stats::Slime { durability, .. } | Stats::Skull { durability, .. }) => *durability,
        Some(Stats::Repair { amount }) => *amount,
        _ => 0,
    }
}

/// CraftCountModifierHook.maxStackSize: 1 for an unstackable item, else the recipe's limit within the item's.
fn max_size(host: &dyn Host, tool: &ItemStack, recipe: u32) -> u32 {
    let item = max_stack(host, tool);
    if item == 1 { 1 } else { recipe.min(item) }
}

/// ToolDamageUtil.repair: the damage less `amount`, at least 0.
fn repair_by(stack: &mut ItemStack, amount: i32) {
    if amount > 0 {
        let damage = stack.damage() as i32;
        set_tool_damage(stack, (damage - amount).max(0));
    }
}

/// MaterialSwappingRecipe.swapMaterial: material `index` becomes `material`; a `cost` repairs cost × the material's
/// durability of that stat type ÷ 3 (through the repair factors); unchanged and nothing to repair passes. The result
/// keeps the stack's count within the recipe's limit.
#[allow(clippy::too_many_arguments)]
fn swap_material(host: &dyn Host, tool: &ItemStack, material: &MatId, index: usize, cost: i32, mut repair: bool, max_stack: u32) -> Result<Option<ItemStack>, Fail> {
    let tools = tooling(host);
    let Some(def) = tools.defs.get(sid(tool)) else { return Ok(None) };
    let max = max_size(host, tool, max_stack);
    let stats = &def.stat_types;
    if index >= stats.len() {
        return Err(Fail::Swap(3));
    }
    let mut list = tool_materials(tool);
    if list.len() < stats.len() {
        list.resize(stats.len(), UNKNOWN_MATERIAL.to_owned());
    }
    let old = parse_material(&list[index]).unwrap_or_else(|| (UNKNOWN_MATERIAL.to_owned(), String::new()));
    let changed = !matches_variant(material, &old);
    let mut value = 0.0f32;
    if cost > 0 {
        let mats = materials(host);
        value = (cost * stat_durability(&mats, &material.0, &stats[index])) as f32;
        repair |= value > 0.0;
    }
    if !changed && (tool.damage() == 0 || !repair) {
        return Ok(None);
    }
    let Some(mut out) = with_count(tool, 1) else { return Ok(None) };
    if changed {
        list[index] = material_string(material);
        if !write_tool(host, &mut out, &list) {
            return Ok(None);
        }
    }
    if value > 0.0 {
        value /= 3.0;
        if value > 0.0 {
            value = md::repair_factor(host, &out) * value;
        }
        if value > 0.0 {
            repair_by(&mut out, value as i32);
        }
    }
    if let Some(e) = mr::try_validate(host, &out) {
        return Err(e);
    }
    let count = tool.count().min(max);
    if count == 0 {
        return Err(Fail::Swap(1));
    }
    Ok(with_count(&out, count))
}

fn outcome(r: Result<Option<ItemStack>, Fail>, uses: impl FnOnce(&ItemStack) -> Vec<Use>) -> Outcome {
    match r {
        Ok(Some(out)) => {
            let u = uses(&out);
            Outcome::Done(out, u)
        }
        Ok(None) => Outcome::Pass,
        Err(e) => Outcome::Fail(e),
    }
}

fn tool_shrink(tool: &ItemStack, out: &ItemStack) -> Use {
    Use::Shrink { slot: 0, item: tool.clone(), amount: out.count().min(tool.count()) }
}

/// ModifierRecipe.checkMatch with no extra requirements: every filled input is one `claimed` takes, at least one.
fn all_claimed(inputs: &[Option<ItemStack>], claimed: impl Fn(&ItemStack) -> bool) -> bool {
    let mut found = false;
    for s in inputs.iter().flatten() {
        if !claimed(s) {
            return false;
        }
        found = true;
    }
    found
}

/// MaterialRecipeCache.findRecipe: the first material recipe for the item (with a known material).
fn material_recipe<'a>(recipes: &'a MaterialRecipes, mats: &Materials, item: &str) -> Option<&'a MaterialValueRecipe> {
    recipes.values.iter().find(|r| mats.get(&r.material.0).is_some() && r.items.contains(item))
}

fn value_items_used(r: &MaterialValueRecipe, cost: i32) -> i32 {
    MaterialValue { material: r.material.clone(), value: r.value, needed: r.needed, leftover: r.leftover.clone() }.items_used(cost)
}

fn part_swap(host: &dyn Host, x: &StationExtra, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    let tools = tooling(host);
    let def = tools.defs.get(sid(tool))?;
    if def.parts.is_empty() || !all_claimed(inputs, |s| matches!(part_kind(sid(s)), Some(PartKind::Tool(_))) && def.parts.iter().any(|p| p.as_str() == sid(s))) {
        return None;
    }
    if def.parts.len() > inputs.len() {
        return Some(Outcome::Fail(Fail::Swap(0)));
    }
    let mats = materials(host);
    let recipes = material_recipes(host);
    for (i, s) in inputs.iter().enumerate() {
        let Some(s) = s else { continue };
        let Some(material) = part_material(&mats, s) else { return Some(Outcome::Pass) };
        let index = match def.parts.get(i).is_some_and(|p| p.as_str() == sid(s)) {
            true => i,
            false => match def.parts.iter().position(|p| p.as_str() == sid(s)) {
                Some(k) => k,
                None => return Some(Outcome::Pass),
            },
        };
        let cost = recipes.costs.get(sid(s)).copied().unwrap_or(0);
        let r = swap_material(host, tool, &material, index, cost, false, x.max_stack);
        // TinkerStationPartSwapping.shrinkPart: every part input gives one.
        return Some(outcome(r, |out| {
            let mut uses = vec![tool_shrink(tool, out)];
            uses.extend(inputs.iter().enumerate().filter_map(|(k, s)| Some(Use::Shrink { slot: k + 1, item: s.clone()?, amount: 1 })));
            uses
        }));
    }
    Some(Outcome::Pass)
}

fn tool_swap(host: &dyn Host, x: &StationExtra, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    let tools = tooling(host);
    let def = tools.defs.get(sid(tool))?;
    if def.stat_types.is_empty() || !all_claimed(inputs, |s| s.item() == tool.item()) {
        return None;
    }
    let stats = &def.stat_types;
    if stats.len() > inputs.len() {
        return Some(Outcome::Fail(Fail::Swap(0)));
    }
    let (i, other) = inputs.iter().enumerate().find_map(|(i, s)| Some((i, s.as_ref()?)))?;
    if !md::entries_of(other, md::C_UPGRADES).is_empty() {
        return Some(Outcome::Fail(Fail::Swap(4)));
    }
    let index = if i < stats.len() { i } else { 0 };
    let can_repair = STAT_TYPES.iter().any(|(id, _, r)| *r && *id == stats[index].as_str());
    let material = tool_materials(other).get(index).and_then(|m| parse_material(m)).unwrap_or_else(|| (UNKNOWN_MATERIAL.to_owned(), String::new()));
    let mut r = swap_material(host, tool, &material, index, 0, can_repair, x.max_stack);
    // ToolMaterialSwappingRecipe: a repairable slot also takes the other tool's durability left, plus a twentieth.
    if let Ok(Some(out)) = &mut r {
        if can_repair && out.damage() > 0 {
            let left = tool_durability(other) - other.damage() as i32;
            repair_by(out, left + tool_durability(out) / 20);
        }
    }
    Some(outcome(r, |out| {
        let mut uses = vec![tool_shrink(tool, out)];
        uses.extend(inputs.iter().enumerate().filter_map(|(k, s)| Some(Use::Shrink { slot: k + 1, item: s.clone().filter(|s| s.item() == tool.item())?, amount: 1 })));
        uses
    }))
}

fn index_swap(host: &dyn Host, x: &StationExtra, indices: &[usize], how: &SwapMaterial, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    let tools = tooling(host);
    let def = tools.defs.get(sid(tool))?;
    let stats = &def.stat_types;
    if indices[0] >= stats.len() {
        return None;
    }
    let mats = materials(host);
    let recipes = material_recipes(host);
    let is_material = |s: &ItemStack| match how {
        SwapMaterial::Value { stat_type, cost } => material_recipe(&recipes, &mats, sid(s))
            .is_some_and(|r| stat_type.as_ref().is_none_or(|t| mats.stats(&r.material.0, t).is_some()) && s.count() as i32 >= value_items_used(r, *cost)),
        SwapMaterial::Fixed { items, amount, .. } => s.count() >= *amount && items.contains(sid(s)),
    };
    if !all_claimed(inputs, &is_material) {
        return None;
    }
    if stats.len() > inputs.len() {
        return Some(Outcome::Fail(Fail::Swap(0)));
    }
    let (i, s) = inputs.iter().enumerate().find_map(|(i, s)| Some((i, s.as_ref().filter(|s| is_material(s))?)))?;
    let (material, repair) = match how {
        SwapMaterial::Value { cost, .. } => (material_recipe(&recipes, &mats, sid(s))?.material.clone(), *cost),
        SwapMaterial::Fixed { material, repair, .. } => (material.clone(), *repair),
    };
    if material.0 == UNKNOWN_MATERIAL {
        return Some(Outcome::Pass);
    }
    let mut index = indices[0];
    if i < stats.len() && indices[1..].contains(&i) {
        index = i;
    }
    if mats.stats(mats.resolve(&material.0), &stats[index]).is_none() {
        return Some(Outcome::Fail(Fail::Swap(2)));
    }
    let r = swap_material(host, tool, &material, index, repair, false, x.max_stack);
    Some(outcome(r, |out| {
        let mut uses = vec![tool_shrink(tool, out)];
        for (k, s) in inputs.iter().enumerate() {
            let Some(s) = s.as_ref().filter(|s| is_material(s)) else { continue };
            match how {
                // MaterialValueSwappingRecipe.shrinkPart: the items its cost uses, the material recipe's leftover.
                SwapMaterial::Value { cost, .. } => {
                    let Some(r) = material_recipe(&recipes, &mats, sid(s)) else { continue };
                    let v = MaterialValue { material: r.material.clone(), value: r.value, needed: r.needed, leftover: r.leftover.clone() };
                    uses.push(Use::Shrink { slot: k + 1, item: s.clone(), amount: v.items_used(*cost).max(0) as u32 });
                    if let Some(l) = v.leftover(*cost) {
                        uses.push(Use::Give(l));
                    }
                }
                SwapMaterial::Fixed { amount, .. } => uses.push(Use::Shrink { slot: k + 1, item: s.clone(), amount: *amount }),
            }
        }
        uses
    }))
}

// ---- Damaging, dyeing, trims and banners

fn damaging(host: &dyn Host, items: &HashSet<String>, amount: i32, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    let e = extra(host);
    if !e.durability.contains(sid(tool)) || !tool_initialized(tool) || !mr::only_ingredient(items, inputs) {
        return None;
    }
    if tool_broken(tool) {
        return Some(Outcome::Fail(Fail::Broken));
    }
    let mut out = with_count(tool, 1)?;
    let want = mr::available(items, inputs, amount);
    // ToolDamageUtil.directDamage: through the modifiers' tool damage (seeded by the inputs, so the result holds
    // still between settles), at most the durability left.
    let seed = inputs.iter().flatten().fold(stack_hash(tool), |h, s| h.rotate_left(7) ^ stack_hash(s));
    let dealt = md::seeded(seed, || md::tool_damage(host, &mut out, want));
    let damage = out.damage() as i32;
    let left = tool_durability(&out) - damage;
    let dealt = dealt.min(left).max(0);
    if dealt > 0 {
        set_tool_damage(&mut out, damage + dealt);
    }
    let delta = out.damage() as i32 - tool.damage() as i32;
    let mut uses = vec![Use::Shrink { slot: 0, item: tool.clone(), amount: 1 }];
    mr::incremental_uses(items, inputs, delta, amount, None, &mut uses);
    Some(Outcome::Done(out, uses))
}

fn stack_hash(s: &ItemStack) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    stack_key(&Some(s.clone())).hash(&mut h);
    h.finish()
}

fn stack_key(s: &Option<ItemStack>) -> String {
    super::station::stack_key(s)
}

/// DyeableLeatherItem.dyeArmor's mix (ArmorDyeingRecipe): the old colour and each dye's diffuse colour averaged, then
/// scaled so the brightest channel keeps the average of their brightest channels.
pub(crate) fn mix_dyes(old: Option<i32>, dyes: &[usize]) -> Option<i32> {
    let (mut r, mut g, mut b, mut max_total, mut count) = (0i32, 0i32, 0i32, 0i32, 0i32);
    if let Some(c) = old {
        let (cr, cg, cb) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        max_total += cr.max(cg).max(cb);
        r += cr;
        g += cg;
        b += cb;
        count += 1;
    }
    for &d in dyes {
        let rgb = DYES.get(d)?.1;
        // DyeColor.getTextureDiffuseColors: floats of 255, read back × 255.
        let f = |shift: u32| (((rgb >> shift) & 255) as f32 / 255.0 * 255.0) as i32;
        let (cr, cg, cb) = (f(16), f(8), f(0));
        max_total += cr.max(cg).max(cb);
        r += cr;
        g += cg;
        b += cb;
        count += 1;
    }
    if count == 0 || dyes.is_empty() {
        return None;
    }
    let (ar, ag, ab) = (r / count, g / count, b / count);
    let avg_max = max_total as f32 / count as f32;
    let scale = avg_max / ar.max(ag).max(ab) as f32;
    let (nr, ng, nb) = ((ar as f32 * scale) as i32, (ag as f32 * scale) as i32, (ab as f32 * scale) as i32);
    Some((nr << 16) | (ng << 8) | nb)
}

/// ToolStack.addModifier(id, 1) when the tool lacks it, rebuilt.
fn add_once(host: &dyn Host, out: &mut ItemStack, id: &str) {
    if md::modifier_level(out, id) == 0 {
        let mut ups = md::entries_of(out, md::C_UPGRADES);
        mr::add_modifier(&mut ups, id, 1);
        md::set_upgrades(out, &ups);
        rebuild(host, out);
    }
}

/// ITinkerStationRecipe.success: the tool stack's count (at most 16); the default updateInputs takes one of every
/// input.
fn success(tool: &ItemStack, out: ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    let count = tool.count().min(16);
    let out = with_count(&out, count)?;
    let mut uses = vec![Use::Shrink { slot: 0, item: tool.clone(), amount: count }];
    uses.extend(inputs.iter().enumerate().filter_map(|(k, s)| Some(Use::Shrink { slot: k + 1, item: s.clone()?, amount: 1 })));
    Some(Outcome::Done(out, uses))
}

fn dyeing(host: &dyn Host, e: &Extra, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    if !e.dyeable.contains(sid(tool)) || !all_claimed(inputs, |s| e.dyes.contains_key(sid(s))) {
        return None;
    }
    let dyes: Vec<usize> = inputs.iter().flatten().filter_map(|s| e.dyes.get(sid(s)).copied()).collect();
    let old = match md::persistent_value(tool, "tconstruct:dyed") {
        Some(Tag::Int(c)) => Some(c),
        _ => None,
    };
    let Some(color) = mix_dyes(old, &dyes) else { return Some(Outcome::Pass) };
    let mut out = tool.clone();
    md::set_persistent(&mut out, "tconstruct:dyed", Some(Tag::Int(color)));
    add_once(host, &mut out, "tconstruct:dyed");
    success(tool, out, inputs)
}

/// ArmorTrimRecipe.findInputs: one template and one trim material (any other item is passed over).
fn trim_inputs<'a>(e: &Extra, inputs: &'a [Option<ItemStack>]) -> Option<(&'a ItemStack, &'a ItemStack)> {
    let (mut template, mut material) = (None, None);
    for s in inputs.iter().flatten() {
        if e.templates.contains(sid(s)) {
            if template.is_some() {
                return None;
            }
            template = Some(s);
        } else if e.trim_materials.contains(sid(s)) {
            if material.is_some() {
                return None;
            }
            material = Some(s);
        }
    }
    Some((template?, material?))
}

fn trim(host: &dyn Host, e: &Extra, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    if !e.trim_tools.contains(sid(tool)) {
        return None;
    }
    let (template, material) = trim_inputs(e, inputs)?;
    // 26.3: the trim material is the item's `provides_trim_material`, the pattern the smithing trim recipe's.
    let Some(Tag::String(m)) = host.item_default_component(material.item(), "minecraft:provides_trim_material") else { return Some(Outcome::Fail(Fail::TrimMaterial)) };
    let m = m.to_string_lossy().to_string();
    let pattern = if e.trim_no_pattern.contains(sid(tool)) {
        None
    } else {
        match e.trim_patterns.get(sid(template)) {
            Some(p) => Some(p.clone()),
            None => return Some(Outcome::Fail(Fail::TrimPattern)),
        }
    };
    let mut out = tool.clone();
    md::set_persistent(&mut out, "tconstruct:trim_material", Some(Tag::String(js(&m))));
    if let Some(p) = &pattern {
        md::set_persistent(&mut out, "tconstruct:trim_pattern", Some(Tag::String(js(p))));
    }
    add_once(host, &mut out, "tconstruct:trim");
    set_trim_component(&mut out);
    success(tool, out, inputs)
}

/// 26.3's `minecraft:trim` from the trim modifier's persistent ids (none without the modifier or a pattern).
pub(crate) fn set_trim_component(stack: &mut ItemStack) {
    let has = md::entries_of(stack, md::C_UPGRADES).iter().any(|e| e.id == "tconstruct:trim");
    let trim = match (has, md::persistent_string(stack, "tconstruct:trim_material"), md::persistent_string(stack, "tconstruct:trim_pattern")) {
        (true, Some(m), Some(p)) => {
            let mut c = Compound::new();
            ss(&mut c, "material", &m);
            ss(&mut c, "pattern", &p);
            Some(Tag::Compound(c))
        }
        _ => None,
    };
    if component(stack, "minecraft:trim") != trim {
        set_component(stack, "minecraft:trim", trim);
    }
}

/// A vanilla banner item's base colour (BannerItem.getColor).
fn banner_color(item: &str) -> Option<&'static str> {
    let c = item.strip_prefix("minecraft:")?.strip_suffix("_banner")?;
    DYES.iter().find(|(d, _)| *d == c).map(|(d, _)| *d)
}

fn banner(host: &dyn Host, e: &Extra, clear: &HashSet<String>, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    if !e.banner_tools.contains(sid(tool)) {
        return None;
    }
    let (mut found_banner, mut found_clear) = (None, false);
    for s in inputs.iter().flatten() {
        if clear.contains(sid(s)) {
            if found_clear {
                return None;
            }
            found_clear = true;
        } else if banner_color(sid(s)).is_some() {
            if found_banner.is_some() {
                return None;
            }
            found_banner = Some(s);
        } else {
            return None;
        }
    }
    let banner = found_banner?;
    let color = if found_clear { None } else { banner_color(sid(banner)) };
    let patterns = match component(banner, "minecraft:banner_patterns") {
        Some(Tag::List(l)) => l,
        _ => Vec::new(),
    };
    if color.is_none() && patterns.is_empty() {
        return Some(Outcome::Fail(Fail::BannerNoPatterns));
    }
    // BannerModule.copyPatterns: the base colour as a `base` layer, then the banner's layers (26.3's form).
    let mut list = Vec::new();
    if let Some(c) = color {
        let mut b = Compound::new();
        ss(&mut b, "pattern", "minecraft:base");
        ss(&mut b, "color", c);
        list.push(Tag::Compound(b));
    }
    list.extend(patterns);
    let mut out = tool.clone();
    md::set_persistent(&mut out, "tconstruct:banner_patterns", Some(Tag::List(list)));
    add_once(host, &mut out, "tconstruct:banner");
    success(tool, out, inputs)
}

/// The first of these recipes that matches the tool and inputs (by recipe id), as the station's recipe lookup.
pub(crate) fn station(host: &dyn Host, tool: &ItemStack, inputs: &[Option<ItemStack>]) -> Option<Outcome> {
    if !tool_initialized(tool) {
        return None;
    }
    let e = extra(host);
    for x in &e.station {
        if !x.tools.is_empty() && !x.tools.contains(sid(tool)) {
            continue;
        }
        let r = match &x.kind {
            Kind::Parts => part_swap(host, x, tool, inputs),
            Kind::Tools => tool_swap(host, x, tool, inputs),
            Kind::Index { indices, how } => index_swap(host, x, indices, how, tool, inputs),
            Kind::Damaging { items, amount } => damaging(host, items, *amount, tool, inputs),
            Kind::Dyeing => dyeing(host, &e, tool, inputs),
            Kind::Trim => trim(host, &e, tool, inputs),
            Kind::Banner { clear } => banner(host, &e, clear, tool, inputs),
        };
        if r.is_some() {
            return r;
        }
    }
    None
}

// ---- The part builder's recycling (PartBuilderRecycle, PartBuilderToolRecycle)

/// PartBuilderRecycle.getAmount: the results' total scaled by the durability left.
fn recycle_amount(host: &dyn Host, stack: &ItemStack, total: i32) -> i32 {
    let max = match component(stack, "minecraft:max_damage") {
        Some(Tag::Int(m)) => m,
        _ => host.max_damage(stack.item()).map_or(0, |m| m as i32),
    };
    if max == 0 { total } else { total * (max - stack.damage() as i32) / max }
}

fn tool_parts(host: &dyn Host, x: &ToolRecycle, tool: &ItemStack) -> (Vec<String>, usize) {
    let tools = tooling(host);
    let Some(def) = tools.defs.get(sid(tool)) else { return (Vec::new(), 0) };
    let parts = x.parts.clone().unwrap_or_else(|| def.parts.clone());
    let n = def.stat_types.len().min(parts.len());
    (parts, n)
}

impl Recycler {
    pub(crate) fn pattern_items(&self) -> &HashSet<String> {
        match self {
            Recycler::Items(x) => &x.pattern_items,
            Recycler::Tool(x) => &x.pattern_items,
        }
    }

    fn partial_match(&self, pattern: Option<&ItemStack>, material: Option<&ItemStack>) -> bool {
        let (Some(p), Some(m)) = (pattern, material) else { return false };
        match self {
            Recycler::Items(x) => x.pattern_items.contains(sid(p)) && x.tool.contains(sid(m)),
            Recycler::Tool(x) => x.pattern_items.contains(sid(p)) && m.count() >= x.amount && x.tools.contains(sid(m)),
        }
    }

    fn matches(&self, host: &dyn Host, material: &ItemStack) -> bool {
        let no_upgrades = md::entries_of(material, md::C_UPGRADES).is_empty();
        match self {
            Recycler::Items(x) => {
                recycle_amount(host, material, x.total) > 0
                    && if tooling(host).modifiable.contains(sid(material)) {
                        no_upgrades
                    } else {
                        !matches!(component(material, "minecraft:enchantments"), Some(Tag::Compound(c)) if !c.is_empty())
                    }
            }
            Recycler::Tool(_) => no_upgrades,
        }
    }

    /// getPatterns: the result keys, or the tool's distinct parts.
    fn patterns(&self, host: &dyn Host, material: &ItemStack) -> Vec<String> {
        match self {
            Recycler::Items(x) => x.results.iter().map(|(p, _)| p.clone()).collect(),
            Recycler::Tool(x) => {
                let (parts, _) = tool_parts(host, x, material);
                let mut seen = HashSet::new();
                parts.into_iter().filter(|p| seen.insert(p.clone())).collect()
            }
        }
    }

    fn items_used(&self) -> u32 {
        match self {
            Recycler::Items(_) => 1,
            Recycler::Tool(x) => x.amount,
        }
    }

    /// assemble and getLeftover (the leftover rolls, as Java's does on each craft).
    fn assemble(&self, host: &dyn Host, material: &ItemStack, pattern: &str) -> Option<(ItemStack, Option<ItemStack>)> {
        match self {
            Recycler::Items(x) => {
                let amount = recycle_amount(host, material, x.total);
                let (item, n) = &x.results.iter().find(|(p, _)| p.as_str() == pattern)?.1;
                let result = new_stack(item, (amount.min(*n as i32)).max(1) as u32)?;
                let rest = amount - *n as i32;
                let others: Vec<&(String, u32)> = x.results.iter().filter(|(p, _)| p.as_str() != pattern).map(|(_, o)| o).collect();
                let leftover = (rest > 0 && x.results.len() > 1 && !others.is_empty())
                    .then(|| {
                        let (item, n) = others[((md::rand_f32() * others.len() as f32) as usize).min(others.len() - 1)];
                        new_stack(item, rest.min(*n as i32).max(1) as u32)
                    })
                    .flatten();
                Some((result, leftover))
            }
            Recycler::Tool(x) => {
                let (parts, n) = tool_parts(host, x, material);
                let mats = materials(host);
                let list = tool_materials(material);
                let index = (0..n).find(|&i| parts[i] == pattern)?;
                let m = list.get(index).and_then(|m| parse_material(m))?;
                if !can_use_material(host, &mats, &parts[index], &m.0) {
                    return None;
                }
                let result = with_material(host, &mats, &parts[index], &m, 1)?;
                // A damaged tool may give no leftover: the chance is its damage over its durability.
                let damage = material.damage() as i32;
                let durability = tool_durability(material);
                if damage > 0 && md::rand_f32() * (durability.max(1) as f32) < damage as f32 {
                    return Some((result, None));
                }
                let others: Vec<usize> = (0..n).filter(|&i| i != index).collect();
                let leftover = (!others.is_empty())
                    .then(|| {
                        let i = others[((md::rand_f32() * others.len() as f32) as usize).min(others.len() - 1)];
                        let m = list.get(i).and_then(|m| parse_material(m))?;
                        with_material(host, &mats, &parts[i], &m, 1)
                    })
                    .flatten();
                Some((result, leftover))
            }
        }
    }
}

/// The recycling buttons for the slots: each pattern once, sorted (cost 0, before the part builder's own).
pub(crate) fn recycle_buttons(host: &dyn Host, pattern: Option<&ItemStack>, material: Option<&ItemStack>) -> Vec<String> {
    let e = extra(host);
    let Some(m) = material else { return Vec::new() };
    let mut out: Vec<String> = e.recycle.iter().filter(|r| r.partial_match(pattern, material)).flat_map(|r| r.patterns(host, m)).collect();
    out.sort();
    out.dedup();
    out
}

/// The data slot code of a recycling pattern.
pub(crate) fn pattern_code(e: &Extra, pattern: &str) -> Option<i32> {
    e.patterns.binary_search_by(|p| p.as_str().cmp(pattern)).ok().map(|i| RECYCLE_BASE + i as i32)
}

/// The pattern a recycling data slot code names.
pub(crate) fn code_pattern(e: &Extra, code: i32) -> Option<&str> {
    usize::try_from(code - RECYCLE_BASE).ok().and_then(|i| e.patterns.get(i)).map(String::as_str)
}

/// The recycling result for the selected pattern: the first recycling recipe with the pattern that matches; what
/// taking it uses (the material slot's items, the pattern unless reusable, the leftover).
pub(crate) fn recycle_result(host: &dyn Host, pattern: Option<&ItemStack>, material: Option<&ItemStack>, selected: &str, slots: (usize, usize)) -> Option<(ItemStack, Vec<Use>)> {
    let e = extra(host);
    let m = material?;
    let r = e.recycle.iter().find(|r| r.partial_match(pattern, material) && r.patterns(host, m).iter().any(|p| p.as_str() == selected) && r.matches(host, m))?;
    let (result, leftover) = r.assemble(host, m, selected)?;
    let mut uses = vec![Use::Shrink { slot: slots.0, item: m.clone(), amount: r.items_used() }];
    if let Some(p) = pattern.filter(|p| !material_recipes(host).patterns_reusable.contains(sid(p))) {
        uses.push(Use::Shrink { slot: slots.1, item: p.clone(), amount: 1 });
    }
    uses.extend(leftover.map(Use::Give));
    Some((result, uses))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dye_mix_matches_vanilla() {
        // One red dye on an undyed piece: red's diffuse colour as is.
        assert_eq!(mix_dyes(None, &[14]), Some(0xB02E26));
        // Red and white: the average (212,150,146) scaled so its top channel is the mean top channel (176+255)/2.
        let c = mix_dyes(None, &[14, 0]).unwrap();
        let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        assert_eq!((r, g, b), (215, 152, 148));
        // No dyes: nothing to mix (the recipe passes).
        assert_eq!(mix_dyes(Some(0x123456), &[]), None);
        // An old colour mixes in as one more dye.
        assert_eq!(mix_dyes(Some(0xB02E26), &[14]), Some(0xB02E26));
    }

    #[test]
    fn banner_colors() {
        assert_eq!(banner_color("minecraft:light_blue_banner"), Some("light_blue"));
        assert_eq!(banner_color("minecraft:banner"), None);
        assert_eq!(banner_color("tconstruct:red_banner"), None);
    }

    #[test]
    fn index_lists() {
        assert_eq!(indices(&mod_api::serde_json::json!(1)), vec![1]);
        assert_eq!(indices(&mod_api::serde_json::json!([0, 2])), vec![0, 2]);
        assert!(indices(&Value::Null).is_empty());
    }

    #[test]
    fn trim_templates_read_as_ingredients() {
        assert_eq!(trim_template_json(&mod_api::serde_json::json!("minecraft:coast_armor_trim_smithing_template")), mod_api::serde_json::json!({"item": "minecraft:coast_armor_trim_smithing_template"}));
        assert_eq!(trim_template_json(&mod_api::serde_json::json!("#minecraft:trim_templates")), mod_api::serde_json::json!({"tag": "minecraft:trim_templates"}));
    }

    #[test]
    fn pattern_codes_round_trip() {
        let e = Extra { patterns: vec!["tconstruct:bowstring".into(), "tconstruct:pick_head".into(), "tconstruct:rod".into()], ..Extra::default() };
        let c = pattern_code(&e, "tconstruct:rod").unwrap();
        assert_eq!(c, RECYCLE_BASE + 2);
        assert_eq!(code_pattern(&e, c), Some("tconstruct:rod"));
        assert_eq!(code_pattern(&e, 5), None);
        assert!(pattern_code(&e, "tconstruct:nope").is_none());
    }
}
