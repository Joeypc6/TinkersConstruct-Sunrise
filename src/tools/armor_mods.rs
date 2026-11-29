//! The armor abilities (audit 2.3: armor protection, walkers, counters, misc., keys and zoom): the modifier modules
//! of `LM/modules/armor/**` and `tools/modules/**` that act from worn armor.
//! - Protection extras (ProtectionModule's kin, ToolEvents.livingHurt/livingDamage): depth and flame barrier
//!   protection (summed with the other protection), recurrent protection and `adjust_damage` (ModifyDamageModifierHook
//!   at the damage, `living_damage_pre`), effect immunity (`mob_effect_applicable`, and a too-weak instance dropped in
//!   the tick), `block_damage` (DamageBlockModifierHook: the hit cancelled).
//! - Walkers (ArmorWalkRadiusModule.onWalk, ToolEvents.livingWalk): the boots act when the wearer moves to another
//!   block on the ground: flamewake, glowing, snowdrift, frost walker (`replace_fluid`), pathing and tilling,
//!   lightspeed's speed.
//! - Counters (OnAttackedModifierHook): `counter_mob_effect`, `fiery_counter`, `freezing_counter`,
//!   `knockback_counter`, enderclearance; MODIFY_HURT's enderdodging (`teleport_dodge`) and `restore_lost_health`;
//!   the attacker's `armor_attack_mob_effect` (DamageDealtModifierHook).
//! - The hit's host only reads, so what a hit does to the world (effects, fire, freezing, knockback, teleports, wear)
//!   is queued for the wearer's next tick.
//! - Equipment changes (EquipmentChangeModifierHook, `living_equipment_change`): `update_health`,
//!   `damage_on_unequip`, `clear_effect_on_unequip`, `reduce_effect_on_unequip`.
//! - Loot: `armor_looting` (`enchanted_entity_loot`), `armor_harvest_enchantment` (`enchanted_block_loot`).
//! - `max_armor_attribute`: the highest level worn gives the wearer the attribute (a transient modifier).
//! - Client: `fov` (farsighted, nearsighted), the helmet's zoom while its key is held and the scope while drawing
//!   (`compute_fov_modifier`, ModifierClientEvents.handleZoom).

use super::armor::{DamagePred, HitCx};
use super::combat::EntPred;
use super::modifier::{self as md, Cond, Fallback, Formula, Lv, ModModule, Modifier, RandomLv, ToolMods};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::serde_json::{self, Value};
use mod_api::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

// ---- The modules

#[derive(Clone, Debug)]
pub(crate) struct Replacement {
    block: String,
    target: String,
    props: Vec<(String, String)>,
    min: i32,
    max: i32,
}

