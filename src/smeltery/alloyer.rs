//! The scorched alloyer (TinkerSmeltery stage 2B): AlloyerBlockEntity's tick (the 4-tick cycle), its MixerAlloyTank
//! (the tanks on its sides as the recipe's inputs, its own tank as the output) and SingleAlloyingModule (one recipe,
//! the last one kept while it still works), its SolidFuelModule (the block below, as the melter's: `melter::find_fuel`),
//! AlloyerContainerMenu (the heater's slot, lent as the melter's; its tank buttons) and AlloyerScreen (the output
//! tank, the input tanks, the fuel).
//!
//! The recipes are the smeltery's (`structure::heat_recipes`, AlloyRecipe's matching in `structure::alloy_match_in`);
//! the block's `facing`, `in_structure`, `active`, its use, comparator, menu lending and tank drawing are the melter's
//! code, which handles both controllers.
//!
//! MixerAlloyTank caches its sides' FLUID_HANDLERs and refreshes them on neighborChanged; here the sides are read
//! again on the ticks that need them (the alloying check and the alloying), which sees the same tanks.

use super::containers::{CapTank, NbtTank, TankAccess};
use super::melter::{self, State};
use super::screen::{self, data_at, fluid_tank, hovered, sprite};
use super::structure::{self, Alloy};
use super::util::*;
use super::{ALLOYER, ALLOYER_CAPACITY, Fields, MELTER, TANKS, tank_capacity};
use mod_api::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// The alloyer's one slot: the heater's item lent to the menu (AlloyerContainerMenu's SmartItemHandlerSlot).
pub(crate) const HEATER_SLOT: usize = 0;
pub(crate) const SLOT_POS: [f32; 2] = [151.0, 32.0];
/// `#tconstruct:alloyer_tanks`, and the blocks it names in the jar, for where the tag can't be read.
const TANKS_TAG: &str = "tconstruct:alloyer_tanks";
/// MixerAlloyTank's sides in Direction.values() order without DOWN: the offset of the tank and the face it is asked
/// from (`direction.getOpposite()`).
const SIDES: [([i32; 3], Direction); 5] = [
    ([0, 1, 0], Direction::Down),
    ([0, 0, -1], Direction::South),
    ([0, 0, 1], Direction::North),
    ([-1, 0, 0], Direction::East),
    ([1, 0, 0], Direction::West),
];
/// AlloyerScreen: at most five input tanks shown.
const MAX_SHOWN: usize = 5;

/// What isn't saved, as Java's isn't: the tick counter, FuelModule.fuelQuality, SingleAlloyingModule.lastRecipe.
#[derive(Clone, Copy, Default)]
struct Rt {
    tick: u8,
    quality: i32,
    last: Option<usize>,
}

static RUNTIME: Mutex<Option<HashMap<melter::Key, Rt>>> = Mutex::new(None);

