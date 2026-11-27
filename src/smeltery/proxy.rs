//! The scorched proxy tank (TinkerSmeltery.scorchedProxyTank): ProxyTankBlock and ProxyTankBlockEntity with its
//! ProxyItemTank. The block holds one fluid container item (a bucket, the copper can, a tank's item, a tool's tank) and
//! its fluid handler is that item's: pipes and the hand fill and drain the item inside instead of a tank of its own.
//!
//! On Sunrise:
//! - one block entity type, `tconstruct:proxy_tank`, with the item as its one container slot (kept and dropped by the
//!   game's container: Java's `dropInventoryItems`), reached by hoppers through `ITEMS` (`ProxyItems`: ProxyItemTank's
//!   isItemValid) and by pipes through `FLUIDS` (`ProxyFluids`: ProxyItemTank's getFluidInTank, fill and drain on the item
//!   in the slot, the container it becomes written back);
//! - `interact` (the hand), the comparator (`1 + 14 * amount / capacity` of the item's tank) and the drawing (four
//!   pillars scaled by the fluid, ProxyTankBlockEntityRenderer) follow Java's.

use super::containers::{self, CapTank};
use super::melter;
use super::util::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) const PROXY: &str = "tconstruct:scorched_proxy_tank";
pub(crate) const PROXY_TYPE: &str = "tconstruct:proxy_tank";
/// What the client needs to draw the item's tank, saved with the block entity as Java's `item` tag carries the item.
const VIEW: &str = "hz_pf";
const CAP: &str = "hz_cap";

// ---- The fluid handler (ProxyItemTank as IFluidHandler)

pub(crate) struct ProxyFluids {
    entity: BlockEntityRef,
}

impl ProxyFluids {
    fn stack(&self, host: &dyn Host) -> Option<ItemStack> {
        self.entity.item_slot(host, 0).ok().flatten()
    }
}

impl ResourceHandler<FluidResource> for ProxyFluids {
    /// ProxyItemTank.getTanks: the item's (an empty proxy tank answers EmptyFluidHandlerItem's one empty tank).
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        let _t = crate::perf::t(crate::perf::CAPS);
        1
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        let _t = crate::perf::t(crate::perf::CAPS);
        let stack = self.stack(&*host)?;
        let ((fluid, amount), _) = containers::item_fluid_view(host, &stack)?;
        if index != 0 {
            return None;
        }
        containers::fluid_res(&*host, fluid.as_deref()?, amount as u32)
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        let _t = crate::perf::t(crate::perf::CAPS);
        let Some(stack) = self.stack(&*host) else { return 0 };
        if index != 0 {
            return 0;
        }
        containers::item_fluid_view(host, &stack).map_or(0, |((_, n), _)| n.max(0) as u32)
    }
    fn capacity(&self, host: &mut dyn ServerHost, index: usize, _resource: Option<&FluidResource>) -> u32 {
        let _t = crate::perf::t(crate::perf::CAPS);
        let Some(stack) = self.stack(&*host) else { return 0 };
        if index != 0 {
            return 0;
        }
        containers::item_fluid_view(host, &stack).map_or(0, |(_, c)| c.max(0) as u32)
    }
    /// ProxyItemTank.fill: the item's, and the container it becomes put back in the slot.
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &FluidResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            let Some(stack) = self.stack(&*host) else { return 0 };
            if index != 0 || amount == 0 {
                return 0;
            }
            let Some((moved, left)) = containers::with_item_fluids(host, &stack, |host, cap| cap.insert_at(host, tx, 0, resource, amount).unwrap_or(0)) else { return 0 };
            if moved > 0 && !self.entity.set_item_slot(host, tx, 0, left).unwrap_or(false) {
                return 0;
            }
            moved
        })())
    }
    /// ProxyItemTank.drain.
    fn extract_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &FluidResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            let Some(stack) = self.stack(&*host) else { return 0 };
            if index != 0 || amount == 0 {
                return 0;
            }
            let Some((moved, left)) = containers::with_item_fluids(host, &stack, |host, cap| cap.extract_at(host, tx, 0, resource, amount).unwrap_or(0)) else { return 0 };
            if moved > 0 && !self.entity.set_item_slot(host, tx, 0, left).unwrap_or(false) {
                return 0;
            }
            moved
        })())
    }
}

