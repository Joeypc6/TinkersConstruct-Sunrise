//! Stage 3D: armor and shields at the hit, and soulbound.
//! - Shields (BlockingModifier, ToolEvents' shield block): a raised Tinkers' blocking tool stops `min(damage, block
//!   amount)` (the content's `minecraft:blocks_attacks` makes the game raise it and block; `living_shield_block` then
//!   caps what it stops) and wears `1 + floor(blocked)` from 3 blocked (ModifiableItem.damageItem's shield wear).
//!   The hook's host reads no entity, so each player's raised tool is noted in their tick.
//! - Protection (ProtectionModule, ArmorUtil.getDamageForEvent): the worn pieces' protection modules for the damage
//!   type, summed in each player's tick (the wearer predicates and entity variables read there), applied to the hit
//!   in `living_incoming_damage` as Java's protection on the damage after armor, capped at 20 (80 %).
//! - Armor wear (ModifiableArmorItem.damageItem through Player.hurtArmor): each worn Tinkers' piece loses
//!   `max(1, damage / 4)` of a hit armor applies to, through the modifiers' tool damage; done in the next tick.
//! - Soulbound (`tconstruct:soulbound`, ModifierEvents.onPlayerDropItems / PlayerEvent.Clone): the stacks leave the
//!   drops and come back a second after the player is alive again (an insert into a just-respawned player's
//!   inventory doesn't take: Ender IO's finding).

use super::combat::EntPred;
use super::modifier::{self as md, ModModule, ToolMods};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::serde_json::Value;
use mod_api::*;
use std::cell::RefCell;
use std::collections::HashMap;

// ---- Damage sources (Mantle's DamageSourcePredicate)

#[derive(Clone, Debug)]
pub(crate) enum DamagePred {
    Any,
    /// CAN_PROTECT: not `#minecraft:bypasses_enchantments` nor `#minecraft:bypasses_invulnerability`.
    CanProtect,
    Tag(String),
    Indirect,
    /// `mantle:damage_type`: that damage type.
    DamageType(String),
    /// `mantle:has_entity`: the source names a causing entity.
    HasEntity,
    /// `mantle:attacker`: the causing (or direct) entity matches.
    Attacker { causing: bool, pred: EntPred },
    And(Vec<DamagePred>),
    Or(Vec<DamagePred>),
    Not(Box<DamagePred>),
    Never,
}

/// The hit as the damage source predicates read it.
pub(crate) struct HitCx<'a> {
    pub ty: &'a str,
    pub causing: i32,
    pub direct: i32,
    /// The hit's tag service: the damage type and entity type tags.
    pub tags: Option<&'a dyn Tags>,
    pub attacker: Option<Attacker<'a>>,
    /// The wearer has enderference (no enderdodging).
    pub wearer_enderference: bool,
}

/// The hit's causing entity: its id, type and the hit's view of it (when living and lent).
pub(crate) struct Attacker<'a> {
    pub id: i32,
    pub kind: Option<EntityTypeKey>,
    pub view: Option<LivingView<'a>>,
}

