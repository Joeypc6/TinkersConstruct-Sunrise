//! Eating a tool (EdibleModule and the EdibleEffectHook modules: savory cheese, tasty pig iron, scrumptious honey).
//!
//! - A tool with the `edible` module, built and not broken, with `tconstruct:hunger` above 0, is eaten on right click
//!   while the player can eat: `tconstruct:eat_duration` ticks (16 by default) with the eating animation.
//! - Every 4 ticks of it, its representative items' particles and the eat sound (EdibleRepresentativeItemModule);
//!   at the end, the food (`hunger` and `saturation`), the eat and burp sounds, then each eaten module: durability
//!   used (`edible_consume_durability`), a random effect cured (`edible_cure_random_effect`), an effect removed
//!   (`edible_remove_effect`).
//! - Worn edible armor may be eaten when its wearer is hurt (EdibleModule.onAttacked, `edible_counter_chance`):
//!   `armor_mods`' queued `Eat`.
//!
//! ModifierUtil.foodConsumer (the representative items handed to diet mods) has no Sunrise counterpart: nothing reads
//! it in Tinkers itself.

use super::modifier::{self as md, ModModule, ToolMods};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::*;
use std::sync::OnceLock;

/// `minecraft:item`, the particle of the eaten items (LivingEntity.spawnItemParticles).
static ITEM_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();

pub(crate) fn register(r: &mut dyn Registrar) {
    let _ = ITEM_PARTICLE.set(r.particle_key("minecraft:item"));
}

pub(crate) const ST_HUNGER: &str = "tconstruct:hunger";
pub(crate) const ST_SATURATION: &str = "tconstruct:saturation";
pub(crate) const ST_EAT_DURATION: &str = "tconstruct:eat_duration";
pub(crate) const ST_COUNTER_CHANCE: &str = "tconstruct:edible_counter_chance";

/// The tool has an `edible` module, is built and whole, and feeds (hunger above 0).
pub(crate) fn edible(host: &dyn Host, stack: &ItemStack) -> bool {
    if !tool_initialized(stack) || tool_broken(stack) || hunger(stack) <= 0 {
        return false;
    }
    let tm = ToolMods::of(host, stack);
    tm.entries().iter().any(|(m, ..)| m.modules.iter().any(|x| matches!(x, ModModule::Edible)))
}

fn hunger(stack: &ItemStack) -> i32 {
    tool_stat(stack, ST_HUNGER).round() as i32
}

/// EdibleModule.getUseDuration: the `eat_duration` stat.
pub(crate) fn duration(stack: &ItemStack) -> i32 {
    tool_stat(stack, ST_EAT_DURATION) as i32
}

pub(crate) fn use_duration(host: &dyn Host, event: &mut UseDurationEvent<'_>) {
    if event.duration <= 0 && edible(host, event.stack) {
        event.duration = duration(event.stack);
    }
}

pub(crate) fn use_animation(host: &dyn Host, event: &mut UseAnimationEvent<'_>) {
    if *event.animation == UseAnimation::None && edible(host, event.stack) {
        *event.animation = UseAnimation::Eat;
    }
}

/// EdibleModule.onToolUse: a full player passes (nothing starts), as Java's `player.canEat(false)`.
pub(crate) fn use_item(host: &dyn Host, player: Option<PlayerRef>, stack: &ItemStack) -> Option<InteractionResult> {
    if !edible(host, stack) {
        return None;
    }
    let can = player.and_then(|p| p.can_eat(host, false)).unwrap_or(false);
    (!can).then_some(InteractionResult::Pass)
}

/// The representative items of the tool's eaten modules that apply.
fn representative(tm: &ToolMods, stack: &ItemStack) -> Vec<String> {
    let mut out = Vec::new();
    for (m, level, _) in tm.entries() {
        for module in &m.modules {
            if let ModModule::EdibleItem { item, cond } = module
                && cond.matches(&tm.reg, &tm.view(sid(stack)), level)
            {
                out.push(item.clone());
            }
        }
    }
    out
}

/// EdibleRepresentativeItemModule.eatEffects: `count` of the item's particles at the mouth and the eat sound.
fn eat_effects(host: &mut dyn ServerHost, living: LivingRef, item: &str, count: i32) {
    let e = living.entity();
    let (Some(eye), Some(look), Some(level)) = (e.eye_position(&*host), e.view_vector(&*host), here(&*host)) else { return };
    let at = [eye[0] + look[0] * 0.6, eye[1] + look[1] * 0.6 - 0.1, eye[2] + look[2] * 0.6];
    if let (Some(key), Some(stack)) = (ITEM_PARTICLE.get().copied(), new_stack(item, 1)) {
        let mut o = ParticleOptions::simple(key);
        o.item_stack = Some(stack);
        let _ = level.send_particles(host, &o, None, at, [0.0, 0.0, 0.0], 0.05, count);
    }
    let volume = 0.5 + 0.5 * (md::rand_f32() * 2.0).floor();
    let pitch = (md::rand_f32() - md::rand_f32()) * 0.2 + 1.0;
    if let Some(p) = e.position(&*host) {
        let _ = level.play_sound(host, "minecraft:entity.generic.eat", p, SoundSource::Players, volume, pitch, None);
    }
}