fn with_rt<T>(f: impl FnOnce(&mut HashMap<melter::Key, Rt>) -> T) -> T {
    let mut g = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

fn offset(p: Pos, d: [i32; 3]) -> Pos {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

/// Whether the block at `pos` is in `#tconstruct:alloyer_tanks` (BlockState.is(ALLOYER_TANKS)).
fn is_alloyer_tank(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    let Some(state) = level.block_state(host, pos) else { return false };
    match crate::compat::block_tag(host.tags(), state.block(), TANKS_TAG) {
        Some(v) => v,
        None => {
            let b = block_id(host, level, pos);
            b == ALLOYER || b == MELTER || TANKS.iter().any(|(t, _)| *t == b)
        }
    }
}

/// MixerAlloyTank.checkTanks: the FLUID_HANDLER of each side's tank in `#tconstruct:alloyer_tanks`, in order.
pub(crate) fn input_caps(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) -> Vec<Capability<dyn ResourceHandler<FluidResource>>> {
    let mut out = Vec::new();
    for (d, face) in SIDES {
        let p = offset(pos, d);
        if !is_alloyer_tank(&*host, level, p) {
            continue;
        }
        if let Some(cap) = level.capability(host, &FLUIDS, p, Some(face)) {
            out.push(cap);
        }
    }
    out
}

/// The input tanks and what each holds (`getFluidInTank(0)`; an empty one as no fluid).
fn read_inputs(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) -> (Vec<CapTank>, Vec<(String, i32)>) {
    let mut tanks: Vec<CapTank> = input_caps(host, level, pos).into_iter().map(CapTank).collect();
    let fluids = tanks
        .iter_mut()
        .map(|t| match t.contents(host) {
            (Some(f), a) => (f, a),
            (None, _) => (String::new(), 0),
        })
        .collect();
    (tanks, fluids)
}

// ---- The recipe on the mixer (pure)

/// MixerAlloyTank.canFit: the whole output fits the alloyer's tank (what the recipe drains is from the other tanks).
pub(crate) fn output_fits(output: &Tank, capacity: i32, fluid: &str, amount: i32) -> bool {
    fill_room(output, capacity, fluid, amount) == amount
}

/// AlloyRecipe.canPerform on the mixer: hot enough, every input found with its amount in a distinct tank, the
/// output fits.
pub(crate) fn can_perform(r: &Alloy, inputs: &[(String, i32)], temperature: i32, output: &Tank, capacity: i32) -> bool {
    temperature >= r.temperature && structure::alloy_match_in(r, inputs, true).is_some() && output_fits(output, capacity, &r.output.0, r.output.1)
}

/// SingleAlloyingModule.findRecipe: the last recipe while it can still be performed, else the first that can.
pub(crate) fn find_recipe(alloys: &[Alloy], inputs: &[(String, i32)], temperature: i32, output: &Tank, capacity: i32, last: Option<usize>) -> Option<usize> {
    if let Some(i) = last
        && alloys.get(i).is_some_and(|r| can_perform(r, inputs, temperature, output, capacity))
    {
        return Some(i);
    }
    (0..alloys.len()).find(|&i| can_perform(&alloys[i], inputs, temperature, output, capacity))
}

// ---- The tick

/// SingleAlloyingModule.doAlloy / AlloyRecipe.performRecipe: the inputs drained from their tanks, the output into the
/// alloyer's.
fn do_alloy(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, e: &mut Fields, temperature: i32, last: &mut Option<usize>) {
    let (mut tanks, inputs) = read_inputs(host, level, pos);
    if tanks.is_empty() {
        return;
    }
    let all = structure::heat_recipes(&*host);
    let Some(i) = find_recipe(&all.alloys, &inputs, temperature, &tank_of(&e.nbt), ALLOYER_CAPACITY, *last) else { return };
    *last = Some(i);
    let r = &all.alloys[i];
    let Some(matched) = structure::alloy_match_in(r, &inputs, true) else { return };
    for (index, amount) in structure::alloy_drained(r, &inputs, &matched) {
        let drained = tanks[index].drain(host, &inputs[index].0, amount, true);
        if drained != amount {
            tlog(&format!("alloyer: wrong amount of {} drained ({drained} of {amount})", inputs[index].0));
        }
    }
    let mut out = NbtTank { nbt: &mut e.nbt, capacity: ALLOYER_CAPACITY };
    let filled = out.fill(host, &r.output.0, r.output.1, true);
    if filled != r.output.1 {
        tlog(&format!("alloyer: filled only {filled} of {}", r.output.0));
    }
}

/// AlloyerBlockEntity.tick (from `melter::tick`, which then syncs the tank and comparators).
pub(crate) fn tick(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, e: &mut Fields) {
    let k: melter::Key = (host.dimension().to_owned(), pos);
    if e.items.len() < HEATER_SLOT + 1 {
        e.items.resize(HEATER_SLOT + 1, None);
    }
    // isFormed: the state's `in_structure` (kept by updateShape).
    let formed = level.block_property(&*host, pos, "in_structure").as_deref() == Some("true");
    melter::lend_tick(host, level, pos, &k, e, HEATER_SLOT);
    let rt = with_rt(|r| r.get(&k).copied().unwrap_or_default());
    let mut s = State::fuel_only(gi(&e.nbt, "fuel", 0), rt.quality, gi(&e.nbt, "temperature", 0), gi(&e.nbt, "rate", 0));
    let mut last = rt.last;
    if formed {
        match rt.tick {
            0 => {
                // The mixer's temperature is the fuel that could burn; with none burning and a recipe it can make,
                // that fuel is taken.
                if s.fuel <= 0 {
                    let t = melter::find_fuel(host, level, pos, e, &mut s, false, HEATER_SLOT);
                    let (_, inputs) = read_inputs(host, level, pos);
                    let all = structure::heat_recipes(&*host);
                    if let Some(i) = find_recipe(&all.alloys, &inputs, t, &tank_of(&e.nbt), ALLOYER_CAPACITY, last) {
                        last = Some(i);
                        melter::find_fuel(host, level, pos, e, &mut s, true, HEATER_SLOT);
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
                    do_alloy(host, level, pos, e, s.temperature, &mut last);
                    s.fuel = (s.fuel - 1).max(0);
                }
            }
            _ => {}
        }
    } else if rt.tick == 2 && s.fuel > 0 {
        s.fuel = (s.fuel - 1).max(0);
    }
    with_rt(|r| r.insert(k, Rt { tick: (rt.tick + 1) % 4, quality: s.quality, last }));
    si(&mut e.nbt, "fuel", s.fuel);
    si(&mut e.nbt, "temperature", s.temperature);
    si(&mut e.nbt, "rate", s.rate);
    // The menu's data slots (`data_slots` 4 in menu/alloyer.json): ValidZeroDataSlot over the SolidFuelModule's
    // fuel, quality, temperature and rate.
    let data = vec![s.fuel, s.quality, s.temperature, s.rate];
    if e.data != data {
        e.data = data;
    }
}

/// `level_tick_post`: runtime state of alloyers gone is dropped now and then.
pub(crate) fn level_tick(host: &mut dyn ServerHost) {
    let Some(level) = here(&*host) else { return };
    if level.game_time(&*host).unwrap_or(0) % 600 != 0 {
        return;
    }
    let dim = host.dimension().to_owned();
    let keys: Vec<Pos> = with_rt(|r| r.keys().filter(|(d, _)| *d == dim).map(|(_, p)| *p).collect());
    for p in keys {
        if level.is_loaded(&*host, p) && block_id(&*host, level, p) != ALLOYER {
            with_rt(|r| r.remove(&(dim.clone(), p)));
        }
    }
}

// ---- The screen (AlloyerScreen)

const TEXTURE: &str = "tconstruct:gui/alloyer";
/// GuiTankModule(114, 16, 34, 52): the output tank.
const TANK_RECT: [i32; 4] = [114, 16, 34, 52];
/// GuiFuelModule(153, 32, 12, 36).
const FUEL_RECT: [i32; 4] = [153, 32, 12, 36];
/// INPUT_TANK_START_X: each input's GuiTankModule(x, 16, 14, 52).
const INPUT_X: [i32; 5] = [54, 22, 38, 70, 6];
const GRAY: u32 = 0xFF40_4040;
const FORMAT: &str = "tconstruct:alloyer";

fn input_rect(i: usize) -> [i32; 4] {
    [INPUT_X[i], 16, 14, 52]
}

/// What the client knows of the alloyer whose menu is open: its tank, its side tanks (Tinkers' own, whose contents
/// the client has), and the block below.
struct Shown {
    tank: Tank,
    inputs: Vec<(Tank, i32)>,
    heater: bool,
    fuel_tank: Option<(Tank, i32)>,
}

fn shown(host: &dyn ClientHost) -> Shown {
    let level = here(host);
    let pos = screen::clicked_pos();
    let data = |p: Pos| level.and_then(|l| host.block_entity(l, p)).and_then(|e| e.data(host));
    let tank = pos.and_then(data).map_or((None, 0), |d| tank_of(&d));
    let mut inputs = Vec::new();
    if let (Some(l), Some(p)) = (level, pos) {
        for (d, _) in SIDES {
            let q = offset(p, d);
            if !is_alloyer_tank(host, l, q) {
                continue;
            }
            let Some(capacity) = tank_capacity(&block_id(host, l, q)) else { continue };
            let Some(nbt) = data(q) else { continue };
            inputs.push((tank_of(&nbt), capacity));
        }
    }
    inputs.truncate(MAX_SHOWN);
    let (heater, fuel_tank) = screen::fuel_below(host, pos);
    Shown { tank, inputs, heater, fuel_tank }
}

fn grown(r: [i32; 4]) -> [i32; 4] {
    [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2]
}

pub(crate) fn draw(host: &dyn ClientHost, data: &[i32], draw: &mut dyn DrawContext, origin: [f32; 2]) {
    let s = shown(host);
    let d = |i| data_at(data, i);
    // drawBackground: the background, the output tank, the input tanks' frames, the fuel, the input tanks.
    sprite(draw, TEXTURE, origin, [0.0, 0.0], [0.0, 0.0, 176.0, 166.0]);
    if let Some(f) = &s.tank.0 {
        fluid_tank(draw, origin, f, s.tank.1, ALLOYER_CAPACITY, TANK_RECT);
    }
    for i in 0..s.inputs.len() {
        let [x, y, _, _] = input_rect(i);
        sprite(draw, TEXTURE, origin, [(x - 1) as f32, (y - 1) as f32], [208.0, 52.0, 16.0, 54.0]);
    }
    screen::fuel_draw(draw, TEXTURE, origin, s.heater, d(0), d(1), &s.fuel_tank);
    for (i, (t, capacity)) in s.inputs.iter().enumerate() {
        if let Some(f) = &t.0 {
            fluid_tank(draw, origin, f, t.1, (*capacity).max(t.1), input_rect(i));
        }
    }
    // drawLabels: the title (AlloyerBlockEntity.NAME) and the inventory's.
    draw.text(&lang(host, "gui.tconstruct.alloyer", "Alloyer"), [origin[0] + 8.0, origin[1] + 6.0], GRAY, false);
    draw.text(&lang(host, "container.inventory", "Inventory"), [origin[0] + 8.0, origin[1] + 72.0], GRAY, false);
    // The hovered fluids' highlights, then the output tank's scale (SCALA).
    let at = screen::mouse();
    screen::tank_highlight(draw, origin, TANK_RECT, s.tank.1, ALLOYER_CAPACITY, at);
    for (i, (t, capacity)) in s.inputs.iter().enumerate() {
        screen::tank_highlight(draw, origin, input_rect(i), t.1, (*capacity).max(t.1), at);
    }
    screen::fuel_highlight(draw, origin, s.heater, at);
    sprite(draw, TEXTURE, origin, [114.0, 16.0], [176.0, 0.0, 34.0, 52.0]);
}

/// AlloyerScreen.mouseClicked (ClickableTankModule.tryClick): the mouse button, plus 2 for the fuel's tank, plus
/// 4 + 2i for input i.
pub(crate) fn click(host: &dyn ClientHost, at: [f32; 2], right: bool) -> Option<i32> {
    let b = i32::from(right);
    if hovered(grown(TANK_RECT), at) {
        return Some(b);
    }
    if hovered(grown(FUEL_RECT), at) {
        return Some(b + 2);
    }
    let n = shown(host).inputs.len();
    (0..n).find(|&i| hovered(grown(input_rect(i)), at)).map(|i| 4 + 2 * i as i32 + b)
}

/// renderTooltip: the output tank's, an input tank's (AlloyerContainerMenu.TOOLTIP_FORMAT, ingots), the fuel's.
pub(crate) fn tooltip(host: &dyn ClientHost, data: &[i32], at: [f32; 2], lines: &mut Vec<String>) {
    let s = shown(host);
    let shift = shift_down(host);
    if screen::tank_tooltip(host, TANK_RECT, &s.tank, ALLOYER_CAPACITY, FORMAT, at, shift, lines) {
        return;
    }
    for (i, (t, capacity)) in s.inputs.iter().enumerate() {
        if screen::tank_tooltip(host, input_rect(i), t, (*capacity).max(t.1), FORMAT, at, shift, lines) {
            return;
        }
    }
    screen::fuel_tooltip(host, s.heater, &s.fuel_tank, data_at(data, 2), at, shift, lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fluid(id: &str, amount: i32) -> (String, i32) {
        (id.to_owned(), amount)
    }

    /// Three ingots of copper and one of tin into four of bronze at 500, with an optional catalyst.
    fn bronze(catalyst: bool) -> Alloy {
        let mut inputs = vec![(vec![(false, "tconstruct:molten_copper".to_owned(), 270)], false), (vec![(false, "tconstruct:molten_tin".to_owned(), 90)], false)];
        if catalyst {
            inputs.push((vec![(false, "minecraft:lava".to_owned(), 10)], true));
        }
        Alloy { inputs, output: ("tconstruct:molten_bronze".to_owned(), 360), temperature: 500 }
    }

    const EMPTY: Tank = (None, 0);

    #[test]
    fn partial_inputs_do_not_alloy() {
        let r = bronze(false);
        // Only one of the two fluids on the sides.
        let inputs = [fluid("tconstruct:molten_copper", 1000)];
        assert!(structure::alloy_match_in(&r, &inputs, false).is_none());
        assert!(!can_perform(&r, &inputs, 1000, &EMPTY, ALLOYER_CAPACITY));
        // Both there, but not enough tin for one batch: matches by fluid, not by amount.
        let inputs = [fluid("tconstruct:molten_copper", 1000), fluid("tconstruct:molten_tin", 89)];
        assert!(structure::alloy_match_in(&r, &inputs, false).is_some());
        assert!(structure::alloy_match_in(&r, &inputs, true).is_none());
        assert!(!can_perform(&r, &inputs, 1000, &EMPTY, ALLOYER_CAPACITY));
        let inputs = [fluid("tconstruct:molten_tin", 90), fluid("tconstruct:molten_copper", 270)];
        assert!(can_perform(&r, &inputs, 1000, &EMPTY, ALLOYER_CAPACITY));
    }

    #[test]
    fn empty_side_tanks_are_skipped() {
        let r = bronze(false);
        let inputs = [fluid("", 0), fluid("tconstruct:molten_copper", 300), fluid("", 0), fluid("tconstruct:molten_tin", 100)];
        assert_eq!(structure::alloy_match_in(&r, &inputs, true), Some(vec![1, 3]));
        assert_eq!(structure::alloy_drained(&r, &inputs, &[1, 3]), vec![(1, 270), (3, 90)]);
    }

    #[test]
    fn one_tank_serves_one_input() {
        // Two inputs of the same fluid need two tanks of it.
        let r = Alloy {
            inputs: vec![(vec![(false, "a".to_owned(), 10)], false), (vec![(false, "a".to_owned(), 10)], false)],
            output: ("b".to_owned(), 20),
            temperature: 1,
        };
        assert!(!can_perform(&r, &[fluid("a", 1000)], 100, &EMPTY, 100));
        assert!(can_perform(&r, &[fluid("a", 10), fluid("a", 10)], 100, &EMPTY, 100));
    }

    #[test]
    fn catalysts_are_needed_but_not_drained() {
        let r = bronze(true);
        let without = [fluid("tconstruct:molten_copper", 270), fluid("tconstruct:molten_tin", 90)];
        assert!(!can_perform(&r, &without, 1000, &EMPTY, ALLOYER_CAPACITY));
        let with = [fluid("minecraft:lava", 10), fluid("tconstruct:molten_copper", 270), fluid("tconstruct:molten_tin", 90)];
        assert!(can_perform(&r, &with, 1000, &EMPTY, ALLOYER_CAPACITY));
        let matched = structure::alloy_match_in(&r, &with, true).expect("matches");
        assert_eq!(structure::alloy_drained(&r, &with, &matched), vec![(1, 270), (2, 90)]);
    }

    #[test]
    fn temperature_rule() {
        let r = bronze(false);
        let inputs = [fluid("tconstruct:molten_copper", 270), fluid("tconstruct:molten_tin", 90)];
        assert!(!can_perform(&r, &inputs, 499, &EMPTY, ALLOYER_CAPACITY));
        assert!(can_perform(&r, &inputs, 500, &EMPTY, ALLOYER_CAPACITY));
        // No fuel: temperature 0, nothing alloys.
        assert!(!can_perform(&r, &inputs, 0, &EMPTY, ALLOYER_CAPACITY));
    }

    #[test]
    fn output_tank_rules() {
        let r = bronze(false);
        let inputs = [fluid("tconstruct:molten_copper", 270), fluid("tconstruct:molten_tin", 90)];
        // Another fluid in the alloyer's tank: nothing fits.
        assert!(!can_perform(&r, &inputs, 1000, &(Some("tconstruct:molten_iron".to_owned()), 1), ALLOYER_CAPACITY));
        // The same fluid: fits while the whole batch has room.
        assert!(can_perform(&r, &inputs, 1000, &(Some("tconstruct:molten_bronze".to_owned()), ALLOYER_CAPACITY - 360), ALLOYER_CAPACITY));
        assert!(!can_perform(&r, &inputs, 1000, &(Some("tconstruct:molten_bronze".to_owned()), ALLOYER_CAPACITY - 359), ALLOYER_CAPACITY));
        assert!(output_fits(&EMPTY, ALLOYER_CAPACITY, "x", ALLOYER_CAPACITY));
        assert!(!output_fits(&EMPTY, ALLOYER_CAPACITY, "x", ALLOYER_CAPACITY + 1));
    }

    #[test]
    fn last_recipe_is_kept_while_it_works() {
        let a = Alloy { inputs: vec![(vec![(false, "x".to_owned(), 10)], false), (vec![(false, "y".to_owned(), 10)], false)], output: ("p".to_owned(), 20), temperature: 1 };
        let b = Alloy { inputs: vec![(vec![(false, "y".to_owned(), 10)], false), (vec![(false, "x".to_owned(), 10)], false)], output: ("q".to_owned(), 20), temperature: 1 };
        let alloys = [a, b];
        let inputs = [fluid("x", 100), fluid("y", 100)];
        assert_eq!(find_recipe(&alloys, &inputs, 100, &EMPTY, 100, None), Some(0));
        assert_eq!(find_recipe(&alloys, &inputs, 100, &EMPTY, 100, Some(1)), Some(1));
        // The last one no longer fits (its output differs from the tank's): the first that can.
        assert_eq!(find_recipe(&alloys, &inputs, 100, &(Some("p".to_owned()), 10), 100, Some(1)), Some(0));
        assert_eq!(find_recipe(&alloys, &inputs, 0, &EMPTY, 100, Some(1)), None);
    }
}