impl<'a> HitCx<'a> {
    /// The hit of a `HitHost` hook: its tags and causing entity.
    pub(crate) fn of(level: &'a dyn HitHost, source: &'a HurtSource<'a>) -> HitCx<'a> {
        let attacker = (source.causing > 0).then(|| {
            let view = level.causing();
            Attacker { id: source.causing, kind: view.as_ref().and_then(LivingView::kind), view }
        });
        HitCx { ty: source.damage_type, causing: source.causing, direct: source.direct, tags: Some(level.tags()), attacker, wearer_enderference: false }
    }

    pub(crate) fn indirect(&self) -> bool {
        self.causing != self.direct
    }

    /// OnAttackedModifierHook.isDirectDamage: an entity's own hit, not thorns.
    pub(crate) fn is_direct(&self) -> bool {
        self.causing > 0 && self.causing == self.direct && !self.ty.ends_with("thorns")
    }

    pub(crate) fn has_entity(&self) -> bool {
        self.causing > 0
    }

    /// A damage type tag: the hit's tags, else the hand-written copy of 26.3's.
    pub(crate) fn in_tag(&self, tag: &str) -> bool {
        let tag = tag.trim_start_matches('#');
        if let Some(t) = self.tags
            && let Ok(id) = Identifier::parse(tag)
            && let Some(k) = t.key(&id)
            && let Some(b) = t.damage_type_in_tag(self.ty, k.typed())
        {
            return b;
        }
        in_tag(tag, self.ty)
    }

    /// TinkerPredicate.matches on the causing entity: no living attacker matches only `any`.
    pub(crate) fn attacker_matches(&self, p: &EntPred) -> bool {
        if matches!(p, EntPred::Any) {
            return true;
        }
        let Some(a) = &self.attacker else { return false };
        let flag = |bit: u8| super::armor_mods::flags_of(a.id).is_some_and(|f| f & bit != 0);
        match p {
            EntPred::Any => true,
            EntPred::Never => false,
            EntPred::Or(l) => l.iter().any(|x| self.attacker_matches(x)),
            EntPred::Tag(t) => {
                let (Some(tags), Some(kind)) = (self.tags, a.kind) else { return false };
                let Ok(id) = Identifier::parse(t.trim_start_matches('#')) else { return false };
                let Some(k) = tags.key(&id) else { return false };
                matches!(tags.entity_types(k.typed()), TagMembers::Members(m) if m.contains(&kind))
            }
            EntPred::HasEffect(id) => {
                let key = md::EFFECT_KEYS.get().and_then(|m| m.get(id.as_str()).copied());
                a.view.as_ref().zip(key).is_some_and(|(v, k)| v.potion_affected(k))
            }
            EntPred::FireImmune => flag(1),
            EntPred::OnFire => flag(2),
            EntPred::Sprinting => flag(4),
            EntPred::Airborne => flag(8),
            EntPred::Crouching => flag(16),
        }
    }
}

impl DamagePred {
    pub(crate) fn parse(v: &Value) -> DamagePred {
        DamagePred::parse_key(v, "type")
    }

    fn parse_key(v: &Value, key: &str) -> DamagePred {
        if v.is_null() {
            return DamagePred::Any;
        }
        let kind = v.as_str().or_else(|| v[key].as_str()).unwrap_or("");
        let list = |v: &Value| v["predicates"].as_array().into_iter().flatten().map(DamagePred::parse).collect();
        match kind.trim_start_matches("mantle:") {
            "any" | "always" => DamagePred::Any,
            "can_protect" => DamagePred::CanProtect,
            "tag" => DamagePred::Tag(v["tag"].as_str().unwrap_or("").to_owned()),
            "is_indirect" => DamagePred::Indirect,
            "damage_type" => DamagePred::DamageType(md::pattern_mc(v["name"].as_str().unwrap_or(""))),
            "has_entity" => DamagePred::HasEntity,
            "attacker" => DamagePred::Attacker { causing: v["which"].as_str() != Some("direct"), pred: EntPred::parse(&v["entity_type"]) },
            "and" => DamagePred::And(list(v)),
            "or" => DamagePred::Or(list(v)),
            "inverted" => DamagePred::Not(Box::new(DamagePred::parse_key(v, "inverted_type"))),
            _ => DamagePred::Never,
        }
    }

    /// Whether the predicate reads the attacker (it can only be decided at the hit).
    pub(crate) fn reads_attacker(&self) -> bool {
        match self {
            DamagePred::Attacker { .. } => true,
            DamagePred::And(l) | DamagePred::Or(l) => l.iter().any(DamagePred::reads_attacker),
            DamagePred::Not(p) => p.reads_attacker(),
            _ => false,
        }
    }

