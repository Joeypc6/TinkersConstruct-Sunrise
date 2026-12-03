//! Stage 3: tool building. 3A: the materials and parts (`data`), the stations (`station`); 3B: the tools (`tool`);
//! 3C: the modifiers (`modifier`), their recipes and the modifier worktable (`modrecipe`), AOE, tool actions and area
//! attacks (`action`). The ranged tools and armor (3D) build on these.

pub(crate) mod action;
pub(crate) mod armor;
pub(crate) mod armor_mods;
pub(crate) mod armor_looks;
pub(crate) mod capacity;
pub(crate) mod chest;
pub(crate) mod combat;
pub(crate) mod data;
pub(crate) mod edible;
pub(crate) mod fluid_fx;
pub(crate) mod grid_recipes;
pub(crate) mod loot;
pub(crate) mod modifier;
pub(crate) mod modrecipe;
pub(crate) mod ranged;
pub(crate) mod side_inv;
pub(crate) mod station;
pub(crate) mod station_recipes;
pub(crate) mod station_ui;
pub(crate) mod tank;
pub(crate) mod tool;
pub(crate) mod tool_inventory;
pub(crate) mod transfer;

use crate::smeltery::util::*;
use mod_api::*;
use station::*;

/// The recipe kinds the clients need (the part builder's screen, the tooltips, the recipe viewer).
pub(crate) const SYNCED: [&str; 24] = [
    "tconstruct:material",
    "tconstruct:part_builder",
    "tconstruct:item_part_builder",
    "tconstruct:tool_building",
    "tconstruct:material_fluid",
    "tconstruct:table_casting_material",
    // The modifier recipes: the worktable's screen and the station's error text are computed on the client too.
    "tconstruct:modifier",
    "tconstruct:incremental_modifier",
    "tconstruct:multilevel_modifier",
    "tconstruct:multilevel_incremental_modifier",
    "tconstruct:swappable_modifier",
    "tconstruct:overslime_modifier",
    "tconstruct:modifier_repair",
    "tconstruct:remove_modifier",
    "tconstruct:extract_modifier",
    "tconstruct:modifier_sorting",
    "tconstruct:modifier_set_worktable",
    "tconstruct:toggle_interaction",
    "tconstruct:enchantment_converting",
    "tconstruct:modifier_salvage",
    // The severing recipes: the recipe viewer's severing category.
    "tconstruct:severing",
    "tconstruct:ageable_severing",
    // The part builder's recycling: its buttons name the patterns by their index in `station_recipes::Extra`.
    "tconstruct:part_builder_recycling",
    "tconstruct:part_builder_tool_recycling",
];

/// Java's block entity types: the crafting station's, the part builder's and the tinker station's (the anvils too).
const TYPES: [(&str, &[&str]); 4] = [
    ("tconstruct:crafting_station", &[CRAFTING_STATION]),
    ("tconstruct:part_builder", &[PART_BUILDER]),
    ("tconstruct:tinker_station", &[TINKER_STATION, TINKERS_ANVIL, SCORCHED_ANVIL]),
    ("tconstruct:modifier_worktable", &[MODIFIER_WORKTABLE]),
];

#[derive(Default)]
pub(crate) struct Tools;

pub(crate) fn register(r: &mut dyn Registrar) {
    combat::register(r);
    chest::register(r);
    tank::register(r);
    for (ty, blocks) in TYPES {
        let key = r.block_entity_type(ty).blocks(blocks).build();
        r.block_entity_part(&key, Tools).expect("the stations' block entity types are native");
    }
    for m in [CRAFTING_STATION, PART_BUILDER, TINKER_STATION, TINKERS_ANVIL, MODIFIER_WORKTABLE] {
        r.menu_part(m, Tools);
        if let Err(e) = r.register_menu_screen(m, std::sync::Arc::new(menu_screen)) {
            crate::smeltery::util::tlog(&format!("{m}: no screen ({e})"));
        }
    }
    let _ = modifier::EFFECT_KEYS.set(modifier::EFFECTS.iter().map(|e| (*e, r.effect_key(e))).collect());
    let t: &mod_api::serde_json::Value = &data::table().json;
    let tools = data::tool_item_ids(t);
    for item in tools.iter().map(String::as_str).chain(data::PARTS.iter().map(|(p, _)| *p)).chain([modrecipe::MODIFIER_CRYSTAL]) {
        let k = r.item_key(item);
        r.item_part(k, Tools);
    }
}

