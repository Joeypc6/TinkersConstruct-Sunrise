# Tinkers' Construct entities: engine API needs

For sunrise#6131 (mod projectile templates) and sunrise#5174 (slime templates). Source: TConstruct 1.20.1-3.12.1.231, decompiled with Vineflower. SRG names are translated to Mojang names. "Likely" marks a translation I could not confirm.

## 0. Registry ids and Java classes

| Registry id | Java class | Vanilla base | Size (w x h) | Track range / update | Group |
|---|---|---|---|---|---|
| `tconstruct:arrow` | `tools.entity.ModifiableArrow` | `AbstractArrow` | 0.5 x 0.5 | 4 / 20 | #6131 |
| `tconstruct:crystalshot` | `tools.item.CrystalshotItem$CrystalshotEntity` | `AbstractArrow` | 0.5 x 0.5 | 4 / 20 | #6131 |
| `tconstruct:thrown_shuriken` | `tools.entity.ThrownShuriken` | `Projectile` (own physics) | 0.25 x 0.25 | 4 / 10 | #6131 |
| `tconstruct:thrown_tool` | `tools.entity.ThrownTool` | `ThrownTrident` | 0.5 x 0.5 | 4 / 20 | #6131 |
| `tconstruct:fishing_bobber` | `tools.entity.CombatFishingHook` | `FishingHook` | 0.25 x 0.25 | 4 / 5, noSave, noSummon | #6131 |
| `tconstruct:fireball` | `tools.entity.CustomFireball` | `Fireball` (abstract hurting projectile) | 0.3125 | 4 / 10 | own template (see 1.6) |
| `tconstruct:fluid_spit` | `tools.entity.FluidEffectProjectile` | `Projectile` (LlamaSpit-like) | 0.25 x 0.25 | 4 / 10, no velocity updates | #6131 (see 1.7) |
| `tconstruct:sky_slime` | `world.entity.SkySlimeEntity` | `Slime` | 2.04 (slime scaling) | 20 | #5174 |
| `tconstruct:ender_slime` | `world.entity.EnderSlimeEntity` | `Slime` | 2.04 | 32 | #5174 |
| `tconstruct:terracube` | `world.entity.TerracubeEntity` | `Slime` | 2.04 | 8 | #5174 |
| `tconstruct:fancy_item_frame` | `gadgets.entity.FancyItemFrameEntity` | `ItemFrame` | 0.5 x 0.5 | 10 / never | neither |
| `tconstruct:armor_stand` | `gadgets.entity.FancyArmorStandEntity` | `ArmorStand` | 0.5 x 1.975 | 10 | neither |

Two id surprises:
- **`earth_slime` has no entity type.** Only a stale lang key exists. The earthslime is vanilla `minecraft:slime` with one extra spawn rule OR'd in (see 2.5). Do not register `tconstruct:earth_slime`.
- **The item frame is registered as `fancy_item_frame`, not `item_frame`.** The lang key is `entity.tconstruct.item_frame` (stale). Keep `fancy_item_frame` for save compatibility.

Shared class hierarchy for slimes: `Slime` -> `ArmoredSlimeEntity` (abstract) -> `TerracubeEntity`, and `ArmoredSlimeEntity` -> `TravelersPlateSlimeEntity` (abstract) -> `SkySlimeEntity`, `EnderSlimeEntity`.

## 0.1 Needs shared by every Tinkers projectile

These apply to arrow, shuriken, thrown tool, fishing hook, fireball and fluid spit.

