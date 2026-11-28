//! Tinkers' fluid effects past the entity leaves in `tank.rs` (FluidEffect, FluidEffects, EffectLevel): the combinators
//! with Java's level arithmetic, the block effects (FluidEffectContext.Block), the general effects both contexts share,
//! the predicates the conditionals test, and the modules that spend a tool's tank on a click or a drink: SplashingModule
//! (right click a block or an entity, with the tool's area) and SlurpingModule (drink the tank: a held tool's use, the
//! helmet's key).
//!
//! Each effect answers the level it used (Java's `float apply`); a file's effects spend
//! `ceil(amount x min(level, the most any effect used))` mB (FluidEffects.apply).

use super::modifier as md;
use super::tank;
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::*;
use serde_json::Value;
use std::sync::OnceLock;

pub(crate) const SPLASHING: &str = "tconstruct:splashing";
pub(crate) const SLURPING: &str = "tconstruct:slurping";
/// SlurpingModule's `duration` (`flat: 21` in slurping.json).
const SLURP_TIME: i32 = 21;
/// SlurpingModule.finishDrinking's sound (SoundEvents.GENERIC_DRINK).
const DRINK: &str = "minecraft:entity.generic.drink";

/// `minecraft:block`, the particle the fluid's block is drawn with (Tinkers' FluidParticleData stand-in).
static BLOCK_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();

pub(crate) fn register(r: &mut dyn Registrar) {
    let _ = BLOCK_PARTICLE.set(r.particle_key("minecraft:block"));
}

// ---- Levels (EffectLevel, FluidEffects.apply, LevelingValue, LevelingInt)

/// EffectLevel: the level the fluid reaches and the most the source allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lv {
    pub value: f32,
    pub max: f32,
}

impl Lv {
    fn full(self) -> bool {
        self.value >= 1.0
    }
    fn effective(self, add: f32) -> f32 {
        (self.value + add).min(self.max)
    }
    fn divide(self, d: f32) -> Lv {
        if d == 1.0 || d == 0.0 { self } else { Lv { value: self.value / d, max: self.max / d } }
    }
    fn subtract(self, s: f32) -> Lv {
        if s == 0.0 { self } else { Lv { value: self.value - s, max: self.max } }
    }
}

/// FluidEffects.apply's level: `scale` when the tank holds that many amounts, else the fraction it holds.
pub(crate) fn level_of(have: i32, per: i32, scale: f32) -> f32 {
    if have as f32 >= per as f32 * scale { scale } else { have as f32 / per as f32 }
}

/// FluidEffects.apply's cost: `ceil(amount x min(level, used))`.
pub(crate) fn spent(per: i32, level: f32, used: f32) -> i32 {
    f64::from(per as f32 * level.min(used)).ceil() as i32
}

/// LevelingValue.compute: `flat + each_level x level` (a bare number is flat).
fn leveling(v: &Value, level: f32) -> f32 {
    if let Some(n) = v.as_f64() {
        return n as f32;
    }
    v["flat"].as_f64().unwrap_or(0.0) as f32 + v["each_level"].as_f64().unwrap_or(0.0) as f32 * level
}

/// LevelingInt.compute(float): `(int) (flat + each_level x level)`.
fn leveling_int(v: &Value, level: f32, default_flat: i32) -> i32 {
    if v.is_null() {
        return default_flat;
    }
    (v["flat"].as_i64().unwrap_or(0) as f32 + v["each_level"].as_i64().unwrap_or(0) as f32 * level) as i32
}

fn flat(v: &Value) -> bool {
    v["each_level"].as_f64().unwrap_or(0.0) == 0.0
}

/// A direct field's object (`offset_type`, `inverted_type`, `block_type`): the same fields, `key` as the type.
fn retype(v: &Value, key: &str) -> Value {
    let mut o = v.clone();
    if let Some(m) = o.as_object_mut() {
        let t = m.remove(key).unwrap_or(Value::Null);
        m.insert("type".to_owned(), t);
    }
    o
}

/// BlockStateLoadable: `"minecraft:dirt"` or `{"block": ..., "properties": {...}}`, as a state string.
fn state_text(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_owned());
    }
    let id = v["block"].as_str().or_else(|| v["Name"].as_str())?;
    let props = v["properties"].as_object().or_else(|| v["Properties"].as_object());
    Some(match props {
        Some(p) if !p.is_empty() => {
            let list: Vec<String> = p.iter().map(|(k, x)| format!("{k}={}", x.as_str().map_or_else(|| x.to_string(), str::to_owned))).collect();
            format!("{id}[{}]", list.join(","))
        }
        _ => id.to_owned(),
    })
}

fn dir_named(name: &str) -> Option<Pos> {
    Some(match name {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        "east" => [1, 0, 0],
        _ => return None,
    })
}

fn direction(face: Pos) -> Direction {
    match face {
        [0, -1, 0] => Direction::Down,
        [0, 0, -1] => Direction::North,
        [0, 0, 1] => Direction::South,
        [-1, 0, 0] => Direction::West,
        [1, 0, 0] => Direction::East,
        _ => Direction::Up,
    }
}

fn add(p: Pos, d: Pos) -> Pos {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

fn neg(d: Pos) -> Pos {
    [-d[0], -d[1], -d[2]]
}

fn center(p: Pos) -> [f64; 3] {
    [f64::from(p[0]) + 0.5, f64::from(p[1]) + 0.5, f64::from(p[2]) + 0.5]
}

// ---- Contexts (FluidEffectContext)

#[derive(Clone, Copy)]
pub(crate) enum Target {
    Entity(EntityRef),
    /// FluidEffectContext.Block: the block hit, the face, the point.
    Block { pos: Pos, face: Pos, point: [f64; 3] },
}

#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    /// The holder (`getEntity`, and `getPlayer` when it is one); none for a fluid cannon's block effects
    /// (FluidEffectContext.builder(level).block(hit) with no `user`).
    pub user: Option<LivingRef>,
    pub target: Target,
}

impl Ctx {
    /// `getBlockPos`: the block hit, or the block the target stands in.
    fn block_pos(&self, host: &dyn Host) -> Option<Pos> {
        match self.target {
            Target::Block { pos, .. } => Some(pos),
            Target::Entity(e) => e.block_position(host),
        }
    }
    /// `getLocation`: the point hit, or the target's position.
    fn location(&self, host: &dyn Host) -> Option<[f64; 3]> {
        match self.target {
            Target::Block { point, .. } => Some(point),
            Target::Entity(e) => e.position(host),
        }
    }
}

fn player_of(host: &mut dyn ServerHost, living: LivingRef) -> Option<PlayerRef> {
    let uuid = living.entity().uuid(host)?;
    host.player(uuid)
}

/// ModifierUtil.consumesResources: anyone but a creative player.
fn consumes(host: &mut dyn ServerHost, living: LivingRef) -> bool {
    player_of(host, living).is_none_or(|p| !p.is_creative(&*host).unwrap_or(false))
}

/// `breakRestricted` / `placeRestricted`: a player who may not build here (adventure mode).
fn restricted(host: &mut dyn ServerHost, cx: &Ctx) -> bool {
    cx.user.and_then(|u| player_of(host, u)).is_some_and(|p| !p.may_build(&*host).unwrap_or(true))
}

fn state_at(host: &dyn Host, pos: Pos) -> Option<BlockState> {
    here(host)?.block_state(host, pos)
}

fn block_id(host: &dyn Host, state: BlockState) -> String {
    host.block_state_string(state).map(|s| s.split('[').next().unwrap_or_default().to_owned()).unwrap_or_default()
}