    pub(crate) fn matches(&self, cx: &HitCx<'_>) -> bool {
        match self {
            DamagePred::Any => true,
            DamagePred::CanProtect => !cx.in_tag("minecraft:bypasses_enchantments") && !cx.in_tag("minecraft:bypasses_invulnerability"),
            DamagePred::Tag(t) => cx.in_tag(t),
            DamagePred::Indirect => cx.indirect(),
            DamagePred::DamageType(t) => cx.ty == t || cx.ty == t.trim_start_matches("minecraft:"),
            DamagePred::HasEntity => cx.has_entity(),
            // The direct entity is the attacker itself for melee; a projectile's own flags aren't noted.
            DamagePred::Attacker { causing, pred } => (*causing || cx.direct == cx.causing) && cx.attacker_matches(pred),
            DamagePred::And(l) => l.iter().all(|p| p.matches(cx)),
            DamagePred::Or(l) => l.iter().any(|p| p.matches(cx)),
            DamagePred::Not(p) => !p.matches(cx),
            DamagePred::Never => false,
        }
    }
}

/// The damage type tags the protection modules and the armor wear name (vanilla 26.3's and Tinkers' own files), for
/// a host with no damage type tags (`HitCx::in_tag` asks the hit's tags first).
pub(crate) fn in_tag(tag: &str, t: &str) -> bool {
    let t = t.strip_prefix("minecraft:").unwrap_or(t);
    let any = |l: &[&str]| l.contains(&t);
    match tag.trim_start_matches('#') {
        "minecraft:is_fire" => any(&["in_fire", "campfire", "on_fire", "lava", "hot_floor", "unattributed_fireball", "fireball"]),
        "minecraft:is_lightning" => any(&["lightning_bolt"]),
        "minecraft:is_explosion" => any(&["fireworks", "explosion", "player_explosion", "bad_respawn_point"]),
        "minecraft:is_fall" => any(&["fall", "ender_pearl", "stalagmite"]),
        "minecraft:is_projectile" => any(&["arrow", "trident", "mob_projectile", "unattributed_fireball", "fireball", "wither_skull", "thrown", "wind_charge", "spit"]),
        "minecraft:witch_resistant_to" => any(&["magic", "indirect_magic", "sonic_boom", "thorns"]),
        "minecraft:bypasses_enchantments" => any(&["sonic_boom", "tconstruct:bleeding"]),
        "minecraft:bypasses_invulnerability" => any(&["out_of_world", "generic_kill"]),
        "minecraft:bypasses_armor" => any(&[
            "on_fire", "in_wall", "cramming", "drown", "fly_into_wall", "generic", "wither", "dragon_breath", "starve", "fall", "ender_pearl", "freeze",
            "stalagmite", "magic", "indirect_magic", "out_of_world", "generic_kill", "sonic_boom", "outside_border",
        ]),
        "tconstruct:is_melee" => any(&["player_attack", "mob_attack", "mob_attack_no_aggro", "sting", "tconstruct:fluid_impact_melee", "tconstruct:fluid_spike_melee"]),
        "tconstruct:protection/blast" => in_tag("minecraft:is_explosion", t),
        "tconstruct:protection/fall" => in_tag("minecraft:is_fall", t) || t == "fly_into_wall",
        "tconstruct:protection/fire" => in_tag("minecraft:is_fire", t) || in_tag("minecraft:is_lightning", t) || t == "tconstruct:shock",
        "tconstruct:protection/magic" => in_tag("minecraft:witch_resistant_to", t) || any(&["wither", "wither_skull", "dragon_breath"]),
        "tconstruct:protection/melee" => in_tag("tconstruct:is_melee", t) || t == "cramming",
        "tconstruct:protection/projectile" => in_tag("minecraft:is_projectile", t) || any(&["falling_anvil", "falling_block", "falling_stalactite"]),
        _ => false,
    }
}

// ---- Each player's worn armor and raised shield, noted in their tick

#[derive(Default)]
pub(crate) struct Worn {
    /// Each protection module that applies to this wearer now: its damage source and what it adds.
    protection: Vec<(DamagePred, f32)>,
    armor: f32,
    toughness: f32,
    /// A Tinkers' piece is worn (it wears on hits).
    tinkers: bool,
    /// The protection cap (ProtectionModifierHook.getProtectionCap: the `protection_cap` attribute x 25, at most 23.75).
    cap: f32,
    /// The wearer has enderference.
    enderference: bool,
    /// The armor abilities' modules worn now (`armor_mods`).
    pub(crate) extra: super::armor_mods::Extra,
}

/// What `f` reads from an entity's worn abilities (noted in its last tick); None without any.
pub(crate) fn with_extra<R>(entity: i32, f: impl FnOnce(&super::armor_mods::Extra) -> R) -> Option<R> {
    WORN.with_borrow(|w| w.get(&entity).map(|x| f(&x.extra)))
}

#[derive(Clone, Copy)]
pub(crate) enum Wear {
    Hand(Hand, i32),
    Armor(i32),
}

thread_local! {
    static WORN: RefCell<HashMap<i32, Worn>> = RefCell::new(HashMap::new());
    /// The raised Tinkers' blocking tool of each player: (hand, block amount).
    static SHIELD: RefCell<HashMap<i32, (Hand, f32)>> = RefCell::new(HashMap::new());
    /// The wear the damage hooks found, done in that player's next tick.
    static WEAR: RefCell<Vec<(i32, Wear)>> = const { RefCell::new(Vec::new()) };
    /// The hits the armor applies to: entity, the damage before armor.
    static HITS: RefCell<Vec<(i32, f32)>> = const { RefCell::new(Vec::new()) };
    /// Soulbound stacks of each dead player, and the ticks they have been alive since.
    static KEPT: RefCell<HashMap<u128, (Vec<ItemStack>, i32)>> = RefCell::new(HashMap::new());
}

const ARMOR_SLOTS: [EquipmentSlot; 4] = [EquipmentSlot::Head, EquipmentSlot::Chest, EquipmentSlot::Legs, EquipmentSlot::Feet];

fn blocking_tool(stack: &ItemStack) -> bool {
    tool_initialized(stack) && !tool_broken(stack) && (md::modifier_level(stack, "tconstruct:blocking") > 0 || md::modifier_level(stack, "tconstruct:parrying") > 0)
}

/// The acting player's tick (server): the pending wear, the raised shield, the worn protection, soulbound returns.
pub(crate) fn player_tick(host: &mut dyn ServerHost) {
    let Some(p) = host.players().acting_player() else { return };
    let (uuid, entity) = (p.uuid(), p.entity());
    let living = LivingRef::new(entity);
    let id = entity.id() as i32;
    let wear: Vec<Wear> = WEAR.with_borrow_mut(|w| {
        let mine = w.iter().filter(|(e, _)| *e == id).map(|(_, x)| *x).collect();
        w.retain(|(e, _)| *e != id);
        mine
    });
    for w in wear {
        match w {
            Wear::Hand(hand, n) => wear_hand(host, living, hand, n),
            Wear::Armor(n) => {
                for slot in ARMOR_SLOTS {
                    wear_slot(host, living, slot, n);
                }
            }
        }
    }
    let shield = living
        .used_item_hand(&*host)
        .and_then(|h| Some((h, living.hand_item(&*host, h)?)))
        .filter(|(_, s)| blocking_tool(s))
        .map(|(h, s)| (h, tool_stat(&s, "tconstruct:block_amount")));
    SHIELD.with_borrow_mut(|m| match shield {
        Some(s) => {
            m.insert(id, s);
        }
        None => {
            m.remove(&id);
        }
    });
    // The worn pieces' summary is rebuilt every 4th tick (performance budget: an armor change counts up to 3 ticks
    // late); the abilities run every tick from it.
    let fresh = crate::perf::now() % 4 == (id as u64) % 4 || WORN.with_borrow(|m| !m.contains_key(&id));
    if fresh {
        let worn = worn(&*host, living);
        WORN.with_borrow_mut(|m| {
            m.insert(id, worn);
        });
    }
    let extra = WORN.with_borrow_mut(|m| m.get_mut(&id).map(|w| std::mem::take(&mut w.extra)));
    if let Some(extra) = extra {
        super::armor_mods::tick(host, living, &extra);
        WORN.with_borrow_mut(|m| {
            if let Some(w) = m.get_mut(&id) {
                w.extra = extra;
            }
        });
    }
    soulbound_tick(host, uuid);
}

/// The worn pieces' protection for this wearer now (the wearer predicates and the formulas' entity variables).
fn worn(host: &dyn ServerHost, living: LivingRef) -> Worn {
    let entity = living.entity();
    let kind = entity.kind(host).and_then(|k| k.id(host)).map(|k| k.as_str().to_owned()).unwrap_or_default();
    let mut w = Worn {
        armor: living.attribute_value(host, "minecraft:armor").unwrap_or(0.0) as f32,
        toughness: living.attribute_value(host, "minecraft:armor_toughness").unwrap_or(0.0) as f32,
        cap: (living.attribute_value(host, super::combat::PROTECTION_CAP).unwrap_or(0.8) as f32 * 25.0).min(23.75),
        enderference: md::effect_key(host, "tconstruct:enderference").is_some_and(|k| living.effect(host, k).is_some()),
        ..Worn::default()
    };
    for slot in ARMOR_SLOTS {
        let Some(stack) = living.equipment(host, slot) else { continue };
        if !tool_initialized(&stack) {
            continue;
        }
        w.tinkers = true;
        if tool_broken(&stack) {
            continue;
        }
        let tm = ToolMods::of(host, &stack);
        let view = tm.view(sid(&stack));
        for (mid, m, level, l) in super::armor_mods::with_ids(&tm) {
            for (index, module) in m.modules.iter().enumerate() {
                // EdibleModule.onAttacked: worn edible armor (with hunger) may be eaten when hit.
                if matches!(module, ModModule::Edible) && super::edible::edible(host, &stack) {
                    w.extra.edible.push((slot, tool_stat(&stack, super::edible::ST_COUNTER_CHANCE)));
                    continue;
                }
                if matches!(module, ModModule::Armor(_)) {
                    let added = super::armor_mods::note(host, &mut w.extra, &tm, &mid, &m, index, level, l, slot, &stack, living, &kind);
                    w.protection.extend(added);
                    continue;
                }
                let ModModule::Protection { formula, source, wearer, attacker, tool } = module else { continue };
                if !tool.matches(&tm.reg, &view) || !wearer.matches(host, entity, &kind) {
                    continue;
                }
                // A module reading the attacker is decided at the hit, where the hit lends the attacker.
                if !matches!(attacker, EntPred::Any) || source.reads_attacker() || formula.reads_attacker() {
                    super::armor_mods::defer(&mut w.extra, source, attacker, formula, formula.level(l), &stack);
                    continue;
                }
                let ctx = |v: &md::Var| super::combat::entity_var(host, v, entity, entity);
                let value = formula.apply_ctx(&[formula.level(l), 0.0], &stack, &ctx);
                if value != 0.0 {
                    w.protection.push((source.clone(), value));
                }
            }
        }
    }
    w
}

/// ToolDamageUtil.damageAnimated on a worn piece.
pub(crate) fn wear_slot(host: &mut dyn ServerHost, living: LivingRef, slot: EquipmentSlot, amount: i32) {
    let Some(stack) = living.equipment(&*host, slot) else { return };
    if !tool_initialized(&stack) || tool_broken(&stack) || component(&stack, "minecraft:unbreakable").is_some() {
        return;
    }
    let creative = living.entity().uuid(host).and_then(|u| host.player(u)).and_then(|p| p.is_creative(&*host)).unwrap_or(false);
    if creative {
        return;
    }
    let mut out = stack.clone();
    let amount = md::tool_damage(&*host, &mut out, amount);
    let damage = out.damage() as i32;
    if amount > 0 {
        set_tool_damage(&mut out, damage + amount.min(tool_durability(&stack) - damage));
    }
    if out != stack {
        let _ = living.set_equipment(host, slot, Some(out));
    }
}

// ---- The hit

/// CombatRules.getDamageAfterAbsorb.
fn after_armor(damage: f32, armor: f32, toughness: f32) -> f32 {
    let divisor = 2.0 + toughness / 4.0;
    let protection = (armor - damage / divisor).clamp(armor * 0.2, 20.0);
    damage * (1.0 - protection / 25.0)
}

/// The damage the armor turns into `after` (increasing in the damage: a bisection).
fn before_armor(after: f32, armor: f32, toughness: f32) -> f32 {
    if after <= 0.0 || armor <= 0.0 {
        return after;
    }
    let (mut lo, mut hi) = (after, after * 5.0 + 1.0);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if after_armor(mid, armor, toughness) < after { lo = mid } else { hi = mid }
    }
    (lo + hi) / 2.0
}