| # | Requirement |
|---|---|
| P1 | **Per-entity mod data, saved with the entity.** Tinkers attaches two Forge capabilities: a modifier list (`EntityModifierCapability`) and a free NBT compound (`PersistentDataCapability`, "ModDataNBT"). Both are saved under ForgeCaps. Engine: an opaque mod-owned NBT blob per entity, saved and loaded with it. |
| P2 | **Sync that blob (or part of it) to clients on start-tracking.** Tinkers sends `SyncProjectileModifiersPacket` when a player starts tracking, so client-side hit hooks run. Engine: a start-tracking hook or a synced mod field. |
| P3 | **Global "projectile impact" pre-hook, cancellable**, for every projectile type, including vanilla arrows and tridents shot by Tinkers bows (`ProjectileImpactEvent`). Inputs: projectile, hit result (entity or block, with hit location and face), owner. Output: cancel the vanilla hit. Runs on server and client. Tinkers also needs the arrow's pierce level and the set of already-pierced entity ids (to skip hooks after the last pierce) and whether the target is blocking with a shield facing the projectile. |
| P4 | **Shoot hook.** After `shoot(dx,dy,dz,velocity,inaccuracy)` the mod must be able to rescale velocity and inaccuracy *before* the motion is computed, then run its own code. |
| P5 | **Per-tick hook** after the vanilla tick, on server (scheduled modifier tasks, saved as NBT key `tasks`). |
| P6 | **Synced custom fields** of type ItemStack, float, byte, bool, int, String, and one mod-defined type (FluidStack, MaterialVariantId). An opaque mod-serialised blob is fine for the last two. |
| P7 | **Water inertia (drag in water) per entity**, synced. Vanilla `getWaterInertia()` is a constant (arrows 0.6, throwables 0.8). Tinkers stores it per entity. |
| P8 | **Custom display name** (`getName`/`getTypeName`) from the carried stack. Used by death messages and Jade. |
| P9 | **Custom damage types** with a source entity (projectile) and owner. Tinkers uses its own: `tconstruct:melee_thrown`, `tconstruct:fishing_hook`, `tconstruct:melee_fishing_hook`, configurable fireball types. |
| P10 | **Entity type tags**: `minecraft:arrows` contains `tconstruct:arrow`; `forge:tridents` contains `tconstruct:thrown_tool`; `forge:bobber` contains `tconstruct:fishing_bobber`; `forge:reusable_ammo` = `#forge:tridents`. |

---

## 1. sunrise#6131: projectile templates

### 1.1 `tconstruct:arrow` (ModifiableArrow extends AbstractArrow)

Carried item: the Tinkers arrow stack (count 1), with all its tool NBT.

Stored:
| Field | Synced | NBT key | Default |
|---|---|---|---|
| stack (ItemStack) | yes (for the renderer) | `stack` | empty |
| water inertia (float) | yes | `water_inertia` | 0.6 |
| dealtDamage (bool) | no | `dealt_damage` | false |
| scheduled tasks | no | `tasks` (list) | none |
| plus vanilla AbstractArrow keys (damage, pickup, pierce, crit, inGround...) | | | |

Behaviour:
- **Create** (`onCreate(stack, shooter)`): copy stack with count 1. Copy its modifiers to P1. Set vanilla base damage = tool stat `projectile_damage`. Set water inertia = tool stat `water_inertia`.
- **Shoot**: velocity x stat `velocity`, inaccuracy x tool accuracy factor. Then run shot hooks (P4).
- **Damage** stays vanilla: `ceil(speed x baseDamage)`, plus crit bonus.
- **Knockback and pierce add up.** `setKnockback(k)` adds k to the current value. `setPierceLevel(p)` adds p. Bow enchants and arrow modifiers stack. Note: on 26.3 (1.21+) vanilla arrows have no knockback field. The template needs a per-arrow extra-knockback value applied on hit.
- **Pickup item** = copy of the stored stack.
- **Reusable ("reclaim") arrows**: when the stack has the volatile flag `indestructible_entity`:
  - never despawn while pickup is ALLOWED (vanilla despawns after 1200 ticks in ground);
  - on entity hit, vanilla discards the arrow. Tinkers catches that discard (only while moving, speed^2 >= 1e-7). Instead: set dealtDamage, multiply velocity by (-0.01, -0.1, -0.01) so it drops;
  - after dealtDamage, `findHitEntity` returns null (no more entity hits); it falls and can be picked up.
- Name = stack hover name.

Engine hooks:
1. Arrow template that **carries an ItemStack**, synced to the client, saved, and used as the pickup item.
2. Settable base damage, extra knockback, pierce level; mod reads and adds to them.
3. **On entity hit, after vanilla damage: option "keep alive"** (do not discard, apply a velocity multiplier, stop hitting entities). Alternative: a "before discard on hit" hook that can veto.
4. **Despawn override**: never despawn when a flag is set.
5. P1-P8.

### 1.2 `tconstruct:crystalshot` (CrystalshotEntity extends AbstractArrow)

Plain arrow with a variant string. No tool stats.
- Synced String `variant`, NBT `variant`. Empty means `amethyst`. Variants: amethyst, earthslime, skyslime, ichor, enderslime, quartz. The item can say `random`; the item then picks one of the six when fired.
- Hit sound = `tconstruct:crystalshot` (set in both constructors). `setSoundEvent` ignores ARROW_HIT and (likely) CROSSBOW_HIT, so a crossbow cannot replace it.
- Pickup item = `tconstruct:crystalshot` with NBT `variant` = current variant, count 1.
- Damage, gravity, despawn: vanilla arrow (base damage 2.0).
- Renderer picks a texture by variant.

Engine hooks: arrow template with (a) a custom hit sound that the launcher cannot override, (b) a custom pickup stack, (c) one synced String for rendering. Fits the same template as 1.1.