fn is_air(host: &dyn Host, state: BlockState) -> bool {
    host.block_states().is_air(state).unwrap_or(false)
}

fn once(what: &str) {
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);
    if SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(what.to_owned()) {
        tlog(&format!("fluid effect {what}: not ported"));
    }
}

// ---- Applying

/// FluidEffects.applyToBlock / applyToEntity: `list` at the level `have` mB reach (at most `scale`); the mB spent.
pub(crate) fn apply_list(host: &mut dyn ServerHost, list: &[Value], per: i32, have: i32, scale: f32, cx: &Ctx) -> i32 {
    if per <= 0 || have <= 0 || list.is_empty() {
        return 0;
    }
    let level = level_of(have, per, scale);
    let lv = Lv { value: level, max: scale };
    let mut used = 0.0f32;
    for e in list {
        let u = apply(host, e, lv, cx);
        if u > used {
            used = u;
        }
    }
    spent(per, level, used)
}

/// One effect (FluidEffect.apply): the level it used, 0 when it did nothing.
pub(crate) fn apply(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx) -> f32 {
    let ty = e["type"].as_str().unwrap_or("");
    match ty {
        // ConditionalFluidEffect.Block (`block`) / .Entity (`target`).
        "tconstruct:conditional" => {
            let ok = match cx.target {
                Target::Block { pos, .. } => state_at(&*host, pos).is_some_and(|s| block_pred(&*host, s, &e["block"])),
                Target::Entity(t) => entity_pred(&*host, t, &e["target"]),
            };
            if ok { apply(host, &e["effect"], lv, cx) } else { 0.0 }
        }
        // ScalingFluidEffect: the highest step the level reaches, at the level over the step's, its use times the step.
        "tconstruct:scaling" => {
            let steps = e["effects"].as_array().cloned().unwrap_or_default();
            for s in steps.iter().rev() {
                let at = s["level"].as_f64().unwrap_or(0.0) as f32;
                if lv.value >= at {
                    return apply(host, &s["effect"], lv.divide(at), cx) * at;
                }
            }
            0.0
        }
        // SequenceFluidEffect: in order until one does nothing; the most any used.
        "tconstruct:sequence" => {
            let mut max = 0.0f32;
            for s in e["effects"].as_array().cloned().unwrap_or_default() {
                let u = apply(host, &s, lv, cx);
                if u <= 0.0 {
                    break;
                }
                max = max.max(u);
            }
            max
        }
        "tconstruct:drop_item" => drop_item(host, e, lv, cx),
        "tconstruct:area_mob_effect" => area_mob_effect(host, e, lv, cx),
        "tconstruct:set_block" => set_block(host, e, lv, cx),
        // BlockInteractFluidEffect / EntityInteractFluidEffect: the holder uses its held item on the block or entity
        // (useOn, BlockState.use, interactLivingEntity). Sunrise has no call that makes a mob or a player use an item
        // from the server, so ender doesn't interact.
        "tconstruct:interact" => {
            once(ty);
            0.0
        }
        // The tank keeps a fluid and its amount only (ToolTank refuses a fluid with components), so a potion never
        // reaches a tool: PotionFluidEffect and PotionCloudFluidEffect have nothing to read.
        "tconstruct:potion" | "tconstruct:potion_cloud" => 0.0,
        "tconstruct:mob_effect" if e["action"].as_str() != Some("remove") => match cx.target {
            Target::Entity(t) => host.living(t).map_or(0.0, |l| mob_effect(host, l, e, lv, e["action"].as_str() != Some("set"))),
            Target::Block { .. } => 0.0,
        },
        "tconstruct:teleport" => teleport(host, e, lv, cx),
        "tconstruct:calcified" => calcified(host, lv, cx),
        _ => match cx.target {
            Target::Block { pos, face, point } => block_effect(host, e, ty, lv, cx, pos, face, point),
            Target::Entity(t) => {
                if cx.user.is_some_and(|u| tank::apply_leaf(host, e, lv.value, u, t)) {
                    lv.value
                } else {
                    0.0
                }
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn block_effect(host: &mut dyn ServerHost, e: &Value, ty: &str, lv: Lv, cx: &Ctx, pos: Pos, face: Pos, point: [f64; 3]) -> f32 {
    match ty {
        // OffsetBlockFluidEffect: the effect (its type in `offset_type`) on the block beside the face, or along
        // `offset_direction`.
        "tconstruct:offset" => {
            let dir = e["offset_direction"].as_str().and_then(dir_named).unwrap_or(face);
            let mut inner = retype(e, "offset_type");
            if let Some(m) = inner.as_object_mut() {
                m.remove("offset_direction");
            }
            let moved = Ctx { user: cx.user, target: Target::Block { pos: add(pos, dir), face: dir, point } };
            apply(host, &inner, lv, &moved)
        }
        "tconstruct:place_block" => place_block(host, e, lv, cx, pos, face, point),
        "tconstruct:break_block" => break_block(host, e, lv, cx, pos),
        "tconstruct:remove_block" => remove_block(host, lv, pos),
        "tconstruct:melt_block" => melt_block(host, e, lv, cx, pos),
        "tconstruct:move_block" => move_block(host, e, lv, cx, pos, face),
        "tconstruct:mob_effect_cloud" => mob_effect_cloud(host, e, lv, cx, pos, face, point),
        "tconstruct:weather" => weather(host, lv, pos),
        "tconstruct:explosion" => {
            // MobExplosion needs an attacker: a cannon's explosion effect does nothing.
            if cx.user.is_some_and(|u| tank::explosion(host, e, lv.value, u, point)) {
                lv.value
            } else {
                0.0
            }
        }
        other => {
            once(other);
            0.0
        }
    }
}

// ---- Predicates (IJsonPredicate<BlockState>, IJsonPredicate<LivingEntity>)

/// The block predicates the fluid effects use.
fn block_pred(host: &dyn Host, state: BlockState, p: &Value) -> bool {
    let ty = match p {
        Value::String(s) => s.as_str(),
        Value::Object(_) => p["type"].as_str().unwrap_or(""),
        _ => return true,
    };
    let bs = host.block_states();
    match ty {
        "mantle:any" => true,
        "mantle:or" => p["predicates"].as_array().is_some_and(|a| a.iter().any(|x| block_pred(host, state, x))),
        "mantle:and" => p["predicates"].as_array().is_none_or(|a| a.iter().all(|x| block_pred(host, state, x))),
        "mantle:inverted" => !block_pred(host, state, &retype(p, "inverted_type")),
        "mantle:set" => {
            let id = block_id(host, state);
            p["blocks"].as_array().is_some_and(|a| a.iter().any(|b| b.as_str() == Some(id.as_str())))
        }
        "mantle:tag" => p["tag"].as_str().is_some_and(|t| crate::compat::block_tag(host.tags(), state.block(), t).unwrap_or(false)),
        // BlockState.blocksMotion: a collision shape, cobweb and bamboo shoots aside.
        "mantle:blocks_motion" => {
            let id = block_id(host, state);
            id != "minecraft:cobweb"
                && id != "minecraft:bamboo_sapling"
                && match bs.collision(state) {
                    Some(StateCollision::Fixed(v)) | Some(StateCollision::Contextual(v)) => !v.is_empty(),
                    Some(StateCollision::Positional) => true,
                    _ => false,
                }
        }
        "mantle:can_be_replaced" => bs.replaceable(state).unwrap_or(false),
        "tconstruct:bush" => bush(host, state),
        // TierPredicate: a tool of `tier` harvests it (the block isn't in `#incorrect_for_<tier>_tool`).
        "tconstruct:harvest_tier" => {
            let tier = p["tier"].as_str().unwrap_or("minecraft:wood");
            let name = tier.rsplit(':').next().unwrap_or(tier);
            !crate::compat::block_tag(host.tags(), state.block(), &format!("minecraft:incorrect_for_{name}_tool")).unwrap_or(false)
        }
        other => {
            once(&format!("block predicate {other}"));
            false
        }
    }
}

/// `instanceof BushBlock`: Sunrise has no class read for it (BlockClass has none), so the plants by their tags and
/// the rest of 1.20's BushBlock family by id.
fn bush(host: &dyn Host, state: BlockState) -> bool {
    const TAGS: [&str; 4] = ["minecraft:flowers", "minecraft:saplings", "minecraft:crops", "minecraft:small_flowers"];
    const IDS: [&str; 18] = [
        "minecraft:short_grass",
        "minecraft:fern",
        "minecraft:dead_bush",
        "minecraft:brown_mushroom",
        "minecraft:red_mushroom",
        "minecraft:sweet_berry_bush",
        "minecraft:nether_wart",
        "minecraft:lily_pad",
        "minecraft:seagrass",
        "minecraft:crimson_fungus",
        "minecraft:warped_fungus",
        "minecraft:crimson_roots",
        "minecraft:warped_roots",
        "minecraft:nether_sprouts",
        "minecraft:pumpkin_stem",
        "minecraft:melon_stem",
        "minecraft:attached_pumpkin_stem",
        "minecraft:attached_melon_stem",
    ];
    let id = block_id(host, state);
    IDS.contains(&id.as_str()) || TAGS.iter().any(|t| crate::compat::block_tag(host.tags(), state.block(), t).unwrap_or(false))
}

/// The living-entity predicates the fluid effects test the target with (TinkerPredicate.matches: a target that
/// isn't living matches only `mantle:any`).
fn entity_pred(host: &dyn Host, t: EntityRef, p: &Value) -> bool {
    let ty = match p {
        Value::String(s) => s.as_str(),
        Value::Object(_) => p["type"].as_str().unwrap_or(""),
        _ => return true,
    };
    if ty == "mantle:any" {
        return true;
    }
    let Some(living) = host.living(t) else { return false };
    match ty {
        // `EntityType.fireImmune`, the game's answer for every mob (a mod's too).
        "mantle:fire_immune" => t.fire_immune(host).unwrap_or(false),
        // LivingEntity.isSensitiveToWater.
        "mantle:water_sensitive" => {
            let kind = t.kind(host).and_then(|k| k.id(host)).as_deref().unwrap_or("").to_owned();
            matches!(kind.as_str(), "minecraft:enderman" | "minecraft:blaze" | "minecraft:snow_golem" | "minecraft:strider")
        }
        "mantle:has_effect" => p["effect"].as_str().and_then(|id| md::effect_key(host, id).or_else(|| crate::gadgets::effect(id))).is_some_and(|k| living.effect(host, k).is_some()),
        "mantle:inverted" => !entity_pred(host, t, &retype(p, "inverted_type")),
        "mantle:or" => p["predicates"].as_array().is_some_and(|a| a.iter().any(|x| entity_pred(host, t, x))),
        "mantle:and" => p["predicates"].as_array().is_none_or(|a| a.iter().all(|x| entity_pred(host, t, x))),
        // BlockAtEntityPredicate: the block the entity stands in.
        "mantle:block_at_entity" => t.block_position(host).and_then(|b| state_at(host, b)).is_some_and(|s| block_pred(host, s, &retype(p, "block_type"))),
        other => {
            once(&format!("entity predicate {other}"));
            false
        }
    }
}

// ---- General effects (both contexts)

/// FluidMobEffect.apply: `add` lengthens a same-level effect by `time x level`; `set` tops it up to `time x level`
/// and uses only the part it added. A `time` of -1 is infinite and needs a full level.
fn mob_effect(host: &mut dyn ServerHost, living: LivingRef, e: &Value, lv: Lv, add: bool) -> f32 {
    let Some(id) = e["effect"].as_str() else { return 0.0 };
    let Some(key) = md::effect_key(&*host, id).or_else(|| crate::gadgets::effect(id)) else { return 0.0 };
    let time = e["time"].as_i64().unwrap_or(-1) as i32;
    let amp = e["level"].as_i64().unwrap_or(1) as i32 - 1;
    let (duration, used) = if time == -1 {
        if !lv.full() {
            return 0.0;
        }
        (-1, 1.0)
    } else {
        match living.effect(&*host, key) {
            Some(ex) if ex.amplifier >= amp => {
                if ex.amplifier > amp {
                    return 0.0;
                }
                if add {
                    let extra = (time as f32 * lv.value) as i32;
                    if extra <= 0 {
                        return 0.0;
                    }
                    (ex.duration + extra, lv.value)
                } else {
                    let existing = ex.duration as f32 / time as f32;
                    let effective = lv.effective(existing);
                    if effective < existing {
                        return 0.0;
                    }
                    ((time as f32 * effective) as i32, effective - existing)
                }
            }
            _ => ((time as f32 * lv.value) as i32, lv.value),
        }
    };
    if duration == 0 {
        return 0.0;
    }
    // Tinkers' own effects hide their particles (TinkerEffect).
    let visible = !id.starts_with("tconstruct:");
    if living.add_effect(host, &ActiveEffect::new(key, duration, amp.clamp(0, 255), false, visible, true)) { used } else { 0.0 }
}

/// AreaMobEffectFluidEffect: the effect on each living entity in the block (`getBlockPos`); `group_cost` "sum" adds
/// their uses (each lowering the level left), "max" keeps the most.
fn area_mob_effect(host: &mut dyn ServerHost, e: &Value, mut lv: Lv, cx: &Ctx) -> f32 {
    let (Some(level), Some(p)) = (here(&*host), cx.block_pos(&*host)) else { return 0.0 };
    let min = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
    let list = entities_in(&*host, level, min, [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0]).unwrap_or_default();
    let sum = e["group_cost"].as_str() != Some("max");
    let add = e["action"].as_str() != Some("set");
    let mut used = 0.0f32;
    for ent in list {
        let Some(l) = host.living(ent) else { continue };
        let u = mob_effect(host, l, e, lv, add);
        if sum {
            used += u;
            lv = lv.subtract(u);
        } else if u > used {
            used = u;
        }
    }
    used
}

/// DropItemFluidEffect: `(int) (level x count)` lots of the item at the location (ModifierUtil.dropItem).
fn drop_item(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx) -> f32 {
    let (id, each) = match &e["item"] {
        Value::String(s) => (s.clone(), 1),
        o => (o["item"].as_str().or_else(|| o["id"].as_str()).unwrap_or_default().to_owned(), o["count"].as_i64().unwrap_or(1).max(1) as i32),
    };
    let count = (lv.value * each as f32) as i32;
    if count <= 0 || id.is_empty() {
        return 0.0;
    }
    let Some(stack) = new_stack(&id, (count * each) as u32) else { return 0.0 };
    let ok = match cx.target {
        Target::Entity(t) => matches!(t.spawn_at_location(host, stack, 0.0), Ok(Some(_))),
        Target::Block { point, .. } => {
            let Some(level) = here(&*host) else { return 0.0 };
            let mut item = Compound::new();
            item.insert(js("id"), Tag::String(js(&id)));
            item.insert(js("count"), Tag::Int(count * each));
            let mut nbt = Compound::new();
            nbt.insert(js("Item"), Tag::Compound(item));
            nbt.insert(js("PickupDelay"), Tag::Short(10));
            matches!(level.summon(host, "minecraft:item", point, nbt), Ok(Some(_)))
        }
    };
    if ok { count as f32 / each as f32 } else { 0.0 }
}

/// SetBlockFluidEffect (a full level): the block at `getBlockPos` becomes the state, with the old one's break effect.
fn set_block(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx) -> f32 {
    if !lv.full() {
        return 0.0;
    }
    let (Some(level), Some(pos)) = (here(&*host), cx.block_pos(&*host)) else { return 0.0 };
    let Some(new) = state_text(&e["block"]).and_then(|t| host.block_state_id(&t)) else {
        once(&format!("set_block {}", e["block"]));
        return 0.0;
    };
    let Some(old) = level.block_state(&*host, pos) else { return 0.0 };
    if old == new || restricted(host, cx) {
        return 0.0;
    }
    if matches!(level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS), Ok(true)) && !is_air(&*host, old) {
        let _ = level.block_break_effect(host, pos, old);
    }
    1.0
}

/// RandomTeleportFluidEffect: TeleportHelper.randomNearbyTeleport with the leveled diameter and tries.
fn teleport(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx) -> f32 {
    let Target::Entity(t) = cx.target else { return 0.0 };
    let Some(living) = host.living(t) else { return 0.0 };
    let is_flat = flat(&e["diameter"]) && flat(&e["chances"]);
    if !lv.full() && is_flat {
        return 0.0;
    }
    let diameter = leveling_int(&e["diameter"], lv.value, 16);
    let chances = leveling_int(&e["chances"], lv.value, 16);
    super::armor_mods::random_nearby_teleport(host, living, diameter, chances);
    if is_flat { 1.0 } else { lv.value }
}

/// StrongBonesModifier.FLUID_EFFECT (milk): with strong bones on the helmet, resistance for `(int) (200 x level)` per
/// modifier level. Java also gives `tconstruct:calcified` to the wearers of calcifiable armor; the port has no such
/// effect (nor the calcifiable armor level), so that half doesn't apply.
fn calcified(host: &mut dyn ServerHost, lv: Lv, cx: &Ctx) -> f32 {
    let Target::Entity(t) = cx.target else { return 0.0 };
    let Some(living) = host.living(t) else { return 0.0 };
    let each = (200.0 * lv.value) as i32;
    let Some(helmet) = living.equipment(&*host, EquipmentSlot::Head) else { return 0.0 };
    let n = md::modifier_level(&helmet, "tconstruct:strong_bones");
    let Some(key) = md::effect_key(&*host, "minecraft:resistance") else { return 0.0 };
    if n > 0 && living.add_effect(host, &ActiveEffect::new(key, each * n, 0, false, true, true)) { lv.value } else { 0.0 }
}

// ---- Block effects

/// PlaceBlockFluidEffect (a full level): the block (or, without one, the holder's off- then main-hand block item,
/// one used up unless creative) placed as a player places it, against the face; its place sound or `sound`.
#[allow(clippy::too_many_arguments)]
fn place_block(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx, pos: Pos, face: Pos, point: [f64; 3]) -> f32 {
    if !lv.full() {
        return 0.0;
    }
    let sound = e["sound"].as_str();
    if let Some(id) = e["block"].as_str() {
        if restricted(host, cx) {
            return 0.0;
        }
        return if place_state(host, cx, id, sound, pos, face, point) { 1.0 } else { 0.0 };
    }
    // The holder's block item: a cannon has no hands, so only a named block is placed from one.
    let Some(user) = cx.user else { return 0.0 };
    for hand in [Hand::Off, Hand::Main] {
        let Some(held) = user.hand_item(&*host, hand) else { continue };
        let id = sid(&held);
        if host.block_state_id(id).is_none() {
            continue;
        }
        if restricted(host, cx) || !place_state(host, cx, id, sound, pos, face, point) {
            return 0.0;
        }
        if consumes(host, user) {
            let left = held.count().saturating_sub(1);
            let rest = if left == 0 { None } else { with_count(&held, left) };
            let _ = user.set_hand_item(host, hand, rest);
        }
        return 1.0;
    }
    0.0
}

/// BlockItem.place through a BlockPlaceContext at the hit: the clicked block if it can be replaced, else the one
/// beside the face; the block's placement state, survival, the write with `setPlacedBy`, the sound.
#[allow(clippy::too_many_arguments)]
fn place_state(host: &mut dyn ServerHost, cx: &Ctx, id: &str, sound: Option<&str>, pos: Pos, face: Pos, point: [f64; 3]) -> bool {
    let Some(level) = here(&*host) else { return false };
    let Some(base) = host.block_state_id(id) else { return false };
    let Some(clicked) = level.block_state(&*host, pos) else { return false };
    let replace_clicked = host.block_states().replaceable(clicked).unwrap_or(false);
    let target = if replace_clicked { pos } else { add(pos, face) };
    if !replace_clicked && !level.block_state(&*host, target).is_some_and(|s| host.block_states().replaceable(s).unwrap_or(false)) {
        return false;
    }
    let mut pc = PlacementContext::new(BlockPos::new(target[0], target[1], target[2]), direction(face), item_key(id));
    pc.hit_pos = BlockPos::new(pos[0], pos[1], pos[2]);
    pc.hit = point;
    pc.replace_clicked = replace_clicked;
    pc.source = match cx.user.map(|u| u.entity()) {
        Some(e) => {
            let rot = e.rotation(&*host).unwrap_or([0.0, 0.0]);
            PlacementSource::Player { yaw: rot[0], pitch: rot[1], sneaking: e.is_shift_key_down(&*host).unwrap_or(false) }
        }
        // A cannon places as a dispenser does, along the face.
        None => PlacementSource::Directional { direction: direction(face) },
    };
    let Some(state) = level.state_for_placement(host, base.block(), &pc).ok().flatten() else { return false };
    if !level.can_survive(&*host, target, state).unwrap_or(false) {
        return false;
    }
    if !matches!(level.place_block(host, target, state, true), Ok(true)) {
        return false;
    }
    if let Some(st) = host.block_states().sound(state) {
        let snd = sound.map_or_else(|| st.place.as_str().to_owned(), str::to_owned);
        let _ = level.play_sound(host, &snd, center(target), SoundSource::Blocks, (st.volume + 1.0) / 2.0, st.pitch * 0.8, None);
    }
    true
}

/// BreakBlockFluidEffect: a block whose hardness over `hardness` (1 without one) the level reaches breaks, dropping
/// as broken by hand; the requirement is the level used.
fn break_block(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx, pos: Pos) -> f32 {
    let Some(level) = here(&*host) else { return 0.0 };
    let Some(state) = level.block_state(&*host, pos) else { return 0.0 };
    if is_air(&*host, state) {
        return 0.0;
    }
    let speed = host.block_states().destroy_speed(state).unwrap_or(-1.0);
    if speed < 0.0 || restricted(host, cx) {
        return 0.0;
    }
    let hardness = e["hardness"].as_f64().unwrap_or(0.0) as f32;
    let need = if hardness == 0.0 { 1.0 } else { speed / hardness };
    if need > lv.value {
        return 0.0;
    }
    let _ = level.destroy_block(host, pos, true, None, cx.user.map(|u| u.entity()), false);
    need
}

/// FluidEffect.REMOVE_BLOCK (a full level): the block becomes what its fluid leaves (a waterlogged block its water),
/// else air.
fn remove_block(host: &mut dyn ServerHost, lv: Lv, pos: Pos) -> f32 {
    if !lv.full() {
        return 0.0;
    }
    let Some(level) = here(&*host) else { return 0.0 };
    let Some(old) = level.block_state(&*host, pos) else { return 0.0 };
    let fluid = level.fluid_state(&*host, pos).filter(|f| f.source).and_then(|f| f.fluid.id(&*host).map(|s| s.to_string()));
    let Some(new) = fluid.and_then(|f| host.block_state_id(&f)).or_else(|| host.block_state_id("minecraft:air")) else { return 0.0 };
    if old == new {
        return 0.0;
    }
    if matches!(level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS), Ok(true)) {
        let _ = level.block_break_effect(host, pos, old);
    }
    1.0
}

/// MeltBlockFluidEffect (a full level): a breakable block whose item melts at `temperature` becomes its fluid, a
/// source from `min_amount` mB, else a flowing fluid of `amount x 8 / min_amount` (air under 1).
fn melt_block(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx, pos: Pos) -> f32 {
    let Some(level) = here(&*host) else { return 0.0 };
    let Some(state) = level.block_state(&*host, pos) else { return 0.0 };
    let valid = e.get("block").is_none_or(|p| block_pred(&*host, state, p));
    if is_air(&*host, state) || !valid || !lv.full() {
        return 0.0;
    }
    if host.block_states().destroy_speed(state).unwrap_or(-1.0) < 0.0 || restricted(host, cx) {
        return 0.0;
    }
    let Some(stack) = new_stack(&block_id(&*host, state), 1) else { return 0.0 };
    let temperature = e["temperature"].as_i64().unwrap_or(0) as i32;
    let Some((all, i)) = crate::smeltery::recipes::find_melting(&*host, &stack) else { return 0.0 };
    let m = &all.melting[i];
    if m.temperature > temperature {
        return 0.0;
    }
    let (fluid, amount) = crate::smeltery::recipes::melting_output(&*host, m, &stack);
    if amount <= 0 {
        return 0.0;
    }
    let min = (e["min_amount"].as_i64().unwrap_or(1) as i32).max(1);
    let block = crate::fluids::world_block(&fluid);
    let new = if amount >= min {
        host.block_state_id(&block)
    } else {
        let fl = amount * 8 / min;
        if fl > 0 { host.block_state_id(&format!("{block}[level={}]", 8 - fl)) } else { None }
    };
    let Some(new) = new.or_else(|| host.block_state_id("minecraft:air")) else { return 1.0 };
    if matches!(level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS), Ok(true)) {
        let _ = level.block_break_effect(host, pos, state);
    }
    1.0
}

/// PistonBaseBlock.isPushable for a slime push.
fn pushable(host: &dyn Host, state: BlockState, dir: Pos, allow_destroy: bool, facing: Pos) -> bool {
    let bs = host.block_states();
    if bs.is_air(state).unwrap_or(false) {
        return true;
    }
    let text = host.block_state_string(state).unwrap_or_default();
    let id = text.split('[').next().unwrap_or_default();
    if matches!(id, "minecraft:obsidian" | "minecraft:crying_obsidian" | "minecraft:respawn_anchor" | "minecraft:reinforced_deepslate") {
        return false;
    }
    if matches!(id, "minecraft:piston" | "minecraft:sticky_piston") {
        if text.contains("extended=true") {
            return false;
        }
    } else {
        if bs.destroy_speed(state).unwrap_or(-1.0) == -1.0 {
            return false;
        }
        match bs.piston_push_reaction(state).ok().flatten() {
            Some(PushReaction::Immoveable) => return false,
            Some(PushReaction::Popped) => return allow_destroy,
            Some(PushReaction::Push) => return dir == facing,
            _ => {}
        }
    }
    !bs.has_block_entity(state).unwrap_or(false)
}

/// MoveBlocksFluidEffect (a full level): a block that pistons pop breaks; else the row from the block (at most 12)
/// moves one block away from the face (`push`) or toward it, when it ends in air or a block that pops. The blocks
/// move at once: Sunrise has no moving-piston block entity to animate them (Java's PushBlockRowPacket).
fn move_block(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx, pos: Pos, face: Pos) -> f32 {
    if !lv.full() || restricted(host, cx) {
        return 0.0;
    }
    let Some(level) = here(&*host) else { return 0.0 };
    let Some(original) = level.block_state(&*host, pos) else { return 0.0 };
    if is_air(&*host, original) {
        return 0.0;
    }
    let bs = host.block_states();
    if bs.piston_push_reaction(original).ok().flatten() == Some(PushReaction::Popped) {
        // LiquidBlock: a fluid's own block stays.
        let fluid = level.fluid_state(&*host, pos).filter(|f| f.amount > 0).and_then(|f| f.fluid.id(&*host).map(|s| s.to_string()));
        if fluid.is_some_and(|f| f == block_id(&*host, original)) {
            return 0.0;
        }
        let _ = level.destroy_block(host, pos, true, None, None, false);
        return 1.0;
    }
    let push = e["push"].as_bool().unwrap_or(true);
    let facing = neg(face);
    let dir = if push { facing } else { face };
    if bs.has_block_entity(original).unwrap_or(false) || !pushable(&*host, original, dir, false, facing) {
        return 0.0;
    }
    for moving in 1..=12 {
        let target = [pos[0] + dir[0] * moving, pos[1] + dir[1] * moving, pos[2] + dir[2] * moving];
        let Some(state) = level.block_state(&*host, target) else { return 0.0 };
        if !pushable(&*host, state, dir, true, facing) {
            return 0.0;
        }
        let pops = host.block_states().piston_push_reaction(state).ok().flatten() == Some(PushReaction::Popped);
        if is_air(&*host, state) || pops {
            if pops {
                let _ = level.destroy_block(host, target, true, None, None, false);
            }
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            for i in (0..moving).rev() {
                let from = [pos[0] + dir[0] * i, pos[1] + dir[1] * i, pos[2] + dir[2] * i];
                let Some(s) = level.block_state(&*host, from) else { return 1.0 };
                if !matches!(level.set_block(host, add(from, dir), s, flags), Ok(true)) {
                    return 1.0;
                }
            }
            if let Some(air) = host.block_state_id("minecraft:air") {
                let _ = level.set_block(host, pos, air, flags);
            }
            let pitch = md::rand_f32() * if push { 0.25 } else { 0.15 } + 0.6;
            let _ = level.play_sound(host, "tconstruct:slime_sling", center(pos), SoundSource::Blocks, 0.5, pitch, None);
            return 1.0;
        }
    }
    0.0
}

/// MobEffectCloudFluidEffect: when the block beside the face is free, an area effect cloud at the point (radius 1,
/// -0.5 a use, 10 ticks' wait, shrinking over its 600 ticks) with each effect for `time x level` ticks (over 10).
#[allow(clippy::too_many_arguments)]
fn mob_effect_cloud(host: &mut dyn ServerHost, e: &Value, lv: Lv, cx: &Ctx, pos: Pos, face: Pos, point: [f64; 3]) -> f32 {
    let Some(level) = here(&*host) else { return 0.0 };
    if !level.block_state(&*host, add(pos, face)).is_some_and(|s| host.block_states().replaceable(s).unwrap_or(false)) {
        return 0.0;
    }
    let mut list = Vec::new();
    for x in e["effects"].as_array().cloned().unwrap_or_default() {
        let time = (x["time"].as_i64().unwrap_or(0) as f32 * lv.value) as i32;
        let Some(id) = x["effect"].as_str() else { continue };
        if time > 10 && (md::effect_key(&*host, id).is_some() || crate::gadgets::effect(id).is_some()) {
            let mut c = Compound::new();
            c.insert(js("id"), Tag::String(js(id)));
            c.insert(js("amplifier"), Tag::Byte((x["level"].as_i64().unwrap_or(1) - 1).clamp(0, 127) as i8));
            c.insert(js("duration"), Tag::Int(time));
            list.push(Tag::Compound(c));
        }
    }
    if list.is_empty() {
        return 0.0;
    }
    let mut contents = Compound::new();
    contents.insert(js("custom_effects"), Tag::List(list));
    let mut nbt = Compound::new();
    nbt.insert(js("potion_contents"), Tag::Compound(contents));
    nbt.insert(js("Radius"), Tag::Float(1.0f32.to_bits()));
    nbt.insert(js("RadiusOnUse"), Tag::Float((-0.5f32).to_bits()));
    nbt.insert(js("WaitTime"), Tag::Int(10));
    nbt.insert(js("Duration"), Tag::Int(600));
    nbt.insert(js("RadiusPerTick"), Tag::Float((-1.0f32 / 600.0).to_bits()));
    if let Some(u) = cx.user.and_then(|u| u.entity().uuid(host)) {
        nbt.insert(js("Owner"), Tag::IntArray(vec![(u >> 96) as i32, (u >> 64) as i32, (u >> 32) as i32, u as i32]));
    }
    let ok = matches!(level.summon(host, "minecraft:area_effect_cloud", point, nbt), Ok(Some(_)));
    if ok { lv.value } else { 0.0 }
}

fn age_index(a: WeatheringAge) -> i32 {
    match a {
        WeatheringAge::Unaffected => 0,
        WeatheringAge::Exposed => 1,
        WeatheringAge::Weathered => 2,
        _ => 3,
    }
}

/// ChangeOverTimeBlock.getNextState's chance: `((older + 1) / (older + same + 1))²` (x 0.75 for fresh copper), none
/// when a younger stage is within 4 blocks (Manhattan).
pub(crate) fn weather_chance(age: i32, neighbours: &[i32]) -> f32 {
    let (mut same, mut older) = (0, 0);
    for &n in neighbours {
        if n < age {
            return 0.0;
        }
        if n > age {
            older += 1;
        } else {
            same += 1;
        }
    }
    let f = (older + 1) as f32 / (older + same + 1) as f32;
    f * f * if age == 0 { 0.75 } else { 1.0 }
}

/// FluidEffect.WEATHER (a full level, weathering copper): WeatheringCopper.applyChangeOverTime, the next stage at
/// the neighbours' chance.
fn weather(host: &mut dyn ServerHost, lv: Lv, pos: Pos) -> f32 {
    if !lv.full() {
        return 0.0;
    }
    let Some(level) = here(&*host) else { return 0.0 };
    let Some(state) = level.block_state(&*host, pos) else { return 0.0 };
    let bs = host.block_states();
    let Some(age) = bs.weathering_age(state) else { return 0.0 };
    let mut near = Vec::new();
    for dx in -4i32..=4 {
        for dy in -4i32..=4 {
            for dz in -4i32..=4 {
                let d = dx.abs() + dy.abs() + dz.abs();
                if d == 0 || d > 4 {
                    continue;
                }
                if let Some(a) = level.block_state(&*host, [pos[0] + dx, pos[1] + dy, pos[2] + dz]).and_then(|s| bs.weathering_age(s)) {
                    near.push(age_index(a));
                }
            }
        }
    }
    if md::rand_f32() < weather_chance(age_index(age), &near)
        && let Some(next) = bs.next_weathering_stage(state)
    {
        let _ = level.set_block(host, pos, next, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
    }
    1.0
}

// ---- Particles (FluidParticleData: the fluid's block particles here)

pub(crate) fn fluid_particles(host: &mut dyn ServerHost, fluid: &str, at: [f64; 3], count: i32, spread: [f64; 3], speed: f64) {
    let (Some(key), Some(level)) = (BLOCK_PARTICLE.get().copied(), here(&*host)) else { return };
    let Some(state) = host.block_state_id(&crate::fluids::world_block(fluid)) else { return };
    let _ = level.send_particles(host, &ParticleOptions::simple(key), Some(state), at, spread, speed, count);
}

// ---- Fluid cannons (FluidCannonBlockEntity.shoot)

/// FluidEffectManager.find for a cannon: the amount a level of the fluid's effects costs, and whether it has block
/// effects and entity effects.
pub(crate) fn cannon_effects(host: &dyn Host, fluid: &str) -> Option<(i32, bool, bool)> {
    let doc = tank::find(host, fluid)?;
    let has = |k: &str| doc[k].as_array().is_some_and(|a| !a.is_empty());
    Some((doc["fluid"]["amount"].as_i64().unwrap_or(0) as i32, has("block_effects"), has("entity_effects")))
}

/// FluidEffects.applyToBlock with no user (a cannon's, or its projectile's hit): the fluid's block effects at `pos`, the
/// level `have` mB reach, at most `power`; the mB spent.
pub(crate) fn apply_block_effects(host: &mut dyn ServerHost, fluid: &str, have: i32, power: f32, pos: Pos, face: Pos, point: [f64; 3]) -> i32 {
    let Some(doc) = tank::find(&*host, fluid) else { return 0 };
    let per = doc["fluid"]["amount"].as_i64().unwrap_or(0) as i32;
    let list = doc["block_effects"].as_array().cloned().unwrap_or_default();
    let cx = Ctx { user: None, target: Target::Block { pos, face, point } };
    apply_list(host, &list, per, have, power, &cx)
}

// ---- Splashing (SplashingModule)

fn splash_ready(host: &dyn Host, stack: &ItemStack, list: &str) -> Option<(i32, String, i32, Vec<Value>, i32)> {
    let lvl = md::modifier_level(stack, SPLASHING);
    if lvl <= 0 || !tool_initialized(stack) || tool_broken(stack) || !super::tool_inventory::can_interact(host, stack, SPLASHING, super::tool_inventory::Source::RightClick) {
        return None;
    }
    let (f, n) = tank::fluid(stack)?;
    let doc = tank::find(host, &f)?;
    let effects = doc[list].as_array().filter(|a| !a.is_empty())?.clone();
    let per = doc["fluid"]["amount"].as_i64().unwrap_or(0) as i32;
    Some((lvl, f, n, effects, per))
}

/// The use's cooldown: `20 / draw speed` ticks.
fn splash_cooldown(host: &mut dyn ServerHost, p: PlayerRef, stack: &ItemStack) {
    let draw = tool_stat(stack, "tconstruct:draw_speed");
    if draw > 0.0 {
        let _ = p.set_item_cooldown(host, sid(stack), (20.0 / draw) as i32);
    }
}

/// After a splash: the tank left (when anything was hit) and `ceil(targets x level)` wear, unless creative.
fn splash_finish(host: &mut dyn ServerHost, living: LivingRef, hand: Hand, stack: &ItemStack, fluid: &str, have: i32, targets: i32, level: f32) {
    if !consumes(host, living) {
        return;
    }
    if targets > 0
        && let Some(mut out) = living.hand_item(&*host, hand).filter(|h| sid(h) == sid(stack))
    {
        tank::set_fluid(&mut out, Some((fluid, have)));
        let _ = living.set_hand_item(host, hand, Some(out));
    }
    wear_hand(host, living, hand, (targets as f32 * level).ceil() as i32);
}

/// SplashingModule.afterBlockUse: the tank's block effects on the block clicked, then on the tool's area (as its
/// transform actions reach) while fluid is left.
pub(crate) fn splash_block(host: &mut dyn ServerHost, event: &UseOnEvent<'_>) -> Option<InteractionResult> {
    let stack = event.stack;
    let (lvl, f, n, list, per) = splash_ready(&*host, stack, "block_effects")?;
    let p = host.player(event.player)?;
    let living = LivingRef::new(p.entity());
    splash_cooldown(host, p, stack);
    let level = lvl as f32;
    let (mut have, mut targets) = (n, 0);
    let point = event.hit.point;
    let mut hit = |host: &mut dyn ServerHost, pos: Pos, point: [f64; 3], have: &mut i32, targets: &mut i32| {
        let cx = Ctx { user: Some(living), target: Target::Block { pos, face: event.face, point } };
        let used = apply_list(host, &list, per, *have, level, &cx);
        if used > 0 {
            *targets += 1;
            fluid_particles(host, &f, point, 10, [0.1, 0.2, 0.1], 0.2);
            *have -= used;
        }
    };
    let origin = here(&*host).and_then(|l| l.block_state(&*host, event.pos));
    hit(host, event.pos, point, &mut have, &mut targets);
    if have > 0
        && let (Some(lvl_ref), Some(state)) = (here(&*host), origin)
    {
        let name = block_id(&*host, state);
        let rot = p.entity().rotation(&*host).unwrap_or([0.0, 0.0]);
        let more = super::action::aoe_positions(&*host, lvl_ref, stack, event.pos, (state.block(), &name), event.face, rot).map(|(l, _)| l).unwrap_or_default();
        for q in more.into_iter().filter(|q| *q != event.pos) {
            let off = [point[0] + f64::from(q[0] - event.pos[0]), point[1] + f64::from(q[1] - event.pos[1]), point[2] + f64::from(q[2] - event.pos[2])];
            hit(host, q, off, &mut have, &mut targets);
            if have <= 0 {
                break;
            }
        }
    }
    tlog(&format!("splashing {f} ({n} mB) on {:?}: {targets} blocks, {} mB left", event.pos, have.max(0)));
    splash_finish(host, living, event.hand, stack, &f, have, targets, level);
    Some(InteractionResult::SuccessServer)
}

/// SplashingModule.beforeEntityUse: the tank's entity effects on the entity clicked, then on the others within
/// `1 + expanded` of it while fluid is left.
pub(crate) fn splash_entity(host: &mut dyn ServerHost, event: &EntityInteractEvent<'_>) -> bool {
    let Some(stack) = event.stack else { return false };
    let Some((lvl, f, n, list, per)) = splash_ready(&*host, stack, "entity_effects") else { return false };
    let Some(p) = host.players().acting_player() else { return false };
    let living = LivingRef::new(p.entity());
    splash_cooldown(host, p, stack);
    let Some(target) = u32::try_from(event.entity).ok().and_then(|id| host.entity(id)) else { return true };
    let level = lvl as f32;
    let (mut have, mut targets) = (n, 0);
    let mut hit = |host: &mut dyn ServerHost, e: EntityRef, have: &mut i32, targets: &mut i32| {
        let cx = Ctx { user: Some(living), target: Target::Entity(e) };
        let used = apply_list(host, &list, per, *have, level, &cx);
        if used > 0 {
            *targets += 1;
            if let Some(at) = e.position(&*host) {
                fluid_particles(host, &f, [at[0], at[1] + 0.5, at[2]], 10, [0.1, 0.2, 0.1], 0.2);
            }
            *have -= used;
        }
    };
    hit(host, target, &mut have, &mut targets);
    if have > 0
        && let (Some(lvl_ref), Some(bb), Some(tp)) = (here(&*host), target.bounding_box(&*host), target.position(&*host))
    {
        let range = 1.0 + f64::from(md::volatile_int(stack, "tconstruct:expanded").max(0));
        let near = entities_in(&*host, lvl_ref, [bb[0][0] - range, bb[0][1] - 0.25, bb[0][2] - range], [bb[1][0] + range, bb[1][1] + 0.25, bb[1][2] + range]).unwrap_or_default();
        for e in near {
            if e.id() == p.entity().id() || e.id() == target.id() {
                continue;
            }
            let kind = e.kind(&*host).and_then(|k| k.id(&*host)).as_deref().unwrap_or("").to_owned();
            if kind == "minecraft:armor_stand" && e.nbt(host).is_some_and(|c| gi(&c, "Marker", 0) != 0) {
                continue;
            }
            let Some(q) = e.position(&*host) else { continue };
            if (q[0] - tp[0]).powi(2) + (q[1] - tp[1]).powi(2) + (q[2] - tp[2]).powi(2) >= range * range {
                continue;
            }
            hit(host, e, &mut have, &mut targets);
            if have <= 0 {
                break;
            }
        }
    }
    tlog(&format!("splashing {f} ({n} mB) on entity {}: {targets} hit, {} mB left", target.id(), have.max(0)));
    splash_finish(host, living, event.hand, stack, &f, have, targets, level);
    true
}

// ---- Slurping (SlurpingModule)

/// SlurpingModule.slurp with SIMULATE, as far as the port can ask without acting: a slurping tool whose tank holds a
/// fluid with entity effects. (Java also asks each effect whether it would act, e.g. a full player refusing soup.)
pub(crate) fn can_slurp(host: &dyn Host, stack: &ItemStack) -> bool {
    md::modifier_level(stack, SLURPING) > 0
        && tool_initialized(stack)
        && !tool_broken(stack)
        && tank::fluid(stack).and_then(|(f, _)| tank::find(host, &f)).is_some_and(|d| d["entity_effects"].as_array().is_some_and(|a| !a.is_empty()))
}

/// SlurpingModule.getUseDuration for a held tool that can drink.
pub(crate) fn use_duration(host: &dyn Host, event: &mut UseDurationEvent<'_>) {
    if event.duration <= 0 && can_slurp(host, event.stack) {
        event.duration = SLURP_TIME;
    }
}

/// SlurpingModule.getUseAction: drinking.
pub(crate) fn use_animation(host: &dyn Host, event: &mut UseAnimationEvent<'_>) {
    if *event.animation == UseAnimation::None && can_slurp(host, event.stack) {
        *event.animation = UseAnimation::Drink;
    }
}

/// SlurpingModule.addFluidParticles: `count` drops in front of the mouth.
fn mouth_particles(host: &mut dyn ServerHost, living: LivingRef, fluid: &str, count: i32) {
    let e = living.entity();
    let (Some(eye), Some(look)) = (e.eye_position(&*host), e.view_vector(&*host)) else { return };
    let at = [eye[0] + look[0] * 0.6, eye[1] + look[1] * 0.6 - 0.45, eye[2] + look[2] * 0.6];
    fluid_particles(host, fluid, at, count, [0.15, 0.15, 0.15], 0.05);
}

fn drink_sound(host: &mut dyn ServerHost, living: LivingRef) {
    let (Some(level), Some(at)) = (here(&*host), living.entity().position(&*host)) else { return };
    let _ = level.play_sound(host, DRINK, at, SoundSource::Players, 0.5, md::rand_f32() * 0.1 + 0.9, None);
}

/// SlurpingModule.finishDrinking: the tank's entity effects on the drinker at slurping's level; the tool with the
/// fluid left when some was drunk (not in creative).
fn finish_drinking(host: &mut dyn ServerHost, living: LivingRef, stack: &ItemStack) -> Option<ItemStack> {
    let (f, n) = tank::fluid(stack)?;
    drink_sound(host, living);
    mouth_particles(host, living, &f, 16);
    let doc = tank::find(&*host, &f)?;
    let per = doc["fluid"]["amount"].as_i64().unwrap_or(0) as i32;
    let list = doc["entity_effects"].as_array().cloned().unwrap_or_default();
    let strength = md::modifier_level(stack, SLURPING) as f32;
    let cx = Ctx { user: Some(living), target: Target::Entity(living.entity()) };
    let used = apply_list(host, &list, per, n, strength, &cx);
    tlog(&format!("slurping {f} ({n} mB): {used} mB"));
    if used <= 0 || !consumes(host, living) {
        return None;
    }
    let mut out = stack.clone();
    tank::set_fluid(&mut out, Some((&f, n - used)));
    Some(out)
}

/// SlurpingModule.onUsingTick for a held tool: drops every 4 ticks, the drink when the use ends (its last tick).
pub(crate) fn use_tick(host: &mut dyn ServerHost, event: &OnUseTickEvent<'_>) {
    let stack = event.stack;
    if md::modifier_level(stack, SLURPING) <= 0 {
        return;
    }
    let Some(e) = event.entity.and_then(|e| u32::try_from(e).ok()).and_then(|e| host.entity(e)) else { return };
    let living = LivingRef::new(e);
    let use_time = SLURP_TIME - event.remaining;
    if event.remaining == 1 {
        if !can_slurp(&*host, stack) {
            return;
        }
        if let Some(out) = finish_drinking(host, living, stack) {
            let hand = [Hand::Main, Hand::Off].into_iter().find(|h| living.hand_item(&*host, *h).is_some_and(|s| sid(&s) == sid(stack)));
            if let Some(hand) = hand {
                let _ = living.set_hand_item(host, hand, Some(out));
            }
        }
    } else if use_time >= 0 && use_time % 4 == 0
        && let Some((f, _)) = tank::fluid(stack)
    {
        mouth_particles(host, living, &f, 5);
        drink_sound(host, living);
    }
}

fn put_persistent(host: &mut dyn ServerHost, place: &ItemPlace, out: &ItemStack) -> bool {
    host.transaction(|host, tx| {
        if place.edit(host, tx, |ed| ed.copy_component_from(out, md::C_PERSISTENT)).is_err() {
            return Err(());
        }
        Ok(())
    })
    .is_ok()
}

/// SlurpingModule.startInteract (the helmet's key, no modifier key): the drink ends `duration` ticks on (the finish
/// tick in the helmet's persistent data).
pub(crate) fn slurp_key(host: &mut dyn ServerHost, uuid: u128, place: &ItemPlace) -> bool {
    let Some(tool) = place.stack(host) else { return false };
    if !can_slurp(&*host, &tool) {
        return false;
    }
    let Some(now) = host.player(uuid).and_then(|p| p.entity().tick_count(&*host)) else { return false };
    let mut out = tool.clone();
    md::set_persistent_int(&mut out, SLURPING, now + SLURP_TIME);
    put_persistent(host, place, &out)
}

/// SlurpingModule.onInventoryTick on the worn helmet: drops and a sip every 4 ticks, the drink once the time is up.
pub(crate) fn helmet_tick(host: &mut dyn ServerHost, player: PlayerRef, place: &ItemPlace, stack: &ItemStack) {
    let Some(Tag::Int(finish)) = md::persistent_value(stack, SLURPING) else { return };
    if finish <= 0 {
        return;
    }
    let living = LivingRef::new(player.entity());
    let Some(now) = player.entity().tick_count(&*host) else { return };
    let left = finish - now;
    if left < 0 {
        let mut out = finish_drinking(host, living, stack).unwrap_or_else(|| stack.clone());
        md::set_persistent(&mut out, SLURPING, None);
        put_persistent(host, place, &out);
    } else if left % 4 == 0 {
        drink_sound(host, living);
        if let Some((f, _)) = tank::fluid(stack) {
            mouth_particles(host, living, &f, 5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn level_and_cost() {
        // 250 mB of a 50 mB fluid at spilling 2: a full level 2; 30 mB reaches 0.6.
        assert_eq!(level_of(250, 50, 2.0), 2.0);
        assert!((level_of(30, 50, 2.0) - 0.6).abs() < 1e-6);
        // ceil(per x min(level, used)).
        assert_eq!(spent(50, 2.0, 1.0), 50);
        assert_eq!(spent(50, 2.0, 2.0), 100);
        assert_eq!(spent(50, 0.5, 1.0), 25);
        assert_eq!(spent(50, 2.0, 0.0), 0);
        assert_eq!(spent(25, 1.0, 0.5), 13);
    }

    #[test]
    fn effect_level_arithmetic() {
        let lv = Lv { value: 3.0, max: 4.0 };
        assert!(lv.full());
        assert_eq!(lv.divide(2.0), Lv { value: 1.5, max: 2.0 });
        assert_eq!(lv.divide(1.0), lv);
        assert_eq!(lv.subtract(1.0), Lv { value: 2.0, max: 4.0 });
        assert_eq!(lv.effective(0.5), 3.5);
        assert_eq!(lv.effective(2.0), 4.0);
        assert!(!Lv { value: 0.9, max: 1.0 }.full());
    }

    #[test]
    fn leveling_values() {
        assert_eq!(leveling(&json!({"each_level": 8}), 1.5), 12.0);
        assert_eq!(leveling(&json!({"flat": 16}), 3.0), 16.0);
        assert_eq!(leveling(&json!(2.5), 3.0), 2.5);
        assert_eq!(leveling_int(&json!({"each_level": 8}), 1.5, 16), 12);
        assert_eq!(leveling_int(&json!({"flat": 2, "each_level": 3}), 0.5, 16), 3);
        assert_eq!(leveling_int(&Value::Null, 2.0, 16), 16);
        assert!(flat(&json!({"flat": 16})));
        assert!(!flat(&json!({"each_level": 8})));
    }

    #[test]
    fn direct_fields() {
        let offset = json!({"type": "tconstruct:offset", "block": "mantle:can_be_replaced", "effect": {"type": "tconstruct:set_block"}, "offset_type": "tconstruct:conditional"});
        let inner = retype(&offset, "offset_type");
        assert_eq!(inner["type"], "tconstruct:conditional");
        assert_eq!(inner["block"], "mantle:can_be_replaced");
        assert_eq!(inner["effect"]["type"], "tconstruct:set_block");
        let inv = json!({"type": "mantle:inverted", "inverted_type": "mantle:has_effect", "effect": "tconstruct:returning"});
        let r = retype(&inv, "inverted_type");
        assert_eq!(r["type"], "mantle:has_effect");
        assert_eq!(r["effect"], "tconstruct:returning");
    }

    #[test]
    fn block_state_text() {
        assert_eq!(state_text(&json!("minecraft:dirt")).as_deref(), Some("minecraft:dirt"));
        assert_eq!(state_text(&json!({"block": "minecraft:oak_slab", "properties": {"type": "top"}})).as_deref(), Some("minecraft:oak_slab[type=top]"));
        assert_eq!(state_text(&json!({"block": "minecraft:stone"})).as_deref(), Some("minecraft:stone"));
        assert_eq!(state_text(&json!(3)), None);
    }

    #[test]
    fn directions() {
        assert_eq!(dir_named("up"), Some([0, 1, 0]));
        assert_eq!(dir_named("west"), Some([-1, 0, 0]));
        assert_eq!(dir_named("sideways"), None);
        assert_eq!(direction([0, 0, -1]), Direction::North);
        assert_eq!(direction([1, 0, 0]), Direction::East);
        assert_eq!(neg([0, 1, 0]), [0, -1, 0]);
    }

    #[test]
    fn weathering_chance() {
        // Alone, fresh copper: 0.75; any younger neighbour stops it; older ones raise it.
        assert_eq!(weather_chance(0, &[]), 0.75);
        assert_eq!(weather_chance(1, &[0]), 0.0);
        assert_eq!(weather_chance(1, &[1, 1, 1]), 0.0625);
        assert_eq!(weather_chance(1, &[2]), 1.0);
        assert!((weather_chance(0, &[0, 1]) - 0.75 * (2.0f32 / 3.0).powi(2)).abs() < 1e-6);
    }
}