/// `living_incoming_damage`: the attacker's worn abilities on its hit; for a player, the worn abilities before the
/// protection (damage blocks, counters, dodges: true cancels the hit), the worn protection (Java's on top of the
/// armor, as the fork applies the armor after this hook, the change is made on the damage before armor), capped by
/// the protection cap, and the hit noted for the armor's wear.
pub(crate) fn incoming_damage(level: &mut dyn HitHost, event: &mut LivingIncomingDamageEvent<'_>) -> bool {
    if event.cancelled {
        return false;
    }
    let level: &dyn HitHost = &*level;
    let mut cx = HitCx::of(level, event.source);
    let causing = event.source.causing;
    if causing > 0 && causing != event.entity {
        WORN.with_borrow(|w| {
            if let Some(x) = w.get(&causing) {
                super::armor_mods::attacker_hit(&x.extra, &cx, causing, event.entity);
            }
        });
    }
    if event.kind != "minecraft:player" {
        return false;
    }
    let bypasses_armor = cx.in_tag("minecraft:bypasses_armor");
    let before = event.container.new_damage();
    let shield = SHIELD.with_borrow(|m| m.get(&event.entity).map(|s| s.0));
    let victim = level.victim();
    let found = WORN.with_borrow(|w| {
        let e = w.get(&event.entity)?;
        cx.wearer_enderference = e.enderference;
        if super::armor_mods::before_protection(&e.extra, &cx, event.entity, before, shield, event.victim.view) {
            return Some(None);
        }
        let mut value: f32 = e.protection.iter().filter(|(p, _)| p.matches(&cx)).map(|(_, v)| v).sum();
        for (source, attacker, formula, lvl, stack) in &e.extra.deferred {
            if !source.matches(&cx) || !cx.attacker_matches(attacker) {
                continue;
            }
            let ctx = |v: &md::Var| match v {
                md::Var::Entity { attacker: true, .. } => cx.attacker.as_ref()?.view.as_ref().and_then(|a| super::armor_mods::view_var(a, v)),
                _ => victim.as_ref().and_then(|a| super::armor_mods::view_var(a, v)),
            };
            value += formula.apply_ctx(&[*lvl, 0.0], stack, &ctx);
        }
        value += super::armor_mods::overshield(&e.extra, &cx, event.entity);
        Some(Some((value, e.armor, e.toughness, e.tinkers, e.cap)))
    });
    let Some(found) = found else { return false };
    let Some((value, armor, toughness, tinkers, cap)) = found else { return true };
    if value != 0.0 && before > 0.0 {
        let mut damage = if bypasses_armor { before } else { after_armor(before, armor, toughness) };
        damage *= 1.0 - protection_capped(value, cap) / 25.0;
        let damage = if bypasses_armor { damage } else { before_armor(damage, armor, toughness) };
        if damage.is_finite() {
            let _ = event.container.set_new_damage(damage.max(0.0));
        }
    }
    if tinkers && !bypasses_armor {
        HITS.with_borrow_mut(|h| {
            if h.len() > 64 {
                h.clear();
            }
            h.push((event.entity, before));
        });
    }
    false
}