pub(crate) fn fluids(level: &dyn LevelHost, at: BlockSide, state: BlockState, entity: BlockEntityRef, offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<FluidResource>>) {
    let _ = (level, at, state);
    offer.offer(|| Box::new(ProxyFluids { entity }));
}

// ---- The item slot (ProxyItemTank as IItemHandler)

/// ProxyItemTank.isItemValid: an item with a fluid handler that isn't in `#tconstruct:proxy_tank_blacklist`.
pub(crate) fn valid_item(host: &mut dyn ServerHost, stack: &ItemStack) -> bool {
    let blacklisted = super::casting_recipes::tag_items(&*host, "tconstruct:proxy_tank_blacklist").contains(sid(stack));
    !blacklisted && containers::is_container(host, stack)
}

/// The slot's limit (`ProxyItemTank(parent, 1)`).
const LIMIT: u32 = 1;

pub(crate) struct ProxyItems {
    entity: BlockEntityRef,
}

impl ResourceHandler<ItemResource> for ProxyItems {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        let _t = crate::perf::t(crate::perf::CAPS);
        1
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        let _t = crate::perf::t(crate::perf::CAPS);
        let s = self.entity.item_slot(&*host, index as u32).ok().flatten()?;
        Some(ItemResource::of(&s))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        let _t = crate::perf::t(crate::perf::CAPS);
        self.entity.item_slot(&*host, index as u32).ok().flatten().map_or(0, |s| s.count())
    }
    fn capacity(&self, _host: &mut dyn ServerHost, _index: usize, _resource: Option<&ItemResource>) -> u32 {
        let _t = crate::perf::t(crate::perf::CAPS);
        LIMIT
    }
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            if index != 0 || amount == 0 || self.entity.item_slot(&*host, 0).ok().flatten().is_some() {
                return 0;
            }
            let Some(one) = resource.to_stack(1) else { return 0 };
            if !valid_item(host, &one) {
                return 0;
            }
            if self.entity.set_item_slot(host, tx, 0, Some(one)).unwrap_or(false) { 1 } else { 0 }
        })())
    }
    fn extract_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            if index != 0 || amount == 0 {
                return 0;
            }
            let Some(s) = self.entity.item_slot(&*host, 0).ok().flatten() else { return 0 };
            if !resource.matches(&s) {
                return 0;
            }
            if self.entity.set_item_slot(host, tx, 0, None).unwrap_or(false) { 1 } else { 0 }
        })())
    }
}

pub(crate) fn items(level: &dyn LevelHost, at: BlockSide, state: BlockState, entity: BlockEntityRef, offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<ItemResource>>) {
    let _ = (level, at, state);
    offer.offer(|| Box::new(ProxyItems { entity }));
}

// ---- Use (ProxyTankBlock.use, ProxyTankBlockEntity.interact)

const LOWER: f64 = 0.3125;
const UPPER: f64 = 0.6875;

/// ProxyTankBlock.use's `clickedTank`: not the bottom face; the point on a corner pillar (outside the middle in both x
/// and z), and on a side face above the base (y over a quarter).
pub(crate) fn clicked_tank(face: [i32; 3], local: [f64; 3]) -> bool {
    if face == [0, -1, 0] {
        return false;
    }
    let outside = |v: f64| !(LOWER..=UPPER).contains(&v);
    let tank = outside(local[0]) && outside(local[2]);
    if tank && face != [0, 1, 0] { local[1] > 0.25 } else { tank }
}

/// Writes the slot: `stack` (or none) in a transaction.
pub(crate) fn set_slot(host: &mut dyn ServerHost, entity: BlockEntityRef, stack: Option<ItemStack>) {
    let _ = host.transaction(|host, tx| entity.set_item_slot(host, tx, 0, stack).map(|_| ()).map_err(|_| ()));
}

