//! The melter's and the heater's behaviour: MelterBlockEntity.tick (the 4-tick cycle), MeltingModuleInventory and
//! MeltingModule (one per input), FuelModule / SolidFuelModule (liquid fuel from the tank below through its `FLUIDS`,
//! solid fuel from the heater below through its `ITEMS`), the block's `active` / `in_structure` (TinyMultiblockController
//! and HeaterBlock.updateShape), the menus (MelterContainerMenu's slots and its four tank buttons), the tanks' clients
//! and comparators, and the heater's slot shown in the melter's menu.
//!
//! The heater's slot in the melter's menu (MelterContainerMenu adds the heater's own SmartItemHandlerSlot): the
//! menu's slot 3 (the alloyer's 0) is a linked slot (`links` in the menu files) that `menu_links` binds to the heater
//! below, so it IS the heater's slot, as Java's: the engine reads, writes and syncs it, hoppers and the heater's own
//! menu reach the same item. With no heater below the slot is unbound and the screen leaves it out, as Java's menu has
//! no such slot. Worlds saved while the old port lent the item into the controller's own slot get it back into the
//! heater on the first tick (`return_old_lent`).

use super::containers::{self, CapTank, NbtTank, TankAccess, Way};
use super::recipes::{self, find_melting, melting_output};
use super::util::*;
use super::{ALLOYER, ALLOYER_CAPACITY, ALLOYER_MENU, Fields, HEATER, HEATER_MENU, MELTER, MELTER_CAPACITY, MELTER_MENU, tank_capacity};
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// MeltingModuleInventory(3).
pub(crate) const INPUTS: usize = 3;
pub(crate) const HEATER_SLOT: usize = 3;
/// MelterContainerMenu: the fuel's four ints, then each input's time, required time and temperature.
pub(crate) const DATA_SLOTS: usize = 13;
/// HeaterItemHandler: SingleItemHandler(64).
const HEATER_MAX: u32 = 64;

pub(crate) type Key = (String, Pos);

/// What isn't saved, as Java's own isn't (the tick counter, FuelModule.fuelQuality), and what hooks without the
/// block entity need: viewers, comparator signals, the tanks' contents for their drops.
#[derive(Default)]
pub(crate) struct Runtime {
    melters: HashMap<Key, (u8, i32)>,
    signals: HashMap<Key, i32>,
    tanks: HashMap<Key, Tank>,
    /// The melter whose menu the server is opening (its screen hook hides slot 3 with no heater below).
    pub opening: Option<Pos>,
    pub opening_heater: bool,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

pub(crate) fn with_rt<T>(f: impl FnOnce(&mut Runtime) -> T) -> T {
    let mut g = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Runtime::default))
}

fn key(host: &dyn Host, pos: Pos) -> Key {
    (host.dimension().to_owned(), pos)
}

/// A comparator signal kept from outside the tank sync (the proxy tank's): neighbours are told when it changes.
pub(crate) fn set_signal(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, strength: i32) {
    let k = key(&*host, pos);
    let changed = with_rt(|r| r.signals.insert(k, strength) != Some(strength));
    if changed
        && let Some(state) = level.block_state(&*host, pos)
    {
        let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
    }
}

pub(crate) fn signal_at(key: &Key) -> i32 {
    with_rt(|r| r.signals.get(key).copied().unwrap_or(0))
}

/// The tank's contents a broken tank's item keeps (taken once).
pub(crate) fn removed_tank(key: &Key) -> Option<Tank> {
    with_rt(|r| r.tanks.remove(key))
}

// ---- Fuels: the items that burn (HeaterItemHandler.isItemValid), for the slot rules, which get no host

static FUELS: OnceLock<HashSet<ItemKey>> = OnceLock::new();

pub(crate) fn ensure_fuels(host: &dyn Host) {
    FUELS.get_or_init(|| host.item_keys().into_iter().filter(|k| host.item_burn_time(*k).unwrap_or(0) > 3).collect());
}

fn is_fuel(stack: &ItemStack) -> bool {
    FUELS.get().is_none_or(|f| f.contains(&stack.item()))
}

/// `is_fuel` for the host-less world insertion (`can_place_item`): refused until the list is built (the melter's and
/// heater's ticks build it), so nothing that doesn't burn gets in before.
pub(crate) fn is_known_fuel(stack: &ItemStack) -> bool {
    FUELS.get().is_some_and(|f| f.contains(&stack.item()))
}