/// The protection the hit gets: a positive sum is capped by the protection cap (else 20), as ToolEvents.livingHurt.
fn protection_capped(value: f32, cap: f32) -> f32 {
    let cap = if value > 0.0 { cap } else { 20.0 };
    value.clamp(-20.0, cap)
}

/// `living_damage_pre` for a player: ModifyDamageModifierHook (adjust damage, recurrent protection).
pub(crate) fn damage_pre(level: &mut dyn HitHost, event: &mut LivingDamagePreEvent<'_>) {
    if event.kind != "minecraft:player" {
        return;
    }
    let level: &dyn HitHost = &*level;
    let cx = HitCx::of(level, event.source);
    let victim = level.victim();
    let d = event.container.new_damage();
    let new = WORN.with_borrow(|w| w.get(&event.entity).map(|e| super::armor_mods::modify_damage(&e.extra, &cx, event.entity, d, victim.as_ref())));
    if let Some(n) = new
        && n != d
        && n.is_finite()
    {
        let _ = event.container.set_new_damage(n);
    }
}

/// `living_shield_block`: a raised Tinkers' shield stops at most its block amount, and wears.
pub(crate) fn shield_block(event: &mut LivingShieldBlockEvent<'_>) {
    if !event.original_blocked || !event.block.blocked {
        return;
    }
    let Some((hand, amount)) = SHIELD.with_borrow(|m| m.get(&event.entity).copied()) else { return };
    let blocked = event.damage.min(amount.max(0.0));
    event.block.blocked_damage = blocked;
    // The game's own item wear is refused for built tools: Tinkers' wear is done in the tick.
    event.block.shield_damage = 0;
    if blocked >= 3.0 {
        WEAR.with_borrow_mut(|w| w.push((event.entity, Wear::Hand(hand, 1 + blocked.floor() as i32))));
    }
}

