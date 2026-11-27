//! Tinkers' crafting-grid recipes, as Sunrise crafting recipe kinds (`register_crafting_recipe_serializer`):
//! - `crafting_table_repair` (CraftingTableRepairKitRecipe): a damaged tool and one repair kit of a material it
//!   repairs with;
//! - `crafting_modifier_repair` (ModifierRepairCraftingRecipe): a tool with the modifier and its repair items (tasty
//!   and bacon), the items not needed given back;
//! - `crafting_overslime_modifier` (OverslimeCraftingTableRecipe): a tool and slime bottles fill its overslime.
//!
//! The kinds' callbacks get no host, so they read the tool data the last data load cached (`warm`, every tick on
//! both sides: the tool definitions, materials, modifiers, and the items of each recipe's ingredient JSON).

use super::data::*;
use super::modifier::{self as md, ToolMods};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::serde_json::{self, Value};
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub(crate) const KINDS: [&str; 3] = ["tconstruct:crafting_table_repair", "tconstruct:crafting_modifier_repair", "tconstruct:crafting_overslime_modifier"];

/// The ingredient JSON texts the decoded recipes name, and their items for the current data load.
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
type Resolved = (Key, HashMap<String, Arc<HashSet<String>>>);
static RESOLVED: Mutex<Option<Resolved>> = Mutex::new(None);

fn remember(json: &Value) -> String {
    let text = json.to_string();
    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if !p.contains(&text) {
        p.push(text.clone());
    }
    text
}

fn items_of(text: &str) -> Option<Arc<HashSet<String>>> {
    RESOLVED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.1.get(text).cloned()
}

/// Keeps what the grid recipes read current: the tool data's caches and the items of each ingredient.
pub(crate) fn warm(host: &dyn Host) {
    let key = recipes_key(host, &["minecraft:crafting"]);
    let _ = tooling(host);
    let _ = materials(host);
    let _ = md::registry(host);
    let _ = md::item_tags(host);
    let pending = PENDING.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut g = RESOLVED.lock().unwrap_or_else(|e| e.into_inner());
    let r = g.get_or_insert_with(|| (key.clone(), HashMap::new()));
    if r.0 != key {
        *r = (key, HashMap::new());
    }
    for p in pending {
        if r.1.contains_key(&p) {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&p) {
            r.1.insert(p, Arc::new(super::modrecipe::ing_items(host, &v)));
        }
    }
}

/// OverslimeCraftingTableRecipe.findTool: one tool, every other filled cell an item of the ingredient (at least one):
/// the tool's cell and how many items.
fn find_tool(cells: &[Option<ItemStack>], is_tool: impl Fn(&ItemStack) -> bool, items: &HashSet<String>) -> Option<(usize, i32)> {
    let (mut tool, mut found) = (None, 0);
    for (i, c) in cells.iter().enumerate() {
        let Some(s) = c else { continue };
        if is_tool(s) {
            if tool.is_some() {
                return None;
            }
            tool = Some(i);
        } else if items.contains(sid(s)) {
            found += 1;
        } else {
            return None;
        }
    }
    (found > 0).then_some(())?;
    Some((tool?, found))
}

/// OverslimeCraftingTableRecipe.getRemainingItems: an ingredient item beyond what `amount` needs comes back, `per`
/// each; a cell's crafting remainder (the bottle) replaces it.
fn remaining(cx: &dyn CraftingRemainders, cells: &[Option<ItemStack>], items: &HashSet<String>, mut amount: i32, per: i32) -> Vec<Option<ItemStack>> {
    let mut out = vec![None; cells.len()];
    for (i, c) in cells.iter().enumerate() {
        let Some(s) = c else { continue };
        if items.contains(sid(s)) {
            if amount <= 0 {
                out[i] = with_count(s, 1);
            }
            amount -= per;
        }
        if let Some(r) = cx.default_remainder(i as u32) {
            out[i] = Some(r);
        }
    }
    out
}

fn durability_tool(s: &ItemStack) -> bool {
    cached_tooling().is_some_and(|t| t.durability.contains(sid(s)))
}

/// ToolDamageUtil.repair on a copy: `amount` through the modifiers' repair factors (none left: nothing).
fn repaired(tool: &ItemStack, amount: f32) -> Option<ItemStack> {
    let tm = ToolMods::cached(tool)?;
    let amount = amount * md::repair_factor_with(&tm, tool);
    if amount <= 0.0 {
        return None;
    }
    let mut out = with_count(tool, 1)?;
    let damage = out.damage() as i32;
    set_tool_damage(&mut out, (damage - amount as i32).max(0));
    Some(out)
}