pub(crate) fn slot_rules(event: &mut MenuSlotRulesEvent<'_>) {
    if event.menu == MELTER_MENU {
        if event.slot < INPUTS {
            // SmartItemHandlerSlot over MeltingModuleInventory: any item, one.
            event.max_stack = event.max_stack.min(1);
        } else {
            // The heater's slot: HeaterItemHandler (burnTime > 3, 64).
            event.may_place = is_fuel(event.stack);
            event.max_stack = event.max_stack.min(HEATER_MAX);
        }
    } else if event.menu == HEATER_MENU || event.menu == ALLOYER_MENU {
        // The heater's own slot, or the alloyer's (AlloyerContainerMenu adds the heater's slot only).
        event.may_place = is_fuel(event.stack);
        event.max_stack = event.max_stack.min(HEATER_MAX);
    }
}

// ---- The structure: `in_structure` from the neighbour (TinyMultiblockControllerBlock, HeaterBlock)

/// The melter's and alloyer's block below is in `#tconstruct:fuel_tanks` (TinyMultiblockControllerBlock); the heater's
/// above in `#tconstruct:heater_controllers`.
pub(crate) fn structure_neighbour(level: &dyn LevelHost, block: &str, neighbour: BlockState) -> bool {
    let (tag, list): (&str, &[&str]) =
        if block != HEATER { ("tconstruct:fuel_tanks", &super::FUEL_TANKS) } else { ("tconstruct:heater_controllers", &super::HEATER_CONTROLLERS) };
    match crate::compat::block_tag(level.tags(), neighbour.block(), tag) {
        Some(v) => v,
        None => level.state_block(neighbour).is_some_and(|n| list.contains(&n)),
    }
}

/// updateShape: the melter and the alloyer follow the block below (losing it turns `active` off), the heater the
/// block above.
pub(crate) fn update_shape(level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
    let block = level.state_block(event.state)?.to_owned();
    let want = if block == MELTER || block == ALLOYER {
        Direction::Down
    } else if block == HEATER {
        Direction::Up
    } else {
        return None;
    };
    if event.direction != want {
        return None;
    }
    let formed = structure_neighbour(&*level, &block, event.neighbour);
    let mut s = level.state_with_property(event.state, "in_structure", if formed { "true" } else { "false" })?;
    if (block == MELTER || block == ALLOYER) && !formed {
        s = level.state_with_property(s, "active", "false")?;
    }
    (s != event.state).then_some(s)
}

// ---- The melter's inputs and the heater's slot as other blocks reach them (IItemHandler)

/// MeltingModuleInventory on every side: one item into an empty input, any input taken out whole at any time.
pub(crate) struct MelterItems {
    entity: BlockEntityRef,
}

impl ResourceHandler<ItemResource> for MelterItems {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        let _t = crate::perf::t(crate::perf::CAPS);
        INPUTS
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
        1
    }
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            if index >= INPUTS || amount == 0 || self.amount(host, index) > 0 {
                return 0;
            }
            let Some(one) = resource.to_stack(1) else { return 0 };
            if self.entity.set_item_slot(host, tx, index as u32, Some(one)).unwrap_or(false) { 1 } else { 0 }
        })())
    }
    fn extract_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            if index >= INPUTS || amount == 0 {
                return 0;
            }
            let Some(s) = self.entity.item_slot(&*host, index as u32).ok().flatten() else { return 0 };
            if !resource.matches(&s) {
                return 0;
            }
            let n = s.count();
            if self.entity.set_item_slot(host, tx, index as u32, None).unwrap_or(false) { n } else { 0 }
        })())
    }
}

pub(crate) fn melter_items(level: &dyn LevelHost, at: BlockSide, state: BlockState, entity: BlockEntityRef, offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<ItemResource>>) {
    let _ = (level, at, state);
    offer.offer(|| Box::new(MelterItems { entity }));
}

/// HeaterItemHandler on every side: fuels only, up to 64.
pub(crate) struct HeaterItems {
    entity: BlockEntityRef,
}