### 1.3 `tconstruct:thrown_shuriken` (ThrownShuriken extends Projectile)

Tinkers writes its own tick. It matches vanilla ThrowableProjectile physics, so a **ThrowableItemProjectile template with configurable water inertia** is enough.

Stored:
| Field | Synced | NBT key | Default |
|---|---|---|---|
| stack | yes | `stack` | empty |
| water inertia | yes | `water_inertia` | 0.8 |
| power (float) | no | (not saved) | 4.0 |
| knockback (float) | no | (not saved) | 0.0 |
| tasks | no | `tasks` | none |

Note: power and knockback are not saved in NBT (a Tinkers quirk; after reload damage is 4).

Tick (same order as vanilla ThrowableProjectile):
1. Hit test along the motion vector (`ProjectileUtil.getHitResultOnMoveVector`).
2. Block hit on a nether portal: enter portal. On an end gateway: teleport through it. Both skip the hit.
3. Entity hit and the tool can `shield_disable`: disable the target's shield first.
4. Fire the impact event (P3); if not cancelled, run onHit.
5. Move: pos += motion. Update rotation. In water: 4 bubble particles, drag = water inertia. Else drag 0.99. Gravity 0.03 per tick unless no-gravity.
6. Scheduled tasks.

Entity hit:
- Damage source: vanilla `thrown(this, owner)`, or `tconstruct:melee_thrown` when the target needs the enderference override.
- **Damage = power, flat** (no speed scaling).
- If damage landed and knockback > 0 and target is living: push = horizontal motion, normalised, x knockback x 0.6 x (1 - knockback resistance); `target.push(x, 0.1, z)`.
- Server: if the hit failed, or the shuriken is reusable: **drop the stack as an item entity** (`spawnAtLocation`). Else broadcast entity event 3 (likely the break particles). Then discard.

Block hit: vanilla block hit, then drop the stack as an item and discard.

Render distance: `boundingBox size x 4 x 64` blocks.

Engine hooks:
1. Thrown-item template that **carries an ItemStack** (synced, saved) and renders it.
2. Per-entity water inertia (P7) and settable damage ("power") and knockback.
3. **On entity hit: cancel vanilla, mod deals its own damage and knockback.**
4. **On hit: drop the carried stack as an item entity at the projectile** (the "return the stack" case).
5. Pre-hit hook to disable the target's shield.
6. Portal and end-gateway handling as vanilla throwables.

### 1.4 `tconstruct:thrown_tool` (ThrownTool extends ThrownTrident)

A thrown melee tool. Uses the vanilla trident's loyalty return, foil and pickup logic.

Stored:
| Field | Synced | NBT key |
|---|---|---|
| tool stack (vanilla trident item field) | vanilla, plus own STACK copy for the renderer | vanilla trident key (1.20 `Trident`; 26.3 `item`) |
| water inertia | yes | `water_inertia` (default 0.6) |
| loyalty level | yes (vanilla ID_LOYALTY byte) | from stack |
| foil | yes (vanilla ID_FOIL) | from stack flag `shiny` |
| charge (float, 0..1) | no | `charge` |
| multiplier (velocity stat) | no | `multiplier` |
| hitBlock (bool) | no | `hit_block` |
| originalSlot (int, -1 none, 40 offhand) | no | `original_slot` |
| tasks | no | `tasks` |
| dealtDamage | vanilla | vanilla `DealtDamage` |

Values that come **from the stack, not enchantments**: loyalty = volatile int `tconstruct:loyalty`; magnet = volatile int `tconstruct:magnet` (server only); no-despawn = flag `indestructible_entity`. On 26.3 vanilla reads loyalty from enchantments. The template must accept a **settable loyalty level**.

Throw (ThrowingModule): needs > 10 ticks of charge. Spawn at eye height - 0.1. Pickup ALLOWED for players, CREATIVE_ONLY in creative. Velocity = charge x velocity stat x 2. Sound TRIDENT_THROW. Remove the stack from the inventory (not in creative). Remember the slot (selected hotbar slot, or 40).

Tick:
- Before vanilla tick: if not dealtDamage and inGroundTime > 4, the tool **loses 1 durability** (server), resync STACK, set dealtDamage. (Vanilla only sets dealtDamage.)
- Vanilla trident tick: loyalty return when dealtDamage or noPhysics.
- Magnet level > 0: pull item entities to the tool. Range 3 + (level - 1). Speed 0.05 x level. +0.04 up. Max 32 items. Skips items closer than 0.5.
- Scheduled tasks.