/// ProxyTankBlock.use: always SUCCESS, the work on the server.
pub(crate) fn use_block(host: &mut dyn ServerHost, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let player = host.player(click.player)?;
    let level = player.level(&*host)?;
    let pos = click.pos;
    let entity = host.block_entity(level, pos)?;
    let local = [click.hit.point[0] - f64::from(pos[0]), click.hit.point[1] - f64::from(pos[1]), click.hit.point[2] - f64::from(pos[2])];
    let on_tank = clicked_tank(click.hit.face, local);
    let held = click.stack.cloned().filter(|s| s.count() > 0);
    let inside = entity.item_slot(&*host, 0).ok().flatten();
    if let Some(inside) = inside.clone() {
        // The held container against the item's tank, then (clicked on the tank) nothing else.
        if held.is_some()
            && let Some(cap) = level.capability(host, &FLUIDS, pos, None)
            && containers::is_container(host, held.as_ref()?)
            && containers::interact_with_container(host, click, level, &mut CapTank(cap))
        {
            return Some(InteractionResult::Success);
        }
        if on_tank {
            return Some(InteractionResult::Success);
        }
        let living = LivingRef::new(player.entity());
        match held {
            // An empty hand takes the item out.
            None => {
                set_slot(host, entity, None);
                let _ = living.set_hand_item(host, click.hand, Some(inside));
            }
            // A full hand: the item goes to the inventory.
            Some(_) => {
                set_slot(host, entity, None);
                containers::give_player(host, click.player, inside);
            }
        }
        return Some(InteractionResult::Success);
    }
    // Nothing inside: a valid item in hand goes in (one of it).
    if let Some(held) = held
        && valid_item(host, &held)
        && let Some(one) = with_count(&held, 1)
    {
        let living = LivingRef::new(player.entity());
        let rest = if held.count() > 1 { with_count(&held, held.count() - 1) } else { None };
        let _ = living.set_hand_item(host, click.hand, rest);
        set_slot(host, entity, Some(one));
    }
    Some(InteractionResult::Success)
}

// ---- The tick (comparator, what the client draws)

/// ProxyTankBlockEntity.calculateComparatorStrength: 0 without a tank, else `1 + 14 * amount / capacity`.
pub(crate) fn strength(amount: i32, capacity: i32) -> i32 {
    if capacity <= 0 { 0 } else { 1 + (14 * i64::from(amount.max(0)) / i64::from(capacity)) as i32 }
}

/// The item's tank as the client draws it, saved in the block entity (Java syncs the item itself).
pub(crate) fn view_of(nbt: &Compound) -> (Tank, i32) {
    let mut c = Compound::new();
    if let Some(t) = nbt.get(&js(VIEW)) {
        c.insert(js("fluids"), t.clone());
    }
    (tank_of(&c), gi(nbt, CAP, 0))
}

/// What each proxy tank held when it was last read (the item and its fluid change together: a container's fluid is in
/// its stack), so the item's handler is asked only when the slot changed.
static LAST: Mutex<Option<HashMap<melter::Key, Option<ItemStack>>>> = Mutex::new(None);