impl ResourceHandler<ItemResource> for HeaterItems {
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
    fn capacity(&self, host: &mut dyn ServerHost, _index: usize, resource: Option<&ItemResource>) -> u32 {
        let _t = crate::perf::t(crate::perf::CAPS);
        // The general limit: the slot's.
        let Some(resource) = resource else { return HEATER_MAX };
        max_stack(&*host, resource.as_stack()).min(HEATER_MAX)
    }
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        // The f8aa80e handler answer: the old u32 body, unchanged, as Ok.
        Ok((|| {
            let _t = crate::perf::t(crate::perf::CAPS);
            let stack = resource.as_stack();
            if index != 0 || amount == 0 || burn_time(&*host, stack) <= 3 {
                return 0;
            }
            let max = max_stack(&*host, stack).min(HEATER_MAX);
            let have = self.entity.item_slot(&*host, 0).ok().flatten();
            let (now, k) = match &have {
                None => (0, amount.min(max)),
                Some(h) if resource.matches(h) => (h.count(), amount.min(max.saturating_sub(h.count()))),
                Some(_) => return 0,
            };
            if k == 0 {
                return 0;
            }
            let Some(new) = resource.to_stack(now + k) else { return 0 };
            if self.entity.set_item_slot(host, tx, 0, Some(new)).unwrap_or(false) { k } else { 0 }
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
            let n = s.count().min(amount);
            let rest = s.clone().shrink(n);
            if self.entity.set_item_slot(host, tx, 0, rest).unwrap_or(false) { n } else { 0 }
        })())
    }
}

pub(crate) fn heater_items(level: &dyn LevelHost, at: BlockSide, state: BlockState, entity: BlockEntityRef, offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<ItemResource>>) {
    let _ = (level, at, state);
    offer.offer(|| Box::new(HeaterItems { entity }));
}

// ---- The melter

/// One input's MeltingModule: current time, required time, required temperature.
#[derive(Clone, Copy, Default)]
pub(crate) struct Module {
    pub current: i32,
    pub required: i32,
    pub temperature: i32,
}

/// The melter's state for a tick (FuelModule's ints and the modules).
pub(crate) struct State {
    modules: [Module; INPUTS],
    pub fuel: i32,
    pub quality: i32,
    pub temperature: i32,
    pub rate: i32,
}

impl State {
    /// The fuel's ints alone (the alloyer's SolidFuelModule, which has no melting modules).
    pub(crate) fn fuel_only(fuel: i32, quality: i32, temperature: i32, rate: i32) -> State {
        State { modules: [Module::default(); INPUTS], fuel, quality, temperature, rate }
    }
}

fn read_modules(nbt: &Compound) -> [Module; INPUTS] {
    let v = gia(nbt, "hz_melt");
    std::array::from_fn(|i| Module { current: v.get(i * 3).copied().unwrap_or(0), required: v.get(i * 3 + 1).copied().unwrap_or(0), temperature: v.get(i * 3 + 2).copied().unwrap_or(0) })
}

pub(crate) fn stack_key(s: &Option<ItemStack>) -> String {
    s.as_ref().filter(|s| s.count() > 0).map_or(String::new(), |s| format!("{s:?}"))
}

/// MeltingModule.setStack for an input whose stack changed: the time starts again and the recipe is looked up.
pub(crate) fn set_stack(host: &dyn Host, m: &mut Module, new: &Option<ItemStack>) {
    match new {
        None => *m = Module::default(),
        Some(n) => {
            m.current = 0;
            let (time, temp) = match find_melting(host, n) {
                Some((all, i)) => (all.melting[i].time.saturating_mul(10), all.melting[i].temperature),
                None => (0, 0),
            };
            m.required = time;
            m.temperature = temp;
        }
    }
}

/// MeltingModule.canHeatItem.
pub(crate) fn can_heat_item(m: &Module, stack: &Option<ItemStack>, temperature: i32) -> bool {
    m.required > 0 && stack.is_some() && m.current != -1 && temperature >= m.temperature
}

/// MeltingModule.onItemFinishedHeating: the recipe's fluid into the tank, all or nothing; true when the module resets.
fn finish_item(host: &mut dyn ServerHost, nbt: &mut Compound, m: &mut Module, slot: &mut Option<ItemStack>) -> bool {
    let Some(stack) = slot.clone() else { return true };
    let Some((all, i)) = find_melting(&*host, &stack) else { return true };
    let (fluid, amount) = melting_output(&*host, &all.melting[i], &stack);
    let mut tank = NbtTank { nbt, capacity: MELTER_CAPACITY };
    if tank.fill(host, &fluid, amount, false) == amount {
        tank.fill(host, &fluid, amount, true);
        *slot = None;
        true
    } else {
        m.current = -1;
        false
    }
}

