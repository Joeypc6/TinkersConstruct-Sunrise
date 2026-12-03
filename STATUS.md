# Tinkers' Construct for Sunrise: status

Updated 2026-12-03.

## State

- **Published:** 3.12.3 (Early Access), pinned to Sunrise Dev 2026-11-24 (f8aa80e). The registry says it doesn't fit
  the current Dev build.
- **Working copy (`sdk-814d486`):** Tinkers 3.12.4 targets Sunrise Dev 2026-12-02 (814d486) and the matching SDK.
  The SDK infers hook versions from the Rust implementations. This manifest declares no explicit hook versions.
  The release hold is active.
  The guide coverage test accepts LF and CRLF front matter.
- **Linux verification:** Cargo all-target checks passed with and without built-in JEI. With JEI enabled,
  all 95 unit tests passed and one doctest was ignored.
- **Built-in JEI:** The ten Tinkers recipe categories and modifier transfer handlers register through the built-in
  plugin event. Its current viewer uses uniform ingredient slots, so fluid wells do not reproduce the old
  capacity-scaled gauges. The old fork's file-triggered recipe view helper was removed. JEI layout and movement
  behavior still need in-game verification.
- **Previous test candidate:** `Z:\AE2Converter-build\shared-test-mods\tconstruct-3.12.4-ba1f24e.smod` (sha256 46d064ee…),
  3.12.4 with the guide changes and the optional damage-tag entries, for the shared ba1f24e game. Its steps are under "Tinkers' Construct" in `shared-test-mods\TESTS.md`.

## Changes since 3.12.3

- **Re-pin to ba1f24e.** The first check had 147 compile errors from the API changes. `src/compat.rs` keeps the old
  call shapes on the new API:
  - `set_prop` (`LevelRef::set_block_property`)
  - `be_sync` (`BlockEntityRef::sync`)
  - `summon` (`LevelRef::summon`)
  - `block_tag` / `fluid_tag` (typed tag keys)
  - `effects` / `passengers` / `attribute_modifiers` (visitors)
  - `client_ticker` (`ticker_when` in place of the removed ticks hooks)
  - `push_lines` (tooltip `HookList`)

  Other API changes:
  - The block and item use hooks take `HostSide` and stay server-only.
  - `critical_hit` runs on both sides, as in Java.
  - `inventory_tick` reads its stack through `event.place`.
  - Command suggestions use `SuggestionRequest`; feedback is sent as `sendSuccess(.., true)`.
  - The loot modifier takes `LootList`.
  - Island templates are read through `visit_structure_template`.
  - The fluid tank GUI draws through `draw_gui`.
  - `destroy_block` names the player as breaker.
  - The config resource is read through `open_resource`.