pub(crate) fn component_types(event: &mut ComponentTypesEvent<'_>) {
    for c in [tool::C_MATERIALS, tool::C_STATS, tool::C_MODIFIERS, modifier::C_UPGRADES, modifier::C_PERSISTENT, modifier::C_VOLATILE, modifier::C_MULTIPLIERS] {
        event.register(c.to_owned().into());
    }
}

/// Whether `stack` is a part of the material `want` (MaterialVariantId.matchesVariant), for material melting.
pub(crate) fn part_is(host: &dyn Host, stack: &ItemStack, want: &str) -> bool {
    let mats = data::materials(host);
    match (data::parse_material(want), data::part_material(&mats, stack)) {
        (Some(w), Some(have)) => data::matches_variant(&w, &have),
        _ => false,
    }
}

pub(crate) fn player_break_speed(host: HostSide, event: &mut PlayerBreakSpeedEvent) {
    match host {
        HostSide::Server(h) => tool::break_speed(&*h, event),
        HostSide::Client(h) => tool::break_speed(&*h, event),
    }
}

pub(crate) fn player_harvest_check(host: HostSide, event: &mut PlayerHarvestCheckEvent) {
    match host {
        HostSide::Server(h) => tool::harvest_check(&*h, event),
        HostSide::Client(h) => tool::harvest_check(&*h, event),
    }
}

/// A player breaks a block: a station's virtual result goes first; the tool wears, its modifiers act and its AOE
/// breaks the other blocks.
pub(crate) fn break_block(host: &mut dyn ServerHost, pos: Pos, state: BlockState) {
    ensure_ids(&*host);
    combat::before_break(&*host);
    if let Some(level) = here(&*host) {
        clear_result(host, level, pos);
    }
    action::block_broken(host, pos, state);
}

#[mod_api::sunrise_part]
impl BlockPart for Tools {
    fn use_without_item(&self, side: HostSide<'_>, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        // The station opens on the server; the client answers SUCCESS too, so it never predicts placing the held item.
        let host = match side {
            HostSide::Server(host) => host,
            HostSide::Client(_) => return Some(InteractionResult::Success),
        };
        let player = host.player(event.click.player)?;
        let level = player.level(&*host)?;
        let entity = host.block_entity(level, event.click.pos)?;
        // Every slot held before the menu opens (sunrise-org/sunrise#4463).
        let block = block_id(&*host, level, event.click.pos);
        pad_slots(host, entity, &block);
        match player.open_menu(host, entity) {
            Ok(true) => Some(InteractionResult::Success),
            _ => None,
        }
    }

    /// Mantle's InventoryBlock.use opens the station whatever the hand holds (a held item is not placed or used on it;
    /// sneaking with an item never reaches here).
    fn use_item_on(&self, side: HostSide<'_>, _event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        // Both sides alike, so the client goes on to `use_without_item` and doesn't place the held item.
        let _ = side;
        Some(InteractionResult::TryWithEmptyHand)
    }

    fn on_block_exploded(&self, host: &mut dyn ServerHost, event: &mut OnBlockExplodedEvent<'_>) {
        if let Some(level) = here(&*host) {
            clear_result(host, level, [event.pos.x, event.pos.y, event.pos.z]);
        }
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Tools {
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        crate::smeltery::util::pad_on_load(&mut event.subject);
    }

    fn block_entity(&self, _level: LevelSide, _event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }


    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let _t = crate::perf::t(crate::perf::BE_STATION);
        crate::tick_fields(event, settle_fields);
    }