/// UsingToolModifierHook.onUsingTick of the edible modules for a held tool; the food at the use's last tick
/// (finishUsingItem → beforeReleaseUsing with 0 left).
pub(crate) fn use_tick(host: &mut dyn ServerHost, event: &OnUseTickEvent<'_>) {
    let stack = event.stack;
    if !edible(&*host, stack) {
        return;
    }
    let Some(e) = event.entity.and_then(|e| u32::try_from(e).ok()).and_then(|e| host.entity(e)) else { return };
    let Some(player) = e.uuid(host).and_then(|u| host.player(u)) else { return };
    if !player.can_eat(&*host, false).unwrap_or(false) {
        return;
    }
    let living = LivingRef::new(e);
    let total = duration(stack);
    let use_time = total - event.remaining + 1;
    let tm = ToolMods::of(&*host, stack);
    let items = representative(&tm, stack);
    if event.remaining <= 1 {
        for i in &items {
            eat_effects(host, living, i, 16);
            eat_effects(host, living, i, 5);
        }
        let slot = [(Hand::Main, EquipmentSlot::MainHand), (Hand::Off, EquipmentSlot::OffHand)]
            .into_iter()
            .find(|(h, _)| living.hand_item(&*host, *h).is_some_and(|s| sid(&s) == sid(stack)));
        if let Some((_, slot)) = slot {
            eat(host, player, slot, stack);
        }
    } else if use_time < total && use_time % 4 == 0 {
        for i in &items {
            eat_effects(host, living, i, 5);
        }
    }
}

/// EdibleModule.eat: the food and sounds, then every module's EdibleEffectHook (durability, curing). The tool in
/// `slot` is the one eaten.
pub(crate) fn eat(host: &mut dyn ServerHost, player: PlayerRef, slot: EquipmentSlot, stack: &ItemStack) {
    let food = hunger(stack);
    if food <= 0 {
        return;
    }
    let saturation = tool_stat(stack, ST_SATURATION);
    let _ = player.feed(host, food, saturation);
    let e = player.entity();
    if let (Some(level), Some(at)) = (here(&*host), e.position(&*host)) {
        let p1 = 1.0 + (md::rand_f32() - md::rand_f32()) * 0.4;
        let _ = level.play_sound(host, "minecraft:entity.generic.eat", at, SoundSource::Neutral, 1.0, p1, None);
        let p2 = md::rand_f32() * 0.1 + 0.9;
        let _ = level.play_sound(host, "minecraft:entity.player.burp", at, SoundSource::Neutral, 0.5, p2, None);
    }
    let living = LivingRef::new(e);
    let tm = ToolMods::of(&*host, stack);
    let mut wear = 0;
    for (m, level, l) in tm.entries() {
        for module in &m.modules {
            match module {
                ModModule::EdibleDurability { usage, cond } if cond.matches(&tm.reg, &tm.view(sid(stack)), level) => {
                    wear += usage.at(l) as i32;
                }
                ModModule::EdibleCureRandom { cond } if cond.matches(&tm.reg, &tm.view(sid(stack)), level) => {
                    crate::gadgets::remove_random_effect(host, living);
                }
                ModModule::EdibleRemoveEffect { effect, cond } if cond.matches(&tm.reg, &tm.view(sid(stack)), level) => {
                    if let Some(k) = md::effect_key(&*host, effect) {
                        let _ = living.remove_effect(host, k);
                    }
                }
                _ => {}
            }
        }
    }
    // ToolDamageUtil.directDamage: the durability, broken in its slot when used up.
    if wear > 0 {
        super::armor::wear_slot(host, living, slot, wear);
    }
    tlog(&format!("ate {}: {food} food, {saturation} saturation, {wear} durability", sid(stack)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edible_stats_are_tool_stats() {
        for s in [ST_HUNGER, ST_SATURATION, ST_EAT_DURATION, ST_COUNTER_CHANCE] {
            assert!(TOOL_STATS.iter().any(|(x, ..)| *x == s), "{s}");
        }
        // EdibleModule.EAT_DURATION's default.
        assert_eq!(TOOL_STATS.iter().find(|(x, ..)| *x == ST_EAT_DURATION).map(|t| t.1), Some(16.0));
    }
}