/// MeltingModule.heatItem.
fn heat_item(host: &mut dyn ServerHost, nbt: &mut Compound, m: &mut Module, slot: &mut Option<ItemStack>, temperature: i32, rate: i32) {
    if m.current == -1 || can_heat_item(m, slot, temperature) {
        if m.current != -1 && m.current < m.required {
            m.current += rate;
        } else if finish_item(host, nbt, m, slot) {
            *m = Module::default();
        }
    }
}

/// MeltingModule.coolItem: a full tank's item tries again (without fuel too); the rest cool by 5 (below 0 too).
fn cool_item(host: &mut dyn ServerHost, nbt: &mut Compound, m: &mut Module, slot: &mut Option<ItemStack>) {
    if m.current == -1 {
        if finish_item(host, nbt, m, slot) {
            *m = Module::default();
        }
    } else if m.current > 0 && m.required > 0 {
        m.current -= 5;
    }
}

/// MeltingModuleInventory.heatItems (`Some((temperature, rate))`) or coolItems.
fn heat_all(host: &mut dyn ServerHost, e: &mut Fields, s: &mut State, heat: Option<(i32, i32)>) {
    for i in 0..INPUTS {
        let mut slot = e.items[i].clone();
        match heat {
            Some((t, r)) => heat_item(host, &mut e.nbt, &mut s.modules[i], &mut slot, t, r),
            None => cool_item(host, &mut e.nbt, &mut s.modules[i], &mut slot),
        }
        if slot != e.items[i] {
            e.items[i] = slot;
        }
    }
}

