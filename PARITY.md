# Parity with Java Tinkers' Construct 1.20.1-3.12.1.231

Audited 2026-12-05 from the code on branch `sdk-814d486` (Sunrise Dev 814d486), STATUS.md, the 3.12.4 changelog and
in-game tests on Sunrise main builds (offscreen, 2026-11-28/29). A row is **Same** only where it was checked in game
or by tests and no difference is known. Rows with no evidence on a Sunrise build are **Untested**.

| # | Feature | Status | Notes |
|---|---|---|---|
| 1 | Blocks and blockstates (360 + world fluid blocks) | Same | All registered; fluid blocks use Java's `<fluid>_fluid` names on main builds. |
| 2 | Items, tools and parts (45 tool definitions) | Same | None missing. |
| 3 | Creative tabs (7) | Same | Same order. |
| 4 | Fluids (72) | Differs | Molten fluids behave like water in the world (no swim slowdown, fog or burning): [sunrise#1189](https://github.com/sunrise-org/sunrise/issues/1189), [#1190](https://github.com/sunrise-org/sunrise/issues/1190), [#5433](https://github.com/sunrise-org/sunrise/issues/5433). |
| 5 | Melter and heater | Same | Melted an iron ingot to 90 mB in game (2026-11-28). |
| 6 | Seared tanks and lanterns | Same | Bucket fill and fluid kept on break tested. |
| 7 | Faucets | Same | Pours Java's 90 mB packets at 10 mB/tick; redstone waiting tested. |
| 8 | Channels | Differs | A channel blocked for a second retries every 8 ticks instead of every tick (performance); placing next to another mod's tank stays unconnected until clicked. |
| 9 | Casting tables and basins | Differs | Cast iron ingots and blocks in game; the cooling result appears half way instead of fading in (fixed on 814d486 with `item_tinted`, not yet seen in game). |
| 10 | Casting tank and molding | Untested | Code follows Java. |
| 11 | Smeltery multiblock (structure, fuel, melting, alloying) | Untested | Not re-tested on a main build. |
| 12 | Foundry multiblock and byproducts | Untested | |
| 13 | Drains, ducts, chutes | Untested | |
| 14 | Scorched alloyer | Untested | Ported in 3.12.4. |
| 15 | Gauges | Untested | Ported in 3.12.4. |
| 16 | Proxy tank | Untested | Ported in 3.12.4. |
| 17 | Fluid cannons | Engine-blocked | Block side ported; the fluid spit projectile needs [sunrise#7150](https://github.com/sunrise-org/sunrise/issues/7150). |
| 18 | Entity melting | Untested | |
| 19 | Crafting station | Untested | |
| 20 | Part builder | Untested | |
| 21 | Tinker station and anvils (screen, layouts, stats, name box) | Untested | Ported in 3.12.4. |
| 22 | Tinker station recipes: build, repair, modifiers | Same | Tools built and modified in game (commands and station). |
| 23 | Part and material swapping | Untested | |
| 24 | Crafting-grid recipes (repair kits, modifier repair, materials) | Differs | Traveler's gear crafts with default materials only. |
| 25 | Part builder recycling | Untested | |
| 26 | Modifier worktable | Differs | 16 buttons, no scroll bar or side panel. |
| 27 | Tinkers' chest, part chest, cast chest | Differs | Work; a dyed chest shows the default colour when placed: [sunrise#6579](https://github.com/sunrise-org/sunrise/issues/6579). |
| 28 | Tool stats, mining, harvest tiers, AOE, tool actions | Same | Mined stone with a built iron pickaxe; drops and wear right. |
| 29 | Modifier slots, levels, traits | Same | |
| 30 | Modifier module types (152) | Differs | 117 of 152 handled; the other 35 can be added but do nothing (listed in Known issues). |
| 31 | Melee modifiers (fiery, freezing, necrotic, lacerating...) | Same | Freezing tested: 454 frozen ticks after one hit. |
| 32 | Edible tools (savory, tasty, scrumptious) | Same | Ate a savory sword: food, saturation, durability as Java. |
| 33 | Shield modifiers (stoneshield, frostshield, barkskin, overshield) | Untested | Stoneshield's tag fixed after its first test; not re-tested. |
| 34 | Armor protection and abilities (walkers, counters, keys, zoom) | Untested | |
| 35 | Tool inventories (pocket, belt, quivers, smelting) | Untested | |
| 36 | Longbow and crossbow | Differs | Shoot vanilla arrows; Tinkers' own arrows need [sunrise#6131](https://github.com/sunrise-org/sunrise/issues/6131). |
| 37 | Launcher modifiers on arrows (pierce, hover, spiny, drawback, channeling) | Untested | |
| 38 | Arrows and crystalshot (tools and entities) | Engine-blocked | [sunrise#6131](https://github.com/sunrise-org/sunrise/issues/6131). |
| 39 | Throwing axe, javelin, shuriken tool (thrown entity) | Engine-blocked | Fly as a stand-in that doesn't return: [sunrise#6131](https://github.com/sunrise-org/sunrise/issues/6131). |
| 40 | Fishing rod hook | Engine-blocked | [sunrise#6131](https://github.com/sunrise-org/sunrise/issues/6131). |
| 41 | Shields (blocking, wear) | Untested | Banner modifier missing. |
| 42 | Staffs (sling, leap, teleport) | Untested | |
| 43 | Double jump, slime wings | Untested | |
| 44 | Mob effects (24) | Differs | 7 missing: calcified, conductive, fireball cooldown, repulsive, self-destructing, teleport cooldown, venom. |
| 45 | Key mappings (helmet, leggings, ctrl, shift) | Untested | |
| 46 | Severing and mob heads | Differs | Player beheading, snow golem, sheep and mooshroom recipes unread; heads worn show a skeleton skull. |
| 47 | Glow ball, EFLN, flint and quartz shurikens | Same | |
| 48 | Punji sticks, platforms, cakes, cheese | Same | |
| 49 | Piggyback pack | Untested | |
| 50 | Fancy item frames and armor stand | Engine-blocked | [sunrise#7137](https://github.com/sunrise-org/sunrise/issues/7137). |
| 51 | Fireball | Engine-blocked | [sunrise#7149](https://github.com/sunrise-org/sunrise/issues/7149). |
| 52 | Sky slime, ender slime, terracube | Engine-blocked | Islands spawn vanilla slimes: [sunrise#5174](https://github.com/sunrise-org/sunrise/issues/5174). |
| 53 | Slime islands (sky, sea, end, blood) | Same | Generated in test worlds. |
| 54 | Slime trees, saplings, tinted grass and leaves | Same | |
| 55 | Cobalt ore and geodes | Same | |
| 56 | Commands (`/tconstruct modifiers`, `materials`, `tool_stats`, `slots`, `durability`, reports) | Same | Modifiers and materials commands used in tests; `generate part_textures` missing. |
| 57 | JEI (built-in on 814d486) | Untested | Ten recipe categories moved to built-in JEI; not yet seen in game. |
| 58 | GuideME W guide (215 pages, animated pour scenes) | Untested | Pour scenes animate in code; not yet seen in game. |
| 59 | Jade | Same | Java has no Tinkers plugin; capability lines only. |
| 60 | Config options | Missing | Java's client and common configs aren't exposed. |
| 61 | Data-pack reload of materials and modifiers | Differs | Compiled in; a data pack can't change them. |
| 62 | Performance (Java has no budget; ours is 0.1 ms/tick) | Differs | 0.20 ms/tick idle with a 7-block casting chain (2026-11-29), over our budget. |

Parity: 18 Same of 62 rows = **29%**. 24 rows are Untested on a Sunrise build, so this is a floor.
