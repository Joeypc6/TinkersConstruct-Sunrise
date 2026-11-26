# Tinkers' Construct for Sunrise: status

Updated 2026-11-26 by the Tinkers session.

## State

- **Published:** 3.12.3 (Early Access), pinned to Sunrise Dev 2026-11-24 (f8aa80e). The registry says it doesn't fit
  the current Dev build.
- **Working copy:** re-pinned to Sunrise Dev 2026-11-26 (ba1f24e). It builds. `cargo sunrise-mod check` is clean,
  clippy shows warnings only, and the 21 lib tests pass. It is packed and committed locally, not pushed or released.
  The version is bumped to 3.12.4; README, page.toml and the new CHANGELOG.md describe it (the piggyback pack is no
  longer listed as a gap).
- **Test candidate:** `Z:\AE2Converter-build\shared-test-mods\tconstruct-3.12.4-ba1f24e.smod` (sha256 46d064ee…),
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
  the shared game, along with 16 vanilla/c biome tags and 9 vanilla enchantment tags (not Tinkers-specific;
  Missing APIs is looking).
- **Clippy:** fixed a constant `n.min(1).max(1)` (lint error) in `containers.rs`.

## Not done / next

1. Run the stages in the shared ba1f24e game (`bash Z:\AE2Converter-build\tcon-shared-stages.sh`). Then check by
   hand: the piggyback pack, double jump (needs real keys), bucketing, and the smeltery and casting looks.
2. Fix what the run finds. The user didn't remember specific Tinkers bugs from 2026-11-26.
3. README, page.toml and CHANGELOG are done for 3.12.4. If the run finds the piggyback pack still broken, put it back
   in the known gaps. Then rebuild, and ask the coordinator to release (UPLOAD REQUEST); don't release from here.
4. Paused, not to restart unasked: effects (Experienced / Ricochet) and the "fancy" rendering.
5. Open API gaps (`Z:\AE2 Converter\MISSING-APIS.md`):
   - #5174 slime templates
   - #5175 block-entity item tint
   - #1189, #1190, #5433 mod fluid behaviour and fog
   - Retextured casting table and basin: sunrise#5951 (item), #961 / #1350 (placed block)