    fn menu_quick_move(&self, event: &mut MenuQuickMoveEvent<'_>) -> Flow {
        // The entity's edits are kept only when the move is handled (an unhandled one's were dropped before too).
        let (container_slots, slot, stack) = (event.container_slots, event.slot, &mut *event.stack);
        crate::scoped_fields(&mut event.subject, false, |host, pos, e| {
            let flow = station::quick_move(host, pos, container_slots, slot, e, stack);
            (flow, matches!(flow, Flow::Cancel))
        })
        .unwrap_or(Flow::Continue)
    }
}

/// The stations' screens, made by the client for each opening of the block's menu (none without the block). The
/// crafting station's and part builder's side inventory hangs on the left (`side_inv`): the table's window is drawn,
/// clicked and hovered from `w` pixels in.
fn menu_screen(host: &dyn ClientHost, open: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let block = open.block?.to_owned();
    ensure_ids(host);
    let mut layout = station::screen(host, &block)?;
    let panel = side_inv::open_screen(host, open.menu, open.pos);
    side_inv::lay_out(open.menu, &mut layout, panel);
    let w = panel.map_or(0.0, |p| p.width);
    let (draw_block, tip_block) = (block.clone(), block.clone());
    Some(
        MenuScreen::new(layout)
            .with_draw(move |host, frame, draw| {
                if w > 0.0 {
                    side_inv::draw(host, draw, frame.origin);
                }
                station::draw(host, &draw_block, frame.data, draw, [frame.origin[0] + w, frame.origin[1]])
            })
            .with_click(move |_host, frame, _right| station::click(&block, frame.data, [frame.at[0] - w, frame.at[1]]))
            .with_tooltip(move |host, frame, _slot, lines| {
                crate::tooltip_lines(lines, |out| station::tooltip(host, &tip_block, frame.data, [frame.at[0] - w, frame.at[1]], out))
            }),
    )
}

#[mod_api::sunrise_part]
impl MenuPart for Tools {
    /// The station's button `id` (the part builder's patterns, the worktable's choices), on the server; a menu opened
    /// without the station's block has no buttons.
    fn menu_button(&self, event: &mut MenuButtonEvent<'_>) {
        let (Some(pos), id) = (event.context.pos, event.context.id) else { return };
        crate::scoped_fields(&mut event.subject, false, |host, _, e| (station::menu_button(host, pos, id, e), true));
    }

    /// Every id reaches `menu_button`, as every `clickMenuButton` reached the Java menus: each checks its own range.
    fn menu_button_valid(&self, _host: &dyn Host, event: &mut MenuButtonValidEvent<'_>) -> Flow {
        if event.block.is_some() { Flow::Cancel } else { Flow::Continue }
    }

    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        station::slot_rules(host, event);
    }

    /// JEI's "+" on a modifier recipe into the tinker station or an anvil (`transfer`).
    fn menu_transfer(&self, host: &mut dyn ServerHost, event: &mut MenuTransferEvent<'_>) -> Option<RecipeTransferResult> {
        ensure_ids(&*host);
        transfer::menu_transfer(host, event)
    }
}

