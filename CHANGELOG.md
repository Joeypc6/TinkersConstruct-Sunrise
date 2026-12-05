# Changelog

## 3.12.4-alpha.1

- Built for Sunrise Dev 2026-12-02 (`814d486`), with JEI's recipes shown through Sunrise's built-in JEI. 3.12.3 doesn't fit that build.
- Guide: the pour scenes play as the game does. The faucet pours, the fluid runs through the channels, the table or
  basin fills at 10 mB a tick, cools for its recipe's time and shows the ingot or block, then the scene starts
  again. Before, the faucet's stream stopped at the first channel and the channels and tables stayed empty.
- Freezing freezes what it hits, with a melee hit or a launcher's arrow: 8 seconds at level 1 and 4 more a level, on top of
  what a freeze needs, and puts out fire. Before, it did nothing on hits.
- Cheap and economical change how many arrows or shurikens a craft makes (half or double), as in Java.
- Five Tinkers tags no longer vanish: stoneshield's stones, the platforms' fence connections, seeds, the anvil
  metals and the ore rates named common tags (`c:sandstone`, `c:fences`, `c:seeds`, `c:storage_blocks/netherite`,
  `c:ore_rates/dense` and `sparse`) that nothing defined on Sunrise, and a tag with a missing entry is dropped whole.
  Tinkers now defines them with the vanilla blocks and items Forge gives them.
- Casting blocks, tanks and the player's armor cost far less each tick: idle faucets, channels, tables, basins and
  tanks are skipped, a channel or waiting faucet stuck for a second retries every 8 ticks, and worn armor is
  re-read every 4th tick.
