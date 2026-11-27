//! The copper and obsidian gauges (TinkerSmeltery.copperGauge, obsidianGauge): Mantle's GaugeBlock, which sits on the side of
//! a block with a fluid handler and tells what it holds when used, and RenderingGaugeBlock with GaugeBlockEntity and its
//! renderer, which also shows the fluid.
//!
//! On Sunrise:
//! - placement (`getStateForPlacement`: the first of the placer's nearest looking directions the gauge survives on),
//!   survival (`canSurvive`: a fluid handler on the side it's attached to) and `updateShape` (gone when that goes) from
//!   the block's `facing`; the outline (`BOUNDS`) is the block's `shapes` in its data, the missing collision
//!   (`noCollission`) its `collision_shapes`, `POPPED` the piston push (`PushReaction.DESTROY`);
//! - use: the action bar says what the tank behind holds, read through `FLUIDS` on the server;
//! - the obsidian gauge's block entity type is `tconstruct:gauge`; its renderer (GaugeBlockEntityRenderer) draws the
//!   fluid's still or flowing sprite on the gauge's window (`block_fluids/obsidian_gauge`) while the tank behind it has
//!   fluid, from the tank's block entity data the client has.
//!
//! `canSurvive` asks the neighbour's block entity for a fluid handler; a part's survival hook has no host, so it knows
//! the blocks that have one (`holds_fluid`: Tinkers' own tanks, controllers, casting blocks and the proxy tank) and
//! another mod's pipes and tanks don't hold a gauge up.

use super::cannon;
use super::casting::{self, DIR_NAMES, dir_index, opposite, state_prop, step};
use super::containers::{CapTank, TankAccess};
use super::util::*;
use mod_api::*;

pub(crate) const COPPER: &str = "tconstruct:copper_gauge";
pub(crate) const OBSIDIAN: &str = "tconstruct:obsidian_gauge";
pub(crate) const GAUGE_TYPE: &str = "tconstruct:gauge";

pub(crate) struct Gauge;

pub(crate) fn is_gauge(block: &str) -> bool {
    block == COPPER || block == OBSIDIAN
}

/// Whether the block has a FLUID_HANDLER the gauge can read (the ones with a tank of Tinkers' own).
pub(crate) fn holds_fluid(block: &str) -> bool {
    super::tank_capacity(block).is_some()
        || block == super::proxy::PROXY
        || block == super::structure::SMELTERY
        || block == super::structure::FOUNDRY
        || super::structure::DRAINS.contains(&block)
        || super::structure::DUCTS.contains(&block)
        || casting::is_casting(block)
        || casting::is_channel(block)
}

/// GaugeBlock.canSurvive for a gauge `facing`, the block it's attached to being `behind`.
pub(crate) fn survives(level: &dyn LevelHost, pos: Pos, facing: usize) -> bool {
    let behind = step(pos, opposite(facing));
    level.block_state(behind).and_then(|s| level.state_block(s)).is_some_and(holds_fluid)
}