- **Piggyback pack:** the first mob is seated on the player with `EntityRef::ride_player` (sunrise#4456).
  `start_riding` refuses a player vehicle, so before this no mob could ride. The second and third mobs still stack
  with `start_riding`.
- **Bucketing:** Java's `getPlayerPOVHitResult(.., Fluid.SOURCE_ONLY)` is now one `clip` with
  `ClipFluid::SourceOnly` (sunrise#4630, in ba1f24e). It replaces the 0.1-block march.
- **Load crash (found in the shared game):** the tool tank capability named the tool definition id
  `tconstruct:slime_chestplate`, not the item `slimy_chestplate`. On ba1f24e an unknown item id stops the game at
  world load. Fixed with `data::tool_item_ids`. A new lib test checks every registered item id against the mod's
  item, block and fluid-bucket files (16 tests now).
- **Guide item links:** every guide page, English and the nine translations, names its items in `item_ids:` front
  matter, as AE2's pages do, so GuideME links an item's name to its page. The items map that used to be in
  `ae2guide/index.json` is now in the pages themselves. The pickaxe now opens Small Tools, like the other small
  tools; before, it opened Repairing. A lib test checks that every item has a page and that pages name only real
  items (17 tests).
- **Damage tags:** every `tconstruct:*` entry in a damage tag is `"required": false` (51 entries, 14 files). Sunrise
  doesn't bind mod damage types when tags load (sunrise#6120), and one missing required entry dropped 17 vanilla
  tags (`is_fire`, `bypasses_armor`...) whole. A lib test keeps the entries optional (18 tests).
- **26.3 ids (round 2 load crash):** the hanging sign recipes named `minecraft:chain`, so the shared game refused
  to load. Fixed to `iron_chain`, with `scute` changed to `turtle_scute` and `convertable_to_mud` to `convertible_to_mud`. Harmonious and the smithing template
  recipes now use Tinkers' own `music_discs` / `trim_templates` tags. Tag members the port lacks (four entity types)
  and the island biome tags' vanilla refs are optional. Lib tests ban the old ids and check every item in
  `minecraft:*` recipes against 26.3's `items.json` (20 tests). Open: the two island biome tags failed to bind in
  the shared game, along with 16 vanilla/c biome tags and 9 vanilla enchantment tags (engine bug sunrise#6129:
  with a mod biome or structure, vanilla's alphabetically last entry drops from the bind list; the optional refs stay
  until it is fixed).
- **Clippy:** fixed a constant `n.min(1).max(1)` (lint error) in `containers.rs`.

## Not done / next

- On the next base past rollup 269: the casting table and basin's cooling result fades in with
  `BlockEntityDrawContext::item_tinted` (sunrise#7112, our #5175); today it shows from half way (README, gaps).

- In game on 54595dff31 (2026-11-29, profile tcon264, offscreen, muted):
  - Pour chain (seared tank, faucet, 3 channels, 3 basins): every basin cast an iron block.
  - Freezing: one hit left a cow at 454 frozen ticks (140 + 320, minus thaw).
  - Savory on an iron sword: food 0 -> 1, saturation 0.8, 8 durability, one random effect cured.
  - Stoneshield: no stone consumed in 15 blocks. Fixed: the breaker is matched by UUID (needs a retest).
  - 0 panics or errors in the game log.
- Performance (budget 0.1 ms/tick): with the debug flag, Tinkers cost about 1.2 ms/tick with the 7 casting blocks
  above (0.65 ms the casting block entities, 0.38 ms capability lookups). Fix in progress: idle casting blocks are
  skipped from their saved fields, stalled channels retry every 4th tick, and the inventory tick does nothing until
  its 20-tick turn. Measured again (same chain, idle): about 0.2 ms/tick (casting 0.12 ms for 7 blocks, player
  tick 0.035 ms, tank 0.01 ms). Next build: channels and waiting faucets throttled only after 20 idle ticks (pours keep
  Java's pace), retried every 8th tick. Client bench 8 with the blocks in view: 30 fps cap, CPU 6.6 ms avg.

- Entity types: 4 of 16 ported (glow ball, EFLN, flint and quartz shuriken; Java has no `earth_slime` type).
  The other 12 wait for Sunrise APIs claimed for us in Sunrise PRs (2026-11-28); spec in docs/ENTITY-API-NEEDS.md:
  sunrise#6131 (arrow and crystalshot, thrown tool, thrown shuriken, fishing bobber), #5174 (sky slime, ender slime,
  terracube), #7137 (fancy item frame, armor stand), #7149 (fireball), #7150 (fluid spit). Use each as it lands.
- Modifier module types (2026-11-28, from the data): 152 types; 95 handled before tonight, batches 1-4 add 22 (117 of 152); the edible armor counter is in too
  (edible x5, freezing_attack, craft_count, arrow_pierce, projectile_gravity, damage_on_shoot, reverse_punch,
  channeling, capacity_bar, durability_shield, loot/melee/mining/launch_capacity, campfire_extinguish, place_glow,
  damage_to_capacity, overshield).
  Open from those: none.

- In-game checks owed (2026-11-27, ported untested): the held-tool slurp writes the finished stack inside `on_use_tick`; check Sunrise doesn't write the old stack back. Spitting waits on sunrise#6131; `interact`, `potion`, `potion_cloud` and the calcified effect aren't ported.
- Done 2026-11-28 on the main base (tools/apply_6118.py, `fluids::world_block`): sunrise#6118. Was: on a base with rollup 241 (fdf9d341c1): sunrise#6118 merged, so set `{"world": {"block": "tconstruct:<name>_fluid"}}` on the 74 molten fluids, and give the 5 tank-only ones (sky_slime, ender_slime, seared_stone, scorched_stone, meat_soup) world blocks the same way. sunrise#6137 merged (#6129): drop the workarounds made only for vanilla biome/structure tag binding (optional `#minecraft:*` refs in the island biome tags). #6120 merged as sunrise#6152 (main 7ef0e790de): on a base at or after that, the `tconstruct:*` damage-tag entries may go back to required (optional also binds); keep them optional on ba1f24e.
- Done 2026-11-26: audit #4 alloyer (src/smeltery/alloyer.rs; the screen draws only Tinkers' own tanks as inputs, since capabilities are server-only), and screen blocks claim the click on the client (no placement flicker). Next: audit #5 armor abilities, then the Ender IO API.
- Done 2026-11-28 (pending the main-base check): `src/api.rs`. Was: Ender IO integration API (promised to the Ender IO session 2026-11-26, after the alloyer): `tconstruct::api` with `register_fluid_temperature(fluid, temp)` (FluidType scale; feed `melting_gen::fluid_temperature`), `register_material(id, definition, stats, traits, colour)` (1.20 JSON files), `register_modifier(id, definition, Option<Box<dyn ModifierHooks>>)` with `after_melee_hit` and `process_harvest_drops`, and `is_tinker_tool`, `is_broken`, `modifier_level`. Message Ender IO when committed.
- On the next re-pin past main fff6f8d10f: `LevelRef::clip` takes a final `CollisionContext` (pass `CollisionContext::Empty`) and returns `Result<ClipOutcome, ClipError>`; the one call is `src/tools/tank.rs:438` (bucketing). Treat `Hit` as today, `Miss`/`Unloaded` as no hit. `EntityRef::pick` is unchanged.

**Port first, test later** (the user, 2026-11-26): keep porting toward a complete 1:1 port before asking for more
shared-game time. The .smod in `shared-test-mods` is only a load check.

The full gap list is `Z:\AE2 Converter\TINKERS-1TO1-AUDIT.md` (2026-11-26, read-only audit against the Java jar
and the ba1f24e API). Work order (its ranking; S/M/L sizes there):

1. Worn armor looks (M). Written 2026-11-26, not yet compiled or seen in game: `tools/armor_looks.rs` gives each
   plate, slimesuit and traveler's layer the stack's material texture (Java's MultilayerArmorModel) through
   `ClientItemExtensions` (`armor_texture`, `armor_layer_tint_color`); `textures/tinker_armor` is on the block atlas;
   base textures under `textures/entity/equipment/` are the fallback; the Slimecage was not wearable (no
   `equippable`) and now is. Open: the dyed layers (needs the `tconstruct:dyed` modifier), the slimeskull head, the
   slimelytra wings.
2. Tinker station UI (L). Written 2026-11-26 (`tools/station_ui.rs`), not seen in game: Java's layout buttons
   (re-laying slots with `set_screen_slot`, per-player selection checked on the server), the info and modifier
   panels with scrolling and tooltips, the name box (rename on take), the part builder's material panel. Differs:
   no stat lines from modifier tooltip hooks, no harvest tier colour, the name is stored as `custom_name`, no paging
   or armor-stand preview.
3. Tool inventories (L). Written 2026-11-26 (`tools/tool_inventory.rs`, three `tool_container*` menus), not seen in
   game: Java's storage in persistent data, the container menu and screen, every way Java opens it, tool belt,
   shield strap, sleeves and trick-quiver selection, bulk and trick quivers as ammo, the crafting-table and
   workbench grids, smelting. Differs: sleeves don't use the item (no API for a player using an item); smelting
   cooks only on melee hits and block breaks; removing an inventory modifier with items in it isn't refused yet
   (station code); at most 54 slots shown; the item frame display is part of the paused "fancy" rendering.
4. Alloyer (M).
5. Armor abilities: walkers, counters, protection gaps, zoom, armor keys (L).
6. Side inventories for the crafting station and part builder; heater link (M).
7. Tinkers' chests (M).
8. Station recipes: swapping, recycling, grid repair, dye, trims, banners (M).
9. Fluid effects: block effects and clouds, splashing and slurping (M). Entity effects started 2026-11-26:
   explosion, add_breath, freeze, award_stat, drop_item and mob_effect removal are written (potion, calcified,
   interact, area_mob_effect still open).
10. Gauges, proxy tank, the fluid cannon's block side (M).
Also: the books open nothing (they're plain items; open the guide on use).

Paused, not to restart unasked: effects (Experienced / Ricochet) and the "fancy" rendering.

Open API gaps (`Z:\AE2 Converter\MISSING-APIS.md`): #5174 slime templates, #5175 block-entity item tint,
#1189 / #1190 / #5433 mod fluid behaviour and fog, retextured casting table and basin (#5951, #961 / #1350), #6120
damage tags (worked around), #6129 biome tag binding (worked around). Projectile entity templates (arrows,
thrown tools, fishing hook): #6131. World fluid block ids: PR #6118 (#6039); once it is in a Dev build, set
`world.block` = `<name>_fluid` for the 74 fluids and give the 5 tank-only ones blocks.