#[derive(Clone, Debug)]
pub(crate) enum Walk {
    /// FireWalkerModule (flamewake): fire where it can be placed.
    Fire,
    /// GlowWalkerModule (glowing): a glow in dark air, then stop.
    Glow { min_light: i32, damage: i32 },
    /// CoverGroundWalkerModule (snowdrift): `block` in air where it survives.
    Cover { block: String },
    /// ReplaceBlockWalkerModule (frost walker): the block under air turns.
    Replace(Vec<Replacement>),
    /// ToolActionWalkerTransformModule (pathing, tilling): the block under replaceable plants turns.
    Action { action: String, sound: String },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Holder {
    Any,
    FullHealth,
    /// `tconstruct:variable_range` on an attribute (dragonheart: max health from 2).
    Range { min: f32, max: f32 },
}

#[derive(Clone, Debug)]
pub(crate) enum ArmorModule {
    DepthProtection { source: DamagePred, entity: EntPred, baseline: f32, range: f32, amount: Lv, cond: Cond },
    Recurrent { duration: Lv, percent: Lv, cond: Cond },
    Adjust { formula: Formula, source: DamagePred, holder: Holder, holder_attr: String, cond: Cond },
    /// DamageToCapacityModule (frostshield): matching damage fills the bar (`owner`'s, else the modifier's),
    /// `multiplier` a point (rounded up), taken off the damage with `reduce_damage`.
    DamageToCapacity { source: DamagePred, multiplier: Lv, reduce: bool, owner: Option<String>, cond: Cond },
    /// OvershieldModule: protection from the overslime it spends (`consumed` at most a hit).
    Overshield { protection: Lv, consumed: Lv },
    Immunity { effect: String, max: Option<Lv>, cond: Cond },
    FlameBarrier { amount: Lv },
    BlockDamage { source: DamagePred, cond: Cond },
    Walk { walk: Walk, radius: Lv, cond: Cond },
    Lightspeed { attribute: String, op: AttributeOperation, per_level: f32, min_light: i32, damage_chance: f32 },
    CounterEffect { effect: String, level: RandomLv, time: RandomLv, chance: Lv, durability: i32, target_self: bool, source: DamagePred, direct: Option<bool>, cond: Cond },
    /// FieryCounterModule (`freezing`: FreezingCounterModule).
    Counter { freezing: bool, chance: Lv, constant: Lv, random: Lv, durability: i32, cond: Cond },
    KnockbackCounter { chance: Lv, flat: Lv, random: Lv, durability: i32, cond: Cond },
    TeleportDodge { chance: Lv, cooldown: Lv, source: DamagePred, cond: Cond },
    Enderclearance { chance: Lv, diameter: Lv, chances: Lv },
    RestoreHealth { chance: Lv, percent: Lv, effect_level: Lv, durability: Lv, cond: Cond },
    AttackEffect { source: DamagePred, effect: String, level: RandomLv, time: RandomLv },
    Looting { level: Lv, cond: Cond },
    Harvest { name: String, level: Lv, cond: Cond },
    MaxAttribute { attribute: String, op: AttributeOperation, value: Lv, allow_broken: bool },
    UpdateHealth { bonus: Lv, slots: Vec<String> },
    DamageOnUnequip { damage: f32, damage_type: String },
    ClearOnUnequip { effect: String },
    ReduceOnUnequip { category: EffectCategory, percent: Lv },
    Fov { increase: bool, value: Lv },
    Zoom { scope: bool },
    /// ArmorLevelModule: the worn levels summed under a key (`tconstruct:magnet`: MagneticEffect.applyMagnet).
    ArmorLevel { key: String },
}

fn f(v: &Value, k: &str, d: f32) -> f32 {
    v[k].as_f64().map_or(d, |x| x as f32)
}

fn int(v: &Value, k: &str, d: i32) -> i32 {
    v[k].as_i64().map_or(d, |x| x as i32)
}

fn op(v: &Value) -> AttributeOperation {
    match v["operation"].as_str().unwrap_or("addition") {
        "multiply_base" => AttributeOperation::AddMultipliedBase,
        "multiply_total" => AttributeOperation::AddMultipliedTotal,
        _ => AttributeOperation::AddValue,
    }
}

/// `mantle:block_properties` (or a plain block id) as the replaced block.
fn replacement(v: &Value) -> Replacement {
    let t = &v["target"];
    let (min, max) = md::int_range(&v["level"], 1, 32767);
    Replacement {
        block: md::pattern_mc(v["block"].as_str().unwrap_or("")),
        target: md::pattern_mc(t["block"].as_str().or_else(|| t.as_str()).unwrap_or("")),
        props: t["properties"].as_object().into_iter().flatten().map(|(k, x)| (k.clone(), x.as_str().map_or_else(|| x.to_string(), str::to_owned))).collect(),
        min,
        max,
    }
}

/// The module types this file handles (`kind` without `tconstruct:`); None for the rest.
pub(crate) fn parse(kind: &str, v: &Value) -> Option<ArmorModule> {
    let cond = || Cond::parse(v);
    let source = |k: &str| DamagePred::parse(&v[k]);
    let durability = |d: i32| int(v, "durability_usage", d);
    Some(match kind {
        "depth_protection" => ArmorModule::DepthProtection {
            source: source("damage_source"),
            entity: EntPred::parse(&v["wearing_entity"]),
            baseline: f(v, "baseline_height", 64.0),
            range: f(v, "neutral_range", 32.0),
            amount: Lv::parse(v),
            cond: cond(),
        },
        "damage_to_capacity" => ArmorModule::DamageToCapacity {
            source: source("source"),
            multiplier: Lv::parse(&v["multiplier"]),
            reduce: v["reduce_damage"].as_bool().unwrap_or(false),
            owner: v["owner"].as_str().map(md::pattern_tc),
            cond: cond(),
        },
        "overshield" => ArmorModule::Overshield { protection: Lv::parse(&v["protection"]), consumed: Lv::parse(&v["consumed"]) },
        "recurrent_protection" => ArmorModule::Recurrent { duration: Lv::int(&v["duration"]), percent: Lv::parse(&v["percent"]), cond: cond() },
        "adjust_damage" => ArmorModule::Adjust {
            formula: Formula::parse(v, &["level", "protection"], Fallback::Add),
            source: source("damage_source"),
            holder: match v["holder"]["type"].as_str().or_else(|| v["holder"].as_str()).unwrap_or("") {
                "tconstruct:full_health" => Holder::FullHealth,
                "tconstruct:variable_range" => Holder::Range { min: f(&v["holder"], "min", f32::MIN), max: f(&v["holder"], "max", f32::MAX) },
                _ => Holder::Any,
            },
            holder_attr: super::combat::attribute_id(v["holder"]["variable"]["attribute"].as_str().unwrap_or("")).unwrap_or_default(),
            cond: cond(),
        },
        "effect_immunity" => ArmorModule::Immunity { effect: md::pattern_mc(v["effect"].as_str().unwrap_or("")), max: v.get("max_level").map(Lv::int), cond: cond() },
        "flame_barrier" => ArmorModule::FlameBarrier { amount: Lv::parse(v) },
        "block_damage" => ArmorModule::BlockDamage { source: source("damage_source"), cond: cond() },
        "fire_walker" => ArmorModule::Walk { walk: Walk::Fire, radius: Lv::parse(&v["radius"]), cond: cond() },
        "glow_walker" => ArmorModule::Walk { walk: Walk::Glow { min_light: int(v, "min_light", 0), damage: int(v, "tool_damage", 0) }, radius: Lv::parse(&v["radius"]), cond: cond() },
        "cover_ground" => ArmorModule::Walk { walk: Walk::Cover { block: md::pattern_mc(v["block"].as_str().unwrap_or("")) }, radius: Lv::parse(&v["radius"]), cond: cond() },
        "replace_fluid" => ArmorModule::Walk { walk: Walk::Replace(v["replace"].as_array().into_iter().flatten().map(replacement).collect()), radius: Lv::parse(&v["radius"]), cond: cond() },
        "tool_action_walk_transform" => ArmorModule::Walk {
            walk: Walk::Action { action: v["tool_action"].as_str().unwrap_or("").to_owned(), sound: md::pattern_mc(v["sound"].as_str().unwrap_or("")) },
            radius: Lv::parse(&v["radius"]),
            cond: cond(),
        },
        "lightspeed_attribute" => ArmorModule::Lightspeed {
            attribute: super::combat::attribute_id(v["attribute"].as_str().unwrap_or(""))?,
            op: op(v),
            per_level: f(v, "per_level", 0.0),
            min_light: int(v, "min_light", 0),
            damage_chance: f(v, "damage_chance", 0.0),
        },
        "counter_mob_effect" => ArmorModule::CounterEffect {
            effect: md::pattern_mc(v["effect"].as_str().unwrap_or("")),
            level: RandomLv::parse(&v["level"]),
            time: RandomLv::parse(&v["time"]),
            chance: if v.get("chance").is_some() { Lv::parse(&v["chance"]) } else { Lv::parse(&serde_json::json!({ "each_level": 0.15 })) },
            durability: durability(1),
            target_self: v["target_self"].as_bool().unwrap_or(false),
            source: source("damage_source"),
            direct: match v["direct_damage"].as_str().unwrap_or("if_true") {
                "always" | "any" => None,
                "if_false" | "false" => Some(false),
                _ => Some(true),
            },
            cond: cond(),
        },
        "fiery_counter" | "freezing_counter" => ArmorModule::Counter {
            freezing: kind == "freezing_counter",
            chance: Lv::parse(&v["chance"]),
            constant: Lv::parse(&v["constant_seconds"]),
            random: Lv::parse(&v["random_seconds"]),
            durability: durability(0),
            cond: cond(),
        },
        "knockback_counter" => ArmorModule::KnockbackCounter {
            chance: Lv::parse(&v["chance"]),
            flat: Lv::parse(&v["flat_knockback"]),
            random: Lv::parse(&v["random_knockback"]),
            durability: durability(0),
            cond: cond(),
        },
        "teleport_dodge" => ArmorModule::TeleportDodge { chance: Lv::parse(&v["chance"]), cooldown: Lv::int(&v["cooldown"]), source: source("damage_source"), cond: cond() },
        "enderclearance" => ArmorModule::Enderclearance {
            chance: Lv::parse(&v["chance"]),
            diameter: if v.get("diameter").is_some() { Lv::int(&v["diameter"]) } else { Lv::parse(&serde_json::json!({ "flat": 16 })) },
            chances: if v.get("teleport_chances").is_some() { Lv::int(&v["teleport_chances"]) } else { Lv::parse(&serde_json::json!({ "flat": 16 })) },
        },
        "restore_lost_health" => ArmorModule::RestoreHealth {
            chance: Lv::parse(&v["chance"]),
            percent: Lv::parse(&v["percentage"]),
            effect_level: Lv::int(&v["effect_level"]),
            durability: Lv::int(&v["durability_usage"]),
            cond: cond(),
        },
        "armor_attack_mob_effect" => ArmorModule::AttackEffect {
            source: source("damage_source"),
            effect: md::pattern_mc(v["effect"].as_str().unwrap_or("")),
            level: RandomLv::parse(&v["level"]),
            time: RandomLv::parse(&v["time"]),
        },
        "armor_looting" => ArmorModule::Looting { level: Lv::int(&v["level"]), cond: cond() },
        "armor_harvest_enchantment" => ArmorModule::Harvest { name: md::pattern_mc(v["name"].as_str().unwrap_or("")), level: Lv::int(&v["level"]), cond: cond() },
        "max_armor_attribute" => ArmorModule::MaxAttribute {
            attribute: super::combat::attribute_id(v["attribute"].as_str().unwrap_or(""))?,
            op: op(v),
            value: Lv::parse(v),
            allow_broken: v["allow_broken"].as_bool().unwrap_or(false),
        },
        "update_health" => ArmorModule::UpdateHealth {
            bonus: Lv::parse(&v["bonus"]),
            slots: v["slots"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
        },
        "damage_on_unequip" => ArmorModule::DamageOnUnequip { damage: f(v, "damage", 0.0), damage_type: md::pattern_mc(v["damage_type"].as_str().unwrap_or("")) },
        "clear_effect_on_unequip" => ArmorModule::ClearOnUnequip { effect: md::pattern_mc(v["effect"].as_str().unwrap_or("")) },
        "reduce_effect_on_unequip" => ArmorModule::ReduceOnUnequip {
            category: match v["category"].as_str().unwrap_or("beneficial") {
                "harmful" => EffectCategory::Harmful,
                "neutral" => EffectCategory::Neutral,
                _ => EffectCategory::Beneficial,
            },
            percent: Lv::parse(&v["percent"]),
        },
        "fov" => ArmorModule::Fov { increase: v["action"].as_str() == Some("increase"), value: Lv::parse(v) },
        "zoom" => ArmorModule::Zoom { scope: v["style"].as_str() == Some("scope") },
        "armor_level" => ArmorModule::ArmorLevel { key: md::pattern_tc(v["key"].as_str().unwrap_or("")) },
        _ => return None,
    })
}

// ---- Pure pieces (unit tested)

/// DepthProtectionModule.getBonusMultiplier: up to 2 below the baseline, down to -1 above the neutral range.
pub(crate) fn depth_multiplier(y: f32, baseline: f32, range: f32) -> f32 {
    if y < baseline {
        ((baseline - y) / baseline).min(2.0)
    } else if y > baseline + range {
        ((baseline + range - y) / baseline).max(-1.0)
    } else {
        0.0
    }
}

/// ConductingModifier.bonusScale: the fire left (full from 200 ticks), halved with fire resistance.
pub(crate) fn fire_scale(fire_ticks: i32, fire_resistant: bool) -> f32 {
    if fire_ticks <= 0 {
        return 0.0;
    }
    let s = if fire_ticks < 200 { fire_ticks as f32 / 200.0 } else { 1.0 };
    if fire_resistant { s / 2.0 } else { s }
}

/// LevelingValue.applyRandom: the flat part plus a random share of the random part.
fn apply_random(level: f32, flat: &Lv, random: &Lv, r: f32) -> f32 {
    let rv = random.at(level);
    let extra = if rv > 0.0 { rv * r } else { 0.0 };
    extra + flat.at(level)
}

/// CounterModule.checkChance.
fn check_chance(chance: f32) -> bool {
    chance > 0.0 && (chance >= 1.0 || md::rand_f32() < chance)
}

/// FovModule.FovAction.
pub(crate) fn fov_factor(increase: bool, v: f32) -> f32 {
    if increase { 1.0 + v } else { 1.0 / (1.0 + v) }
}

/// The scope's zoom while drawing (ZoomModule SCOPE.onUsingTick): down to 0.4 at full draw.
pub(crate) fn scope_zoom(used: i32, drawtime: f32) -> f32 {
    let d = if drawtime <= 0.0 { 20.0 } else { drawtime };
    1.0 - 0.6 * (used as f32 / d).min(1.0)
}

/// UpdateHealthModule.updateHealth: the health moved by `bonus`, at most the maximum; a loss hurts.
pub(crate) enum HealthChange {
    Set(f32),
    Hurt(f32),
    None,
}

pub(crate) fn health_change(health: f32, max: f32, bonus: f32) -> HealthChange {
    let new = health + bonus;
    if new > max {
        HealthChange::Set(max)
    } else if bonus > 0.0 {
        HealthChange::Set(new)
    } else if bonus < 0.0 {
        HealthChange::Hurt(-bonus)
    } else {
        HealthChange::None
    }
}

/// ReduceEffectOnUnequipModule: what's left of an effect's time.
pub(crate) fn reduced_duration(duration: i32, percent: f32) -> i32 {
    ((duration as f32 * (1.0 - percent)) as i32).max(0)
}

// ---- What a wearer wears, noted in the tick

/// One worn module: its modifier (the module at `index`), levels, slot and the piece.
#[derive(Clone)]
pub(crate) struct Entry {
    id: String,
    m: Arc<Modifier>,
    index: usize,
    level: i32,
    eff: f32,
    slot: EquipmentSlot,
    stack: ItemStack,
}

/// The tool's modifiers with their ids: (id, modifier, level, effective level).
pub(crate) fn with_ids(tm: &ToolMods) -> Vec<(String, Arc<Modifier>, i32, f32)> {
    tm.mods.iter().zip(&tm.effective).filter_map(|((id, l), e)| Some((id.clone(), tm.reg.get(id)?.clone(), *l, *e))).collect()
}

impl Entry {
    fn module(&self) -> Option<&ArmorModule> {
        match self.m.modules.get(self.index)? {
            ModModule::Armor(a) => Some(a),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Extra {
    pub entries: Vec<Entry>,
    /// The protection modules that read the attacker: (source, attacker, formula, level, protection so far, piece).
    pub deferred: Vec<(DamagePred, EntPred, Formula, f32, ItemStack)>,
    /// Attacker flags are needed at the hit (`FLAGS`).
    pub needs_flags: bool,
    /// The effects the wearer is immune to and up to which level (EffectImmunityModule's multiset).
    pub immunity: HashMap<String, i32>,
    pub looting: u32,
    pub harvest: HashMap<String, u32>,
    /// Worn edible pieces: (slot, `edible_counter_chance`).
    pub edible: Vec<(EquipmentSlot, f32)>,
}

/// ProtectionModule's tick-time part for a module that reads the attacker: kept for the hit.
pub(crate) fn defer(extra: &mut Extra, source: &DamagePred, attacker: &EntPred, formula: &Formula, level: f32, stack: &ItemStack) {
    extra.needs_flags |= !matches!(attacker, EntPred::Any) || source.reads_attacker();
    extra.deferred.push((source.clone(), attacker.clone(), formula.clone(), level, stack.clone()));
}

/// A worn module (not broken: the caller skips broken pieces), noted with what the tick reads now; returns the
/// protection it adds now (depth, flame barrier), if any.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note(
    host: &dyn Host,
    extra: &mut Extra,
    tm: &ToolMods,
    id: &str,
    m: &Arc<Modifier>,
    index: usize,
    level: i32,
    eff: f32,
    slot: EquipmentSlot,
    stack: &ItemStack,
    living: LivingRef,
    kind: &str,
) -> Option<(DamagePred, f32)> {
    let ModModule::Armor(a) = &m.modules[index] else { return None };
    let view = tm.view(sid(stack));
    let entity = living.entity();
    let ok = |c: &Cond| c.matches(&tm.reg, &view, level);
    let mut out = None;
    match &**a {
        ArmorModule::DepthProtection { source, entity: who, baseline, range, amount, cond } => {
            if ok(cond) && who.matches(host, entity, kind) {
                let y = entity.position(host).map_or(*baseline as f64, |p| p[1]) as f32;
                let v = depth_multiplier(y, *baseline, *range) * amount.at(eff);
                if v != 0.0 {
                    out = Some((source.clone(), v));
                }
            }
        }
        ArmorModule::FlameBarrier { amount } => {
            let fr = md::effect_key(host, "minecraft:fire_resistance").is_some_and(|k| living.effect(host, k).is_some());
            let v = amount.at(eff) * fire_scale(entity.fire_ticks(host).unwrap_or(0), fr);
            if v != 0.0 {
                out = Some((DamagePred::And(vec![DamagePred::CanProtect, DamagePred::Not(Box::new(DamagePred::Tag("minecraft:is_fire".to_owned())))]), v));
            }
        }
        ArmorModule::Immunity { effect, max, cond } if ok(cond) => {
            let n = max.map_or(i32::MAX / 2, |lv| lv.at(level as f32) as i32);
            let e = extra.immunity.entry(effect.clone()).or_insert(0);
            *e = e.saturating_add(n);
        }
        ArmorModule::Looting { level: lv, cond } if ok(cond) => extra.looting += lv.at(level as f32).max(0.0) as u32,
        ArmorModule::Harvest { name, level: lv, cond } if ok(cond) => *extra.harvest.entry(name.clone()).or_insert(0) += lv.at(level as f32).max(0.0) as u32,
        ArmorModule::Immunity { .. } | ArmorModule::Looting { .. } | ArmorModule::Harvest { .. } => {}
        ArmorModule::CounterEffect { source, cond, .. } | ArmorModule::TeleportDodge { source, cond, .. } | ArmorModule::BlockDamage { source, cond } | ArmorModule::Adjust { source, cond, .. } => {
            if ok(cond) {
                extra.needs_flags |= source.reads_attacker();
                extra.entries.push(Entry { id: id.to_owned(), m: m.clone(), index, level, eff, slot, stack: stack.clone() });
            }
        }
        ArmorModule::Recurrent { cond, .. }
        | ArmorModule::Walk { cond, .. }
        | ArmorModule::Counter { cond, .. }
        | ArmorModule::KnockbackCounter { cond, .. }
        | ArmorModule::RestoreHealth { cond, .. } => {
            if ok(cond) {
                extra.entries.push(Entry { id: id.to_owned(), m: m.clone(), index, level, eff, slot, stack: stack.clone() });
            }
        }
        _ => extra.entries.push(Entry { id: id.to_owned(), m: m.clone(), index, level, eff, slot, stack: stack.clone() }),
    }
    out
}

// ---- The hit's actions, queued for the wearer's tick

#[derive(Clone, Debug)]
enum Act {
    Effect { target: i32, effect: String, duration: i32, amplifier: i32 },
    Fire { target: i32, ticks: i32 },
    Freeze { target: i32, add: i32 },
    Knock { target: i32, strength: f64, dir: [f64; 2] },
    /// TeleportHelper.randomNearbyTeleport; enderdodging's cooldown effect after a teleport.
    Teleport { target: i32, diameter: i32, chances: i32, cooldown: i32 },
    Wear { slot: EquipmentSlot, amount: i32 },
    Sound { sound: &'static str },
    /// A capacity bar of the piece in `slot` changed by `add` (CapacitySourceModule.apply with a grant of 1 or -1).
    Capacity { slot: EquipmentSlot, bar: String, add: i32 },
    /// EdibleModule.eat on the piece in `slot` (its wearer a player who can eat).
    Eat { slot: EquipmentSlot },
}

thread_local! {
    static ACTS: RefCell<Vec<(i32, Act)>> = const { RefCell::new(Vec::new()) };
    /// The flags of the living entities near a wearer that needs them (entity id -> bits), refreshed each tick:
    /// 1 fire immune, 2 on fire, 4 sprinting, 8 airborne, 16 crouching.
    static FLAGS: RefCell<HashMap<i32, u8>> = RefCell::new(HashMap::new());
    /// Each wearer's last block position (ToolEvents.livingWalk's `lastPos`).
    static LAST_POS: RefCell<HashMap<i32, [i32; 3]>> = RefCell::new(HashMap::new());
}

fn queue(wearer: i32, act: Act) {
    ACTS.with_borrow_mut(|a| {
        if a.len() > 256 {
            a.clear();
        }
        a.push((wearer, act));
    });
}

/// What this tick's queued capacity changes already add to a piece's bar (several hits in one tick).
fn pending_capacity(wearer: i32, slot: EquipmentSlot, bar: &str) -> i32 {
    ACTS.with_borrow(|a| {
        a.iter()
            .filter(|(w, _)| *w == wearer)
            .map(|(_, act)| match act {
                Act::Capacity { slot: s, bar: b, add } if *s == slot && b == bar => *add,
                _ => 0,
            })
            .sum()
    })
}

/// OvershieldModule.getProtectionModifier at the hit: for a hit armor can protect from, each overshield piece adds
/// its protection x the overslime it spends ÷ the most it spends, and the overslime goes.
pub(crate) fn overshield(extra: &Extra, cx: &HitCx<'_>, wearer: i32) -> f32 {
    if !DamagePred::CanProtect.matches(cx) {
        return 0.0;
    }
    let mut value = 0.0;
    for e in &extra.entries {
        let Some(ArmorModule::Overshield { protection, consumed }) = e.module() else { continue };
        let slime = md::overslime(&e.stack).0 + pending_capacity(wearer, e.slot, md::ST_OVERSLIME);
        let target = (consumed.at(e.eff) as i32).max(1);
        let spent = slime.min(target);
        if spent > 0 {
            value += protection.at(e.eff) * spent as f32 / target as f32;
            queue(wearer, Act::Capacity { slot: e.slot, bar: md::ST_OVERSLIME.to_owned(), add: -spent });
        }
    }
    value
}

pub(crate) fn flags_of(id: i32) -> Option<u8> {
    FLAGS.with_borrow(|f| f.get(&id).copied())
}

/// The counter level (CounterModule.getLevel): doubled for the raised shield's own slot.
fn counter_level(e: &Entry, shield: Option<Hand>) -> f32 {
    let blocking = matches!((e.slot, shield), (EquipmentSlot::MainHand, Some(Hand::Main)) | (EquipmentSlot::OffHand, Some(Hand::Off)));
    if blocking { e.eff * 2.0 } else { e.eff }
}

/// What the hit does before the protection (LivingAttack: DamageBlock, OnAttacked; LivingHurt: MODIFY_HURT). True:
/// the hit is cancelled.
pub(crate) fn before_protection(extra: &Extra, cx: &HitCx<'_>, wearer: i32, damage: f32, shield: Option<Hand>, view: [f64; 3]) -> bool {
    let attacker = cx.attacker.as_ref().map(|a| a.id).filter(|id| *id != wearer && *id > 0);
    let direct = cx.is_direct();
    for e in &extra.entries {
        if let Some(ArmorModule::BlockDamage { source, .. }) = e.module()
            && source.matches(cx)
        {
            return true;
        }
    }
    // OnAttackedModifierHook: EdibleModule's chance to eat each worn edible piece.
    for (slot, chance) in &extra.edible {
        if md::rand_f32() < *chance {
            queue(wearer, Act::Eat { slot: *slot });
        }
    }
    // OnAttackedModifierHook.
    for e in &extra.entries {
        let lvl = counter_level(e, shield);
        match e.module() {
            Some(ArmorModule::CounterEffect { effect, level, time, chance, durability, target_self, source, direct: want, .. }) => {
                let Some(att) = attacker else { continue };
                if want.is_some_and(|w| w != direct) || !source.matches(cx) || !check_chance(chance.at(lvl)) {
                    continue;
                }
                let target = if *target_self { wearer } else { att };
                let amp = level.at(lvl) as i32 - 1;
                let duration = time.at(lvl) as i32;
                if amp >= 0 && duration > 0 {
                    queue(wearer, Act::Effect { target, effect: effect.clone(), duration, amplifier: amp });
                    if *durability > 0 {
                        queue(wearer, Act::Wear { slot: e.slot, amount: *durability });
                    }
                }
            }
            Some(ArmorModule::Counter { freezing, chance, constant, random, durability, .. }) => {
                let Some(att) = attacker else { continue };
                if !check_chance(chance.at(lvl)) {
                    continue;
                }
                let v = apply_random(lvl, constant, random, md::rand_f32());
                if v > 0.0 {
                    queue(wearer, if *freezing { Act::Freeze { target: att, add: (v * 40.0) as i32 } } else { Act::Fire { target: att, ticks: v.round() as i32 * 20 } });
                    if *durability > 0 {
                        queue(wearer, Act::Wear { slot: e.slot, amount: *durability });
                    }
                }
            }
            Some(ArmorModule::Enderclearance { chance, diameter, chances }) => {
                let Some(att) = attacker else { continue };
                if md::rand_f32() < chance.at(lvl) {
                    queue(wearer, Act::Teleport { target: att, diameter: diameter.at(e.level as f32) as i32, chances: chances.at(e.level as f32) as i32, cooldown: 0 });
                }
            }
            _ => {}
        }
    }
    // KnockbackCounterModule: all the springy pieces at once, along the wearer's look.
    if let Some(att) = attacker {
        let mut knock = 0.0;
        for e in &extra.entries {
            let Some(ArmorModule::KnockbackCounter { chance, flat, random, durability, .. }) = e.module() else { continue };
            let lvl = counter_level(e, shield);
            if md::rand_f32() < chance.at(lvl) {
                let k = apply_random(lvl, flat, random, md::rand_f32());
                knock += k;
                if *durability > 0 && k > 0.0 {
                    queue(wearer, Act::Wear { slot: e.slot, amount: *durability });
                }
            }
        }
        if knock > 0.0 {
            queue(wearer, Act::Knock { target: att, strength: f64::from(knock), dir: [-view[0], -view[2]] });
        }
    }
    // MODIFY_HURT: enderdodging (the hit is dodged; the teleport follows in the tick), restore lost health.
    for e in &extra.entries {
        match e.module() {
            Some(ArmorModule::TeleportDodge { chance, cooldown, source, .. }) => {
                if cx.wearer_enderference || !source.matches(cx) {
                    continue;
                }
                if md::rand_f32() < chance.at(counter_level(e, shield)) {
                    queue(wearer, Act::Teleport { target: wearer, diameter: 16, chances: 16, cooldown: cooldown.at(e.eff) as i32 });
                    queue(wearer, Act::Wear { slot: e.slot, amount: 1 });
                    return true;
                }
            }
            Some(ArmorModule::RestoreHealth { chance, percent, effect_level, durability, .. }) => {
                if attacker.is_none() && !cx.has_entity() {
                    continue;
                }
                let el = effect_level.at(e.eff) as i32;
                if el <= 0 || md::rand_f32() >= chance.at(e.eff) {
                    continue;
                }
                let amount = (percent.at(e.eff) * damage) as i32;
                if amount > 0 {
                    let duration = amount * (50 >> (el - 1).clamp(0, 31));
                    queue(wearer, Act::Effect { target: wearer, effect: "minecraft:regeneration".to_owned(), duration, amplifier: 0 });
                    queue(wearer, Act::Sound { sound: "tconstruct:necrotic_heal" });
                    let d = durability.at(e.eff) as i32;
                    if d > 0 {
                        queue(wearer, Act::Wear { slot: e.slot, amount: d });
                    }
                }
            }
            _ => {}
        }
    }
    false
}

/// The attacker's armor at its hit (DamageDealtModifierHook: `armor_attack_mob_effect`).
pub(crate) fn attacker_hit(extra: &Extra, cx: &HitCx<'_>, attacker: i32, victim: i32) {
    for e in &extra.entries {
        let Some(ArmorModule::AttackEffect { source, effect, level, time }) = e.module() else { continue };
        if !source.matches(cx) {
            continue;
        }
        let amp = level.at(e.eff) as i32 - 1;
        let duration = time.at(e.eff) as i32;
        if amp >= 0 && duration > 0 {
            queue(attacker, Act::Effect { target: victim, effect: effect.clone(), duration, amplifier: amp });
        }
    }
}

/// MODIFY_DAMAGE (ToolEvents.livingDamage): `adjust_damage` in order, then recurrent protection's momentum.
pub(crate) fn modify_damage(extra: &Extra, cx: &HitCx<'_>, wearer: i32, mut damage: f32, victim: Option<&LivingView<'_>>) -> f32 {
    // SlotInChargeModule: one recurrent piece is in charge (the highest level).
    let in_charge = extra.entries.iter().filter(|e| matches!(e.module(), Some(ArmorModule::Recurrent { .. }))).max_by_key(|e| e.level).map(|e| e.slot);
    for e in &extra.entries {
        match e.module() {
            Some(ArmorModule::Adjust { formula, source, holder, holder_attr, .. }) => {
                let holds = match holder {
                    Holder::Any => true,
                    Holder::FullHealth => victim.and_then(|v| Some(v.health()? >= v.max_health()?)).unwrap_or(false),
                    Holder::Range { min, max } => victim.and_then(|v| v.attribute_value(holder_attr)).is_some_and(|x| (x as f32) >= *min && (x as f32) < *max),
                };
                if holds && source.matches(cx) {
                    let ctx = |var: &md::Var| victim.and_then(|v| view_var(v, var));
                    damage = formula.apply_ctx(&[formula.level(e.eff), damage], &e.stack, &ctx);
                }
            }
            Some(ArmorModule::DamageToCapacity { source, multiplier, reduce, owner, .. }) if source.matches(cx) => {
                let bar = owner.clone().unwrap_or_else(|| e.id.clone());
                let tm = ToolMods::cached(&e.stack);
                let cap = tm.as_ref().map_or(0, |tm| super::capacity::capacity(tm, &e.stack, &bar));
                let current = super::capacity::amount(&e.stack, &bar) + pending_capacity(wearer, e.slot, &bar);
                if current < cap {
                    let added = (cap - current).min((damage * multiplier.at(e.eff)).ceil() as i32);
                    if added > 0 {
                        queue(wearer, Act::Capacity { slot: e.slot, bar, add: added });
                        if *reduce {
                            damage -= added as f32;
                        }
                    }
                }
            }
            Some(ArmorModule::Recurrent { duration, percent, .. }) => {
                if in_charge != Some(e.slot) || cx.in_tag("minecraft:bypasses_invulnerability") {
                    continue;
                }
                let current = victim
                    .and_then(|v| v.effect(md::EFFECT_KEYS.get()?.get("tconstruct:momentum_armor").copied()?))
                    .map_or(0, |x| x.amplifier + 1);
                damage -= current as f32;
                let amount = (percent.at(e.level as f32) * damage) as i32;
                if amount > 0 {
                    let d = duration.at(e.level as f32) as i32;
                    queue(wearer, Act::Effect { target: wearer, effect: "tconstruct:momentum_armor".to_owned(), duration: d, amplifier: amount - 1 });
                }
            }
            _ => {}
        }
    }
    damage.max(0.0)
}

/// An entity variable through the hit's view of that entity (the rest: the fallback).
pub(crate) fn view_var(v: &LivingView<'_>, var: &md::Var) -> Option<f32> {
    let md::Var::Entity { kind, .. } = var else { return None };
    Some(match kind {
        md::EntVar::FullHealth { yes, no } => {
            if v.health()? >= v.max_health()? { *yes } else { *no }
        }
        md::EntVar::Health => v.health()?,
        md::EntVar::Attribute(a) => v.attribute_value(a)? as f32,
        md::EntVar::EffectLevel(id) => v.effect(md::EFFECT_KEYS.get()?.get(id.as_str()).copied()?).map_or(0.0, |x| (x.amplifier + 1) as f32),
        md::EntVar::EquipmentCount(slots) => slots
            .iter()
            .filter_map(|s| match s.as_str() {
                "mainhand" => Some(Hand::Main),
                "offhand" => Some(Hand::Off),
                _ => None,
            })
            .filter(|h| v.with_hand_item(*h, |_| ()).is_some())
            .count() as f32,
        _ => return None,
    })
}

// ---- The tick

/// The wearer's tick (server): the queued acts, effect immunity, the flags the hits need, the walkers, the
/// attributes of the highest worn level.
pub(crate) fn tick(host: &mut dyn ServerHost, living: LivingRef, extra: &Extra) {
    let entity = living.entity();
    let id = entity.id() as i32;
    run_acts(host, living, id);
    // EffectImmunityModule: an instance at or under the worn level goes (the `applicable` hook refuses any level).
    for (effect, n) in &extra.immunity {
        if let Some(k) = md::effect_key(&*host, effect)
            && living.effect(&*host, k).is_some_and(|e| e.amplifier < *n)
        {
            let _ = living.remove_effect(host, k);
        }
    }
    if extra.needs_flags {
        note_flags(&*host, entity);
    }
    walk(host, living, extra);
    max_attributes(host, living, extra);
    let magnet: i32 = extra.entries.iter().filter(|e| matches!(e.module(), Some(ArmorModule::ArmorLevel { key }) if key == "tconstruct:magnet")).map(|e| e.level).sum();
    if magnet > 0 {
        let odd = MAGNET_TICK.with(|t| {
            let n = t.get().wrapping_add(1);
            t.set(n);
            n & 1 == 1
        });
        if !odd {
            magnet_pull(host, entity, magnet - 1);
        }
    }
}

thread_local! {
    static MAGNET_TICK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// MagneticEffect.applyMagnet: items within `3 + amplifier` blocks (not within half a block) speed toward the wearer
/// by `0.05 x (amplifier + 1)`, lifted 0.04 against gravity; 100 at most.
fn magnet_pull(host: &mut dyn ServerHost, wearer: EntityRef, amplifier: i32) {
    let (Some(level), Some(p)) = (here(&*host), wearer.position(&*host)) else { return };
    let r = f64::from(3 + amplifier);
    let list = entities_in(&*host, level, [p[0] - r, p[1] - r, p[2] - r], [p[0] + r, p[1] + r, p[2] + r]).unwrap_or_default();
    let mut moved = 0;
    for e in list {
        if e.kind(&*host).and_then(|k| k.id(&*host)).is_none_or(|k| k.as_str() != "minecraft:item") {
            continue;
        }
        let Some(at) = e.position(&*host) else { continue };
        if let Some(v) = magnet_velocity(p, at, amplifier) {
            let now = e.velocity(&*host).unwrap_or([0.0; 3]);
            let _ = e.set_velocity(host, [now[0] + v[0], now[1] + v[1], now[2] + v[2]]);
            moved += 1;
            if moved > 100 {
                break;
            }
        }
    }
}

/// The pull on one item at `at` toward `to` (None within half a block).
pub(crate) fn magnet_velocity(to: [f64; 3], at: [f64; 3], amplifier: i32) -> Option<[f64; 3]> {
    let d = [to[0] - at[0], to[1] - at[1], to[2] - at[2]];
    let len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    if len2 < 0.25 {
        return None;
    }
    let len = len2.sqrt();
    let k = f64::from(0.05f32 * (amplifier + 1) as f32) / len;
    Some([d[0] * k, d[1] * k + 0.04, d[2] * k])
}

fn run_acts(host: &mut dyn ServerHost, wearer: LivingRef, id: i32) {
    let mine: Vec<Act> = ACTS.with_borrow_mut(|a| {
        let m = a.iter().filter(|(w, _)| *w == id).map(|(_, x)| x.clone()).collect();
        a.retain(|(w, _)| *w != id);
        m
    });
    for act in mine {
        let living_of = |host: &dyn ServerHost, t: i32| if t == id { Some(wearer) } else { host.entity(t as u32).map(LivingRef::new) };
        match act {
            Act::Effect { target, effect, duration, amplifier } => {
                if let Some(t) = living_of(&*host, target) {
                    md::give_effect(host, t, &effect, duration, amplifier);
                }
            }
            Act::Fire { target, ticks } => {
                if let Some(t) = living_of(&*host, target) {
                    let now = t.entity().fire_ticks(&*host).unwrap_or(0);
                    if ticks > now {
                        let _ = t.entity().set_remaining_fire_ticks(host, ticks);
                    }
                }
            }
            Act::Freeze { target, add } => {
                if let Some(t) = living_of(&*host, target) {
                    let now = t.entity().ticks_frozen(&*host).unwrap_or(0);
                    let _ = t.entity().set_ticks_frozen(host, now.max(140) + add);
                    let _ = t.entity().clear_fire(host);
                }
            }
            Act::Knock { target, strength, dir } => {
                if let Some(t) = living_of(&*host, target) {
                    let _ = t.knockback(host, strength, dir);
                }
            }
            Act::Teleport { target, diameter, chances, cooldown } => {
                if let Some(t) = living_of(&*host, target)
                    && random_nearby_teleport(host, t, diameter, chances)
                    && cooldown > 0
                {
                    md::give_effect(host, t, "tconstruct:enderference", cooldown, 0);
                }
            }
            Act::Wear { slot, amount } => super::armor::wear_slot(host, wearer, slot, amount),
            Act::Eat { slot } => {
                if let (Some(stack), Some(player)) = (wearer.equipment(&*host, slot), wearer.entity().uuid(host).and_then(|u| host.player(u)))
                    && player.can_eat(&*host, true).unwrap_or(false)
                {
                    super::edible::eat(host, player, slot, &stack);
                }
            }
            Act::Capacity { slot, bar, add } => {
                if let Some(stack) = wearer.equipment(&*host, slot) {
                    let tm = ToolMods::of(&*host, &stack);
                    let mut out = stack.clone();
                    super::capacity::apply(&tm, &mut out, &bar, add.abs(), add.signum());
                    if out != stack {
                        let _ = wearer.set_equipment(host, slot, Some(out));
                    }
                }
            }
            Act::Sound { sound } => {
                if let (Some(level), Some(at)) = (here(&*host), wearer.entity().position(&*host)) {
                    let _ = level.play_sound(host, sound, at, SoundSource::Players, 1.0, 1.0, None);
                }
            }
        }
    }
}

/// TeleportHelper.randomNearbyTeleport: up to `chances` random spots within `diameter`; the enderman's sound.
pub(crate) fn random_nearby_teleport(host: &mut dyn ServerHost, living: LivingRef, diameter: i32, chances: i32) -> bool {
    let Some(p) = living.entity().position(&*host) else { return false };
    let d = diameter.max(1);
    for _ in 0..chances.max(1) {
        let x = p[0] + f64::from(md::rand_f32() - 0.5) * f64::from(d);
        let y = p[1] + f64::from((md::rand_f32() * d as f32) as i32 - d / 2);
        let z = p[2] + f64::from(md::rand_f32() - 0.5) * f64::from(d);
        if living.random_teleport(host, [x, y, z], None) {
            if let Some(level) = here(&*host) {
                let _ = level.play_sound(host, "minecraft:entity.enderman.teleport", p, SoundSource::Players, 1.0, 1.0, None);
            }
            return true;
        }
    }
    false
}

/// The flags of the living entities within 24 blocks, for the attacker predicates at the hit.
fn note_flags(host: &dyn ServerHost, wearer: EntityRef) {
    let (Some(level), Some(p)) = (here(host), wearer.position(host)) else { return };
    let r = 24.0;
    let list = entities_in(host, level, [p[0] - r, p[1] - r, p[2] - r], [p[0] + r, p[1] + r, p[2] + r]).unwrap_or_default();
    FLAGS.with_borrow_mut(|f| {
        if f.len() > 4096 {
            f.clear();
        }
        for e in list {
            let bit = |b: bool, v: u8| if b { v } else { 0 };
            let flags = bit(e.fire_immune(host).unwrap_or(false), 1)
                | bit(e.fire_ticks(host).unwrap_or(0) > 0, 2)
                | bit(e.is_sprinting(host).unwrap_or(false), 4)
                | bit(!e.on_ground(host).unwrap_or(true), 8)
                | bit(e.is_crouching(host).unwrap_or(false), 16);
            f.insert(e.id() as i32, flags);
        }
    });
}

/// ToolEvents.livingWalk: on a new block position, alive and on the ground, each boots module acts (the walkers in
/// the boots' modifier order; a walker that breaks the boots stops the rest).
fn walk(host: &mut dyn ServerHost, living: LivingRef, extra: &Extra) {
    let entity = living.entity();
    let id = entity.id() as i32;
    let Some(p) = entity.position(&*host) else { return };
    let block = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
    let moved = LAST_POS.with_borrow_mut(|m| m.insert(id, block) != Some(block));
    if !moved || !living.alive(&*host).unwrap_or(false) || !entity.on_ground(&*host).unwrap_or(false) {
        return;
    }
    let uuid = entity.uuid(host);
    if uuid.and_then(|u| host.player(u)).and_then(|pl| pl.is_spectator(&*host)).unwrap_or(false) {
        return;
    }
    let Some(level) = here(&*host) else { return };
    for e in extra.entries.iter().filter(|e| e.slot == EquipmentSlot::Feet) {
        match e.module() {
            Some(ArmorModule::Walk { walk, radius, .. }) => {
                let r = radius.at(e.eff).min(16.0);
                let i = r.floor() as i32;
                let center = [p[0].floor() as i32, (p[1] + 0.5).floor() as i32, p[2].floor() as i32];
                let mut stop = false;
                'area: for dx in -i..=i {
                    for dz in -i..=i {
                        let at = [center[0] + dx, center[1], center[2] + dz];
                        let (cx, cy, cz) = (f64::from(at[0]) + 0.5, f64::from(at[1]) + 0.5, f64::from(at[2]) + 0.5);
                        if (cx - p[0]).powi(2) + (cy - p[1]).powi(2) + (cz - p[2]).powi(2) >= f64::from(r * r) {
                            continue;
                        }
                        if walk_on(host, level, living, e, walk, at) {
                            stop = true;
                            break 'area;
                        }
                    }
                }
                if stop {
                    break;
                }
            }
            Some(ArmorModule::Lightspeed { attribute, op, per_level, min_light, damage_chance }) => {
                let Ok(mid) = Identifier::parse(&format!("tconstruct:lightspeed_{}", attribute.replace(':', "_"))) else { continue };
                let light = level.brightness(&*host, LightLayer::Block, [p[0].floor() as i32, (p[1] + 0.5).floor() as i32, p[2].floor() as i32]).unwrap_or(0);
                if light > *min_light {
                    let amount = f64::from((light - min_light) as f32 * per_level * e.eff);
                    let _ = living.replace_attribute_modifier(host, attribute, AttributeModifier::new(mid, amount, *op), ModifierLifetime::Transient);
                    if md::rand_f32() < *damage_chance {
                        super::armor::wear_slot(host, living, EquipmentSlot::Feet, 1);
                    }
                } else {
                    let _ = living.remove_attribute_modifier(host, attribute, &mid);
                }
            }
            _ => {}
        }
    }
}

fn is_air(host: &dyn ServerHost, level: LevelRef, at: [i32; 3]) -> bool {
    level.block_state(host, at).is_some_and(|s| s.block().id(host).is_some_and(|i| i.ends_with(":air")))
}

/// One walker on one position: true stops the area (the boots broke, or glowing placed its glow).
fn walk_on(host: &mut dyn ServerHost, level: LevelRef, living: LivingRef, e: &Entry, walk: &Walk, at: [i32; 3]) -> bool {
    let feet = EquipmentSlot::Feet;
    let broken = |host: &dyn ServerHost| living.equipment(host, feet).is_none_or(|s| tool_broken(&s));
    let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    let center = |p: [i32; 3]| [f64::from(p[0]) + 0.5, f64::from(p[1]) + 0.5, f64::from(p[2]) + 0.5];
    match walk {
        Walk::Fire => {
            // BaseFireBlock.canBePlacedAt: air with a sturdy top below (soul fire on soul soil and soul sand).
            if !is_air(&*host, level, at) || !level.block_face_sturdy(&*host, below(at), BlockFace::Up, SupportType::Full).unwrap_or(false) {
                return false;
            }
            let under = block_id(&*host, level, below(at));
            let fire = if under == "minecraft:soul_soil" || under == "minecraft:soul_sand" { "minecraft:soul_fire" } else { "minecraft:fire" };
            let Some(state) = host.block_state_id(fire) else { return false };
            let pitch = md::rand_f32() * 0.4 + 0.8;
            let _ = level.play_sound(host, "minecraft:item.flintandsteel.use", center(at), SoundSource::Blocks, 1.0, pitch, None);
            let _ = level.set_block(host, at, state, flags);
            super::armor::wear_slot(host, living, feet, 1);
            broken(&*host)
        }
        Walk::Glow { min_light, damage } => {
            if !is_air(&*host, level, at) || level.brightness(&*host, LightLayer::Block, at).unwrap_or(15) >= *min_light {
                return false;
            }
            if !crate::gadgets::add_glow(host, level, at, crate::smeltery::casting::dir_index("down").unwrap_or(0)) {
                return false;
            }
            let _ = level.play_sound(host, "minecraft:block.wool.place", center(at), SoundSource::Blocks, 1.0, 1.0, None);
            super::armor::wear_slot(host, living, feet, *damage);
            true
        }
        Walk::Cover { block } => {
            if is_air(&*host, level, at)
                && let Some(state) = host.block_state_id(block)
                && level.can_survive(&*host, at, state).unwrap_or(false)
            {
                let _ = level.set_block(host, at, state, flags);
            }
            false
        }
        Walk::Replace(list) => {
            if !is_air(&*host, level, at) {
                return false;
            }
            let under = below(at);
            for r in list.iter().filter(|r| (r.min..=r.max).contains(&e.level)) {
                let Some(old) = level.block_state(&*host, under) else { continue };
                if block_id(&*host, level, under) != r.target {
                    continue;
                }
                let states = host.block_states();
                if r.props.iter().any(|(k, v)| old.property(&states, k).ok().flatten() != Some(v.as_str())) {
                    continue;
                }
                let Some(new) = host.block_state_id(&r.block) else { continue };
                if !level.can_survive(&*host, under, new).unwrap_or(false) {
                    continue;
                }
                let _ = level.set_block(host, under, new, flags);
            }
            broken(&*host)
        }
        Walk::Action { action, sound } => {
            let Some(here_state) = level.block_state(&*host, at) else { return false };
            if !host.block_states().replaceable(here_state).unwrap_or(false) {
                return false;
            }
            if !super::action::transform_block(host, level, below(at), action, sound, false, -1, false) {
                return false;
            }
            if !is_air(&*host, level, at) {
                let _ = level.destroy_block(host, at, true, None, Some(living.entity()), false);
            }
            let _ = level.play_sound(host, sound, center(below(at)), SoundSource::Blocks, 1.0, 1.0, None);
            super::armor::wear_slot(host, living, feet, 1);
            broken(&*host)
        }
    }
}

/// MaxArmorAttributeModule: per modifier, its highest level worn gives the attribute (`value` at that level).
fn max_attributes(host: &mut dyn ServerHost, living: LivingRef, extra: &Extra) {
    let mut best: HashMap<(String, String), (f32, AttributeOperation, Lv)> = HashMap::new();
    for e in &extra.entries {
        if let Some(ArmorModule::MaxAttribute { attribute, op, value, allow_broken }) = e.module() {
            if !*allow_broken && tool_broken(&e.stack) {
                continue;
            }
            let key = (e.id.clone(), attribute.clone());
            let b = best.entry(key).or_insert((0.0, *op, *value));
            b.0 = b.0.max(e.eff);
        }
    }
    MAX_SEEN.with_borrow_mut(|seen| {
        let id = living.entity().id() as i32;
        let before = seen.remove(&id).unwrap_or_default();
        for (modifier, attribute) in &before {
            if !best.contains_key(&(modifier.clone(), attribute.clone()))
                && let Ok(mid) = Identifier::parse(&max_id(modifier))
            {
                let _ = living.remove_attribute_modifier(host, attribute, &mid);
            }
        }
        let mut now = Vec::new();
        for ((modifier, attribute), (level, op, value)) in best {
            let Ok(mid) = Identifier::parse(&max_id(&modifier)) else { continue };
            let amount = f64::from(value.at(level));
            let _ = living.replace_attribute_modifier(host, &attribute, AttributeModifier::new(mid, amount, op), ModifierLifetime::Transient);
            now.push((modifier, attribute));
        }
        if !now.is_empty() {
            seen.insert(id, now);
        }
    });
}

fn max_id(modifier: &str) -> String {
    format!("tconstruct:max_armor/{}", modifier.replace(':', "/").replace('.', "_"))
}

thread_local! {
    static MAX_SEEN: RefCell<HashMap<i32, Vec<(String, String)>>> = RefCell::new(HashMap::new());
}

// ---- Equipment changes

/// EquipmentChangeModifierHook.didUnequip / didEquip: the modifier's level differs between the old and new piece.
fn level_in(stack: Option<&ItemStack>, id: &str) -> i32 {
    stack.filter(|s| tool_initialized(s)).map_or(0, |s| md::modifier_level(s, id))
}

fn slot_name(slot: EquipmentSlot) -> &'static str {
    match slot {
        EquipmentSlot::MainHand => "mainhand",
        EquipmentSlot::OffHand => "offhand",
        EquipmentSlot::Head => "head",
        EquipmentSlot::Chest => "chest",
        EquipmentSlot::Legs => "legs",
        EquipmentSlot::Feet => "feet",
        _ => "",
    }
}

/// `living_equipment_change`: the unequipped piece's modules, then the equipped one's.
pub(crate) fn equipment_change(host: &mut dyn ServerHost, event: &LivingEquipmentChangeEvent<'_>) {
    let from = event.from.as_ref().and_then(|v| v.project()).filter(tool_initialized);
    let to = event.to.as_ref().and_then(|v| v.project()).filter(tool_initialized);
    if from.is_none() && to.is_none() {
        return;
    }
    let living = event.entity;
    let slot = event.slot;
    if let Some(old) = &from
        && !tool_broken(old)
    {
        for (id, m, level, eff) in with_ids(&ToolMods::of(&*host, old)) {
            if level_in(to.as_ref(), &id) == level {
                continue;
            }
            for module in &m.modules {
                let ModModule::Armor(a) = module else { continue };
                match &**a {
                    ArmorModule::UpdateHealth { bonus, slots } if slots.iter().any(|s| s == slot_name(slot)) => update_health(host, living, -bonus.at(eff)),
                    ArmorModule::DamageOnUnequip { damage, damage_type } => {
                        let _ = living.entity().hurt(host, damage_type, damage * eff, None, None);
                    }
                    ArmorModule::ClearOnUnequip { effect } => {
                        if let Some(k) = md::effect_key(&*host, effect) {
                            let _ = living.remove_effect(host, k);
                        }
                    }
                    ArmorModule::ReduceOnUnequip { category, percent } => reduce_effects(host, living, *category, percent.at(eff)),
                    _ => {}
                }
            }
        }
    }
    if let Some(new) = &to
        && !tool_broken(new)
    {
        for (id, m, level, eff) in with_ids(&ToolMods::of(&*host, new)) {
            if level_in(from.as_ref(), &id) == level {
                continue;
            }
            for module in &m.modules {
                if let ModModule::Armor(a) = module
                    && let ArmorModule::UpdateHealth { bonus, slots } = &**a
                    && slots.iter().any(|s| s == slot_name(slot))
                {
                    update_health(host, living, bonus.at(eff));
                }
            }
        }
    }
}

fn update_health(host: &mut dyn ServerHost, living: LivingRef, bonus: f32) {
    let (Some(health), Some(max)) = (living.health(&*host), living.max_health(&*host)) else { return };
    match health_change(health, max, bonus) {
        HealthChange::Set(h) => {
            let _ = living.set_health(host, h);
        }
        HealthChange::Hurt(d) => {
            let _ = living.entity().hurt(host, "tconstruct:update_health", d, None, None);
        }
        HealthChange::None => {}
    }
}

/// ReduceEffectOnUnequipModule: each effect of the category (not ambient, curable) keeps `1 - percent` of its time.
fn reduce_effects(host: &mut dyn ServerHost, living: LivingRef, category: EffectCategory, percent: f32) {
    if percent <= 0.0 {
        return;
    }
    let mut list = Vec::new();
    let _ = living.visit_effects(&*host, &mut |e| {
        list.push(e);
        std::ops::ControlFlow::Continue(())
    });
    for e in list {
        if e.ambient || e.id.category(&*host) != Some(category) {
            continue;
        }
        let left = reduced_duration(e.duration, percent);
        let _ = living.remove_effect(host, e.id);
        if left > 0 {
            let _ = living.add_effect(host, &ActiveEffect::new(e.id, left, e.amplifier, e.ambient, e.visible, e.show_icon));
        }
    }
}

// ---- Loot

/// `enchanted_entity_loot`: the killer's worn looting adds to the weapon's (ArmorLootingModifierHook).
pub(crate) fn entity_loot(event: &mut EnchantedEntityLootEvent<'_>) {
    if event.enchantment.as_str() != "minecraft:looting" {
        return;
    }
    let Some(a) = event.attacker else { return };
    let add = super::armor::with_extra(a.id() as i32, |x| x.looting).unwrap_or(0);
    event.level = event.level.saturating_add(add).min(1024);
}

/// `enchanted_block_loot`: the breaker's worn harvest enchantments add to the tool's (EnchantmentModule.ArmorHarvest).
pub(crate) fn block_loot(event: &mut EnchantedBlockLootEvent<'_>) {
    let Some(e) = event.entity else { return };
    let name = event.enchantment.as_str().to_owned();
    let add = super::armor::with_extra(e.id() as i32, |x| x.harvest.get(&name).copied().unwrap_or(0)).unwrap_or(0);
    event.level = event.level.saturating_add(add).min(1024);
}

/// `mob_effect_applicable`: a worn immunity to every level refuses the effect (MobEffectEvent.Applicable DENY).
pub(crate) fn applicable(host: &dyn Host, event: &MobEffectApplicableEvent) -> Option<EffectApplicable> {
    let id = event.entity.entity().id() as i32;
    let deny = super::armor::with_extra(id, |x| {
        x.immunity.iter().any(|(effect, n)| *n >= i32::MAX / 4 && md::effect_key(host, effect) == Some(event.effect))
    })
    .unwrap_or(false);
    deny.then_some(EffectApplicable::Deny)
}

// ---- Client: the field of view

/// ModifierClientEvents.handleZoom: the worn fov modules, the helmet's zoom while its key is held, the scope while
/// drawing.
pub(crate) fn compute_fov(host: &dyn ClientHost, event: &mut ComputeFovModifierEvent) {
    let living = LivingRef::new(event.player.entity());
    let mut mult = 1.0f32;
    let local = host.local_player().is_some_and(|p| p.entity() == event.player.entity());
    let key_down = local && host.mod_key_mapping("tconstruct", "helmet_interact").ok().and_then(|k| k.is_down(host).ok()).unwrap_or(false);
    let mut zoom = false;
    for slot in [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet] {
        let Some(stack) = living.equipment(host, slot) else { continue };
        if !tool_initialized(&stack) || tool_broken(&stack) {
            continue;
        }
        let tm = ToolMods::of(host, &stack);
        for (m, _, eff) in tm.entries() {
            for module in &m.modules {
                let ModModule::Armor(a) = module else { continue };
                match &**a {
                    ArmorModule::Fov { increase, value } => mult *= fov_factor(*increase, value.at(eff)),
                    ArmorModule::Zoom { scope: false } if slot == EquipmentSlot::Head && key_down => zoom = true,
                    _ => {}
                }
            }
        }
    }
    if zoom {
        mult *= 0.1;
    }
    // The scope: the hand in use with a scope-style zoom module.
    if let Some(hand) = living.used_item_hand(host)
        && let Some(stack) = living.hand_item(host, hand)
        && tool_initialized(&stack)
        && ToolMods::of(host, &stack)
            .entries()
            .iter().any(|(m, _, _)| m.modules.iter().any(|x| matches!(x, ModModule::Armor(a) if matches!(**a, ArmorModule::Zoom { scope: true }))))
    {
        let used = 72000 - living.item_use_remaining(host).unwrap_or(72000);
        let draw = (20.0 / tool_stat(&stack, "tconstruct:draw_speed").max(0.01)).ceil().max(1.0);
        mult *= scope_zoom(used, draw);
    }
    if mult != 1.0 {
        event.modifier = (event.modifier * mult).clamp(0.01, 10.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_multiplier_matches_java() {
        assert_eq!(depth_multiplier(64.0, 64.0, 32.0), 0.0);
        assert_eq!(depth_multiplier(32.0, 64.0, 32.0), 0.5);
        assert_eq!(depth_multiplier(-100.0, 64.0, 32.0), 2.0);
        assert_eq!(depth_multiplier(96.0, 64.0, 32.0), 0.0);
        assert_eq!(depth_multiplier(128.0, 64.0, 32.0), -0.5);
        assert_eq!(depth_multiplier(400.0, 64.0, 32.0), -1.0);
    }

    #[test]
    fn fire_scale_matches_conducting() {
        assert_eq!(fire_scale(0, false), 0.0);
        assert_eq!(fire_scale(100, false), 0.5);
        assert_eq!(fire_scale(400, false), 1.0);
        assert_eq!(fire_scale(400, true), 0.5);
    }

    #[test]
    fn fov_and_scope() {
        assert!((fov_factor(true, 0.1) - 1.1).abs() < 1e-6);
        assert!((fov_factor(false, 0.1) - 1.0 / 1.1).abs() < 1e-6);
        assert_eq!(scope_zoom(0, 20.0), 1.0);
        assert!((scope_zoom(10, 20.0) - 0.7).abs() < 1e-6);
        assert!((scope_zoom(40, 20.0) - 0.4).abs() < 1e-6);
        assert!((scope_zoom(10, 0.0) - 0.7).abs() < 1e-6);
    }

    #[test]
    fn health_updates() {
        assert!(matches!(health_change(19.0, 20.0, 2.0), HealthChange::Set(h) if h == 20.0));
        assert!(matches!(health_change(10.0, 20.0, 2.0), HealthChange::Set(h) if h == 12.0));
        assert!(matches!(health_change(10.0, 20.0, -2.0), HealthChange::Hurt(d) if d == 2.0));
        assert!(matches!(health_change(10.0, 20.0, 0.0), HealthChange::None));
        assert_eq!(reduced_duration(200, 0.2), 160);
        assert_eq!(reduced_duration(200, 1.5), 0);
    }

    #[test]
    fn magnet_pull_strength() {
        assert!(magnet_velocity([0.0; 3], [0.3, 0.0, 0.0], 0).is_none());
        let v = magnet_velocity([0.0; 3], [2.0, 0.0, 0.0], 1).unwrap();
        assert!((v[0] + 0.1).abs() < 1e-6 && (v[1] - 0.04).abs() < 1e-9 && v[2] == 0.0);
    }

    #[test]
    fn random_values() {
        let flat = Lv::parse(&serde_json::json!({ "flat": 1.0 }));
        let rand = Lv::parse(&serde_json::json!({ "flat": 6.0 }));
        assert_eq!(apply_random(1.0, &flat, &rand, 0.0), 1.0);
        assert_eq!(apply_random(1.0, &flat, &rand, 0.5), 4.0);
        assert!(!check_chance(0.0));
        assert!(check_chance(1.0));
    }

    #[test]
    fn parses_the_armor_modules() {
        let walker = serde_json::json!({ "radius": { "each_level": 1.0, "flat": 2.0 }, "replace": [{ "block": "minecraft:frosted_ice", "target": { "block": "minecraft:water", "properties": { "level": "0" }, "type": "mantle:block_properties" } }], "type": "tconstruct:replace_fluid" });
        let Some(ArmorModule::Walk { walk: Walk::Replace(r), radius, .. }) = parse("replace_fluid", &walker) else { panic!("replace_fluid") };
        assert_eq!(r[0].target, "minecraft:water");
        assert_eq!(r[0].props, vec![("level".to_owned(), "0".to_owned())]);
        assert_eq!(radius.at(1.0), 3.0);
        let dodge = serde_json::json!({ "chance": { "each_level": 0.15 }, "cooldown": { "flat": 200 }, "damage_source": { "tag": "minecraft:is_projectile", "type": "mantle:tag" }, "type": "tconstruct:teleport_dodge" });
        assert!(matches!(parse("teleport_dodge", &dodge), Some(ArmorModule::TeleportDodge { .. })));
        let fov = serde_json::json!({ "action": "increase", "each_level": 0.05, "type": "tconstruct:fov" });
        assert!(matches!(parse("fov", &fov), Some(ArmorModule::Fov { increase: true, .. })));
        assert!(parse("not_a_module", &fov).is_none());
    }
}
