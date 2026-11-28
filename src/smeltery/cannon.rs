//! The fluid cannons (TinkerSmeltery.searedFluidCannon, scorchedFluidCannon, endFluidCannon): FluidCannonBlock,
//! KnightMetalFluidCannonBlock and FluidCannonBlockEntity, a tank with a facing, an item slot and a redstone trigger.
//!
//! On Sunrise:
//! - the cannons are `tconstruct:tank` block entities (the game's tank, `light`, comparator, the fluid kept in the item
//!   when broken, all the tanks' own code) with one container slot (FluidCannonItemHandler, up to 64 of anything), as
//!   Java's FluidCannonBlockEntity extends TankBlockEntity;
//! - placed facing the placer (`getNearestLookingDirection().getOpposite()`), used by hand (`interact`: the upper half of
//!   the block is the tank, the rest the item slot);
//! - redstone as FluidCannonBlock.neighborChanged: a rising edge ticks the block 4 ticks later and sets `triggered`; the
//!   tick (`tick_block`, which can't reach the block entity) waits for the level's tick, where `shoot` runs.
//!
//! The projectile (`tconstruct:fluid_spit`, FluidEffectProjectile) isn't ported (sunrise#6131), so a shot that would
//! fly flies in `fly`: the projectile's own path (start 0.7 out, `facing + 0.1` up, drag 0.99, gravity 0.06) is walked
//! with the game's ray cast, and the first block it meets gets the fluid's block effects at the level the fluid's amount
//! reaches, as FluidEffectProjectile.onHitBlock does. Entities aren't hit: their effects need an attacker.

use super::casting::{DIR_NAMES, dir_index, opposite, state_prop, step};
use super::containers::{self, CapTank, TankAccess};
use super::util::*;
use mod_api::*;
use std::sync::Mutex;

pub(crate) const SEARED: &str = "tconstruct:seared_fluid_cannon";
pub(crate) const SCORCHED: &str = "tconstruct:scorched_fluid_cannon";
pub(crate) const END: &str = "tconstruct:end_fluid_cannon";

/// FluidCannonBlock(properties, capacity, power, velocity, inaccuracy), as TinkerSmeltery constructs them.
pub(crate) struct Spec {
    pub block: &'static str,
    pub capacity: i32,
    pub power: f32,
    pub velocity: f32,
    pub inaccuracy: f32,
}

pub(crate) const CANNONS: [Spec; 3] = [
    Spec { block: SEARED, capacity: 2000, power: 1.0, velocity: 1.1, inaccuracy: 4.5 },
    Spec { block: SCORCHED, capacity: 2000, power: 2.0, velocity: 1.5, inaccuracy: 6.0 },
    Spec { block: END, capacity: 4000, power: 1.5, velocity: 3.0, inaccuracy: 3.0 },
];

pub(crate) fn spec(block: &str) -> Option<&'static Spec> {
    CANNONS.iter().find(|s| s.block == block)
}

pub(crate) fn is_cannon(block: &str) -> bool {
    spec(block).is_some()
}

// ---- Direction (pure)

/// Direction.orderedByNearest: the six directions, the one the placer looks along first (`yaw`, `pitch` in degrees; the
/// indices are `DIRS`'s).
pub(crate) fn nearest_looking(yaw: f32, pitch: f32) -> [usize; 6] {
    const DOWN: usize = 0;
    const UP: usize = 1;
    const NORTH: usize = 2;
    const SOUTH: usize = 3;
    const WEST: usize = 4;
    const EAST: usize = 5;
    let f = pitch * (std::f32::consts::PI / 180.0);
    let f1 = -yaw * (std::f32::consts::PI / 180.0);
    let (f2, f3, f4, f5) = (f.sin(), f.cos(), f1.sin(), f1.cos());
    let (east, up, south) = (f4 > 0.0, f2 < 0.0, f5 > 0.0);
    let f6 = if east { f4 } else { -f4 };
    let f7 = if up { -f2 } else { f2 };
    let f8 = if south { f5 } else { -f5 };
    let (f9, f10) = (f6 * f3, f8 * f3);
    let x = if east { EAST } else { WEST };
    let y = if up { UP } else { DOWN };
    let z = if south { SOUTH } else { NORTH };
    let make = |a: usize, b: usize, c: usize| [a, b, c, opposite(c), opposite(b), opposite(a)];
    if f6 > f8 {
        if f7 > f9 {
            make(y, x, z)
        } else if f10 > f7 {
            make(x, z, y)
        } else {
            make(x, y, z)
        }
    } else if f7 > f10 {
        make(y, z, x)
    } else if f9 > f7 {
        make(z, x, y)
    } else {
        make(z, y, x)
    }
}