#[mod_api::sunrise_part]
impl ItemPart for Tools {
    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_, '_>) {
        ensure_ids(host);
        crate::compat::push_lines(event.lines, |l| tool::tool_tooltip(host, event.stack, l));
        crate::compat::push_lines(event.lines, |l| tool::part_tooltip(host, event.stack, l));
        crate::compat::push_lines(event.lines, |l| modrecipe::crystal_tooltip(host, event.stack, l));
    }

    /// DurabilityDisplayModifierHook: a shield's or overslime's bar in its colour while it holds some.
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        if let Some(bar) = capacity::bar(host, event.stack) {
            *event.bar = Some(bar);
        }
    }

    fn use_duration(&self, host: &dyn Host, event: &mut UseDurationEvent<'_>) {
        ranged::use_duration(event);
        fluid_fx::use_duration(host, event);
        edible::use_duration(host, event);
    }

    fn use_animation(&self, host: &dyn Host, event: &mut UseAnimationEvent<'_>) {
        ranged::use_animation(event);
        fluid_fx::use_animation(host, event);
        edible::use_animation(host, event);
    }

    /// SlurpingModule.onUsingTick: a held tool drinking its tank.
    fn on_use_tick(&self, host: HostSide, event: &mut OnUseTickEvent<'_>) {
        if let HostSide::Server(h) = host {
            fluid_fx::use_tick(h, event);
            edible::use_tick(h, event);
        }
    }

    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        // EdibleModule.onToolUse: a player who can't eat doesn't start.
        let refused = match &host {
            HostSide::Server(h) => edible::use_item(&**h, h.player(event.player), event.stack),
            HostSide::Client(h) => edible::use_item(&**h, h.local_player(), event.stack),
        };
        if refused.is_some() {
            return refused;
        }
        match host {
            HostSide::Server(h) => {
                ensure_ids(&*h);
                // BucketModule.onToolUse: a fluid source on the look into the tool's tank.
                if let Some(player) = h.players().acting_player() {
                    let living = LivingRef::new(player.entity());
                    if let Some(out) = tank::bucket_pickup(h, living, event.hand, event.stack) {
                        let _ = living.set_hand_item(h, event.hand, Some(out));
                        return Some(InteractionResult::Success);
                    }
                }
                ranged::use_item(HostSide::Server(h), event)
            }
            client => ranged::use_item(client, event),
        }
    }

    fn release_using(&self, host: HostSide, event: &mut ReleaseUsingEvent<'_>) {
        match host {
            HostSide::Server(host) => {
                ensure_ids(&*host);
                ranged::release(host, event);
                ranged::sling_release(host, event);
            }
            HostSide::Client(host) => ranged::sling_client(host, event.stack, event.time_left),
        }
    }

    fn hurt_enemy(&self, host: &mut dyn ServerHost, event: &mut HurtEnemyEvent<'_>) {
        ensure_ids(&*host);
        if let Some(stack) = event.stack.project() {
            tool::hurt_enemy(host, &stack, event.entity);
        }
    }

    /// ModifiableItem.useOn: the right-click tool actions (strip, till, flatten...) and their AOE.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        // The server's, as the fork's was: a claimed use swung there.
        let HostSide::Server(host) = host else { return None };
        ensure_ids(&*host);
        // BucketModule.afterBlockUse: sneaking, the tank's fluid placed against the face.
        if let Some(player) = host.player(event.player) {
            let living = LivingRef::new(player.entity());
            if let Some(out) = tank::bucket_place(host, living, event.stack, event.pos, event.face) {
                let _ = living.set_hand_item(host, event.hand, Some(out));
                return Some(InteractionResult::SuccessServer);
            }
        }
        // SplashingModule.afterBlockUse: the tank's block effects on the block and the tool's area.
        if let Some(r) = fluid_fx::splash_block(host, event) {
            return Some(r);
        }
        action::use_on(host, event).then_some(InteractionResult::SuccessServer)
    }

    /// InventoryTickModifierHook every 20 ticks (overgrowth's overslime).
    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        let _t = crate::perf::t(crate::perf::INVENTORY);
        ensure_ids(&*host);
        let Some(player) = host.players().acting_player() else { return };
        // Only the worn helmet (slurping) acts every tick; the rest every 20th, before the stack is copied
        // (performance budget: a tool given unbuilt is built at most a second later).
        let every20 = player.entity().tick_count(&*host).unwrap_or(1) % 20 == 0;
        if event.slot != 103 && !every20 {
            return;
        }
        // The current stack, owned (the event lends it through its place since hook version 2).
        let Some(stack) = event.place.with_stack(host, |s| s.project()).flatten() else { return };
        // SlurpingModule.onInventoryTick: the worn helmet's drink (slot 103, the head).
        if event.slot == 103 {
            fluid_fx::helmet_tick(host, player, event.place, &stack);
        }
        // IModifiable.verifyTagAfterLoad: a tool given with its materials but no data is built from them.
        let mut fresh = None;
        // A tool without parts (the staffs) is built from no materials.
        let partless = || data::tooling(&*host).defs.get(sid(&stack)).is_some_and(|d| d.parts.is_empty());
        if !tool::tool_initialized(&stack) && (!tool::tool_materials(&stack).is_empty() || partless()) {
            let mut out = stack.clone();
            if tool::rebuild(&*host, &mut out) {
                fresh = Some(out);
            } else {
                static SEEN: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);
                let key = format!("{} {:?}", sid(&stack), tool::tool_materials(&stack));
                if SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key.clone()) {
                    crate::smeltery::util::tlog(&format!("{key} could not be built (slot {})", event.slot));
                }
            }
        }
        let out = match fresh {
            Some(out) => Some(out),
            None if event.slot < 0 || !every20 || !tool::tool_initialized(&stack) => return,
            None => modifier::inventory_tick(&*host, &stack),
        };
        if let Some(out) = out {
            let place = ItemPlace::PlayerSlot { player: player.uuid(), slot: event.slot };
            // The whole stack (a stack of shurikens is rebuilt at once: one alone can't go back in beside the rest).
            let (res, n) = (ItemResource::of(&stack), stack.count());
            let ok = host.transaction(|host, tx| {
                if place.extract(host, tx, &res, n) == Ok(n) && place.insert(host, tx, &ItemResource::of(&out), n) == Ok(n) {
                    return Ok(());
                }
                Err(())
            });
            if !tool::tool_initialized(&stack) {
                crate::smeltery::util::tlog(&format!("built {} x{n} in slot {}: {}", sid(&stack), event.slot, if ok.is_ok() { "ok" } else { "refused" }));
            }
        }
    }

    /// ModifiableItem.damageItem: a tool wears only through ToolDamageUtil (its own hooks): the game's own wear,
    /// which would destroy it at its max damage, is refused.
    fn damage_item(&self, _host: &mut dyn ServerHost, event: &mut DamageItemEvent<'_>) -> Flow {
        if tool::tool_initialized(event.stack) { Flow::Cancel } else { Flow::Continue }
    }
}