Entity hit (replaces vanilla trident damage completely):
1. Set dealtDamage.
2. If owner is living and the stack is not empty, and the tool can attack the target:
   - melee disabled: owner plays `tconstruct:toy_squeak`; no damage;
   - else **put the tool in the owner's offhand temporarily** (unless target is the owner), run the full Tinkers melee attack: base damage = tool `attack_damage` x multiplier, cooldown = charge, projectile = this. If it hit a living target, call doPostHurtEffects. Restore the offhand.
   - If the target cannot be hit by projectiles (enderference), return now (no bounce).
3. Velocity x (-0.01, -0.1, -0.01) (bounce off).
4. Server: unless the tool has `channeling`, play ITEM_BREAK (likely) if broken, else TRIDENT_HIT. Resync STACK. Vanilla trident lightning is not used.

Block hit (first block only, tracked by hitBlock):
- If not dealtDamage, the stack is in `#tconstruct:modifiable/harvest`, owner is a ServerPlayer, tool not broken, block hardness != -1, tool is effective: speed = max(1, tool mining speed for the block) x charge x multiplier (/5 if in water and water inertia < 0.9), then Tinkers break-speed hooks. If speed > 1.5 x hardness: **put the tool in the owner's main hand, break the block (with area harvest) as the owner, restore the hand.** If any block broke: dealtDamage, bounce, resync, and **skip** the vanilla block hit (the tool does not stick).
- Otherwise vanilla (sticks in the block).

Below the world (`onBelowWorld`): if pickup ALLOWED and loyalty > 0: set dealtDamage (it flies back) and lose 1 durability. Else vanilla (discard).

Despawn (`tickDespawn`):
- pickup not ALLOWED, or empty stack: discard after 1200 ticks.
- else, not indestructible and loyalty 0: discard after **6000** ticks.
- else never.

Pickup (`tryPickup`):
- ALLOWED: put it back into `originalSlot` if that slot is empty, or grow it if same item and stackable; else normal inventory add.
- CREATIVE_ONLY: only creative players.
- DISALLOWED: only when noPhysics (returning) and owned by the player, then as above.

`isChanneling()` = tool has the `channeling` modifier.

Engine hooks:
1. Trident template that **carries any ItemStack** (synced for rendering, saved).
2. **Settable loyalty level and foil** independent of enchantments.
3. **On entity hit: cancel vanilla damage**; give the mod the target, owner and stack; mod deals damage. Mod needs "attack as owner with this stack in a given hand" (temporary hand swap is fine).
4. **On block hit: optional cancel of sticking**, with velocity control; mod needs "break block as owner player with this stack".
5. **Pickup hook** that chooses the inventory slot (return to the slot it was thrown from).
6. Despawn override (1200 / 6000 / never) and below-world override (return instead of discard).
7. Damage the carried stack's durability and resync it.
8. Read/write dealtDamage, inGroundTime, pickup mode, owner.

### 1.5 `tconstruct:fishing_bobber` (CombatFishingHook extends FishingHook)

Not saved to disk (`noSave`) and not summonable. Vanilla fishing loot still applies.

Synced fields:
| Field | Type | Default |
|---|---|---|
| GRAPPLE | byte: 0 NONE, 1 DASH, 2 DRILL | 0 |
| COLLECTING | bool | false |
| MATERIAL | material variant id (string) | `unknown` (renderer texture) |
NBT: `material`. Not synced/saved: power (float), knockback (float), impactVelocity (1.0), wallState.

Cast (FishingModule): luck = stat `sea_luck`, lure = stat `lure` (ints). Own spawn math instead of vanilla's fixed speed: position = owner eye, offset 0.3 back along yaw. Direction as vanilla. Each axis is scaled by `velocity/length + triangle(0.5, 0.03 x inaccuracy^2)`. Power = `projectile_damage` stat. Material from the tool. Grapple DRILL if the tool can `drill_attack`, DASH if it can `grapple_hook`. Collecting if it can `item_hook`. Sounds and stats as vanilla (FISHING_BOBBER_THROW / RETRIEVE).

Damage: `ceil(v x power x 15) / 10`. v = impact speed if hooked, else current speed.