/// A small random source (the level's random isn't on every host).
pub(crate) fn rand01() -> f64 {
    static SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut x = SEED.load(std::sync::atomic::Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, std::sync::atomic::Ordering::Relaxed);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// SolidFuelModule's drop of a container that doesn't go back: at the fuel's block, `rand * 0.5 + 0.25` on each axis.
fn drop_at(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, stack: ItemStack) {
    let x = f64::from(pos[0]) + rand01() * 0.5 + 0.25;
    let y = f64::from(pos[1]) + rand01() * 0.5 + 0.25;
    let z = f64::from(pos[2]) + rand01() * 0.5 + 0.25;
    let _ = level.spawn_item(host, x, y, z, stack, 10);
}

/// FuelModule.findFuel / tryLiquidFuel / SolidFuelModule.trySolidFuel: the fuel the block below offers (its tank 0
/// through `FLUIDS`, else its items through `ITEMS`), its temperature (0 for none); with `consume`, it is taken and
/// burns from now.
pub(crate) fn find_fuel(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, s: &mut State, consume: bool) -> i32 {
    let below = below(pos);
    let all = recipes::recipes(&*host);
    // A liquid fuel: the tank below's fluid, as much as one burn takes.
    if let Some(cap) = level.capability(host, &FLUIDS, below, None) {
        let mut tank = CapTank(cap);
        if let (Some(fluid), amount) = tank.contents(host)
            && let Some(f) = recipes::fluid_fuel(&all, &fluid)
            && amount >= f.amount
        {
            if consume {
                if tank.drain(host, &fluid, f.amount, true) < f.amount {
                    return 0;
                }
                s.fuel += f.duration;
                s.quality = f.duration;
                s.temperature = f.temperature;
                s.rate = f.rate;
            }
            return f.temperature;
        }
    }
    // A solid fuel: the first item below that burns, a quarter of its burn time.
    if let Some(solid) = recipes::solid_fuel(&all) {
        let (temperature, rate) = (solid.temperature, solid.rate);
        if let Some(items) = level.capability(host, &ITEMS, below, None) {
            for i in 0..items.size(host) {
                let Some(res) = items.resource(host, i) else { continue };
                let stack = res.as_stack().clone();
                let time = burn_time(&*host, &stack) / 4;
                if time <= 0 {
                    continue;
                }
                if consume {
                    let took = host.transaction(|host, tx| if items.extract_at(host, tx, i, &res, 1) == Ok(1) { Ok(()) } else { Err(()) });
                    if took.is_err() {
                        return 0;
                    }
                    if let Some(r) = host.item_crafting_remainder(&stack) {
                        let n = r.count();
                        let rr = ItemResource::of(&r);
                        let put = host.transaction(|host, tx| Ok::<u32, ()>(items.insert(host, tx, &rr, n).unwrap_or(0))).unwrap_or(0);
                        if put < n
                            && let Some(rest) = with_count(&r, n - put)
                        {
                            drop_at(host, level, below, rest);
                        }
                    }
                    s.fuel += time;
                    s.quality = time;
                    s.temperature = temperature;
                    s.rate = rate;
                }
                return temperature;
            }
        }
    }
    if consume {
        s.temperature = 0;
        s.rate = 0;
    }
    0
}

/// Each block entity's tick: the melter's (MelterBlockEntity.tick) and, for the melter and the tanks, what their
/// clients and comparators see.
pub(crate) fn tick(host: &mut dyn ServerHost, pos: Pos, entity: &mut Fields) {
    ensure_ids(&*host);
    ensure_fuels(&*host);
    let Some(level) = here(&*host) else { return };
    let block = block_id(&*host, level, pos);
    if block == HEATER {
        if entity.items.is_empty() {
            entity.items.resize(1, None);
        }
        return;
    }
    if block == super::proxy::PROXY {
        let mut e = entity.clone();
        super::proxy::tick(host, level, pos, &mut e);
        if e.nbt != entity.nbt {
            entity.nbt = e.nbt;
        }
        return;
    }
    let mut e = entity.clone();
    if block == MELTER {
        melter_tick(host, level, pos, &mut e);
    } else if block == ALLOYER {
        super::alloyer::tick(host, level, pos, &mut e);
    }
    if let Some(capacity) = tank_capacity(&block) {
        sync(host, level, pos, &block, &mut e, capacity);
    }
    // Written back only where something changed (each write is a revision clients may redraw for).
    if e.nbt != entity.nbt {
        entity.nbt = e.nbt;
    }
    if e.items != entity.items {
        entity.items = e.items;
    }
    if e.data != entity.data {
        entity.data = e.data;
    }
}

fn melter_tick(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, e: &mut Fields) {
    let k = key(&*host, pos);
    if e.items.len() < INPUTS + 1 {
        e.items.resize(INPUTS + 1, None);
    }
    // MelterBlockEntity.isFormed: the state's `in_structure` (kept by updateShape).
    let formed = level.block_property(&*host, pos, "in_structure").as_deref() == Some("true");
    // An input holds one (getSlotLimit): what got past that goes back out on top.
    for slot in 0..INPUTS {
        if let Some(s) = e.items[slot].clone().filter(|s| s.count() > 1) {
            let extra = with_count(&s, s.count() - 1);
            e.items[slot] = with_count(&s, 1);
            if let Some(x) = extra {
                let _ = level.spawn_item(host, f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 1.0, f64::from(pos[2]) + 0.5, x, 10);
            }
        }
    }
    let (tick, quality) = with_rt(|r| r.melters.get(&k).copied().unwrap_or((0, 0)));
    let mut s = State {
        modules: read_modules(&e.nbt),
        fuel: gi(&e.nbt, "fuel", 0),
        quality,
        temperature: gi(&e.nbt, "temperature", 0),
        rate: gi(&e.nbt, "rate", 0),
    };
    // The inputs' changes since the last tick (clicks, hoppers): MeltingModule.setStack for each.
    let mut seen = get_strings(&e.nbt, "hz_seen", INPUTS);
    for slot in 0..INPUTS {
        let kk = stack_key(&e.items[slot]);
        if kk != seen[slot] {
            set_stack(&*host, &mut s.modules[slot], &e.items[slot]);
            seen[slot] = kk;
        }
    }
    return_old_lent(host, level, pos, e, HEATER_SLOT);

    if formed {
        match tick {
            0 => {
                if s.fuel <= 0 {
                    let t = find_fuel(host, level, pos, &mut s, false);
                    if (0..INPUTS).any(|i| can_heat_item(&s.modules[i], &e.items[i], t)) {
                        find_fuel(host, level, pos, &mut s, true);
                    }
                }
            }
            2 => {
                let has_fuel = s.fuel > 0;
                let lit = if has_fuel { "true" } else { "false" };
                if level.block_property(&*host, pos, "active").is_some_and(|v| v != lit) {
                    crate::compat::set_prop(host, pos, "active", lit, 3);
                    // The heater below shows it too (a fuel tank has no `active`).
                    let b = below(pos);
                    if level.block_property(&*host, b, "active").is_some_and(|v| v != lit) {
                        crate::compat::set_prop(host, b, "active", lit, 3);
                    }
                }
                if has_fuel {
                    let heat = Some((s.temperature, s.rate));
                    heat_all(host, e, &mut s, heat);
                    s.fuel = (s.fuel - 1).max(0);
                } else {
                    heat_all(host, e, &mut s, None);
                }
            }
            _ => {}
        }
    } else if tick == 2 {
        if s.fuel > 0 {
            s.fuel = (s.fuel - 1).max(0);
        } else {
            heat_all(host, e, &mut s, None);
        }
    }
    // A melted item left its slot.
    for slot in 0..INPUTS {
        if e.items[slot].is_none() && !seen[slot].is_empty() {
            seen[slot].clear();
            s.modules[slot] = Module::default();
        }
    }
    with_rt(|r| r.melters.insert(k, ((tick + 1) % 4, s.quality)));
    sia(&mut e.nbt, "hz_melt", s.modules.iter().flat_map(|m| [m.current, m.required, m.temperature]).collect());
    set_strings(&mut e.nbt, "hz_seen", &seen);
    si(&mut e.nbt, "fuel", s.fuel);
    si(&mut e.nbt, "temperature", s.temperature);
    si(&mut e.nbt, "rate", s.rate);
    // The menu's data slots (ValidZeroDataSlot): the fuel's four ints, then each input's three.
    let mut data = vec![0; DATA_SLOTS];
    data[0] = s.fuel;
    data[1] = s.quality;
    data[2] = s.temperature;
    data[3] = s.rate;
    for i in 0..INPUTS {
        data[4 + i * 3] = s.modules[i].current;
        data[5 + i * 3] = s.modules[i].required;
        data[6 + i * 3] = s.modules[i].temperature;
    }
    if e.data != data {
        e.data = data;
    }
    // What the screen's heat bars need of the inputs (the client's copy has no item slots).
    let ids: Vec<String> = (0..INPUTS).map(|i| e.items[i].as_ref().map_or(String::new(), |s| sid(s).to_owned())).collect();
    set_strings(&mut e.nbt, "hz_items", &ids);
}

/// What clients draw of a block (its tank, the melter's inputs): when it changes they are sent it again
/// (FluidUpdatePacket, InventorySlotSyncPacket); when its comparator signal changes the comparators read it again
/// (ITankBlockEntity.onTankContentsChanged); the tank as a broken tank's item keeps it.
/// A tank (not a melter or alloyer) whose fluid is the one `sync` last sent and noted (its light, comparator and
/// clients are up to date).
pub(crate) fn tank_settled(nbt: &Compound, pos: Pos) -> bool {
    let tank = tank_of(nbt);
    gs(nbt, "hz_vis").is_some_and(|v| v == format!("{:?}={}", tank.0, tank.1)) && with_rt(|r| r.tanks.iter().any(|(k, t)| k.1 == pos && *t == tank))
}

pub(crate) fn sync(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, block: &str, e: &mut Fields, capacity: i32) {
    let k = key(&*host, pos);
    let tank = tank_of(&e.nbt);
    let mut vis = format!("{:?}={}", tank.0, tank.1);
    if block == MELTER {
        vis.push_str(&get_strings(&e.nbt, "hz_items", INPUTS).join(","));
    }
    if gs(&e.nbt, "hz_vis").as_deref() != Some(vis.as_str()) {
        ss(&mut e.nbt, "hz_vis", &vis);
        crate::compat::be_sync(host, pos);
    }
    // SearedTankBlock.LIGHT: a tank's and a lantern's light is its fluid's (TankBlockEntity.onTankContentsChanged).
    if block != MELTER && block != ALLOYER {
        let light = tank.0.as_deref().map_or(0, |f| fluid_light(&*host, f));
        let want = light.to_string();
        if level.block_property(&*host, pos, "light").is_some_and(|v| v != want) {
            crate::compat::set_prop(host, pos, "light", &want, 3);
        }
    }
    let strength = signal(tank.1, capacity);
    let changed = with_rt(|r| {
        if block != MELTER && block != ALLOYER {
            if r.tanks.get(&k) != Some(&tank) {
                r.tanks.insert(k.clone(), tank.clone());
            }
        }
        r.signals.insert(k.clone(), strength) != Some(strength)
    });
    if changed
        && let Some(state) = level.block_state(&*host, pos)
    {
        let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
    }
}

/// FluidType.getLightLevel (`fluids::light`): Tinkers' from its table, lava's and another mod's from the game.
fn fluid_light(host: &dyn Host, fluid: &str) -> u8 {
    crate::fluids::light(host, fluid)
}

/// `block_entity_update_tag`: the tank and the inputs' ids.
pub(crate) fn update_tag(nbt: &Compound) -> Compound {
    let mut out = Compound::new();
    for k in ["fluids", "hz_items", "hz_pf", "hz_cap"] {
        if let Some(v) = nbt.get(&js(k)) {
            out.insert(js(k), v.clone());
        }
    }
    out
}

/// `level_tick_post`: runtime state of blocks gone (their tick counters and signals) is dropped now and then.
pub(crate) fn level_tick(host: &mut dyn ServerHost) {
    let Some(level) = here(&*host) else { return };
    let t = level.game_time(&*host).unwrap_or(0);
    if t % 600 != 0 {
        return;
    }
    let dim = host.dimension().to_owned();
    let keys: Vec<Pos> = with_rt(|r| r.melters.keys().chain(r.signals.keys()).filter(|(d, _)| *d == dim).map(|(_, p)| *p).collect());
    for p in keys {
        if level.is_loaded(&*host, p) && tank_capacity(&block_id(&*host, level, p)).is_none() && block_id(&*host, level, p) != super::proxy::PROXY {
            let k = (dim.clone(), p);
            with_rt(|r| {
                r.melters.remove(&k);
                r.signals.remove(&k);
            });
        }
    }
}

// ---- The heater's slot in the melter's menu

/// `menu_links`: the melter's slot 3 and the alloyer's slot 0 are the heater's below.
pub(crate) fn menu_links(host: &mut dyn ServerHost, event: &mut MenuLinksEvent<'_>) {
    if event.menu != MELTER_MENU && event.menu != ALLOYER_MENU {
        return;
    }
    let Some(level) = host.player(event.player).and_then(|p| p.level(&*host)) else { return };
    let b = below(event.pos);
    if block_id(&*host, level, b) == HEATER {
        event.links.push(b);
    }
}

/// `stack` into `h` up to `max`; what doesn't fit.
fn merge_into(h: &mut Option<ItemStack>, stack: ItemStack, max: u32) -> Option<ItemStack> {
    match h {
        None => {
            let keep = stack.count().min(max);
            let rest = with_count(&stack, stack.count() - keep);
            *h = with_count(&stack, keep);
            rest
        }
        Some(hs) if hs.is_stackable_with(&stack) => {
            let moved = stack.count().min(max.saturating_sub(hs.count()));
            if moved > 0 {
                let _ = hs.grow(moved);
            }
            with_count(&stack, stack.count() - moved)
        }
        Some(_) => Some(stack),
    }
}

/// The heater's slot through its block entity.
fn heater_slot(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<(BlockEntityRef, Option<ItemStack>)> {
    let e = host.block_entity(level, pos)?;
    let s = e.item_slot(host, 0).ok()?;
    Some((e, s))
}

fn set_heater_slot(host: &mut dyn ServerHost, e: BlockEntityRef, stack: Option<ItemStack>) -> bool {
    host.transaction(|host, tx| if e.set_item_slot(host, tx, 0, stack).unwrap_or(false) { Ok(()) } else { Err(()) }).is_ok()
}

/// A world saved while the old port lent the heater's item into the controller's own slot `index` (`hz_lent`): the
/// item goes back into the heater below (what doesn't merge, or all of it with no heater, out on top), once. The slot
/// is the linked one now and never holds anything else.
pub(crate) fn return_old_lent(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, e: &mut Fields, index: usize) {
    if gi(&e.nbt, "hz_lent", 0) != 0 {
        e.nbt.remove(&js("hz_lent"));
    }
    let Some(item) = e.items.get_mut(index).and_then(Option::take) else { return };
    let b = below(pos);
    let mut rest = Some(item.clone());
    if block_id(&*host, level, b) == HEATER
        && let Some((he, mut slot)) = heater_slot(&*host, level, b)
    {
        let max = max_stack(&*host, &item).min(HEATER_MAX);
        let left = merge_into(&mut slot, item, max);
        if set_heater_slot(host, he, slot) {
            rest = left;
        }
    }
    if let Some(r) = rest {
        let _ = level.spawn_item(host, f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 1.0, f64::from(pos[2]) + 0.5, r, 10);
    }
}

// ---- Clicks

/// MelterBlock.use, AlloyerBlock (TinyMultiblockControllerBlock.use), SearedTankBlock.use, HeaterBlock
/// (InventoryBlock.use): a fluid container in hand first, then the menu (the melter's and alloyer's only in a structure,
/// else the action bar says why).
/// The client's read-only half of `use_block`: the blocks whose empty-hand use opens a screen (or answers in the
/// action bar), so their use claims the click on both sides.
pub(crate) fn opens_screen(host: &dyn Host, pos: Pos) -> bool {
    let Some(level) = host.level(host.dimension()) else { return false };
    let block = block_id(host, level, pos);
    block == MELTER || block == ALLOYER || block == HEATER
}

pub(crate) fn use_block(host: &mut dyn ServerHost, click: &BlockClick<'_>, with_item: bool) -> Option<InteractionResult> {
    ensure_ids(&*host);
    let player = host.player(click.player)?;
    let level = player.level(&*host)?;
    let pos = click.pos;
    let block = block_id(&*host, level, pos);
    // SearedLanternBlock has no use().
    if super::LANTERNS.contains(&block.as_str()) {
        return None;
    }
    if with_item && block != HEATER && containers::interact_with_tank(host, click, level) {
        return Some(InteractionResult::Success);
    }
    if with_item {
        // Anything else in hand: the block's own use (useWithoutItem), as vanilla falls through.
        return None;
    }
    if block == MELTER || block == ALLOYER {
        if level.block_property(&*host, pos, "in_structure").as_deref() != Some("true") {
            let _ = player.action_bar(host, tr("multiblock.tconstruct.tiny.no_fuel_tank", "Must be placed above a fuel tank or a heater to function", Vec::new()));
            return Some(InteractionResult::Success);
        }
        let entity = host.block_entity(level, pos)?;
        let heater = block_id(&*host, level, below(pos)) == HEATER;
        with_rt(|r| {
            r.opening = Some(pos);
            r.opening_heater = heater;
        });
        pad_slots(host, entity, &block);
        let r = player.open_menu(host, entity);
        with_rt(|r| r.opening = None);
        return match r {
            Ok(true) => Some(InteractionResult::Success),
            _ => None,
        };
    }
    if block == HEATER {
        let entity = host.block_entity(level, pos)?;
        pad_slots(host, entity, HEATER);
        return match player.open_menu(host, entity) {
            Ok(true) => Some(InteractionResult::Success),
            _ => None,
        };
    }
    None
}

/// MelterContainerMenu.clickMenuButton: 0/1 the melter's tank, 2/3 the fuel tank below; even fills the cursor's item
/// from the tank, odd empties it into the tank (ClickableTankModule: the mouse button plus 2 for the fuel's). From the
/// server's own cursor stack; the result as FluidTransferHelper.handleUIResult. AlloyerContainerMenu.clickMenuButton
/// the same, with its input tanks after: input `id / 2 - 2` (MixerAlloyTank.getFluidHandler; none past the last).
pub(crate) fn menu_button(host: &mut dyn ServerHost, player: u128, pos: Pos, id: i32, e: &mut Fields, carried: &mut Option<ItemStack>) {
    ensure_ids(&*host);
    let Some(p) = host.player(player) else { return };
    let Some(level) = p.level(&*host) else { return };
    let block = block_id(&*host, level, pos);
    let alloyer = block == ALLOYER;
    if id < 0 || (!alloyer && id > 3) {
        return;
    }
    if (block != MELTER && !alloyer) || p.game_mode(&*host) == Some(GameMode::Spectator) {
        return;
    }
    let Some(held) = carried.clone().filter(|c| c.count() > 0) else { return };
    let way = if id & 1 == 0 { Way::FillItem } else { Way::EmptyItem };
    let moved = match id / 2 {
        0 => {
            let capacity = if alloyer { ALLOYER_CAPACITY } else { MELTER_CAPACITY };
            let mut tank = NbtTank { nbt: &mut e.nbt, capacity };
            containers::transfer(host, &held, &mut tank, way)
        }
        1 => {
            let b = below(pos);
            if tank_capacity(&block_id(&*host, level, b)).is_none() {
                return;
            }
            let Some(cap) = level.capability(host, &FLUIDS, b, None) else { return };
            containers::transfer(host, &held, &mut CapTank(cap), way)
        }
        n => {
            let Some(cap) = super::alloyer::input_caps(host, level, pos).into_iter().nth((n - 2) as usize) else { return };
            containers::transfer(host, &held, &mut CapTank(cap), way)
        }
    };
    let Some(m) = moved else { return };
    p.play_sound(host, containers::bucket_sound(&m.fluid, m.filled_item), SoundSource::Players, 1.0, 1.0);
    if held.count() <= 1 {
        *carried = m.result;
    } else {
        *carried = with_count(&held, held.count() - 1);
        if let Some(r) = m.result {
            containers::give_player(host, player, r);
        }
    }
}
