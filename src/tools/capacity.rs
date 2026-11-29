//! Capacity bars (CapacityBarHook): a pool kept in the tool's persistent data under the modifier's id, as overslime's.
//!
//! - CapacityBarModule: the pool's capacity, `capacity` (by level) x the `multiplier` stat's multiplier.
//! - DurabilityShieldModule: the pool is spent before durability, `cost` a point; the durability bar shows it in
//!   `color` while there is some (stoneshield, frostshield, barkskin; overslime's own is `0x00A0FF`).
//! - The sources (CapacitySourceModule.apply: a grant of 0 empties the bar, above 0 adds, below 0 removes; `owner`
//!   names another modifier's bar, overslime's adding through overworked): LootToCapacityModule (drops consumed into
//!   it), MeleeCapacityModule (a hit), MiningCapacityModule (a block), LaunchCapacityModule (a shot).

use super::modifier::{self as md, ModModule, Modifier, ToolMods, ST_OVERSLIME};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// The capacity of `id`'s bar on the tool (overslime's is its stat).
pub(crate) fn capacity(tm: &ToolMods, stack: &ItemStack, id: &str) -> i32 {
    if id == ST_OVERSLIME {
        return md::overslime(stack).1;
    }
    for (name, m, _, l) in tm.named() {
        if name != id {
            continue;
        }
        for module in &m.modules {
            if let ModModule::CapacityBar { capacity, multiplier } = module {
                let mult = multiplier.as_deref().map_or(1.0, |s| md::tool_multiplier(stack, s));
                return ((capacity.at(l) as i32) as f32 * mult) as i32;
            }
        }
    }
    0
}

pub(crate) fn amount(stack: &ItemStack, id: &str) -> i32 {
    md::persistent_int(stack, id)
}

/// PersistentDataCapacityBar.setAmount: at most the capacity; 0 or less removes it.
pub(crate) fn set_amount(tm: &ToolMods, stack: &mut ItemStack, id: &str, value: i32) {
    let cap = capacity(tm, stack, id);
    md::set_persistent_int(stack, id, value.min(cap).max(0));
}

/// CapacitySourceModule.apply on `id`'s bar: `harvested` x `grant` (0 empties it). Overslime adds through
/// overworked (OverslimeModule.addAmount).
pub(crate) fn apply(tm: &ToolMods, stack: &mut ItemStack, id: &str, harvested: i32, grant: i32) {
    let now = amount(stack, id);
    match grant {
        0 => set_amount(tm, stack, id, 0),
        g if g > 0 && id == ST_OVERSLIME => md::add_overslime(stack, harvested * g),
        g => set_amount(tm, stack, id, now.saturating_add(harvested * g)),
    }
}

/// DurabilityShieldModule.onDamageTool for modifier `id` (its own bar): each point of `amount` costs `cost` of the
/// shield; what it can't pay goes on, with the remainder's chance of one more point paid.
pub(crate) fn shield_damage(tm: &ToolMods, stack: &mut ItemStack, id: &str, m: &Modifier, l: f32, mut amount: i32) -> i32 {
    for module in &m.modules {
        let ModModule::DurabilityShield { cost, .. } = module else { continue };
        let cost = (cost.at(l) as i32).max(0);
        let shield = self::amount(stack, id);
        if shield <= 0 || cost <= 0 {
            continue;
        }
        let can = shield / cost;
        if can >= amount {
            set_amount(tm, stack, id, shield - amount * cost);
            return 0;
        }
        amount -= can;
        let rest = shield % cost;
        if cost > 1 && rest > 0 && rest as f32 > md::rand_f32() * cost as f32 {
            amount -= 1;
        }
        set_amount(tm, stack, id, 0);
    }
    amount
}


/// The durability bar (DurabilityDisplayModifierHook.getDurabilityWidth / RGB): the first modifier with a shield
/// that holds some, in modifier order; else none (the game's own bar).
pub(crate) fn bar(host: &dyn Host, stack: &ItemStack) -> Option<(i32, u32)> {
    if !tool_initialized(stack) || tool_broken(stack) {
        return None;
    }
    let tm = ToolMods::of(host, stack);
    for (id, m, _, _) in tm.named() {
        let color = if m.code == md::Code::Overslime {
            Some(0x00A0FF)
        } else {
            m.modules.iter().find_map(|x| match x {
                ModModule::DurabilityShield { color, .. } => Some(*color),
                _ => None,
            })
        };
        let Some(color) = color else { continue };
        let have = amount(stack, &id);
        if have <= 0 {
            continue;
        }
        let cap = capacity(&tm, stack, &id).max(1);
        let width = if have >= cap { 13 } else { 1 + 13 * (have - 1) / cap };
        return Some((width, color));
    }
    None
}

/// The capacity grants of one kind (`which`: melee, mining or launch) for the tool: (bar id, grant).
fn grants(tm: &ToolMods, stack: &ItemStack, which: u8, before: bool) -> Vec<(String, i32)> {
    let mut out = Vec::new();
    for (id, m, level, l) in tm.named() {
        for module in &m.modules {
            let (grant, owner, cond, b) = match (which, module) {
                (0, ModModule::MeleeCapacity { grant, before, owner, cond }) => (grant, owner, cond, *before),
                (1, ModModule::MiningCapacity { grant, before, owner, cond }) => (grant, owner, cond, *before),
                (2, ModModule::LaunchCapacity { grant, owner, cond }) => (grant, owner, cond, false),
                _ => continue,
            };
            if b != before || !cond.matches(&tm.reg, &tm.view(sid(stack)), level) {
                continue;
            }
            let bar = owner.clone().unwrap_or_else(|| id.clone());
            if bar == id || tm.mods.iter().any(|(n, _)| *n == bar) {
                out.push((bar, grant.at(l) as i32));
            }
        }
    }
    out
}