- Pathing puts out lit campfires on right click (in the tool's area too), and glowing places glow on the face you
  right click, for 5 durability, as in Java.
- Shield traits work: stoneshield, frostshield and barkskin hold a pool (shown with the modifier, as "Stoneshield:
  120 / 300") that takes durability damage first, drawn on the durability bar in their colour. Stoneshield fills from
  the stone your tool mines, which it eats (20% a level). Overslime's blue bar shows too. Overwield and war charge
  fill and spend their pools on hits, blocks and shots. Frostshield soaks up freezing damage into its pool, and
  overshield armor turns its overslime into protection, spending it as it blocks.
- Bow and crossbow traits and upgrades act on their arrows: impaling (crossbows) pierces through mobs,
  hover (end rod) keeps arrows level for a second, spiny (cactus) pricks you for each shot, drawback pulls what
  it hits toward you, and a launcher with channeling calls lightning where its arrow lands, if the sky is open
  (sure in a thunderstorm, 65% in rain, 15% when clear).
- Tools with savory (cheese), tasty (pig iron) or scrumptious (honey) can be eaten: hold right click for the eat
  time, get their food, and they lose durability. Savory cures a random effect and scrumptious cures poison.
  Worn edible armor may be eaten when you are hit (15% a level).
- The piggyback pack now seats mobs on the player: the first mob rides you and up to two more stack on it, as in
  Java. Before this no mob could ride.
- Filling a tool's tank from the world takes the first fluid source you look at, as Java's bucket does, and no longer
  skips past it or picks a flowing block.
- Guide: every page, in English and the nine translations, names its items in `item_ids:`, as AE2's pages do. W over
  an item and the item-name links work as before, with each page listing its own items. W over a pickaxe now
  opens Small Tools, not Repairing.
- Vanilla damage tags such as `minecraft:is_fire`, `is_projectile` and `bypasses_armor` are no longer dropped
  while Tinkers is installed. Tinkers' entries in damage tags are now optional, so a Tinkers damage type the
  tags can't see (sunrise#6120) leaves out only itself, not the whole tag.
- Recipes use the item names 26.3 has: iron chain (the four hanging signs, which stopped the game from loading on
  this build, the iron chain melting recipe, ballista, grapple and sweeping edge), turtle scute and mud. Harmonious
  takes any music disc and smithing templates melt again, through Tinkers' own tags, since 26.3 dropped the
  vanilla ones.
- Tags no longer fail over things the port doesn't have yet. Before, vanilla's `minecraft:arrows` and `frog_food`
  and the `c:` slime, trident and bobber tags were dropped while Tinkers was installed. Its unported entities
  (fishing bobber, thrown tools, its arrow, the sky and ender slimes and terracube), menus and creative tabs are
  optional entries now, and the sky slime and clay island biome tags keep whichever of their vanilla biome tags bind.
- Worn Tinkers armor draws in its materials: each plate, slimesuit and traveler's layer takes the texture of the
  material in its slot, as in Java. The Slimecage can be worn.
- The tinker station and anvils have Java's screen: buttons for every tool layout that move the slots, the tool's
  stats and modifiers in side panels, and a name box. The part builder shows the material's stats.
- Tool inventories: pocket, tool belt, shield strap, sleeves, the quivers, the crafting-table and workbench
  modifiers, and smelting open the tool's container and work as in Java.
- The Scorched Alloyer works: it draws fluids from the tanks beside and above it, burns fuel from the heater or tank
  below, alloys into its own tank (faucets drain it) and has Java's screen with the input tanks, fuel and output.
- Right-clicking a station, melter, alloyer, heater, smeltery or foundry controller or duct while holding a block
  opens its screen without placing the block for a moment first.
- The crafting station and part builder show the chest, barrel or other container beside them in a side panel, as
  in Java. The heater's slot in the melter and alloyer screens is the heater's own slot now, not a lent copy.
- Tinkers' chests work: the tinker's chest (64 slots, dyeable), part chest and cast chest (256 slots, only parts or
  casts), with Java's screens and hopper rules. The cast chest keeps its casts when broken.
- Tinker station recipes: part and material swapping, damaging, armor dyeing and trims, and banners on shields.
  Repair kits, bacon/tasty repair and overslime work in the crafting grid. The part builder recycles parts and tools.
  The modifier worktable scrolls when it has more than 16 buttons.
- Gauges attach to Tinkers' tanks and show their contents; the obsidian gauge draws the fluid level.
- The proxy tank works: its fluid is the item inside (bucket, can, tank item or tool tank), for faucets, hoppers
  and comparators.
- Fluid cannons hold fluid and items and fire on a redstone pulse. Until Sunrise has the fluid projectile
  (sunrise#6131), a shot applies its fluid's block effects where it lands, and doesn't hit mobs.
- The six Tinkers books open the W guide at their section.
- Armor abilities: flamewake, glowing, snowdrift, frost walker, pathing and tilling walks, lightspeed and soulspeed;
  the counters (fiery, freezing, springy, conductive, decay, enderference, revenge, enderclearance, enderdodging,
  restore, rebuff); depth, recurrent, attacker-based and capped protection, dragonheart, warded, flame barrier and
  effect immunity; armor looting, revitalizing, entangled; farsighted, nearsighted, the helmet zoom and the scope.
  Hit reactions apply on the wearer's next tick, and only players wearing the armor get them.
- More fluid effects on spilling: explosions, breath, freezing, stats and dropped items; effect removal works.
  Spilling and splashing on blocks now act too (placing, breaking, melting and moving blocks, effect clouds,
  weather, teleports), and slurping drinks from a tool's tank, from the hand or with the helmet key.
- Fixed a crash at world load on the new build: the slimy chestplate's tank was registered under the wrong item id.
- Fluids in the world use Java's block names (`tconstruct:molten_iron_fluid` and so on; sunrise#6118), so their
  names show right. Sky and ender slime, seared and scorched stone and meat soup can be poured into the world as in
  Java, and the sky and ender slime islands' pools are slime again, not water. Molten fluids placed in a world with
  3.12.3 are gone after the update.
- Other mods can add to Tinkers through `tconstruct::api`: fluid temperatures, tool materials and modifiers (1.20
  JSON, with code hooks for melee hits and harvested drops), and tool queries (is a Tinkers tool, broken, modifier
  level). Ender IO uses it for its alloys.
- Fixed worlds failing to open: trim materials, trim atlases, advancements, function folders and island mob spawns
  now use 26.3's data formats. Tinkers' metals and crystals can trim armor again.

## 3.12.3

- First Early Access release on Sunrise Dev 2026-11-24 (`f8aa80e`).