pub(crate) fn register(r: &mut dyn Registrar) {
    let key = r.block_entity_type(GAUGE_TYPE).blocks(&[OBSIDIAN]).build();
    r.block_entity_part(&key, Gauge).expect("the gauge's block entity type is native");
    let copper = r.block_key(COPPER);
    r.block_part(copper, Gauge);
    for item in [COPPER, OBSIDIAN] {
        let k = r.item_key(item);
        r.item_part(k, Gauge);
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Gauge {
    /// GaugeBlock.getStateForPlacement: the nearest looking direction (opposite) it survives on.
    fn state_for_placement(&self, level: LevelSide<'_>, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let (LevelSide::Server(level) | LevelSide::Client(level)) = level;
        if !level.state_block(event.state).is_some_and(is_gauge) {
            return None;
        }
        let c = event.context;
        let pos = [c.pos.x, c.pos.y, c.pos.z];
        let (yaw, pitch) = cannon::placer_view(c);
        for look in cannon::nearest_looking(yaw, pitch) {
            let facing = opposite(look);
            if survives(level, pos, facing) {
                return Some(level.state_with_property(event.state, "facing", DIR_NAMES[facing]));
            }
        }
        Some(None)
    }

    fn can_survive(&self, level: LevelSide<'_>, event: &mut CanSurviveEvent) -> Option<bool> {
        let (LevelSide::Server(level) | LevelSide::Client(level)) = level;
        if !level.state_block(event.state).is_some_and(is_gauge) {
            return None;
        }
        let facing = state_prop(level, event.state, "facing").as_deref().and_then(dir_index)?;
        Some(survives(level, [event.pos.x, event.pos.y, event.pos.z], facing))
    }

    /// GaugeBlock.updateShape: gone when what it's attached to stops having a tank.
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let lh: &dyn LevelHost = &*level;
        if !lh.state_block(event.state).is_some_and(is_gauge) {
            return None;
        }
        let facing = state_prop(lh, event.state, "facing").as_deref().and_then(dir_index)?;
        if dir_index_of(event.direction) != Some(opposite(facing)) {
            return None;
        }
        let kept = lh.state_block(event.neighbour).is_some_and(holds_fluid);
        if kept { None } else { lh.block_state_id("minecraft:air") }
    }

    /// `PushReaction.DESTROY`.
    fn piston_push_reaction(&self, event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        let _ = event;
        Some(PushReaction::Popped)
    }

    /// GaugeBlock.use: always SUCCESS, the tank behind told on the server.
    fn use_item_on(&self, side: HostSide<'_>, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let host = match side {
            HostSide::Server(h) => h,
            HostSide::Client(_) => return Some(InteractionResult::Success),
        };
        show(host, event.click)
    }

    fn use_without_item(&self, side: HostSide<'_>, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let host = match side {
            HostSide::Server(h) => h,
            HostSide::Client(_) => return Some(InteractionResult::Success),
        };
        show(host, event.click)
    }
}

fn dir_index_of(d: Direction) -> Option<usize> {
    casting::DIRS.iter().position(|x| *x == d)
}