Behaviour:
- **Entity hit**: vanilla hooking, then remember impact speed, then the rod loses 1 durability (the rod in main hand, else offhand, if it can `fishing_rod_cast`).
- **canHitEntity**: vanilla, plus (when collecting) alive item entities, arrows and anything in `#tconstruct:collectables`.
- **pullEntity** (on reel-in with a hooked entity):
  1. Collectable target (tag, item, or arrow) and collecting and owner is a Player: call `target.playerTouch(player)` (instant pickup). If removed, stop. If in `#tconstruct:collectables/discardable`, discard it and stop.
  2. Power > 0 and not collectable: owner.setLastHurtMob(target). Damage the target with `tconstruct:fishing_hook` (or `melee_fishing_hook`). Vanilla knockback is turned off during this damage. On success: thorns-style enchant effects, then Tinkers launcher-hit hooks with the damage dealt.
  3. Pull: `target.motion += (owner - hook) x scale`. scale = 0.1, plus knockback x 0.25 x (likely) invSqrt(distance^2). So knockback adds a fixed push of knockback x 0.25 toward the owner, whatever the distance.
  4. DRILL: also pull the owner to the hook.
- **retrieve(rod)** returns rod damage:
  - Not on ground and not on a wall: min(vanilla, 3).
  - On ground or wall: grapple pulls the owner: `v = hook - owner; v x 0.58 x |v|^-0.5`, `owner.push(v)`, and send a motion packet to that player. DRILL also starts a 20-tick spin attack. Then launcher block-hit hooks. Return clamp(vanilla, 2, 3).
- **Block hit**, grapple only: **stick to the wall**. setOnGround(true), remember the block state, snap to the exact hit point, motion = offset to it.
- **move()**: while stuck, ignore self-movement. If the block changed and there is no collision in a 0.06 box around the hook, start falling (motion x random 0..0.2 per axis, life = 0). External moves also re-check this.
- **tick**: while stuck (server), life keeps counting; discard at 1200.

Engine hooks:
1. Fishing hook template whose owner link (`player.fishing`) works for mod rods. **The "is the owner still holding a valid rod" check must be a mod predicate**, not `is(minecraft:fishing_rod)`. (Forge changed it to "can perform fishing_rod_cast".) Same for the rod-use path that reels in.
2. Custom spawn velocity and inaccuracy; luck and lure as ints.
3. **Custom retrieve**: mod gets the rod stack, owner, hooked entity, on-ground state; returns rod damage; may push the owner (and must be able to send that motion to the client at once).
4. **Custom pull**: replace vanilla `pullEntity` (deal damage, instant pickup of items, scaled pull).
5. canHitEntity extension (hit items and arrows).
6. Block-hit hook that can freeze the hook in place, and a move/tick override for "stuck to wall".
7. Synced byte/bool/material fields for rendering. Start spin attack on a player.

### 1.6 `tconstruct:fireball` (CustomFireball extends Fireball)

Does **not** fit the three #6131 templates. It is an accelerating ("hurting") projectile like `small_fireball`. Suggest a 4th template kind in #6131, or a separate "hurting projectile" template.

Stored (NBT only, nothing extra synced): `damage_power` (default 2.5), `damage_multiplier` (2.0), `damage_type`, `enderference_type` (resource ids). Plus vanilla Fireball keys: display item and acceleration power. Spawned with acceleration x velocity stat (26.3: `accelerationPower`). Display item set from the fired ammo.

Overrides vs vanilla small fireball:
- `shouldBurn()` = false: the fireball itself is not on fire.
- `isPickable()` = false and `hurt()` = false: it **cannot be punched back or deflected**.
- **No fire, no explosion on hit.** Entity hit (server): damage the target with the configured damage type (or the enderference type) for `ceil(speed x power x multiplier)`. If it hit and the owner is living: doEnchantDamageEffects. Fire comes only from Tinkers modifiers (P3).
- Discard after any hit (server).
- **Lifetime 2400 ticks**, then discard.
- Below/above the world: discard when y < minY - 64 or y > maxY + 64.
- Name = display item hover name.

Engine hooks: hurting-projectile template with carried display stack; on-hit cancel of vanilla fire/explosion; custom damage + damage type; not deflectable; max-age; P1-P3.

### 1.7 `tconstruct:fluid_spit` (FluidEffectProjectile extends Projectile)

Fits #6131 as a **"plain projectile, no item" (LlamaSpit-like) template**, if it exposes gravity, drag and hit hooks. It carries a fluid, not an item.

Stored:
| Field | Synced | NBT key | Default |
|---|---|---|---|
| fluid (FluidStack: id, amount in mB, NBT) | yes | `fluid` | empty |
| water inertia | yes, capped at 0.99 | `water_inertia` | 0.6 |
| power | no | `power` | 1.0 |
| knockback | no | `knockback` | 1.0 |
| cannon (BlockPos, optional) | no | `cannon` | none |

Tick:
- Hit test along motion; impact event (P3); onHit.
- If still alive: position += motion. On a block hit, place it at hit point + motion.normalised x (0.01 + height for Y faces, else width/2), so it can pass the surface.
- Drag: water inertia in water, else 0.99. **Gravity 0.06 down, or 0.06 up if the fluid is lighter than air.**
- Discard if y > maxY + 64.