// ---- crafting_table_repair

/// CraftingTableRepairKitRecipe.getRelevantInputs: one repair kit and one tool, nothing else.
fn kit_and_tool(cells: &[Option<ItemStack>]) -> Option<(&ItemStack, &ItemStack)> {
    let (mut kit, mut tool) = (None, None);
    for s in cells.iter().flatten() {
        if sid(s) == "tconstruct:repair_kit" {
            if kit.is_some() {
                return None;
            }
            kit = Some(s);
        } else if durability_tool(s) {
            if tool.is_some() {
                return None;
            }
            tool = Some(s);
        } else {
            return None;
        }
    }
    Some((kit?, tool?))
}

/// The repair a kit gives: the tool's repair amount of the kit's material × the kit's 2 ÷ 3.
fn kit_repair(cells: &[Option<ItemStack>]) -> Option<(ItemStack, f32)> {
    let (kit, tool) = kit_and_tool(cells)?;
    let (tools, mats) = (cached_tooling()?, cached_materials()?);
    let material = part_material(&mats, kit)?;
    if !tool_initialized(tool) || (!tool_broken(tool) && tool.damage() == 0) {
        return None;
    }
    let amount = repair_amount_with(&tools, &mats, tool, &material.0);
    (amount > 0.0).then(|| (tool.clone(), amount * 2.0 / 3.0))
}

struct TableRepair;

impl CraftingRecipeKind for TableRepair {
    type Value = ();

    fn decode(&self, _json: &str) -> Result<(), String> {
        Ok(())
    }

    fn write(&self, _value: &()) -> Result<String, String> {
        Ok("{}".to_owned())
    }

    fn matches(&self, _cx: &dyn LoopContext, _value: &(), grid: CraftingGrid) -> bool {
        kit_repair(&grid.cells).is_some()
    }

    fn assemble(&self, _cx: &dyn LoopContext, _value: &(), grid: CraftingGrid) -> Option<ItemStack> {
        let (tool, amount) = kit_repair(&grid.cells)?;
        repaired(&tool, amount)
    }
}

// ---- crafting_modifier_repair

struct ModRepairValue {
    modifier: String,
    ingredient: String,
    amount: i32,
}

struct ModifierRepair;

impl ModifierRepair {
    /// matches: one tool (broken or damaged) with the modifier, the rest its repair items.
    fn found(value: &ModRepairValue, cells: &[Option<ItemStack>]) -> Option<(ItemStack, i32, Arc<HashSet<String>>)> {
        let items = items_of(&value.ingredient)?;
        let (t, found) = find_tool(cells, durability_tool, &items)?;
        let tool = cells[t].clone()?;
        ((tool_broken(&tool) || tool.damage() > 0) && md::modifier_level(&tool, &value.modifier) > 0).then_some((tool, found, items))
    }
}

impl CraftingRecipeKind for ModifierRepair {
    type Value = ModRepairValue;

    fn decode(&self, json: &str) -> Result<ModRepairValue, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Ok(ModRepairValue {
            modifier: md::pattern_tc(v["modifier"].as_str().ok_or("no modifier")?),
            ingredient: remember(&v["ingredient"]),
            amount: v["repair_amount"].as_i64().ok_or("no repair_amount")?.max(1) as i32,
        })
    }

    fn write(&self, value: &ModRepairValue) -> Result<String, String> {
        let ing: Value = serde_json::from_str(&value.ingredient).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({ "modifier": value.modifier, "ingredient": ing, "repair_amount": value.amount }).to_string())
    }

    fn matches(&self, _cx: &dyn LoopContext, value: &ModRepairValue, grid: CraftingGrid) -> bool {
        Self::found(value, &grid.cells).is_some()
    }

    fn assemble(&self, _cx: &dyn LoopContext, value: &ModRepairValue, grid: CraftingGrid) -> Option<ItemStack> {
        let (tool, found, _) = Self::found(value, &grid.cells)?;
        repaired(&tool, (found * value.amount * md::modifier_level(&tool, &value.modifier)) as f32)
    }

    fn remaining_items(&self, cx: &dyn CraftingRemainders, value: &ModRepairValue, grid: CraftingGrid) -> Option<Vec<Option<ItemStack>>> {
        let (tool, _, items) = Self::found(value, &grid.cells)?;
        let per = md::modifier_level(&tool, &value.modifier) * value.amount;
        Some(remaining(cx, &grid.cells, &items, tool.damage() as i32, per))
    }
}