/// GaugeBlock.use: `Capacity: N mb` of the tank behind, or `Contains: A / N mb Fluid`, on the action bar.
fn show(host: &mut dyn ServerHost, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let player = host.player(click.player)?;
    let level = player.level(&*host)?;
    let pos = click.pos;
    let facing = level.block_property(&*host, pos, "facing").as_deref().and_then(dir_index)?;
    let behind = step(pos, opposite(facing));
    // te.getCapability(FLUID_HANDLER, side): the side is the gauge's facing.
    let Some(cap) = level.capability(host, &FLUIDS, behind, Some(casting::DIRS[facing])) else { return Some(InteractionResult::Success) };
    if cap.size(host) > 0 {
        let capacity = cap.capacity(host, 0, None).min(i32::MAX as u32) as i32;
        let (fluid, amount) = CapTank(cap).contents(host);
        let text = match fluid {
            Some(f) => {
                let format = tr("gui.mantle.fluid.format", "%s / %s mb %s", vec![Text::literal(commas(i64::from(amount))), Text::literal(commas(i64::from(capacity))), fluid_text(&f)]);
                tr("gui.mantle.fluid.contents", "Contains: %s", vec![format])
            }
            None => tr("gui.mantle.fluid.capacity", "Capacity: %s mb", vec![Text::literal(commas(i64::from(capacity)))]),
        };
        let _ = player.action_bar(host, text);
    }
    Some(InteractionResult::Success)
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Gauge {
    fn block_entity(&self, _level: LevelSide, _event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        submit(host, event);
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Gauge {
    /// TooltipBlockItem: the `.tooltip` key's lines.
    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_, '_>) {
        let id = sid(event.stack);
        if is_gauge(id) {
            let key = format!("block.{}.tooltip", id.replacen(':', ".", 1));
            crate::compat::push_lines(event.lines, |l| super::containers::block_tooltip(host, &key, l));
        }
    }
}

// ---- The renderer (GaugeBlockEntityRenderer, `block_fluids/obsidian_gauge`)

/// The window's box in pixels and the face it's drawn on, by `facing` (the data's order: `DIRS`').
const WINDOWS: [([f32; 3], [f32; 3]); 6] = [
    // down
    ([5.0, 15.5, 6.0], [11.0, 15.5, 11.0]),
    // up
    ([5.0, 0.5, 5.0], [11.0, 0.5, 10.0]),
    // north
    ([5.0, 6.0, 15.5], [11.0, 11.0, 15.5]),
    // south
    ([5.0, 6.0, 0.5], [11.0, 11.0, 0.5]),
    // west
    ([15.5, 6.0, 5.0], [15.5, 11.0, 11.0]),
    // east
    ([0.5, 6.0, 5.0], [0.5, 11.0, 11.0]),
];

/// The `facing` of a block state's text (`tconstruct:obsidian_gauge[facing=north]`).
pub(crate) fn facing_of(state: &str) -> Option<usize> {
    let rest = state.split("facing=").nth(1)?;
    let name = rest.split([',', ']']).next()?;
    dir_index(name)
}

/// The fluid in the tank behind the gauge, from the data the client has of that block entity.
fn tank_behind(host: &dyn ClientHost, pos: Pos, facing: usize) -> Option<String> {
    let level = here(host)?;
    let behind = step(pos, opposite(facing));
    let nbt = host.block_entity(level, behind)?.data(host)?;
    if super::proxy::PROXY == block_id(host, level, behind) {
        return super::proxy::view_of(&nbt).0.0;
    }
    tank_of(&nbt).0
}

fn submit(host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
    let Some(facing) = host.block_state_string(event.state).as_deref().and_then(facing_of) else { return };
    let Some(fluid) = tank_behind(host, event.pos, facing) else { return };
    let (from, to) = WINDOWS[facing];
    let (still, flowing, tint) = super::render::sprites(&fluid);
    let draw = &mut *event.draw;
    let light = draw.light();
    let block_light = ((light >> 8) & 0xFF).max(super::render::fluid_light(host, &fluid).min(15) * 16);
    draw.set_light((light & 0xFF) | (block_light << 8) | (light & 0xFFFF_0000));
    let [x0, y0, z0] = from.map(|v| v / 16.0);
    let [x1, y1, z1] = to.map(|v| v / 16.0);
    // FluidRenderer: up and down in the still sprite, the sides in the flowing one (half of it, as Mantle's FluidCuboid).
    let (v0, v1) = ((16.0 - to[1]) * 0.5, (16.0 - from[1]) * 0.5);
    let _ = match facing {
        0 => draw.quad(&still, [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]], [from[0], from[2], to[0], to[2]], tint),
        1 => draw.quad(&still, [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]], [from[0], from[2], to[0], to[2]], tint),
        2 => draw.quad(&flowing, [[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]], [from[0] * 0.5, v0, to[0] * 0.5, v1], tint),
        3 => draw.quad(&flowing, [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]], [from[0] * 0.5, v0, to[0] * 0.5, v1], tint),
        4 => draw.quad(&flowing, [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]], [from[2] * 0.5, v0, to[2] * 0.5, v1], tint),
        _ => draw.quad(&flowing, [[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]], [from[2] * 0.5, v0, to[2] * 0.5, v1], tint),
    };
    draw.set_light(light);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_fluid_blocks() {
        assert!(holds_fluid("tconstruct:seared_fuel_tank"));
        assert!(holds_fluid("tconstruct:seared_melter"));
        assert!(holds_fluid("tconstruct:scorched_proxy_tank"));
        assert!(holds_fluid("tconstruct:seared_fluid_cannon"));
        assert!(!holds_fluid("minecraft:stone"));
        assert!(!holds_fluid(COPPER));
    }

    #[test]
    fn facing_from_the_state_text() {
        assert_eq!(facing_of("tconstruct:obsidian_gauge[facing=north]"), Some(2));
        assert_eq!(facing_of("tconstruct:obsidian_gauge[facing=down]"), Some(0));
        assert_eq!(facing_of("tconstruct:obsidian_gauge"), None);
    }
}