Client spawn (`recreateFromPacket`): 7 SPIT particles (likely), like LlamaSpit, then set motion from the packet.

Entity hit (does **not** discard by default; it pierces while fluid remains):
- If knockback > 0: horizontal motion, normalised x knockback x 0.6; `push(x, 0.1, z)`.
- Server: look up the data-driven fluid effect for the fluid. Apply entity effects with this power; that uses up some mB. If any was used and there is a cannon, write the context item back into cannon slot 0. Shrink the fluid. Empty: discard; else resync the fluid.

Block hit (server): apply block effects at the hit. If fluid remains and the hit block is now air, keep flying. Else try the 6 neighbours, nearest to the motion first, until the fluid runs out. Update the cannon slot if anything changed. Discard.

Owner can be an entity or a block (fluid cannon, `cannon` pos). The cannon's slot 0 item is passed to the effects and written back.

Engine hooks: plain projectile template with settable gravity (sign too) and drag; synced mod-typed data (P6); **on entity hit: do not discard unless the mod says so**; on block hit: mod decides; client spawn hook for particles; block-entity inventory access by position.

---

## 2. sunrise#5174: slime templates

### 2.1 Shared: ArmoredSlimeEntity (sky_slime, ender_slime, terracube)

Category MONSTER. Attributes: `Monster.createMonsterAttributes()`; vanilla `setSize` then sets health = size^2, speed and attack as vanilla slime. Size scaling, jump, split, loot by size: vanilla.

Stored: synced bool METAL, NBT `metal` (loot tables read it, see 2.6).

Spawn eggs (primary/secondary colour, decimal ints): sky 4714485/11337716, ender 6488240/13860095, terracube 11516374/10594225.

Constructor (server): add MULTIPLY_TOTAL modifiers of +3.0 (x4) to armor, armor toughness and knockback resistance ("small armor bonus": a helmet alone counts 4x). Mod needs a per-entity permanent attribute modifier at creation.

finalizeSpawn:
- vanilla, then `setCanPickUpLoot(random < 0.55 x specialMultiplier)`.
- populate equipment (per type, below).
- Halloween (Oct 31, empty head, 25%): carved pumpkin, or 10% jack o'lantern; head drop chance 0.
- Enchant-on-spawn is **disabled** (`populateDefaultEquipmentEnchantments` is empty).

Equipment:
- Only the HEAD slot matters. `getArmorSlots()` = [head]. `canTakeItem` only for helmets.
- Death drop (replaces vanilla): head item only. Drop chance capped at 0.25 when size > 1. Needs recentlyHit or chance > 1. No vanishing-curse items. Looting adds 1% per level. Random durability unless guaranteed.

**Split (replaces vanilla `Slime.remove`)**: server, size > 1, dead:
- 2 + rand(3) children (2..4), same type, size/2.
- Copy custom name, noAI, invulnerable, persistence, **metal flag**.
- Helmet: one random child gets the real helmet (parent loses it). Each other child gets a copy with 25% chance if the drop chance < 1.
- Offsets: x = (i%2 - 0.5) x size/4, z = (i/2 - 0.5) x size/4, y + 0.5, random yaw.
- Then setRemoved; ENTITY_DIE game event if killed.

Engine hooks:
1. Slime template with vanilla size, jump, split, AI and attack.
2. **Split hook: per child, a callback with (parent, child, index)** so the mod copies fields and equipment. Also a way to set the child count (2..4 matches vanilla, so a callback is enough).
3. finalizeSpawn hook; equipment slot API with drop chances; can-pick-up-loot flag; item filter for picked-up loot.
4. Death-drop override for equipment.
5. Custom particle type for jumps (`getParticleType`).
6. Override jump power and attack damage.
7. Synced/saved mod bool readable by the loot-table NBT predicate.

### 2.2 `tconstruct:sky_slime` (SkySlimeEntity)

- Particle `tconstruct:sky_slime`.
- Jump power = sqrt(size) x blockJumpFactor / 2 (vanilla 0.42 x factor). Big ones jump high.
- **No fall damage. Bounces**: on landing from > 2 blocks: motion = (x/0.95, -0.9 y, z/0.95), remember that y, fallDistance 0, onGround false, play `tconstruct:slimy_bounce`. The next `move()` forces y = the remembered bounce (then clears it). When bounce is suppressed: normal fall damage x 0.2.
- Equipment: travelers/plate (2.4), plating = steel. Metal variant drops steel shards.
- Spawn: `#minecraft:is_overworld`, weight 100, group 2-4. ON_GROUND, MOTION_BLOCKING_NO_LEAVES. Rule: not peaceful; spawner always OK; else block below in `#tconstruct:sky_slime_spawn`. **No light check**, so they spawn in daylight on sky islands.