/// The placer's view as vanilla's `BlockPlaceContext` has it (a dispenser's direction looks along itself).
pub(crate) fn placer_view(c: &PlacementContext) -> (f32, f32) {
    match c.source {
        PlacementSource::Player { yaw, pitch, .. } => (yaw, pitch),
        PlacementSource::Directional { direction } => match direction {
            Direction::Down => (0.0, 90.0),
            Direction::Up => (0.0, -90.0),
            Direction::South => (0.0, 0.0),
            Direction::West => (90.0, 0.0),
            Direction::East => (270.0, 0.0),
            _ => (180.0, 0.0),
        },
        _ => (180.0, 0.0),
    }
}

/// FluidCannonBlock.getStateForPlacement: facing the placer.
pub(crate) fn placement(level: &dyn LevelHost, event: &StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
    let block = level.state_block(event.state)?;
    if !is_cannon(block) {
        return None;
    }
    let (yaw, pitch) = placer_view(event.context);
    let facing = opposite(nearest_looking(yaw, pitch)[0]);
    Some(level.state_with_property(event.state, "facing", DIR_NAMES[facing]))
}

// ---- Redstone (FluidCannonBlock.neighborChanged)

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Rising,
    Falling,
    Steady,
}

pub(crate) fn edge(has_signal: bool, triggered: bool) -> Edge {
    match (has_signal, triggered) {
        (true, false) => Edge::Rising,
        (false, true) => Edge::Falling,
        _ => Edge::Steady,
    }
}

/// The block ticks that came due (dimension, place), for `level_tick` to shoot: the hook that gets them can't reach the
/// block entity.
static DUE: Mutex<Vec<(String, Pos)>> = Mutex::new(Vec::new());

pub(crate) fn neighbor_changed(level: &mut dyn LevelWriteHost, event: &NeighborChangedEvent) {
    let Some(block) = level.state_block(event.state).map(str::to_owned) else { return };
    if !is_cannon(&block) {
        return;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    // Unknown (the neighbours not loaded): nothing changes.
    let (Some(here), Some(above)) = (level.has_neighbor_signal(pos), level.has_neighbor_signal([pos[0], pos[1] + 1, pos[2]])) else { return };
    let triggered = state_prop(&*level, event.state, "triggered").as_deref() == Some("true");
    match edge(here || above, triggered) {
        Edge::Rising => {
            level.schedule_block_tick(pos, event.state.block(), 4);
            level.set_block_property(pos, "triggered", "true", BlockUpdateFlags::from_bits_retain(4));
        }
        Edge::Falling => {
            level.set_block_property(pos, "triggered", "false", BlockUpdateFlags::from_bits_retain(4));
        }
        Edge::Steady => {}
    }
}

/// FluidCannonBlock.tick: the shot waits for `level_tick`.
pub(crate) fn tick_block(level: &dyn LevelHost, event: &TickBlockEvent) {
    if !level.state_block(event.state).is_some_and(is_cannon) {
        return;
    }
    let due = (event.dimension.key().id().to_owned(), [event.pos.x, event.pos.y, event.pos.z]);
    let mut g = DUE.lock().unwrap_or_else(|e| e.into_inner());
    if !g.contains(&due) {
        g.push(due);
    }
}

/// `level_tick_post`: the cannons whose tick came due shoot.
pub(crate) fn level_tick(host: &mut dyn ServerHost) {
    let dim = host.dimension().to_owned();
    let mine: Vec<Pos> = {
        let mut g = DUE.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, rest): (Vec<_>, Vec<_>) = g.drain(..).partition(|(d, _)| *d == dim);
        *g = rest;
        mine.into_iter().map(|(_, p)| p).collect()
    };
    let Some(level) = here(&*host) else { return };
    for pos in mine {
        shoot(host, level, pos);
    }
}