// ---- crafting_overslime_modifier

struct OverslimeValue {
    tools: Option<String>,
    ingredient: String,
    restore: i32,
}

struct Overslime;

impl Overslime {
    fn found(value: &OverslimeValue, cells: &[Option<ItemStack>]) -> Option<(ItemStack, i32, Arc<HashSet<String>>)> {
        let items = items_of(&value.ingredient)?;
        let tools = match &value.tools {
            Some(t) => Some(items_of(t)?),
            None => None,
        };
        let is_tool = |s: &ItemStack| match &tools {
            Some(t) => t.contains(sid(s)),
            None => durability_tool(s),
        };
        let (t, found) = find_tool(cells, is_tool, &items)?;
        let tool = cells[t].clone()?;
        let (pool, cap) = md::overslime(&tool);
        (md::modifier_level(&tool, "tconstruct:overslime") <= 0 || pool < cap).then_some((tool, found, items))
    }
}

impl CraftingRecipeKind for Overslime {
    type Value = OverslimeValue;

    fn decode(&self, json: &str) -> Result<OverslimeValue, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Ok(OverslimeValue {
            tools: (!v["tools"].is_null()).then(|| remember(&v["tools"])),
            ingredient: remember(&v["ingredient"]),
            restore: v["restore_amount"].as_i64().ok_or("no restore_amount")?.max(1) as i32,
        })
    }

    fn write(&self, value: &OverslimeValue) -> Result<String, String> {
        let ing: Value = serde_json::from_str(&value.ingredient).map_err(|e| e.to_string())?;
        let mut o = serde_json::json!({ "ingredient": ing, "restore_amount": value.restore });
        if let Some(t) = &value.tools {
            o["tools"] = serde_json::from_str(t).map_err(|e| e.to_string())?;
        }
        Ok(o.to_string())
    }

    fn matches(&self, _cx: &dyn LoopContext, value: &OverslimeValue, grid: CraftingGrid) -> bool {
        Self::found(value, &grid.cells).is_some()
    }

    fn assemble(&self, _cx: &dyn LoopContext, value: &OverslimeValue, grid: CraftingGrid) -> Option<ItemStack> {
        let (tool, found, _) = Self::found(value, &grid.cells)?;
        let mut out = with_count(&tool, 1)?;
        md::add_overslime(&mut out, found * value.restore);
        Some(out)
    }

    fn remaining_items(&self, cx: &dyn CraftingRemainders, value: &OverslimeValue, grid: CraftingGrid) -> Option<Vec<Option<ItemStack>>> {
        let (tool, _, items) = Self::found(value, &grid.cells)?;
        let (pool, cap) = md::overslime(&tool);
        let per = value.restore * (1 + md::modifier_level(&tool, "tconstruct:overworked"));
        Some(remaining(cx, &grid.cells, &items, cap - pool, per))
    }
}

/// Registers the three kinds (each also its recipe type's serializer, so `RECIPE_TYPES` skips them).
pub(crate) fn register(r: &mut dyn Registrar) {
    r.register_crafting_recipe_serializer(KINDS[0], TableRepair);
    r.register_crafting_recipe_serializer(KINDS[1], ModifierRepair);
    r.register_crafting_recipe_serializer(KINDS[2], Overslime);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_and_write_round_trip() {
        let v = ModifierRepair.decode(r#"{"ingredient":{"item":"tconstruct:bacon"},"modifier":"tconstruct:tasty","repair_amount":25}"#).unwrap();
        assert_eq!((v.modifier.as_str(), v.amount), ("tconstruct:tasty", 25));
        let back: Value = serde_json::from_str(&ModifierRepair.write(&v).unwrap()).unwrap();
        assert_eq!(back["ingredient"]["item"], "tconstruct:bacon");
        let o = Overslime.decode(r#"{"ingredient":{"item":"tconstruct:earth_slime_bottle"},"restore_amount":20,"tools":{"tag":"tconstruct:modifiable/durability"}}"#).unwrap();
        assert_eq!(o.restore, 20);
        assert!(o.tools.is_some());
        assert!(PENDING.lock().unwrap().iter().any(|p| p.contains("earth_slime_bottle")));
        assert!(Overslime.decode(r#"{"ingredient":{"item":"x:y"}}"#).is_err());
    }

    #[test]
    fn no_items_no_match() {
        assert!(find_tool(&[None, None], |_| true, &HashSet::new()).is_none());
    }
}