/// The tool in `hand` after one of its capacity grants (`which`: 0 a melee hit, 1 a mined block, 2 a shot), or
/// None when nothing changed.
pub(crate) fn after(host: &mut dyn ServerHost, living: LivingRef, hand: Hand, which: u8, before: bool, count: i32) {
    let Some(stack) = living.hand_item(&*host, hand) else { return };
    let tm = ToolMods::of(&*host, &stack);
    let list = grants(&tm, &stack, which, before);
    let pending = if which == 1 && !before { living.entity().uuid(host).map(take_loot).unwrap_or_default() } else { Vec::new() };
    if list.is_empty() && pending.is_empty() {
        return;
    }
    let mut out = stack.clone();
    for (bar, grant) in list {
        apply(&tm, &mut out, &bar, count, grant);
    }
    for (bar, add) in pending {
        apply(&tm, &mut out, &bar, add, 1);
    }
    if out != stack {
        let _ = living.set_hand_item(host, hand, Some(out));
    }
}

/// Shield points the last drops gave, by breaker, for its tool's bars (written once the break is done).
static LOOT: Mutex<Option<HashMap<u128, Vec<(String, i32)>>>> = Mutex::new(None);

fn take_loot(breaker: u128) -> Vec<(String, i32)> {
    LOOT.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&breaker)).unwrap_or_default()
}

/// LootToCapacityModule.processLoot on a block's drops: each matching drop item is consumed at the chance (all of it
/// at 100%), `amount` shield points each, noted for the breaker's tool.
pub(crate) fn loot(event: &mut BlockDropsEvent<'_>) {
    let Some(tool) = event.tool.as_ref().and_then(|t| t.project()) else { return };
    // The debug log's trail for stoneshield's tools (while this is checked in game).
    if md::entries_of(&tool, C_MODIFIERS).iter().any(|e| e.id == "tconstruct:stoneshield") {
        tlog(&format!("loot to capacity: tool {} breaker {:?} drops {}", sid(&tool), event.breaker, event.drops.len()));
    }
    let Some(breaker) = event.breaker else { return };
    if !tool_initialized(&tool) || tool_broken(&tool) {
        return;
    }
    let Some(tm) = ToolMods::cached(&tool) else {
        tlog("loot to capacity: no cached modifiers");
        return;
    };
    let mut gained: Vec<(String, i32)> = Vec::new();
    for (id, m, level, l) in tm.named() {
        for module in &m.modules {
            let ModModule::LootToCapacity { consume, amount, chance, owner, cond } = module else { continue };
            if !cond.matches(&tm.reg, &tm.view(sid(&tool)), level) {
                continue;
            }
            let chance = chance.at(l);
            tlog(&format!("loot to capacity: {id} consumes {consume} at {chance}"));
            let mut added = 0;
            // Backwards, so a drop used up can be removed in place.
            for i in (0..event.drops.len()).rev() {
                let Some(s) = event.drops.get(i).and_then(|d| d.stack()).and_then(|v| v.project()) else { continue };
                let item = key_id(s.item());
                let hit = match consume.strip_prefix('#') {
                    Some(tag) => tm.tags.has(tag, item),
                    None => consume == item,
                };
                if !hit {
                    tlog(&format!("loot to capacity: {item} not in {consume}"));
                    continue;
                }
                let have = s.count() as i32;
                let took = if chance >= 1.0 { have } else { (0..have).filter(|_| md::rand_f32() < chance).count() as i32 };
                if took <= 0 {
                    continue;
                }
                added += took;
                if took >= have {
                    event.drops.remove(i);
                } else if let (Some(mut d), Some(rest)) = (event.drops.get_mut(i), with_count(&s, (have - took) as u32)) {
                    let _ = d.set_stack(rest);
                }
            }
            if added > 0 {
                gained.push((owner.clone().unwrap_or_else(|| id.clone()), added * amount));
            }
        }
    }
    if !gained.is_empty() {
        tlog(&format!("loot to capacity: {gained:?}"));
        LOOT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().entry(breaker).or_default().extend(gained);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stoneshield_modules_parse() {
        let v = mod_api::serde_json::json!({"type": "tconstruct:loot_to_capacity", "amount": 3, "chance": {"each_level": 0.2}, "consume": {"tag": "tconstruct:stoneshields"}});
        let ModModule::LootToCapacity { consume, amount, chance, owner, .. } = md::parse_module_for_test(&v) else { panic!("not loot_to_capacity") };
        assert_eq!((consume.as_str(), amount, owner), ("#tconstruct:stoneshields", 3, None));
        assert!((chance.at(1.0) - 0.2).abs() < 1e-6);
        let v = mod_api::serde_json::json!({"type": "tconstruct:capacity_bar", "each_level": 100, "multiplier": "tconstruct:durability"});
        let ModModule::CapacityBar { capacity, multiplier } = md::parse_module_for_test(&v) else { panic!("not capacity_bar") };
        assert_eq!((capacity.at(1.0), multiplier.as_deref()), (100.0, Some("tconstruct:durability")));
        let v = mod_api::serde_json::json!({"type": "tconstruct:durability_shield", "color": "7F7F7F"});
        let ModModule::DurabilityShield { cost, color } = md::parse_module_for_test(&v) else { panic!("not durability_shield") };
        assert_eq!((cost.at(1.0), color), (1.0, 0x7F7F7F));
    }
}
