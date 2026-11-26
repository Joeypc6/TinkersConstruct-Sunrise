# Changelog

## 3.12.4 (unreleased)

- Pinned to Sunrise Dev 2026-11-26 (`ba1f24e`). 3.12.3 doesn't fit that build.
- The piggyback pack now seats mobs on the player: the first mob rides you and up to two more stack on it, as in
  Java. Before this no mob could ride.
- Filling a tool's tank from the world takes the first fluid source you look at, as Java's bucket does, and no longer
  skips past it or picks a flowing block.
- Fixed a crash at world load on the new build: the slimy chestplate's tank was registered under the wrong item id.

## 3.12.3

- First Early Access release on Sunrise Dev 2026-11-24 (`f8aa80e`).