/// `living_damage_post` for a player: a hit the armor applied to wears each worn Tinkers' piece `max(1, damage / 4)`
/// (the damage before armor, what the shield let through).
pub(crate) fn damage_post(event: &LivingDamagePostEvent<'_>) {
    if event.kind != "minecraft:player" {
        return;
    }
    let Some(before) = HITS.with_borrow_mut(|h| h.iter().rposition(|(e, _)| *e == event.entity).map(|i| h.remove(i).1)) else { return };
    let damage = before - event.container.blocked();
    if damage <= 0.0 {
        return;
    }
    let amount = ((damage / 4.0) as i32).max(1);
    WEAR.with_borrow_mut(|w| w.push((event.entity, Wear::Armor(amount))));
}

// ---- Soulbound

fn soulbound(stack: &ItemStack) -> bool {
    tool_initialized(stack) && md::modifier_level(stack, "tconstruct:soulbound") > 0
}

/// `living_drops` of a player: soulbound stacks leave the drops.
pub(crate) fn drops(host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) {
    let player = event.player.or_else(|| (event.kind == "minecraft:player").then(|| { let e = host.entity(event.entity); e.and_then(|e| e.uuid(host)) }).flatten());
    let Some(player) = player else { return };
    let mut kept = Vec::new();
    event.drops.retain(|d| {
        if soulbound(&d.stack) {
            kept.push(d.stack.clone());
            false
        } else {
            true
        }
    });
    if !kept.is_empty() {
        KEPT.with_borrow_mut(|k| k.entry(player).or_insert_with(|| (Vec::new(), 0)).0.extend(kept));
    }
}