fn with_last<T>(f: impl FnOnce(&mut HashMap<melter::Key, Option<ItemStack>>) -> T) -> T {
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// Server tick (ProxyTankBlockEntity.onTankContentsChanged, run when the item changed): the item's tank is read into
/// the entity, clients are sent it again and the comparators told when the strength changed.
pub(crate) fn tick(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, e: &mut super::Fields) {
    let k: melter::Key = (host.dimension().to_owned(), pos);
    let stack = e.items.first().cloned().flatten();
    if with_last(|m| m.get(&k) == Some(&stack)) {
        return;
    }
    let (tank, capacity) = match &stack {
        Some(s) => containers::item_fluid_view(host, s).unwrap_or(((None, 0), 0)),
        None => ((None, 0), 0),
    };
    if view_of(&e.nbt) != (tank.clone(), capacity) {
        let t = tank_tag(tank.0.as_deref(), tank.1);
        if e.nbt.get(&js(VIEW)) != Some(&t) {
            e.nbt.insert(js(VIEW), t);
        }
        si(&mut e.nbt, CAP, capacity);
        crate::compat::be_sync(host, pos);
    }
    melter::set_signal(host, level, pos, strength(tank.1, capacity));
    with_last(|m| m.insert(k, stack));
}

/// `level_tick_post`: what is kept of proxy tanks gone is dropped now and then.
pub(crate) fn level_tick(host: &mut dyn ServerHost) {
    let Some(level) = here(&*host) else { return };
    if level.game_time(&*host).unwrap_or(0) % 600 != 0 {
        return;
    }
    let dim = host.dimension().to_owned();
    let keys: Vec<Pos> = with_last(|m| m.keys().filter(|(d, _)| *d == dim).map(|(_, p)| *p).collect());
    for p in keys {
        if level.is_loaded(&*host, p) && block_id(&*host, level, p) != PROXY {
            with_last(|m| m.remove(&(dim.clone(), p)));
        }
    }
}

// ---- The drawing (ProxyTankBlockEntityRenderer)

/// The four corner pillars of `block_fluids/scorched_proxy_tank`, in pixels.
const PILLARS: [([f32; 3], [f32; 3]); 4] = [
    ([0.08, 4.0, 0.08], [4.92, 15.92, 4.92]),
    ([11.08, 4.0, 0.08], [15.92, 15.92, 4.92]),
    ([0.08, 4.0, 11.08], [4.92, 15.92, 15.92]),
    ([11.08, 4.0, 11.08], [15.92, 15.92, 15.92]),
];

/// FluidRenderer.renderScaledCuboid: each pillar's height scaled by the fill, from the bottom.
pub(crate) fn submit(host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
    let ((fluid, amount), capacity) = view_of(&event.entity.nbt());
    let (Some(fluid), true) = (fluid, capacity > 0) else { return };
    let frac = (amount as f32 / capacity as f32).clamp(0.0, 1.0);
    if frac <= 0.0 {
        return;
    }
    let (still, flowing, tint) = super::render::sprites(&fluid);
    let draw = &mut *event.draw;
    let light = draw.light();
    let block_light = ((light >> 8) & 0xFF).max(super::render::fluid_light(host, &fluid).min(15) * 16);
    draw.set_light((light & 0xFF) | (block_light << 8) | (light & 0xFFFF_0000));
    for (from, to) in PILLARS {
        let top = from[1] + (to[1] - from[1]) * frac;
        let [x0, y0, z0] = from.map(|v| v / 16.0);
        let (x1, y1, z1) = (to[0] / 16.0, top / 16.0, to[2] / 16.0);
        draw.quad(&still, [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], [from[0], from[2], to[0], to[2]], tint);
        let (v0, v1) = ((16.0 - top) * 0.5, (16.0 - from[1]) * 0.5);
        let (ux0, ux1, uz0, uz1) = (from[0] * 0.5, to[0] * 0.5, from[2] * 0.5, to[2] * 0.5);
        draw.quad(&flowing, [[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]], [ux0, v0, ux1, v1], tint);
        draw.quad(&flowing, [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]], [ux0, v0, ux1, v1], tint);
        draw.quad(&flowing, [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]], [uz0, v0, uz1, v1], tint);
        draw.quad(&flowing, [[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]], [uz0, v0, uz1, v1], tint);
    }
    draw.set_light(light);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparator_strength() {
        assert_eq!(strength(0, 0), 0);
        assert_eq!(strength(0, 1000), 1);
        assert_eq!(strength(500, 1000), 8);
        assert_eq!(strength(1000, 1000), 15);
    }

    #[test]
    fn click_regions() {
        // The bottom face is never the tank.
        assert!(!clicked_tank([0, -1, 0], [0.1, 0.0, 0.1]));
        // The top face: a corner pillar is the tank, the middle isn't.
        assert!(clicked_tank([0, 1, 0], [0.1, 1.0, 0.1]));
        assert!(!clicked_tank([0, 1, 0], [0.5, 1.0, 0.1]));
        // A side face: a pillar above the base is, the base isn't.
        assert!(clicked_tank([0, 0, -1], [0.1, 0.5, 0.0]));
        assert!(!clicked_tank([0, 0, -1], [0.1, 0.2, 0.0]));
        // The middle (the recess) isn't.
        assert!(!clicked_tank([0, 0, -1], [0.5, 0.5, 0.0]));
    }
}
