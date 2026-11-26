//! The host calls Sunrise Dev ba1f24e moved onto handles and typed tag keys, kept under their old shapes so the
//! port's call sites read as before (the same move AE2's port made in its util.rs).

use mod_api::*;

/// The level the host has in place.
pub(crate) fn here(host: &dyn Host) -> Option<LevelRef> {
    host.level(host.dimension())
}

/// `Level.setBlock(pos, state.setValue(key, value), flags)` in the level in place: what the API's former
/// `set_block_property_with` did. Whether it was written.
pub(crate) fn set_prop(host: &mut dyn ServerHost, pos: [i32; 3], key: &str, value: &str, flags: i32) -> bool {
    let Some(level) = here(&*host) else { return false };
    matches!(level.set_block_property(host, pos, key, value, BlockUpdateFlags::from_bits_retain(flags)), Ok(true))
}

/// `Level.sendBlockUpdated` for the block entity at `pos` in the level in place (the former `block_entity_sync`).
pub(crate) fn be_sync(host: &mut dyn ServerHost, pos: [i32; 3]) {
    if let Some(level) = here(&*host)
        && let Some(be) = host.block_entity(level, pos)
    {
        let _ = be.sync(host);
    }
}

/// `EntityType.spawn` in dimension `dim`: the new entity's id (the former `host.summon`).
pub(crate) fn summon(host: &mut dyn ServerHost, dim: &str, kind: &str, at: [f64; 3], nbt: Compound) -> Option<u32> {
    let level = host.level(dim)?;
    level.summon(host, kind, at, nbt).ok().flatten().map(EntityRef::id)
}

/// `BlockState.is(TagKey)` by the tag's name (the former `block_in_tag(block, name)`).
pub(crate) fn block_tag(tags: &dyn Tags, block: BlockKey, tag: &str) -> Option<bool> {
    let key = tags.key(&Identifier::parse(tag).ok()?)?;
    tags.block_in_tag(block, key.typed::<BlockKey>())
}

/// `FluidState.is(TagKey)` by the fluid's and the tag's names (the former `fluid_in_tag(fluid, name)`).
pub(crate) fn fluid_tag(host: &dyn Host, fluid: &str, tag: &str) -> Option<bool> {
    let fluid = host.fluid_key(fluid)?;
    let tags = host.tags();
    let key = tags.key(&Identifier::parse(tag).ok()?)?;
    tags.fluid_in_tag(fluid, key.typed::<FluidKey>())
}

/// A `ticker_when` selector: every state ticks on the server; on the client only the blocks `client` names (the
/// former `block_entity_ticks` / `block_entity_client_ticks` hooks).
pub(crate) fn client_ticker(
    client: fn(&str) -> bool,
) -> impl Fn(&dyn BlockMetadata, BlockState, LogicalSide) -> bool + Send + Sync + 'static {
    move |meta, state, side| side != LogicalSide::Client || meta.name(state.block()).is_ok_and(client)
}

/// `LivingEntity.getActiveEffects`, as an owned list (the former `living.effects`).
pub(crate) fn effects(living: LivingRef, host: &dyn Host) -> Option<Vec<ActiveEffect>> {
    let mut out = Vec::new();
    living
        .visit_effects(host, &mut |e| {
            out.push(e);
            std::ops::ControlFlow::Continue(())
        })
        .ok()?;
    Some(out)
}

/// `Entity.getPassengers`, in seat order (the former `entity.passengers`).
pub(crate) fn passengers(entity: EntityRef, host: &dyn Host) -> Option<Vec<EntityRef>> {
    let mut out = Vec::new();
    entity
        .visit_passengers(host, &mut |rider| {
            out.push(rider);
            std::ops::ControlFlow::Continue(())
        })
        .ok()?;
    Some(out)
}

/// `AttributeInstance.getModifiers` of attribute `id`, as owned modifiers (the former `living.attribute_modifiers`).
pub(crate) fn attribute_modifiers(living: LivingRef, host: &dyn Host, id: &str) -> Option<Vec<AttributeModifier>> {
    let mut out = Vec::new();
    living
        .visit_attribute_modifiers(host, id, &mut |m| {
            if let Ok(parsed) = Identifier::parse(m.id) {
                out.push(AttributeModifier::new(parsed, m.amount, m.operation));
            }
            std::ops::ControlFlow::Continue(())
        })
        .ok()?;
    Some(out)
}

/// Runs a tooltip writer that appends to a `Vec` against the hook's list (its lines appended in order).
pub(crate) fn push_lines<E: std::fmt::Debug>(list: &mut HookList<'_, (Text, u32), E>, write: impl FnOnce(&mut Vec<(Text, u32)>)) {
    let mut lines = Vec::new();
    write(&mut lines);
    for line in lines {
        let _ = list.push(line);
    }
}