Engine hooks: fall-damage override (return no damage, change motion, play sound); post-move hook to set velocity; jump-power override.

### 2.3 `tconstruct:ender_slime` (EnderSlimeEntity)

- Particle `tconstruct:ender_slime`.
- After a successful attack (`doEnchantDamageEffects` in Slime.dealDamage): **teleport the target** randomly nearby.
- After taking damage (`actuallyHurt`): if alive and health went down, **teleport itself**.
- Teleport: 16 tries. x/z = pos + (rand - 0.5) x 16; y = pos + rand(16) - 8, clamped to the world. Dismount first, TELEPORT game event, cancellable mod teleport event, `randomTeleport(..., true)`. On success: `tconstruct:slime_teleport` sound at the old spot and on the entity.
- Equipment: travelers/plate, plating = knightmetal. Metal drops knightmetal shards.
- Spawn: `#minecraft:is_end`, weight 10, group 2-4, rule like sky slime with `#tconstruct:ender_slime_spawn`.

Engine hooks: post-attack hook (attacker, target); post-damage hook with old/new health; random-teleport helper (vanilla `randomTeleport`).

### 2.4 `tconstruct:terracube` (TerracubeEntity)

- Particle `tconstruct:terracube`.
- Jump power = 0.5 x blockJumpFactor. Attack damage = attack attribute + 2. **No fall damage.**
- Equipment: with chance 0.15 x special: vanilla armor quality roll (rand(3), +1 three times at 25%). Helmet tier from vanilla `getEquipmentForSlot(HEAD, quality)`. Quality 5 gives (likely) a turtle helmet. Then vanilla `enchantSpawnedArmor`.
- Spawn: overworld, not `#forge:no_default_monsters`, weight 10, group 2-4, ON_GROUND. Rule: not peaceful; spawner OK; **in water (this block and the one below are water) OK**; else valid spawn block below and dark enough (`Monster.isDarkEnoughToSpawn`).
- Loot: clay balls, smelted into bricks if it died burning (`furnace_smelt` + `is_on_fire`).

Engine hooks: fall-damage override, attack-damage override, custom spawn predicate with fluid checks.

### 2.5 Earthslime (no entity type)

Vanilla `minecraft:slime` gets an **extra spawn rule, OR'd** with the vanilla one: not peaceful; spawner OK; block below in `#tconstruct:earth_slime_spawn`. Engine: let a mod OR a spawn predicate onto a vanilla type's existing placement rule.

### 2.6 Loot and frogs (all three)

- `minecraft:frog_food` gains sky_slime, ender_slime, terracube. Frogs eat only size-1 slimes. The template must count as a Slime for the frog check (`size == 1`).
- Loot tables use: `type_specific: {type: slime, size: 1}` (or `size: {min: 2}`), `nbt: "{metal:1b}"` on `this`, damage source entity type frog, `looting_enchant`, `furnace_smelt` with `is_on_fire`. The slime size predicate and the NBT predicate must work on mod slime types; the NBT must include the mod's saved `metal` key.
- Frog-killed slimes drop: sky/ender slime ball or shard (count 1); terracube drops `tconstruct:seared_lamp`.
- `forge:slimes` tag lists all five slime types; `forge:small_armor` = `#forge:slimes`.

### 2.7 TravelersPlate equipment (sky, ender)

15%: metal = true. With chance 0.15 x special: a Tinkers helmet: plate (0.35 x special) or travelers, random materials (fixed plating + "ancient" random), defense modifiers into free slots while rand <= 0.5 x special, 50% x special a gem upgrade. This is Tinkers code. Engine only needs "set head equipment in finalizeSpawn" and the per-difficulty special multiplier.

---

## 3. Not covered by #6131 or #5174

### 3.1 `tconstruct:fancy_item_frame` (FancyItemFrameEntity extends ItemFrame)

Variants (synced int VARIANT, NBT `Variant`): 0 REVERSED_GOLD, 1 DIAMOND, 2 MANYULLYN, 3 GOLD, 4 CLEAR, 5 NETHERITE. NBT `RotationTimer` for rotating frames. Update interval: never (static). The spawn packet carries variant, hanging block pos and facing (Forge extra spawn data).