/// The player's kept stacks come back after 20 ticks alive: hotbar slot k gets stack k as the held stack of that slot
/// (the write that takes on a just-respawned player), the rest through the inventory, else dropped.
fn soulbound_tick(host: &mut dyn ServerHost, uuid: u128) {
    let Some(p) = host.player(uuid) else { return };
    let living = LivingRef::new(p.entity());
    let alive = living.alive(&*host).unwrap_or(false) && living.health(&*host).unwrap_or(0.0) > 0.0;
    let ready = KEPT.with_borrow_mut(|k| {
        let e = k.get_mut(&uuid)?;
        e.1 = if alive { e.1 + 1 } else { 0 };
        if e.1 < 20 {
            return None;
        }
        k.remove(&uuid).map(|(s, _)| s)
    });
    let Some(stacks) = ready else { return };
    let before = p.selected_slot(&*host);
    for (k, stack) in stacks.into_iter().enumerate() {
        if k < 9 && p.set_selected_slot(host, k) && living.hand_item(&*host, Hand::Main).is_none() {
            let _ = living.set_hand_item(host, Hand::Main, Some(stack));
            continue;
        }
        let r = ItemResource::of(&stack);
        let n = stack.count();
        let mut went = 0;
        for slot in 0..36 {
            if went >= n {
                break;
            }
            let place = ItemPlace::PlayerSlot { player: uuid, slot };
            went += host.transaction(|host, tx| Ok::<u32, ()>(place.insert(host, tx, &r, n - went).unwrap_or(0))).unwrap_or(0);
        }
        if let Some(rest) = with_count(&stack, n - went) {
            let _ = p.drop_stack(host, rest, false);
        }
    }
    if let Some(b) = before {
        let _ = p.set_selected_slot(host, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx(ty: &str, causing: i32, direct: i32) -> HitCx<'_> {
        HitCx { ty, causing, direct, tags: None, attacker: None, wearer_enderference: false }
    }

    #[test]
    fn damage_predicates() {
        let melee = DamagePred::parse(&mod_api::serde_json::json!({ "predicates": ["mantle:can_protect", { "tag": "tconstruct:protection/melee", "type": "mantle:tag" }, { "inverted_type": "mantle:is_indirect", "type": "mantle:inverted" }], "type": "mantle:and" }));
        assert!(melee.matches(&cx("minecraft:mob_attack", 5, 5)));
        assert!(!melee.matches(&cx("minecraft:arrow", 5, 9)));
        let hot = DamagePred::parse(&mod_api::serde_json::json!({ "name": "minecraft:hot_floor", "type": "mantle:damage_type" }));
        assert!(hot.matches(&cx("minecraft:hot_floor", 0, 0)));
        let scorch = DamagePred::parse(&mod_api::serde_json::json!({ "predicates": ["mantle:can_protect", { "entity_type": "mantle:fire_immune", "type": "mantle:attacker", "which": "causing" }], "type": "mantle:and" }));
        assert!(scorch.reads_attacker());
        // No attacker: only `any` matches it.
        assert!(!scorch.matches(&cx("minecraft:mob_attack", 0, 0)));
        let entity = DamagePred::parse(&mod_api::serde_json::json!("mantle:has_entity"));
        assert!(entity.matches(&cx("minecraft:mob_attack", 3, 3)));
        assert!(!entity.matches(&cx("minecraft:magic", 0, 0)));
    }

    #[test]
    fn protection_cap() {
        assert_eq!(protection_capped(30.0, 20.0), 20.0);
        assert_eq!(protection_capped(30.0, 23.75), 23.75);
        assert_eq!(protection_capped(-30.0, 23.75), -20.0);
        assert_eq!(protection_capped(5.0, 20.0), 5.0);
    }
}