// ---- Use (FluidCannonBlock.use, FluidCannonBlockEntity.interact)

/// FluidCannonBlock.use's `clickedTank`: the upper half, and on the top face of an upward cannon only the rim.
pub(crate) fn clicked_tank(facing: &str, face: [i32; 3], local: [f64; 3]) -> bool {
    let tank = local[1] > 0.5;
    if tank && face == [0, 1, 0] && facing == "up" {
        let (x, z) = (local[0], local[2]);
        return 0.25 > x || x > 0.75 || 0.25 > z || z > 0.75;
    }
    tank
}

/// FluidCannonBlock.use: always SUCCESS, the work on the server.
pub(crate) fn use_block(host: &mut dyn ServerHost, click: &BlockClick<'_>) -> Option<InteractionResult> {
    let player = host.player(click.player)?;
    let level = player.level(&*host)?;
    let pos = click.pos;
    let facing = level.block_property(&*host, pos, "facing").unwrap_or_default();
    let p = click.hit.point;
    let local = [p[0] - f64::from(pos[0]), p[1] - f64::from(pos[1]), p[2] - f64::from(pos[2])];
    let held = click.stack.cloned().filter(|s| s.count() > 0);
    if clicked_tank(&facing, click.hit.face, local) {
        // FluidTransferHelper.interactWithContainer against the cannon's tank.
        if let Some(h) = &held
            && containers::is_container(host, h)
            && let Some(cap) = level.capability(host, &FLUIDS, pos, None)
        {
            containers::interact_with_container(host, click, level, &mut CapTank(cap));
        }
        return Some(InteractionResult::Success);
    }
    let entity = host.block_entity(level, pos)?;
    let inside = entity.item_slot(&*host, 0).ok().flatten();
    let living = LivingRef::new(player.entity());
    match (inside, held) {
        // The item slot empty: the held stack goes in.
        (None, Some(h)) => {
            super::proxy::set_slot(host, entity, Some(h));
            let _ = living.set_hand_item(host, click.hand, None);
        }
        (None, None) => {}
        // An empty hand takes the stack out.
        (Some(i), None) => {
            super::proxy::set_slot(host, entity, None);
            let _ = living.set_hand_item(host, click.hand, Some(i));
        }
        // A full hand: the stack goes to the inventory.
        (Some(i), Some(_)) => {
            super::proxy::set_slot(host, entity, None);
            containers::give_player(host, click.player, i);
        }
    }
    Some(InteractionResult::Success)
}

// ---- Shooting (FluidCannonBlockEntity.shoot)

/// The projectile's flight: the segments `(from, to)` of each tick. It starts 0.7 out of the cannon's face, is shot
/// along `facing` and a tenth up at `speed` (with `spread` added to the direction, Projectile.shoot's inaccuracy), loses
/// a hundredth to drag and 0.06 to gravity each tick (FluidEffectProjectile.tick; a gas would rise).
pub(crate) fn flight(pos: Pos, facing: usize, speed: f32, spread: [f64; 3], ticks: usize) -> Vec<([f64; 3], [f64; 3])> {
    let d = step([0, 0, 0], facing).map(f64::from);
    let mut at = [f64::from(pos[0]) + 0.5 + 0.7 * d[0], f64::from(pos[1]) + 0.5 + 0.7 * d[1], f64::from(pos[2]) + 0.5 + 0.7 * d[2]];
    // Projectile.shoot: the direction (with the tenth up) scaled to the speed.
    let dir = [d[0], d[1] + 0.1, d[2]];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let mut v = [0, 1, 2].map(|i| (dir[i] / len + spread[i]) * f64::from(speed));
    let mut out = Vec::with_capacity(ticks);
    for _ in 0..ticks {
        let to = [at[0] + v[0], at[1] + v[1], at[2] + v[2]];
        out.push((at, to));
        at = to;
        v = [v[0] * 0.99, v[1] * 0.99 - 0.06, v[2] * 0.99];
    }
    out
}