| Variant | Behaviour |
|---|---|
| GOLD | Server: rotation +1 every 20 ticks |
| REVERSED_GOLD | Server: rotation -1 every 20 ticks (wraps to 7) |
| DIAMOND | 16 rotation steps. Player rotation clamps at 16 (no wrap) and plays `tconstruct:item_frame_click`. Every 300 ticks rotation drops by 1 toward 0 (timer runs on both sides). `updateRotationTimer(true)` sets the timer to -300 |
| MANYULLYN | 16 rotation steps (22.5 deg), wraps at 16 |
| NETHERITE | 16 rotation steps; **fire immune and explosion immune** |
| CLEAR | Right-click (not sneaking) with an item in the frame **passes the click to the block behind**; if that consumes, stop. Renders no frame |

Other overrides:
- Setting the item on a rotating frame resets rotation to 0.
- Comparator output: 16-step frames output the raw rotation (0..16); others rotation%8+1; empty 0.
- Drops and pick-block: the variant's frame item (`tconstruct:<variant>_item_frame`). Pick-block with an item in it returns the item.
- Name = frame item name.
- Placement: item on a block face, like vanilla HangingEntityItem, copying item NBT (EntityTag).

**Is a vanilla ItemFrame template enough?** Only with these hooks:
1. Synced variant int that is known at first render (in the spawn data).
2. Configurable rotation count (8 or 16), and a rotate hook (clamp, sound).
3. Server/client tick hook (auto-rotate).
4. Interact pre-hook (pass the click through).
5. Custom frame drop item and pick result.
6. Fire and explosion immunity flags.
7. Comparator output override.
8. Mod renderer per variant (frame model, invisible frame for CLEAR).

### 3.2 `tconstruct:armor_stand` (FancyArmorStandEntity extends ArmorStand)

Attributes: LivingEntity defaults (same as vanilla). Loot table empty.

Synced: int VARIANT (NBT `Variant`), bool LEFT_HANDED (NBT `LeftHanded`). Types: 0 BAMBOO (sets Small), 1 BONE (ShowArms), 2 NECROTIC_BONE (ShowArms, renders full-bright), 3 CLEAR.

Overrides:
- **Always fire immune.**
- CLEAR with any equipment: `isInvisibleTo(player)` = true (only the gear shows).
- Main arm = left if LeftHanded.
- Broken by a player: **drops its own stand item** (with the stand's custom name), not `minecraft:armor_stand`, then vanilla brokenByAnything (drops the equipment).
- Pick-block = stand item. Name = stand item name.

Placement (FancyArmorStandItem): not on a DOWN face; needs room for a vanilla armor stand box. Spawn via EntityType.spawn with item NBT (EntityTag), reason SPAWN_EGG. Apply type flags. LeftHanded = (used hand is main hand) == (player's main arm is left). Yaw snapped to 45 deg. Sound ARMOR_STAND_PLACE (likely), 0.75 vol, 0.8 pitch. ENTITY_PLACE game event. Also a dispenser behaviour.

**Is a vanilla ArmorStand template enough?** Yes, with:
1. Synced variant int + bool, saved.
2. Custom break-drop item (and keep vanilla equipment drops).
3. Fire-immune flag; main-arm override; invisible-to-viewer override.
4. Set vanilla flags (Small, ShowArms) from the mod.
5. Mod renderer per variant (full-bright for necrotic).

---

## 4. Summary of new engine API, by priority

| Pri | API | Needed by |
|---|---|---|
| 1 | Projectile carries a synced, saved ItemStack (render + pickup + drop) | arrow, shuriken, thrown_tool, crystalshot, fireball |
| 1 | Cancellable on-hit-entity / on-hit-block hooks; mod deals own damage | all projectiles |
| 1 | Per-entity mod NBT blob, saved, synced on start-tracking | all projectiles |
| 1 | Global cancellable projectile-impact hook (also for vanilla arrows) | Tinkers bows/crossbows |
| 1 | Slime template with split callback per child and finalizeSpawn hook | slimes |
| 2 | Trident template: settable loyalty/foil, slot-aware pickup, despawn and below-world override | thrown_tool |
| 2 | Fishing hook: mod rod predicate, custom retrieve, custom pull, block stick | fishing_bobber |
| 2 | Per-entity water inertia, gravity, drag | shuriken, arrow, thrown_tool, fluid_spit |
| 2 | Fall-damage, jump-power, attack-damage, post-attack, post-damage hooks | slimes |
| 2 | Spawn predicates (OR onto vanilla slime too), biome spawn entries, frog-food size check | slimes |
| 3 | Hurting-projectile template (not deflectable, no fire, max age) | fireball |
| 3 | ItemFrame/ArmorStand variant hooks (3.1, 3.2) | fancy_item_frame, armor_stand |