#[cfg(test)]
mod item_id_tests {
    use std::collections::HashSet;

    /// The items this mod declares: its item and block files, and its fluids' buckets.
    fn declared() -> HashSet<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/tconstruct/sunrise");
        let mut out = HashSet::new();
        for dir in ["item", "block"] {
            for e in std::fs::read_dir(root.join(dir)).expect("the mod's content folder") {
                let name = e.expect("an entry").file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".json") {
                    out.insert(format!("tconstruct:{id}"));
                }
            }
        }
        // A fluid with `"world": {"bucket": true}` declares its `<fluid>_bucket` item.
        for e in std::fs::read_dir(root.join("fluid")).expect("the mod's fluid folder") {
            let path = e.expect("an entry").path();
            let doc: mod_api::serde_json::Value = mod_api::serde_json::from_str(&std::fs::read_to_string(&path).expect("a fluid file")).expect("fluid json");
            if doc["world"]["bucket"].as_bool() == Some(true)
                && let Some(stem) = path.file_stem()
            {
                out.insert(format!("tconstruct:{}_bucket", stem.to_string_lossy()));
            }
        }
        out
    }

    /// Since Sunrise Dev ba1f24e an item key or item capability naming an unknown item stops the game at world load
    /// ("mod tconstruct requested unknown item tconstruct:slime_chestplate").
    #[test]
    fn every_registered_item_id_is_declared() {
        let known = declared();
        let mut asked: Vec<String> = super::data::tool_item_ids(&super::data::table().json);
        asked.extend(super::data::PARTS.iter().map(|(p, _)| (*p).to_owned()));
        asked.push(super::modrecipe::MODIFIER_CRYSTAL.to_owned());
        asked.extend(crate::fluids::table().buckets.values().cloned());
        asked.extend([crate::smeltery::MELTER, crate::smeltery::HEATER, crate::smeltery::ALLOYER, crate::smeltery::containers::COPPER_CAN].map(str::to_owned));
        asked.extend(crate::smeltery::TANKS.iter().map(|(b, _)| (*b).to_owned()));
        asked.extend(crate::smeltery::LANTERNS.iter().map(|b| (*b).to_owned()));
        let missing: Vec<&String> = asked.iter().filter(|id| !id.starts_with("minecraft:") && !known.contains(*id)).collect();
        assert!(missing.is_empty(), "registered but not declared: {missing:?}");
    }

    /// The `item_ids:` of every guide page, translations (`_<lang>/`) included (GuideME links an item's name to its
    /// page, and W opens it).
    fn guide_items(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).expect("the guide folder") {
            let path = e.expect("an entry").path();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if path.is_dir() {
                guide_items(&path, out);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
            if name.ends_with(".md")
                && let Some(rest) = text.strip_prefix("---\n")
                && let Some(end) = rest.find("\n---")
            {
                out.extend(rest[..end].lines().filter_map(|l| l.strip_prefix("- ")).map(|i| i.trim().to_owned()));
            }
        }
    }

    /// Tinkers' damage types in damage tags (vanilla's and its own) are optional entries: a required entry the world's
    /// registry lacks drops the WHOLE tag (sunrise `damage_source/resources.rs`), so with the types missing 17 vanilla
    /// tags such as `minecraft:is_fire` were dropped. An optional entry drops only itself.
    #[test]
    fn tinkers_damage_tag_entries_are_optional() {
        fn walk(dir: &std::path::Path, bad: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                if path.is_dir() {
                    walk(&path, bad);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let doc: mod_api::serde_json::Value = mod_api::serde_json::from_str(&text).expect("tag json");
                for v in doc["values"].as_array().into_iter().flatten() {
                    let required = match v {
                        mod_api::serde_json::Value::String(id) => id.starts_with("tconstruct:"),
                        _ => v["id"].as_str().is_some_and(|id| id.starts_with("tconstruct:")) && v["required"].as_bool() != Some(false),
                    };
                    if required {
                        bad.push(format!("{}: {v}", path.display()));
                    }
                }
            }
        }
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let mut bad = Vec::new();
        for ns in std::fs::read_dir(&data).expect("the data folder").flatten() {
            walk(&ns.path().join("tags/damage_type"), &mut bad);
        }
        assert!(bad.is_empty(), "required Tinkers damage type entries: {bad:?}");
    }

    fn json_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                json_files(&path, out);
            } else if path.extension().is_some_and(|x| x == "json") {
                out.push(path);
            }
        }
    }

    /// A required tag member the game lacks drops the whole tag, vanilla's included (`minecraft:arrows` lost its
    /// behaviour while `tconstruct:arrow` wasn't ported). Every Tinkers entity type, menu and creative tab a tag names
    /// is one this mod registers, or optional.
    #[test]
    fn tag_members_are_registered_or_optional() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let own = |dir: &str| -> HashSet<String> {
            std::fs::read_dir(root.join("tconstruct/sunrise").join(dir))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(|n| format!("tconstruct:{n}")))
                .collect()
        };
        let mut bad = Vec::new();
        for (kind, known) in [("entity_type", own("entity_type")), ("menu", own("menu")), ("creative_mode_tab", own("creative_tab"))] {
            let mut files = Vec::new();
            for ns in std::fs::read_dir(&root).expect("data").flatten() {
                json_files(&ns.path().join("tags").join(kind), &mut files);
            }
            for f in files {
                let doc: mod_api::serde_json::Value = mod_api::serde_json::from_str(&std::fs::read_to_string(&f).expect("tag")).expect("tag json");
                for v in doc["values"].as_array().into_iter().flatten() {
                    if let Some(id) = v.as_str()
                        && id.starts_with("tconstruct:")
                        && !known.contains(id)
                    {
                        bad.push(format!("{}: {id}", f.display()));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "required tag members the mod doesn't register: {bad:?}");
    }

    /// 26.3's data formats where 1.20.1's differ: each of these stopped the shared game at world load or dropped
    /// data (2026-11-26). Trim materials are `description` + `palette_id` (its palette at
    /// `textures/palettes/<path>.png`); advancements have no Forge `advancements` wrapper and their predicate fields
    /// are one object; functions live in `function/`; structure spawns give `count`; atlases name 26.3's trim palettes.
    #[test]
    fn data_uses_26_3_formats() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |p: &std::path::Path| -> mod_api::serde_json::Value { mod_api::serde_json::from_str(&std::fs::read_to_string(p).expect("file")).expect("json") };
        let mut bad = Vec::new();
        let mut files = Vec::new();
        json_files(&root.join("data/tconstruct/trim_material"), &mut files);
        assert!(!files.is_empty(), "no trim materials");
        for f in &files {
            let d = read(f);
            let keys: Vec<&String> = d.as_object().map(|o| o.keys().collect()).unwrap_or_default();
            if keys.iter().any(|k| *k != "description" && *k != "palette_id") {
                bad.push(format!("{}: keys {keys:?}", f.display()));
            }
            let palette = d["palette_id"].as_str().unwrap_or_default();
            let (ns, path) = palette.split_once(':').unwrap_or(("", ""));
            if !root.join(format!("assets/{ns}/textures/palettes/{path}.png")).exists() {
                bad.push(format!("{}: no palette {palette}", f.display()));
            }
        }
        let mut adv = Vec::new();
        for ns in std::fs::read_dir(root.join("data")).expect("data").flatten() {
            json_files(&ns.path().join("advancement"), &mut adv);
            if ns.path().join("functions").exists() {
                bad.push(format!("{}: functions/ is function/ since 1.21", ns.path().display()));
            }
        }
        for f in &adv {
            let d = read(f);
            if d.get("advancements").is_some() {
                bad.push(format!("{}: Forge conditional wrapper", f.display()));
            }
            for c in d["criteria"].as_object().into_iter().flat_map(|o| o.values()) {
                for (k, v) in c["conditions"].as_object().into_iter().flatten() {
                    if v.as_array().is_some_and(|a| a.iter().any(|x| x.get("type").is_some() || x.get("condition").is_some())) {
                        bad.push(format!("{}: criteria {k} is a list of conditions", f.display()));
                    }
                }
            }
        }
        let mut structures = Vec::new();
        json_files(&root.join("data/tconstruct/worldgen/structure"), &mut structures);
        for f in &structures {
            if std::fs::read_to_string(f).unwrap_or_default().contains("\"minCount\"") {
                bad.push(format!("{}: spawn minCount/maxCount (26.3: count)", f.display()));
            }
        }
        if root.join("assets/minecraft/atlases/armor_trims.json").exists() {
            bad.push("atlases/armor_trims.json: no such atlas in 26.3".into());
        }
        for a in ["blocks", "items"] {
            let text = std::fs::read_to_string(root.join(format!("assets/minecraft/atlases/{a}.json"))).unwrap_or_default();
            if text.contains("color_palettes") {
                bad.push(format!("atlases/{a}.json: 1.20 trim palette ids"));
            }
        }
        assert!(bad.is_empty(), "pre-26.3 data: {bad:?}");
    }

    /// Ids 1.20.1 had and 26.3 renamed or removed. The game refuses a whole world load over one vanilla recipe naming
    /// an unknown item (the shared game, 2026-11-26: `minecraft:chain` in the hanging sign recipes).
    #[test]
    fn data_names_no_pre_26_ids() {
        const GONE: [&str; 5] = [
            "\"minecraft:chain\"",              // minecraft:iron_chain
            "\"minecraft:scute\"",              // minecraft:turtle_scute
            "\"minecraft:convertable_to_mud\"", // minecraft:convertible_to_mud
            "\"minecraft:music_discs\"",        // tconstruct:music_discs
            "\"minecraft:trim_templates\"",     // tconstruct:trim_templates
        ];
        let mut files = Vec::new();
        json_files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"), &mut files);
        let bad: Vec<String> = files
            .iter()
            .flat_map(|f| {
                let text = std::fs::read_to_string(f).unwrap_or_default();
                GONE.iter().filter(|g| text.contains(**g)).map(|g| format!("{}: {g}", f.display())).collect::<Vec<_>>()
            })
            .collect();
        assert!(bad.is_empty(), "ids 26.3 doesn't have: {bad:?}");
    }

    /// Every item a `minecraft:*` recipe names (the engine reads these) is a 26.3 item or this mod's. Needs vanilla's
    /// item list from `prepare` (`SUNRISE_VANILLA_ITEMS`, default the shared export); skipped without it.
    #[test]
    fn vanilla_recipes_name_known_items() {
        let list = std::env::var("SUNRISE_VANILLA_ITEMS").unwrap_or_else(|_| "Z:/AE2Converter-build/shared-res/26.3/items.json".into());
        let Ok(text) = std::fs::read_to_string(&list) else {
            eprintln!("skipped: no {list}");
            return;
        };
        let vanilla: mod_api::serde_json::Map<String, mod_api::serde_json::Value> = mod_api::serde_json::from_str(&text).expect("items.json");
        let mut known = declared();
        known.extend(vanilla.keys().cloned());
        known.extend(super::data::tool_item_ids(&super::data::table().json));
        known.extend(super::data::PARTS.iter().map(|(p, _)| (*p).to_owned()));
        fn walk(v: &mod_api::serde_json::Value, key: &str, out: &mut Vec<String>) {
            match v {
                mod_api::serde_json::Value::Object(m) => {
                    for (k, x) in m {
                        // Component values (`tconstruct:materials`) are not items.
                        if k != "components" {
                            walk(x, k, out);
                        }
                    }
                }
                mod_api::serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, key, out)),
                mod_api::serde_json::Value::String(s) if !["type", "group", "category"].contains(&key) && s.contains(':') && !s.starts_with('#') => out.push(s.clone()),
                _ => {}
            }
        }
        let mut files = Vec::new();
        for ns in std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data")).expect("data").flatten() {
            json_files(&ns.path().join("recipe"), &mut files);
        }
        let mut bad = Vec::new();
        for f in files {
            let doc: mod_api::serde_json::Value = mod_api::serde_json::from_str(&std::fs::read_to_string(&f).expect("recipe")).expect("recipe json");
            if !doc["type"].as_str().is_some_and(|t| t.starts_with("minecraft:")) {
                continue;
            }
            let mut ids = Vec::new();
            walk(&doc, "", &mut ids);
            bad.extend(ids.into_iter().filter(|i| !known.contains(i)).map(|i| format!("{}: {i}", f.display())));
        }
        assert!(bad.is_empty(), "vanilla recipes name unknown items: {bad:?}");
    }

    /// Every item has a guide page, as AE2's do, and every page names only real items.
    #[test]
    fn every_item_has_a_guide_page() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut pages = Vec::new();
        guide_items(&root.join("assets/tconstruct/ae2guide"), &mut pages);
        let covered: HashSet<&String> = pages.iter().collect();
        let known = declared();
        let unknown: Vec<&String> = pages.iter().filter(|i| i.starts_with("tconstruct:") && !known.contains(*i)).collect();
        assert!(unknown.is_empty(), "guide pages name unknown items: {unknown:?}");
        // Blocks without an item: `"item": false` (potted plants) and the wall forms of heads and signs.
        let blocks = root.join("data/tconstruct/sunrise/block");
        let itemless = |id: &str| {
            let file = blocks.join(format!("{}.json", id.trim_start_matches("tconstruct:")));
            std::fs::read_to_string(file).ok().and_then(|t| mod_api::serde_json::from_str::<mod_api::serde_json::Value>(&t).ok()).is_some_and(|b| {
                b["item"].as_bool() == Some(false) || b["template"].as_str().is_some_and(|t| t.contains("_wall_"))
            })
        };
        let mut missing: Vec<&String> = known.iter().filter(|i| !covered.contains(i) && !itemless(i)).collect();
        missing.sort();
        assert!(missing.is_empty(), "items without a guide page: {missing:?}");
    }
}