/// Projectile.shoot's `random.triangle(0, 0.0172275 * inaccuracy)` on each axis.
fn spread(inaccuracy: f32) -> [f64; 3] {
    let tri = || f64::from(crate::tools::modifier::rand_f32() - crate::tools::modifier::rand_f32()) * 0.017_227_5 * f64::from(inaccuracy);
    [tri(), tri(), tri()]
}

/// How many ticks the shot is followed (a fluid spit lives far less before it falls out of the world or hits).
const FLIGHT_TICKS: usize = 120;

fn face_vec(face: BlockFace) -> Pos {
    match face {
        BlockFace::Down => [0, -1, 0],
        BlockFace::Up => [0, 1, 0],
        BlockFace::North => [0, 0, -1],
        BlockFace::South => [0, 0, 1],
        BlockFace::West => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}

fn block_face(d: usize) -> BlockFace {
    [BlockFace::Down, BlockFace::Up, BlockFace::North, BlockFace::South, BlockFace::West, BlockFace::East][d]
}

/// `!state.getCollisionShape().isEmpty()`.
fn has_collision(host: &dyn Host, state: BlockState) -> bool {
    match host.block_states().collision(state) {
        Some(StateCollision::Fixed(b) | StateCollision::Contextual(b)) => !b.is_empty(),
        Some(_) | None => true,
    }
}

/// The projectile's first block (`ProjectileUtil.getHitResultOnMoveVector`): where along the flight it hits: the block,
/// the face's normal and the point.
fn fly(host: &dyn Host, level: LevelRef, path: &[([f64; 3], [f64; 3])]) -> Option<(Pos, Pos, [f64; 3])> {
    for (from, to) in path {
        let Ok(ClipOutcome::Hit(hit)) = level.clip(host, *from, *to, ClipBlock::Collider, ClipFluid::None, CollisionContext::Empty)
        else {
            continue;
        };
        if !hit.miss {
            return Some((hit.block, face_vec(hit.face), hit.location));
        }
    }
    None
}

/// FluidCannonBlockEntity.shoot.
fn shoot(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let block = block_id(&*host, level, pos);
    let Some(spec) = spec(&block) else { return };
    let Some(facing) = level.block_property(&*host, pos, "facing").as_deref().and_then(dir_index) else { return };
    let Some(cap) = level.capability(host, &FLUIDS, pos, None) else { return };
    let mut tank = CapTank(cap);
    if let (Some(fluid), have) = tank.contents(host)
        && have > 0
        && let Some((per, has_block, has_entity)) = crate::tools::fluid_fx::cannon_effects(&*host, &fluid)
        && (has_block || has_entity)
    {
        let target = step(pos, facing);
        let face = step([0, 0, 0], opposite(facing));
        if has_block && level.block_state(&*host, target).is_some_and(|s| has_collision(&*host, s)) {
            // The block in front of the cannon takes the effects, no projectile.
            let point = [f64::from(target[0]) + 0.5 + 0.5 * f64::from(face[0]), f64::from(target[1]) + 0.5 + 0.5 * f64::from(face[1]), f64::from(target[2]) + 0.5 + 0.5 * f64::from(face[2])];
            let used = crate::tools::fluid_fx::apply_block_effects(host, &fluid, have, spec.power, target, face, point);
            if used > 0 {
                crate::tools::fluid_fx::fluid_particles(host, &fluid, point, 10, [0.1, 0.2, 0.1], 0.2);
                tank.drain(host, &fluid, used, true);
                let _ = level.level_event(host, 2000, pos, facing as i32);
                return;
            }
        }
        let sturdy = level.block_face_sturdy(&*host, target, block_face(opposite(facing)), SupportType::Full).unwrap_or(false);
        if !sturdy {
            let amount = have.min((per as f32 * spec.power) as i32);
            if amount > 0 {
                // The projectile takes `amount` of the tank, whatever it then does.
                tank.drain(host, &fluid, amount, true);
                let at = [f64::from(pos[0]) + 0.5 + 0.7 * f64::from(step([0, 0, 0], facing)[0]), f64::from(pos[1]) + 0.5 + 0.7 * f64::from(step([0, 0, 0], facing)[1]), f64::from(pos[2]) + 0.5 + 0.7 * f64::from(step([0, 0, 0], facing)[2])];
                let pitch = 1.0 / (crate::tools::modifier::rand_f32() * 0.4 + 1.2) + 0.5;
                let _ = level.play_sound(host, "minecraft:entity.generic.splash", at, SoundSource::Blocks, 1.0, pitch, None);
                if let Some((hit, hit_face, point)) = fly(&*host, level, &flight(pos, facing, spec.velocity, spread(spec.inaccuracy), FLIGHT_TICKS)) {
                    let used = crate::tools::fluid_fx::apply_block_effects(host, &fluid, amount, spec.power, hit, hit_face, point);
                    if used > 0 {
                        crate::tools::fluid_fx::fluid_particles(host, &fluid, point, 10, [0.1, 0.2, 0.1], 0.2);
                    }
                }
                let _ = level.level_event(host, 2000, pos, facing as i32);
                return;
            }
        }
    }
    // LevelEvent.SOUND_DISPENSER_FAIL: nothing to shoot.
    let _ = level.level_event(host, 1001, pos, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_order_starts_with_the_look() {
        // Yaw 0 is south, pitch 0 level; positive pitch looks down.
        assert_eq!(nearest_looking(0.0, 0.0)[0], 3);
        assert_eq!(nearest_looking(180.0, 0.0)[0], 2);
        assert_eq!(nearest_looking(90.0, 0.0)[0], 4);
        assert_eq!(nearest_looking(270.0, 0.0)[0], 5);
        assert_eq!(nearest_looking(0.0, 90.0)[0], 0);
        assert_eq!(nearest_looking(0.0, -90.0)[0], 1);
    }

    #[test]
    fn looking_order_ends_with_the_opposite() {
        for (yaw, pitch) in [(0.0, 0.0), (45.0, 30.0), (200.0, -60.0), (300.0, 10.0)] {
            let o = nearest_looking(yaw, pitch);
            assert_eq!(o[5], opposite(o[0]));
            assert_eq!(o[4], opposite(o[1]));
            let mut seen = o;
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn redstone_edges() {
        assert_eq!(edge(true, false), Edge::Rising);
        assert_eq!(edge(false, true), Edge::Falling);
        assert_eq!(edge(true, true), Edge::Steady);
        assert_eq!(edge(false, false), Edge::Steady);
    }

    #[test]
    fn tank_is_the_upper_half() {
        assert!(clicked_tank("north", [0, 0, -1], [0.5, 0.75, 0.0]));
        assert!(!clicked_tank("north", [0, 0, -1], [0.5, 0.25, 0.0]));
        // An upward cannon's top face: only the rim is the tank.
        assert!(!clicked_tank("up", [0, 1, 0], [0.5, 1.0, 0.5]));
        assert!(clicked_tank("up", [0, 1, 0], [0.1, 1.0, 0.5]));
    }

    #[test]
    fn flight_leaves_the_face_and_falls() {
        let f = flight([0, 64, 0], 5, 1.1, [0.0; 3], 40);
        assert_eq!(f.len(), 40);
        // East: starts 0.7 out of the centre, x grows each tick.
        assert!((f[0].0[0] - 1.2).abs() < 1e-9);
        assert!(f.iter().all(|(a, b)| b[0] > a[0]));
        // Gravity: it ends below where it started, and each tick's drop grows.
        assert!(f[39].1[1] < f[0].0[1]);
        let dy = |i: usize| f[i].1[1] - f[i].0[1];
        assert!(dy(10) < dy(0));
    }
}
