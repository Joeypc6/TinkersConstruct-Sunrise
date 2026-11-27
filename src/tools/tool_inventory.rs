//! Tool inventories (ToolInventoryCapability, InventoryModule, ToolContainerMenu and ToolContainerScreen): the
//! modifiers whose tools hold items and the ones that use the tool as a crafting table.
//!
//! - **Storage** is Java's: each `tconstruct:inventory` / `quiver_inventory` module keeps a list of item compounds,
//!   each with its `Slot`, in the tool's persistent data under its `key` (the modifier's id by default). The slots of
//!   a module are `slots` at the modifier's level (LevelingInt.computeForLevel), its stack limit `limit` (64 by
//!   default), its filter `filter` (Mantle's item predicate). The tool's slot `n` counts through the modifiers in
//!   reverse (ReversedListIterator), each modifier's modules in order. Smelting adds two modules: its input (`fire`
//!   pattern) and `<id>_output` (nothing goes in). Items that can't fit in containers (`#tconstruct:inventory_blacklist`,
//!   bundles, shulker boxes) and items with their own inventory never go in.
//! - **The menu** is a blockless mod menu with menu-owned slots (`tconstruct:tool_container`, `_workbench` with a 2x2
//!   grid, `_crafting` with a 3x3 grid): Java's slots and layout, `textures/gui/tool_inventory.png`, the tool's slot in
//!   the player's inventory locked and framed, empty slots showing their pattern, the off hand shown with the shield
//!   strap. The server owns everything: the menu's slots are a copy that each click writes straight back to the tool
//!   (`menu_slot_changed`, inside the click's transaction), the tool is checked to still be where it was before each
//!   click and every tick (else the menu closes), and the copy is dropped at close, so nothing is duplicated and a
//!   disconnect loses nothing. The crafting grid's items are recorded on the tool while the menu is open and handed
//!   back at close (or put back in the grid next time, when the player was already gone).
//! - **Opening** is Java's: the tool's use (InventoryMenuModule, by the sneak key), a right click on the tool in the
//!   inventory (InventorySlotMenuModule), the helmet and leggings interaction keys (Z and I) for worn armor and the
//!   empty-hand use for the chestplate, a left click for the bows' quivers.
//! - **Modifiers:** tool belt (hotbar swap), shield strap (off hand rotation), sleeves (selection), bulk and trick
//!   quivers (bow and crossbow ammo, `ranged.rs`), smelting (items cook on hits and harvests).

use super::modifier as md;
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::serde_json::Value;
use mod_api::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) const MENU_PLAIN: &str = "tconstruct:tool_container";
pub(crate) const MENU_WORKBENCH: &str = "tconstruct:tool_container_workbench";
pub(crate) const MENU_CRAFTING: &str = "tconstruct:tool_container_crafting";
const MENUS: [&str; 3] = [MENU_PLAIN, MENU_WORKBENCH, MENU_CRAFTING];
/// The tool slots each menu type declares (six rows); a tool with fewer hides the rest.
pub(crate) const MAX_SLOTS: usize = 54;

const FLAG_OFFHAND: &str = "tconstruct:inventory_show_offhand";
const FLAG_CRAFTING: &str = "tconstruct:crafting_table";
const FLAG_INV_CRAFTING: &str = "tconstruct:inventory_crafting";
/// Sunrise only: the crafting grid's items while the tool's menu is open (Java's grid is transient and goes back to
/// the player at close; here it is also on the tool, so a player gone before the close loses nothing).
const GRID_RECORD: &str = "tconstruct:sunrise_crafting_grid";
const SLEEVES_SELECTED: &str = "tconstruct:sleeves_selected";
const TRICK_SELECTED: &str = "tconstruct:trick_quiver_selected";
const QUIVER_LAST: &str = "tconstruct:quiver_last_selected";
const TIME_KEY: &str = "tic_remaining_time";
const TEXTURE: &str = "tconstruct:gui/tool_inventory";
const EQUIP_SOUND: &str = "minecraft:item.armor.equip_generic";

// ---- The modules (InventoryModule and the hooks of the inventory modifiers), from the modifier table

/// Mantle's TooltipKey: the key held with an interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TipKey {
    Normal,
    Shift,
    Control,
    Alt,
    /// TooltipKey.UNKNOWN: `"on_key": "any"`.
    Any,
}

impl TipKey {
    fn parse(s: &str) -> TipKey {
        match s {
            "normal" => TipKey::Normal,
            "shift" => TipKey::Shift,
            "control" => TipKey::Control,
            "alt" => TipKey::Alt,
            _ => TipKey::Any,
        }
    }

    pub(crate) fn byte(self) -> u8 {
        match self {
            TipKey::Normal => 0,
            TipKey::Shift => 1,
            TipKey::Control => 2,
            TipKey::Alt => 3,
            TipKey::Any => 4,
        }
    }

    pub(crate) fn from_byte(b: u8) -> Option<TipKey> {
        Some(match b {
            0 => TipKey::Normal,
            1 => TipKey::Shift,
            2 => TipKey::Control,
            3 => TipKey::Alt,
            _ => return None,
        })
    }

    /// InventoryMenuModule's check: `any`, or the key pressed.
    fn accepts(self, pressed: TipKey) -> bool {
        self == TipKey::Any || self == pressed
    }
}

/// Mantle's item predicate, as the inventory modules use it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Filter {
    Any,
    Nothing,
    Tag(String),
    Items(Vec<String>),
    Not(Box<Filter>),
    And(Vec<Filter>),
    Or(Vec<Filter>),
}

impl Filter {
    pub(crate) fn parse(v: &Value) -> Filter {
        match v {
            Value::Null => Filter::Any,
            Value::String(s) => match s.as_str() {
                "mantle:always" | "mantle:any" => Filter::Any,
                "mantle:never" | "mantle:none" => Filter::Nothing,
                // `tconstruct:map` (minimap): the map items.
                "tconstruct:map" => Filter::Items(vec!["minecraft:map".into(), "minecraft:filled_map".into()]),
                _ => Filter::Any,
            },
            Value::Object(o) => match o.get("type").and_then(Value::as_str).unwrap_or("") {
                "mantle:tag" => Filter::Tag(o.get("tag").and_then(Value::as_str).unwrap_or("").to_owned()),
                "mantle:set" | "mantle:items" => Filter::Items(o.get("items").and_then(Value::as_array).map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect()).unwrap_or_default()),
                "mantle:single" | "mantle:item" => Filter::Items(o.get("item").and_then(Value::as_str).map(|i| vec![i.to_owned()]).unwrap_or_default()),
                "mantle:inverted" => {
                    let mut inner = o.clone();
                    let t = o.get("inverted_type").cloned().unwrap_or(Value::Null);
                    inner.insert("type".into(), t);
                    Filter::Not(Box::new(Filter::parse(&Value::Object(inner))))
                }
                "mantle:and" => Filter::And(o.get("predicates").and_then(Value::as_array).map(|a| a.iter().map(Filter::parse).collect()).unwrap_or_default()),
                "mantle:or" => Filter::Or(o.get("predicates").and_then(Value::as_array).map(|a| a.iter().map(Filter::parse).collect()).unwrap_or_default()),
                "mantle:always" | "mantle:any" => Filter::Any,
                "mantle:never" | "mantle:none" => Filter::Nothing,
                _ => Filter::Any,
            },
            _ => Filter::Any,
        }
    }

    /// Whether `item` passes; `has` answers an item tag.
    pub(crate) fn test(&self, item: &str, has: &dyn Fn(&str, &str) -> bool) -> bool {
        match self {
            Filter::Any => true,
            Filter::Nothing => false,
            Filter::Tag(t) => has(t, item),
            Filter::Items(l) => l.iter().any(|i| i == item),
            Filter::Not(f) => !f.test(item, has),
            Filter::And(l) => l.iter().all(|f| f.test(item, has)),
            Filter::Or(l) => l.iter().any(|f| f.test(item, has)),
        }
    }

    #[cfg(test)]
    fn tags(&self, out: &mut Vec<String>) {
        match self {
            Filter::Tag(t) => out.push(t.clone()),
            Filter::Not(f) => f.tags(out),
            Filter::And(l) | Filter::Or(l) => l.iter().for_each(|f| f.tags(out)),
            _ => {}
        }
    }
}

/// One InventoryModule (or QuiverInventoryModule): its storage key, slots, stack limit, filter and empty-slot pattern.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InvModule {
    pub key: String,
    pub flat: i32,
    pub each: i32,
    pub limit_flat: i32,
    pub limit_each: i32,
    pub filter: Filter,
    pub pattern: Option<String>,
    pub quiver: bool,
}

impl InvModule {
    /// InventoryModule.getSlots: `max(0, slots.computeForLevel(level))`.
    pub(crate) fn slots(&self, level: f32) -> usize {
        if level <= 0.0 {
            return 0;
        }
        (self.flat as f32 + self.each as f32 * level).max(0.0) as usize
    }

    /// InventoryModule.getSlotLimit: `limit.compute(level)`.
    pub(crate) fn limit(&self, level: f32) -> i32 {
        (self.limit_flat as f32 + self.limit_each as f32 * level) as i32
    }
}

/// A GeneralInteractionModifierHook of an inventory modifier, in module order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum General {
    Menu(TipKey),
    Sleeves,
    Trick,
}

/// A KeybindInteractModifierHook (armor keys) of an inventory modifier, in module order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Armor {
    Menu(TipKey),
    ToolBelt(Vec<TipKey>),
    ShieldStrap(Vec<TipKey>),
}

/// What one modifier's modules give the tool's inventory.
#[allow(dead_code)]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InvModifier {
    pub inv: Vec<InvModule>,
    pub general: Vec<General>,
    pub armor: Vec<Armor>,
    /// InventorySlotMenuModule: a right click on the tool in the inventory opens it.
    pub slot_menu: bool,
    /// BulkQuiverModule's `check_standard_arrows`.
    pub bulk_quiver: Option<bool>,
    pub trick_quiver: bool,
    pub sleeves: bool,
    /// SmeltingModule: the recipe type and the power multiplier.
    pub smelting: Option<(String, f32)>,
}

fn leveling(v: &Value, default_flat: i32) -> (i32, i32) {
    match v {
        Value::Null => (default_flat, 0),
        Value::Number(n) => (n.as_i64().unwrap_or(0) as i32, 0),
        o => (o["flat"].as_i64().unwrap_or(0) as i32, o["each_level"].as_i64().unwrap_or(0) as i32),
    }
}

fn keys_of(v: &Value) -> Vec<TipKey> {
    match v {
        Value::String(s) => vec![TipKey::parse(s)],
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(TipKey::parse).collect(),
        _ => Vec::new(),
    }
}

fn inv_module(id: &str, m: &Value, quiver: bool) -> InvModule {
    let (flat, each) = leveling(&m["slots"], 0);
    let (limit_flat, limit_each) = leveling(&m["limit"], 64);
    InvModule {
        key: m["key"].as_str().map_or_else(|| id.to_owned(), md::pattern_tc),
        flat,
        each,
        limit_flat,
        limit_each,
        // QuiverInventoryModule passes ItemPredicate.ANY and checks the ammo itself.
        filter: if quiver { Filter::Any } else { Filter::parse(&m["filter"]) },
        pattern: m["pattern"].as_str().map(md::pattern_tc),
        quiver,
    }
}

/// The inventory parts of modifier `id`'s modules (`None` when it has none).
pub(crate) fn parse_modifier(id: &str, doc: &Value) -> Option<InvModifier> {
    let mut out = InvModifier::default();
    for m in doc["modules"].as_array().into_iter().flatten() {
        let kind = m["type"].as_str().unwrap_or("").trim_start_matches("tconstruct:");
        match kind {
            "inventory" => out.inv.push(inv_module(id, m, false)),
            "quiver_inventory" => out.inv.push(inv_module(id, m, true)),
            "inventory_menu" => {
                let k = TipKey::parse(m["on_key"].as_str().unwrap_or("any"));
                out.general.push(General::Menu(k));
                out.armor.push(Armor::Menu(k));
            }
            "inventory_slot_menu" => out.slot_menu = true,
            "tool_belt" => out.armor.push(Armor::ToolBelt(keys_of(&m["on_key"]))),
            "shield_strap" => out.armor.push(Armor::ShieldStrap(keys_of(&m["on_key"]))),
            "sleeves" => {
                out.sleeves = true;
                out.general.push(General::Sleeves);
            }
            "bulk_quiver" => out.bulk_quiver = Some(m["check_standard_arrows"].as_bool().unwrap_or(true)),
            "trick_quiver" => {
                out.trick_quiver = true;
                out.general.push(General::Trick);
            }
            "smelting" => {
                // SmeltingModule: its input module (the modifier's own key) and `<key>_output`, nothing going in.
                let mut input = inv_module(id, m, false);
                input.pattern = Some(m["pattern"].as_str().map_or_else(|| "tconstruct:fire".to_owned(), md::pattern_tc));
                let mut output = input.clone();
                output.key = m["output_key"].as_str().map_or_else(|| format!("{}_output", input.key), md::pattern_tc);
                output.filter = Filter::Nothing;
                output.pattern = Some(m["output_pattern"].as_str().map_or_else(|| "tconstruct:result".to_owned(), md::pattern_tc));
                out.smelting = Some((md::pattern_mc(m["recipe_type"].as_str().unwrap_or("minecraft:smelting")), m["multiplier"].as_f64().unwrap_or(1.0) as f32));
                out.inv.push(input);
                out.inv.push(output);
            }
            _ => {}
        }
    }
    (out != InvModifier::default()).then_some(out)
}

/// Every inventory modifier of the jar's data, by id (redirects followed by the registry at use).
pub(crate) fn table() -> &'static HashMap<String, InvModifier> {
    static T: OnceLock<HashMap<String, InvModifier>> = OnceLock::new();
    T.get_or_init(|| {
        let mut out = HashMap::new();
        for (id, doc) in super::data::table().json["modifiers"].as_object().into_iter().flatten() {
            if let Some(m) = parse_modifier(id, doc) {
                out.insert(id.clone(), m);
            }
        }
        out
    })
}

fn modifier_of(id: &str) -> Option<&'static InvModifier> {
    let t = table();
    t.get(id).or_else(|| md::cached().map(|(r, _)| r.resolve(id)).and_then(|r| t.get(&r)))
}

// ---- The layout: the tool's slots through its modifiers (ToolInventoryCapability)

/// One module's run of the tool's slots.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub modifier: String,
    pub level: i32,
    pub module: InvModule,
    pub start: usize,
    pub count: usize,
}

/// The tool's slots: the modifiers in reverse (ReversedListIterator), each modifier's modules in order.
pub(crate) fn layout_with(mods: &[(String, i32)], lookup: &dyn Fn(&str) -> Option<InvModifier>) -> Vec<Section> {
    let mut out = Vec::new();
    let mut start = 0;
    for (id, level) in mods.iter().rev() {
        let Some(m) = lookup(id) else { continue };
        for module in &m.inv {
            let count = module.slots(*level as f32);
            if count == 0 {
                continue;
            }
            out.push(Section { modifier: id.clone(), level: *level, module: module.clone(), start, count });
            start += count;
        }
    }
    out
}

/// The tool's inventory layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    pub sections: Vec<Section>,
    pub total: usize,
}

impl Layout {
    pub(crate) fn from_mods(mods: &[(String, i32)], lookup: &dyn Fn(&str) -> Option<InvModifier>) -> Layout {
        let sections = layout_with(mods, lookup);
        let total = sections.iter().map(|s| s.count).sum();
        Layout { sections, total }
    }

    pub(crate) fn of(stack: &ItemStack) -> Layout {
        if !tool_initialized(stack) {
            return Layout::default();
        }
        Layout::from_mods(&tool_modifiers(stack), &|id| modifier_of(id).cloned())
    }

    /// The section holding slot `n` and the slot's index in it.
    pub(crate) fn at(&self, n: usize) -> Option<(&Section, usize)> {
        self.sections.iter().find(|s| n >= s.start && n < s.start + s.count).map(|s| (s, n - s.start))
    }

    fn section_of(&self, modifier: &str, key: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.modifier == modifier && s.module.key == key)
    }
}

// ---- Storage (InventoryModule.getStack / setStack on the persistent data)

fn list(p: &Compound, key: &str) -> Vec<Compound> {
    match p.get(&js(key)) {
        Some(Tag::List(l)) => l.iter().filter_map(|t| if let Tag::Compound(c) = t { Some(c.clone()) } else { None }).collect(),
        _ => Vec::new(),
    }
}

/// InventoryModule.getStack's compound: the entry for `slot` when `slot < count`.
pub(crate) fn raw_get(p: &Compound, key: &str, slot: usize, count: usize) -> Option<Compound> {
    if slot >= count {
        return None;
    }
    list(p, key).into_iter().find(|c| gi(c, "Slot", -1) == slot as i32)
}

/// InventoryModule.setStack on compounds: replaces or removes the entry for `slot`, else inserts it before the first
/// entry of a later slot (the list kept in slot order).
pub(crate) fn raw_set(p: &mut Compound, key: &str, slot: usize, count: usize, item: Option<Compound>) {
    if slot >= count {
        return;
    }
    let had = p.contains_key(&js(key));
    let mut l = list(p, key);
    if !had && item.is_none() {
        return;
    }
    let mut insert_at = 0;
    let mut done = false;
    for i in 0..l.len() {
        let s = gi(&l[i], "Slot", -1);
        if s == slot as i32 {
            match &item {
                None => {
                    l.remove(i);
                }
                Some(c) => {
                    let mut c = c.clone();
                    si(&mut c, "Slot", slot as i32);
                    l[i] = c;
                }
            }
            done = true;
            break;
        }
        if s < slot as i32 {
            insert_at = i + 1;
        }
    }
    if !done && let Some(c) = item {
        let mut c = c;
        si(&mut c, "Slot", slot as i32);
        if insert_at > l.len() {
            l.push(c);
        } else {
            l.insert(insert_at, c);
        }
    }
    p.insert(js(key), Tag::List(l.into_iter().map(Tag::Compound).collect()));
}

fn encode(host: &dyn Host, stack: &ItemStack) -> Option<Compound> {
    stack.to_nbt(host)
}

fn decode(host: &dyn Host, c: &Compound) -> Option<ItemStack> {
    ItemStack::from_nbt(host, c)
}

/// The stack in the tool's slot `n`.
pub(crate) fn get(host: &dyn Host, tool: &ItemStack, layout: &Layout, n: usize) -> Option<ItemStack> {
    let (s, i) = layout.at(n)?;
    decode(host, &raw_get(&md::persistent_compound(tool), &s.module.key, i, s.count)?)
}

/// Every slot of the tool, in order.
pub(crate) fn contents(host: &dyn Host, tool: &ItemStack, layout: &Layout) -> Vec<Option<ItemStack>> {
    let p = md::persistent_compound(tool);
    (0..layout.total)
        .map(|n| {
            let (s, i) = layout.at(n)?;
            decode(host, &raw_get(&p, &s.module.key, i, s.count)?)
        })
        .collect()
}

/// Puts `stack` in the tool's slot `n` (None empties it).
pub(crate) fn set(host: &dyn Host, tool: &mut ItemStack, layout: &Layout, n: usize, stack: Option<&ItemStack>) {
    let Some((s, i)) = layout.at(n) else { return };
    let mut p = md::persistent_compound(tool);
    let item = stack.and_then(|st| encode(host, st));
    raw_set(&mut p, &s.module.key, i, s.count, item);
    md::set_persistent(tool, &s.module.key, p.get(&js(&s.module.key)).cloned());
}

/// ToolInventoryCapability.isBlacklisted: items that can't go in containers (bundles, shulker boxes, the
/// `#tconstruct:inventory_blacklist` tag) and items with an inventory of their own.
pub(crate) fn blacklisted(host: &dyn Host, stack: &ItemStack) -> bool {
    let id = sid(stack);
    if crate::smeltery::casting_recipes::tag_items(host, "tconstruct:inventory_blacklist").contains(id) || crate::smeltery::casting_recipes::tag_items(host, "minecraft:shulker_boxes").contains(id) {
        return true;
    }
    if component(stack, "minecraft:container").is_some() || component(stack, "minecraft:bundle_contents").is_some() {
        return true;
    }
    Layout::of(stack).total > 0
}

fn tag_has(host: &dyn Host) -> impl Fn(&str, &str) -> bool + '_ {
    move |t: &str, item: &str| crate::smeltery::casting_recipes::tag_items(host, md::pattern_mc(t).trim_start_matches('#')).contains(item)
}

/// ToolInventoryCapability.isItemValid for slot `n` (the blacklist, then the module's filter or quiver rule).
pub(crate) fn valid(host: &dyn Host, tool: &ItemStack, layout: &Layout, n: usize, stack: &ItemStack) -> bool {
    let Some((s, _)) = layout.at(n) else { return false };
    if blacklisted(host, stack) {
        return false;
    }
    if s.module.quiver {
        return quiver_accepts(host, tool, stack);
    }
    s.module.filter.test(sid(stack), &tag_has(host))
}

/// QuiverInventoryModule.isItemValid: arrows; firework rockets on crossbows; ballista ammo on a ballista.
fn quiver_accepts(host: &dyn Host, tool: &ItemStack, stack: &ItemStack) -> bool {
    let id = sid(stack);
    let tags = |t: &str| crate::smeltery::casting_recipes::tag_items(host, t);
    if tags("minecraft:arrows").contains(id) {
        return true;
    }
    if id == "minecraft:firework_rocket" && tags("tconstruct:modifiable/ranged/crossbows").contains(sid(tool)) {
        return true;
    }
    tags("tconstruct:ballista_ammo").contains(id) && md::modifier_level(tool, "tconstruct:ballista") > 0
}

/// The most slot `n` holds of `stack`: the module's limit, at most the item's own.
pub(crate) fn limit(host: &dyn Host, layout: &Layout, n: usize, stack: &ItemStack) -> u32 {
    let Some((s, _)) = layout.at(n) else { return 0 };
    (s.module.limit(s.level as f32).max(0) as u32).min(max_stack(host, stack))
}

fn same_stack(a: &ItemStack, b: &ItemStack) -> bool {
    a.same_item(b) && a.same_components(b)
}

// ---- ITEM_ITEMS (ToolInventoryCapability as an IItemHandler)

/// The tool's inventory as an item handler, for hoppers and other mods' machines.
pub(crate) struct ToolItems {
    place: ItemPlace,
}

impl ToolItems {
    fn tool(&self, host: &mut dyn ServerHost) -> Option<(ItemStack, Layout)> {
        let s = self.place.stack(host)?;
        let l = Layout::of(&s);
        (s.count() == 1).then_some((s, l))
    }

    fn write(&self, host: &mut dyn ServerHost, tx: &TransactionContext, old: &ItemStack, new: &ItemStack) -> bool {
        if old == new {
            return true;
        }
        self.place.edit(host, tx, |ed| ed.copy_component_from(new, md::C_PERSISTENT)).is_ok()
    }
}

impl ResourceHandler<ItemResource> for ToolItems {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.tool(host).map_or(0, |(_, l)| l.total)
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        let (t, l) = self.tool(host)?;
        get(&*host, &t, &l, index).map(|s| ItemResource::of(&s))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        self.tool(host).and_then(|(t, l)| get(&*host, &t, &l, index)).map_or(0, |s| s.count())
    }
    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&ItemResource>) -> u32 {
        let Some((_, l)) = self.tool(host) else { return 0 };
        match resource {
            Some(r) => limit(&*host, &l, index, r.as_stack()),
            None => l.at(index).map_or(0, |(s, _)| s.module.limit(s.level as f32).max(0) as u32),
        }
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let Some((t, l)) = self.tool(host) else { return false };
        valid(&*host, &t, &l, index, resource.as_stack())
    }
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        Ok((|| {
            let (t, l) = self.tool(host)?;
            if amount == 0 || !valid(&*host, &t, &l, index, resource.as_stack()) {
                return Some(0);
            }
            let cap = limit(&*host, &l, index, resource.as_stack());
            let have = get(&*host, &t, &l, index);
            let n = match &have {
                Some(h) if !same_stack(h, resource.as_stack()) => return Some(0),
                Some(h) => cap.saturating_sub(h.count()).min(amount),
                None => cap.min(amount),
            };
            if n == 0 {
                return Some(0);
            }
            let put = resource.to_stack(have.as_ref().map_or(0, ItemStack::count) + n)?;
            let mut out = t.clone();
            set(&*host, &mut out, &l, index, Some(&put));
            self.write(host, tx, &t, &out).then_some(n)
        })()
        .unwrap_or(0))
    }
    fn extract_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        Ok((|| {
            let (t, l) = self.tool(host)?;
            let have = get(&*host, &t, &l, index)?;
            if amount == 0 || !same_stack(&have, resource.as_stack()) {
                return Some(0);
            }
            let n = amount.min(have.count());
            let left = with_count(&have, have.count() - n);
            let mut out = t.clone();
            set(&*host, &mut out, &l, index, left.as_ref());
            self.write(host, tx, &t, &out).then_some(n)
        })()
        .unwrap_or(0))
    }
}

// ---- The menu's geometry (ToolContainerMenu and ToolContainerScreen)

/// ToolInventoryCapability.CraftingType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Craft {
    None,
    /// `tconstruct:inventory_crafting` (workbench): 2x2.
    Inventory,
    /// `tconstruct:crafting_table`: 3x3.
    Full,
}

impl Craft {
    pub(crate) fn of(stack: &ItemStack) -> Craft {
        if md::volatile_int(stack, FLAG_CRAFTING) > 0 {
            Craft::Full
        } else if md::volatile_int(stack, FLAG_INV_CRAFTING) > 0 {
            Craft::Inventory
        } else {
            Craft::None
        }
    }

    /// The grid's width and height (getCraftingHeight).
    pub(crate) fn size(self) -> usize {
        match self {
            Craft::None => 0,
            Craft::Inventory => 2,
            Craft::Full => 3,
        }
    }

    fn menu(self) -> &'static str {
        match self {
            Craft::None => MENU_PLAIN,
            Craft::Inventory => MENU_WORKBENCH,
            Craft::Full => MENU_CRAFTING,
        }
    }

    fn byte(self) -> u8 {
        self.size() as u8
    }

    fn from_byte(b: u8) -> Craft {
        match b {
            2 => Craft::Inventory,
            3 => Craft::Full,
            _ => Craft::None,
        }
    }

    /// The menu type's container slots: the result and grid (Java's order), the tool's slots, the off hand.
    pub(crate) fn container_slots(self) -> usize {
        self.base() + MAX_SLOTS + 1
    }

    /// The first tool slot.
    pub(crate) fn base(self) -> usize {
        if self == Craft::None { 0 } else { 1 + self.size() * self.size() }
    }
}

/// One opening's shape: the crafting grid, the tool's slots, the off hand, the tool's slot in the player's inventory.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub craft: Craft,
    pub count: usize,
    pub offhand: bool,
    /// The tool's slot in the player's inventory (`ENTITY_ITEMS`: hotbar 0..9, main 9..36, armor 36..40, off hand 40).
    pub tool_slot: i32,
}

impl Geometry {
    pub(crate) fn offhand_slot(&self) -> usize {
        self.craft.base() + MAX_SLOTS
    }

    /// The off hand is shown (and takes clicks) when the tool asks and isn't itself in the off hand (Java's
    /// ReadOnlySlot there).
    pub(crate) fn offhand_open(&self) -> bool {
        self.offhand && self.tool_slot != 40
    }

    fn crafting_y(&self) -> f32 {
        // ToolContainerMenu: `(slots == 0 ? 17 : 4) + 1`.
        if self.count == 0 { 18.0 } else { 5.0 }
    }

    fn tool_y(&self) -> f32 {
        // `17 + craftingHeight * 18 + 1`.
        18.0 + (self.craft.size() * 18) as f32
    }

    /// The tool's slots plus the off hand (the screen's `slots`).
    fn shown(&self) -> usize {
        self.count + usize::from(self.offhand)
    }

    /// ToolContainerScreen: rows of the tool's slots (with the off hand) and the last row's slots.
    fn rows(&self) -> (usize, usize) {
        let s = self.shown();
        let (mut rows, mut last) = (s / 9, s % 9);
        if last == 0 {
            last = 9;
        } else {
            rows += 1;
        }
        (rows, last)
    }

    /// `imageHeight`: `113 + rows * 18 + craftingHeight * 18`.
    pub(crate) fn height(&self) -> f32 {
        (113 + self.rows().0 * 18 + self.craft.size() * 18) as f32
    }

    /// The first inventory row: `toolY + 13 + ((slots + 8) / 9) * 18`.
    pub(crate) fn inventory_y(&self) -> f32 {
        self.tool_y() + 13.0 + ((self.shown() + 8) / 9 * 18) as f32
    }

    /// Every container slot's place (None hidden), in menu order.
    pub(crate) fn slot_places(&self) -> Vec<Option<[f32; 2]>> {
        let mut out = vec![None; self.craft.container_slots()];
        let cy = self.crafting_y();
        match self.craft {
            Craft::Full => {
                out[0] = Some([124.0, cy + 18.0]);
                for i in 0..9 {
                    out[1 + i] = Some([30.0 + (i % 3) as f32 * 18.0, cy + (i / 3) as f32 * 18.0]);
                }
            }
            Craft::Inventory => {
                out[0] = Some([108.0, cy + 10.0]);
                for i in 0..4 {
                    out[1 + i] = Some([52.0 + (i % 2) as f32 * 18.0, cy + (i / 2) as f32 * 18.0]);
                }
            }
            Craft::None => {}
        }
        let base = self.craft.base();
        let ty = self.tool_y();
        for i in 0..self.count.min(MAX_SLOTS) {
            out[base + i] = Some([8.0 + (i % 9) as f32 * 18.0, ty + (i / 9) as f32 * 18.0]);
        }
        if self.offhand {
            let i = self.count;
            out[self.offhand_slot()] = Some([8.0 + (i % 9) as f32 * 18.0, ty + (i / 9) as f32 * 18.0]);
        }
        out
    }

    /// Where the player's inventory slot `slot` shows (for the tool's frame).
    fn player_slot_place(&self, slot: i32) -> Option<[f32; 2]> {
        let y = self.inventory_y();
        match slot {
            0..=8 => Some([8.0 + slot as f32 * 18.0, y + 58.0]),
            9..=35 => Some([8.0 + ((slot - 9) % 9) as f32 * 18.0, y + ((slot - 9) / 9) as f32 * 18.0]),
            40 if self.offhand => self.slot_places()[self.offhand_slot()],
            _ => None,
        }
    }

    /// The title's y: 6, moved down past the grid when the tool has slots (`titleLabelY += craftingHeight * 18`).
    fn title_y(&self) -> f32 {
        if self.shown() > 0 { 6.0 + (self.craft.size() * 18) as f32 } else { 6.0 }
    }
}

// ---- The opening bytes (Java's MINIMAL tool sync: the slots, crafting type and off hand)

pub(crate) fn encode_extra(g: &Geometry, patterns: &[Option<String>]) -> Vec<u8> {
    let mut out = vec![1u8, g.craft.byte(), g.count.min(MAX_SLOTS) as u8, u8::from(g.offhand), g.tool_slot as i8 as u8];
    for p in patterns.iter().take(MAX_SLOTS) {
        let s = p.as_deref().unwrap_or("");
        let b = &s.as_bytes()[..s.len().min(255)];
        out.push(b.len() as u8);
        out.extend_from_slice(b);
    }
    out
}

pub(crate) fn decode_extra(b: &[u8]) -> Option<(Geometry, Vec<Option<String>>)> {
    if b.len() < 5 || b[0] != 1 {
        return None;
    }
    let g = Geometry { craft: Craft::from_byte(b[1]), count: usize::from(b[2]).min(MAX_SLOTS), offhand: b[3] != 0, tool_slot: i32::from(b[4] as i8) };
    let mut patterns = Vec::new();
    let mut i = 5;
    while i < b.len() && patterns.len() < g.count {
        let n = usize::from(b[i]);
        let s = b.get(i + 1..i + 1 + n)?;
        let s = String::from_utf8(s.to_vec()).ok()?;
        patterns.push((!s.is_empty()).then_some(s));
        i += 1 + n;
    }
    Some((g, patterns))
}

/// The empty-slot pattern of each tool slot (InventoryModifierHook.getPattern with no stack).
fn patterns_of(layout: &Layout) -> Vec<Option<String>> {
    (0..layout.total).map(|n| layout.at(n).and_then(|(s, _)| s.module.pattern.clone())).collect()
}

// ---- Open menus (the server's and the client's)

struct Open {
    menu: &'static str,
    geo: Geometry,
    /// The tool as opened, by what doesn't change while it's used (item, materials, modifiers).
    identity: (ItemKey, Option<Tag>, Option<Tag>),
    filled: bool,
    close: bool,
    age: u32,
}

fn opens<R>(f: impl FnOnce(&mut HashMap<u128, Open>) -> R) -> R {
    static M: Mutex<Option<HashMap<u128, Open>>> = Mutex::new(None);
    f(M.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// The client's open tool menu (from the opening bytes), for the slot rules' prediction.
fn client_geo() -> &'static Mutex<Option<(u128, Geometry)>> {
    static C: Mutex<Option<(u128, Geometry)>> = Mutex::new(None);
    &C
}

fn identity(stack: &ItemStack) -> (ItemKey, Option<Tag>, Option<Tag>) {
    (stack.item(), component(stack, C_MATERIALS), component(stack, C_MODIFIERS))
}

fn tool_place(uuid: u128, slot: i32) -> ItemPlace {
    ItemPlace::PlayerSlot { player: uuid, slot }
}

/// Opens or queues nothing: the player opens `slot`'s tool's menu (ToolInventoryCapability.tryOpenContainer). False
/// when the tool has neither slots nor a crafting grid.
pub(crate) fn try_open(host: &mut dyn ServerHost, uuid: u128, slot: i32) -> bool {
    if !(0..=40).contains(&slot) {
        return false;
    }
    let Some(player) = host.player(uuid) else { return false };
    let Some(tool) = tool_place(uuid, slot).stack(host) else { return false };
    if !tool_initialized(&tool) {
        return false;
    }
    let layout = Layout::of(&tool);
    let craft = Craft::of(&tool);
    if layout.total == 0 && craft == Craft::None {
        return false;
    }
    let geo = Geometry { craft, count: layout.total.min(MAX_SLOTS), offhand: md::volatile_int(&tool, FLAG_OFFHAND) > 0, tool_slot: slot };
    let Some(key) = host.menu_keys().into_iter().find(|k| k.id(&*host).as_deref() == Some(craft.menu())) else {
        tlog(&format!("tool inventory: no menu type {}", craft.menu()));
        return false;
    };
    let selected = player.selected_slot(&*host).map_or(-1, |s| s as i32);
    let hand = if slot == 40 { Some(Hand::Off) } else if slot == selected { Some(Hand::Main) } else { None };
    let (ns, path) = sid(&tool).split_once(':').unwrap_or(("tconstruct", ""));
    let title = tr(&format!("item.{ns}.{path}"), &words(path), Vec::new());
    let mut req = ModMenuOpen::new(key, title);
    req.extra = encode_extra(&geo, &patterns_of(&layout));
    req.opening_hand = hand;
    match player.open_mod_menu(host, req) {
        Ok(Some(_)) => {
            let menu = craft.menu();
            opens(|m| m.insert(uuid, Open { menu, geo, identity: identity(&tool), filled: false, close: false, age: 0 }));
            true
        }
        Ok(None) => false,
        Err(e) => {
            tlog(&format!("tool inventory: the menu didn't open ({e:?})"));
            false
        }
    }
}

/// A request to open from a click: done at the end of the server tick, outside the click.
fn queue_open(uuid: u128, slot: i32) {
    pending(|p| p.push((uuid, slot)));
}

fn pending<R>(f: impl FnOnce(&mut Vec<(u128, i32)>) -> R) -> R {
    static P: Mutex<Vec<(u128, i32)>> = Mutex::new(Vec::new());
    f(&mut P.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Writes `stack` into `place`, whatever it held (extract then insert, in `tx`).
fn replace(host: &mut dyn ServerHost, tx: &TransactionContext, place: &ItemPlace, stack: Option<&ItemStack>) -> bool {
    if let Some(old) = place.stack(host) {
        if stack.is_some_and(|s| *s == old) {
            return true;
        }
        if place.extract(host, tx, &ItemResource::of(&old), old.count()) != Ok(old.count()) {
            return false;
        }
    }
    match stack {
        Some(s) => place.insert(host, tx, &ItemResource::of(s), s.count()) == Ok(s.count()),
        None => true,
    }
}

/// The end of each server tick: queued openings, then each open tool menu: closed when its tool left its slot, filled
/// from the tool once installed, and set back to the tool where something else changed it.
pub(crate) fn server_tick(host: &mut dyn ServerHost) {
    for (uuid, slot) in pending(std::mem::take) {
        try_open(host, uuid, slot);
    }
    let players: Vec<u128> = opens(|m| m.keys().copied().collect());
    for uuid in players {
        let Some((menu_id, geo, ident, filled)) = opens(|m| {
            let o = m.get_mut(&uuid)?;
            o.age += 1;
            Some((o.menu, o.geo.clone(), o.identity.clone(), o.filled))
        }) else {
            continue;
        };
        let Some(player) = host.player(uuid) else {
            opens(|m| m.remove(&uuid));
            continue;
        };
        let Some(menu) = player.container_menu(&*host).filter(|m| m.kind(&*host).flatten().as_deref() == Some(menu_id)) else {
            // Not installed yet (the open waits for the player's action to end), or already replaced.
            if opens(|m| m.get(&uuid).is_some_and(|o| o.age > 40 || o.filled)) {
                opens(|m| m.remove(&uuid));
            }
            continue;
        };
        let place = tool_place(uuid, geo.tool_slot);
        let Some(tool) = place.stack(host).filter(|t| identity(t) == ident) else {
            opens(|m| m.get_mut(&uuid).map(|o| o.close = true));
            menu.close_container(host);
            continue;
        };
        let layout = Layout::of(&tool);
        let have = contents(&*host, &tool, &layout);
        let base = geo.craft.base();
        let off = tool_place(uuid, 40);
        let real_off = if geo.offhand_open() { off.stack(host) } else { None };
        // The grid kept on the tool from an opening whose player was gone at its close.
        let grid: Vec<Option<ItemStack>> = if !filled { grid_record(&*host, &tool) } else { Vec::new() };
        let ok = host.transaction(|host, tx| {
            for i in 0..geo.count {
                let want = have.get(i).cloned().flatten();
                let slot = ItemPlace::MenuSlot { menu, slot: base + i };
                if menu.slot(&*host, base + i).flatten() != want && !replace(host, tx, &slot, want.as_ref()) {
                    return Err(());
                }
            }
            if geo.offhand_open() {
                let slot = ItemPlace::MenuSlot { menu, slot: geo.offhand_slot() };
                if menu.slot(&*host, geo.offhand_slot()).flatten() != real_off && !replace(host, tx, &slot, real_off.as_ref()) {
                    return Err(());
                }
            }
            if !filled && !grid.is_empty() {
                for (i, s) in grid.iter().enumerate().take(geo.craft.size() * geo.craft.size()) {
                    if let Some(s) = s
                        && !replace(host, tx, &ItemPlace::MenuSlot { menu, slot: 1 + i }, Some(s))
                    {
                        return Err(());
                    }
                }
            }
            Ok(())
        });
        if ok.is_ok() && !filled {
            opens(|m| m.get_mut(&uuid).map(|o| o.filled = true));
        } else if ok.is_err() {
            tlog("tool inventory: the menu could not be filled from the tool");
        }
    }
}

fn grid_record(host: &dyn Host, tool: &ItemStack) -> Vec<Option<ItemStack>> {
    match md::persistent_value(tool, GRID_RECORD) {
        Some(Tag::List(l)) => {
            let mut out = vec![None; 9];
            for t in l {
                if let Tag::Compound(c) = t {
                    let i = gi(&c, "Slot", -1);
                    if (0..9).contains(&i) {
                        out[i as usize] = decode(host, &c);
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

fn grid_tag(host: &dyn Host, grid: &[Option<ItemStack>]) -> Option<Tag> {
    let l: Vec<Tag> = grid
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let mut c = encode(host, s.as_ref()?)?;
            si(&mut c, "Slot", i as i32);
            Some(Tag::Compound(c))
        })
        .collect();
    (!l.is_empty()).then_some(Tag::List(l))
}

/// The open tool menu of `uuid` whose type is `menu` (the server's, else the client's from the opening bytes).
fn geometry(uuid: Option<u128>, menu: &str) -> Option<Geometry> {
    let uuid = uuid?;
    if let Some(g) = opens(|m| m.get(&uuid).filter(|o| o.menu == menu).map(|o| o.geo.clone())) {
        return Some(g);
    }
    let c = client_geo().lock().unwrap_or_else(|e| e.into_inner());
    c.as_ref().filter(|(u, g)| *u == uuid && g.craft.menu() == menu).map(|(_, g)| g.clone())
}

/// The crafting result of the menu's grid (CraftingMenu.slotChangedCraftingGrid).
fn craft_result(host: &dyn Host, uuid: u128, craft: Craft, grid: Vec<Option<ItemStack>>) -> Option<RecipeMatch> {
    let n = craft.size() as u32;
    if n == 0 || grid.iter().all(Option::is_none) {
        return None;
    }
    let level = host.player(uuid)?.level(host)?;
    let kind = Identifier::parse("minecraft:crafting").ok()?;
    level.recipe_for(host, &kind, &RecipeInput::Crafting { width: n, height: n, slots: grid }).ok().flatten()
}

#[derive(Default)]
pub(crate) struct ToolMenu;

#[mod_api::sunrise_part]
impl MenuPart for ToolMenu {
    /// Clicks wait for the menu to be filled from the tool; the hotbar swap can't move the tool, and the off hand's
    /// swap key can't touch the off hand the menu shows (ToolContainerScreen.slotClicked).
    fn menu_clicked(&self, host: &mut dyn ServerHost, event: &mut MenuClickedEvent<'_>) -> Flow {
        let uuid = event.uuid;
        let Some((filled, geo)) = opens(|m| m.get(&uuid).filter(|o| o.menu == event.menu).map(|o| (o.filled, o.geo.clone()))) else { return Flow::Cancel };
        if !filled {
            return Flow::Cancel;
        }
        // The tool must still be where it was.
        let ident = opens(|m| m.get(&uuid).map(|o| o.identity.clone()));
        if tool_place(uuid, geo.tool_slot).stack(host).map(|t| identity(&t)) != ident {
            opens(|m| m.get_mut(&uuid).map(|o| o.close = true));
            if let Some(menu) = host.player(uuid).and_then(|p| p.container_menu(&*host)) {
                menu.close_container(host);
            }
            return Flow::Cancel;
        }
        if event.mode == 2 && (event.button == geo.tool_slot || (event.button == 40 && geo.offhand)) {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    /// The tool's slots follow the menu's at once (ToolContainerSlot writing through to the tool), the off hand its
    /// slot, the crafting result the grid.
    fn menu_slot_changed(&self, host: &mut dyn ServerHost, event: &mut MenuSlotChangedEvent<'_>) {
        let Some(uuid) = event.context.player else { return };
        let Some((geo, ident, filled)) = opens(|m| m.get(&uuid).filter(|o| o.menu == event.menu).map(|o| (o.geo.clone(), o.identity.clone(), o.filled))) else { return };
        if !filled {
            return;
        }
        let place = tool_place(uuid, geo.tool_slot);
        let Some(tool) = place.stack(host).filter(|t| identity(t) == ident) else {
            // An out-of-range write undoes the click.
            event.outputs.push(MenuSlotWrite::new(MenuContainer::Main, usize::MAX, None));
            opens(|m| m.get_mut(&uuid).map(|o| o.close = true));
            return;
        };
        let layout = Layout::of(&tool);
        let base = geo.craft.base();
        let g = geo.craft.size() * geo.craft.size();
        let mut out = tool.clone();
        let have = contents(&*host, &tool, &layout);
        for i in 0..geo.count.min(layout.total) {
            let want = event.context.slot(MenuContainer::Main, base + i);
            if have.get(i).cloned().flatten() != want {
                set(&*host, &mut out, &layout, i, want.as_ref());
            }
        }
        let grid: Vec<Option<ItemStack>> = (0..g).map(|i| event.context.slot(MenuContainer::Main, 1 + i)).collect();
        if g > 0 {
            let tag = grid_tag(&*host, &grid);
            if md::persistent_value(&out, GRID_RECORD) != tag {
                md::set_persistent(&mut out, GRID_RECORD, tag);
            }
        }
        let off = (geo.offhand_open()).then(|| event.context.slot(MenuContainer::Main, geo.offhand_slot()));
        let ok = host.transaction(|host, tx| {
            if out != tool && place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).is_err() {
                return Err(());
            }
            if let Some(off) = &off
                && !replace(host, tx, &tool_place(uuid, 40), off.as_ref())
            {
                return Err(());
            }
            Ok(())
        });
        if ok.is_err() {
            event.outputs.push(MenuSlotWrite::new(MenuContainer::Main, usize::MAX, None));
            return;
        }
        if g > 0 && event.changed.iter().any(|c| c.container == MenuContainer::Main && (1..=g).contains(&c.slot)) {
            let result = craft_result(&*host, uuid, geo.craft, grid).map(|r| r.output);
            event.outputs.push(MenuSlotWrite::new(MenuContainer::Main, 0, result));
        }
    }

    /// Taking the crafting result uses one of each grid item and leaves the recipe's remainders (ResultSlot.onTake).
    fn menu_slot_take(&self, event: &mut MenuSlotTakeEvent<'_>) {
        if event.slot != 0 {
            return;
        }
        let uuid = event.player;
        let Some(geo) = opens(|m| m.get(&uuid).filter(|o| o.menu == event.menu).map(|o| o.geo.clone())) else { return };
        let g = geo.craft.size() * geo.craft.size();
        if g == 0 {
            return;
        }
        let host = event.subject.host();
        let Some(menu) = host.player(uuid).and_then(|p| p.container_menu(&*host)) else { return };
        let grid: Vec<Option<ItemStack>> = (0..g).map(|i| menu.slot(&*host, 1 + i).flatten()).collect();
        let remainders = craft_result(&*host, uuid, geo.craft, grid.clone()).map(|r| r.remainders).unwrap_or_default();
        let mut leftover = Vec::new();
        let _ = host.transaction(|host, tx| {
            for (i, s) in grid.iter().enumerate() {
                let Some(s) = s else { continue };
                let place = ItemPlace::MenuSlot { menu, slot: 1 + i };
                if place.extract(host, tx, &ItemResource::of(s), 1) != Ok(1) {
                    return Err(());
                }
                if let Some(r) = remainders.get(i).cloned().flatten() {
                    if s.count() == 1 {
                        if place.insert(host, tx, &ItemResource::of(&r), r.count()) != Ok(r.count()) {
                            leftover.push(r);
                        }
                    } else {
                        leftover.push(r);
                    }
                }
            }
            Ok(())
        });
        if let Some(p) = host.player(uuid) {
            for r in leftover {
                if let Ok(Some(rest)) = p.give_stack(host, r) {
                    let _ = p.drop_stack(host, rest, false);
                }
            }
        }
    }

    /// The tool's slots hold what their module takes, up to its limit; slots past the tool's are hidden; the tool's
    /// own slot in the inventory is locked (ReadOnlySlot); the off hand only when shown.
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        let Some(geo) = geometry(event.context.player, event.menu) else {
            if matches!(event.container, MenuContainer::Main) {
                event.may_place = false;
                event.may_pickup = false;
            }
            return;
        };
        match event.container {
            MenuContainer::Player => {
                if event.slot as i32 == geo.tool_slot {
                    event.may_place = false;
                    event.may_pickup = false;
                }
            }
            MenuContainer::Main => {
                let base = geo.craft.base();
                let s = event.slot;
                if s < base {
                    return;
                }
                if s == geo.offhand_slot() {
                    if !geo.offhand_open() {
                        event.may_place = false;
                        event.may_pickup = false;
                    }
                    return;
                }
                let i = s - base;
                let tool = (0..=40).contains(&geo.tool_slot).then(|| event.context.slot(MenuContainer::Player, geo.tool_slot as usize)).flatten();
                let Some(tool) = tool.filter(|_| i < geo.count) else {
                    event.may_place = false;
                    event.may_pickup = false;
                    return;
                };
                let layout = Layout::of(&tool);
                if i >= layout.total || !valid(host, &tool, &layout, i, event.stack) {
                    event.may_place = false;
                }
                event.max_stack = event.max_stack.min(limit(host, &layout, i, event.stack));
            }
            _ => {}
        }
    }

    /// Open while its entry is (the tick closes it when the tool left its slot).
    fn menu_still_valid(&self, _context: &dyn LoopContext, event: &mut MenuStillValidEvent<'_>) {
        let uuid = event.player;
        let ok = opens(|m| m.get(&uuid).is_some_and(|o| o.menu == event.menu && !o.close));
        if !ok {
            event.valid = false;
        }
    }

    /// The menu's copy of the tool's slots is dropped (the tool has them); the crafting grid goes back to the player
    /// (ToolContainerMenu.removed), once it is off the tool.
    fn menu_removed(&self, host: &mut dyn ServerHost, event: &mut MenuRemovedEvent<'_>) {
        let uuid = event.uuid;
        let Some(open) = opens(|m| m.remove(&uuid)) else { return };
        let g = open.geo.craft.size() * open.geo.craft.size();
        let Some(player) = event.player else { return };
        if g == 0 || !open.filled {
            return;
        }
        let grid: Vec<ItemStack> = event.owned_slots.iter().skip(1).take(g).filter_map(Clone::clone).collect();
        let place = tool_place(uuid, open.geo.tool_slot);
        let cleared = host.transaction(|host, tx| {
            let Some(tool) = place.stack(host).filter(|t| identity(t) == open.identity) else { return Err(()) };
            if md::persistent_value(&tool, GRID_RECORD).is_none() {
                return Ok(());
            }
            let mut out = tool.clone();
            md::set_persistent(&mut out, GRID_RECORD, None);
            place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).map_err(|_| ())
        });
        if cleared.is_err() {
            // Still on the tool: back in the grid at its next opening.
            return;
        }
        for s in grid {
            if let Ok(Some(rest)) = player.give_stack(host, s) {
                let _ = player.drop_stack(host, rest, false);
            }
        }
    }
}

// ---- The screen (ToolContainerScreen)

fn menu_screen(host: &dyn ClientHost, open: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let (geo, patterns) = decode_extra(open.extra)?;
    if let Some(uuid) = host.local_player().map(|p| p.uuid()) {
        *client_geo().lock().unwrap_or_else(|e| e.into_inner()) = Some((uuid, geo.clone()));
    }
    let height = geo.height();
    let layout = MenuScreenLayout {
        width: 176.0,
        height,
        slots: crate::screen_slots(geo.slot_places()),
        inventory_y: geo.inventory_y(),
        inventory_x: 8.0,
        title_label: Some([8.0, geo.title_y()]),
        inventory_label: Some([8.0, height - 93.0]),
        own_background: true,
        ..MenuScreenLayout::default()
    };
    Some(MenuScreen::new(layout).with_draw(move |host, frame, draw| draw_bg(host, &geo, &patterns, draw, frame.origin)))
}

fn sprite(draw: &mut dyn DrawContext, o: [f32; 2], at: [f32; 2], uv: [f32; 4]) {
    draw.sprite(TEXTURE, uv, [o[0] + at[0], o[1] + at[1], uv[2], uv[3]], None);
}

/// ToolContainerScreen.renderBg.
fn draw_bg(host: &dyn ClientHost, geo: &Geometry, patterns: &[Option<String>], draw: &mut dyn DrawContext, o: [f32; 2]) {
    let craft = geo.craft.size() as f32;
    let (rows, last) = geo.rows();
    // The top, the rows repeated, then the inventory part.
    let top = 17.0 + (rows as f32 + craft) * 18.0;
    if top < 125.0 {
        sprite(draw, o, [0.0, 0.0], [0.0, 0.0, 176.0, top]);
    } else {
        sprite(draw, o, [0.0, 0.0], [0.0, 0.0, 176.0, 125.0]);
        let (mut y, mut left) = (125.0, top - 125.0);
        while left > 108.0 {
            sprite(draw, o, [0.0, y], [0.0, 17.0, 176.0, 108.0]);
            y += 108.0;
            left -= 108.0;
        }
        sprite(draw, o, [0.0, y], [0.0, 17.0, 176.0, left]);
    }
    sprite(draw, o, [0.0, top], [0.0, 125.0, 176.0, 96.0]);
    let cy = if geo.shown() == 0 { 17.0 } else { 4.0 };
    match geo.craft {
        Craft::Full => {
            sprite(draw, o, [29.0, cy], [176.0, 74.0, 54.0, 54.0]);
            sprite(draw, o, [83.0, cy], [176.0, 20.0, 62.0, 54.0]);
        }
        Craft::Inventory => sprite(draw, o, [51.0, cy], [176.0, 128.0, 74.0, 36.0]),
        Craft::None => {}
    }
    if geo.shown() > 0 {
        let y0 = 17.0 - 18.0 + craft * 18.0;
        for r in 1..rows {
            sprite(draw, o, [7.0, y0 + r as f32 * 18.0], [0.0, 238.0, 162.0, 18.0]);
        }
        sprite(draw, o, [7.0, y0 + rows as f32 * 18.0], [0.0, 238.0, last as f32 * 18.0, 18.0]);
    }
    // The tool's own slot, framed.
    if let Some(p) = geo.player_slot_place(geo.tool_slot) {
        sprite(draw, o, [p[0] - 2.0, p[1] - 2.0], [176.0, 0.0, 20.0, 20.0]);
    }
    // Empty slots show their pattern; the empty off hand the shield's.
    let menu = host.local_player().and_then(|p| p.container_menu(host));
    let places = geo.slot_places();
    let base = geo.craft.base();
    let empty = |i: usize| menu.and_then(|m| m.slot(host, i)).flatten().is_none();
    for (i, p) in patterns.iter().enumerate().take(geo.count) {
        let (Some(p), Some(Some(at))) = (p, places.get(base + i)) else { continue };
        if empty(base + i) {
            pattern(draw, p, [o[0] + at[0], o[1] + at[1]]);
        }
    }
    if geo.offhand && empty(geo.offhand_slot()) && let Some(Some(at)) = places.get(geo.offhand_slot()) {
        pattern(draw, "tconstruct:shield", [o[0] + at[0], o[1] + at[1]]);
    }
}

fn pattern(draw: &mut dyn DrawContext, id: &str, at: [f32; 2]) {
    let (ns, path) = id.split_once(':').unwrap_or(("tconstruct", id));
    draw.sprite(&format!("{ns}:gui/tinker_pattern/{path}"), [0.0, 0.0, 16.0, 16.0], [at[0], at[1], 16.0, 16.0], None);
}

// ---- Interactions (InventoryMenuModule, ToolBeltModule, ShieldStrapModule, SleevesModule, TrickQuiverModule)

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    RightClick,
    LeftClick,
    Armor,
}

/// InteractionToolModule.canInteract for the tool's definition (no module: any).
pub(crate) fn can_interact(host: &dyn Host, tool: &ItemStack, modifier: &str, source: Source) -> bool {
    let defs = &super::data::table().json["tool_definitions"];
    let def = defs.get(sid(tool)).or_else(|| defs.get(sid(tool).replace("tconstruct:", "")));
    let module = def.and_then(|d| d["modules"].as_array()).and_then(|a| a.iter().find(|m| m["type"].as_str().is_some_and(|t| t.ends_with("_interaction")))).cloned();
    let Some(module) = module else { return true };
    let in_set = |key: &str| match md::persistent_value(tool, key) {
        Some(Tag::List(l)) => l.iter().any(|t| matches!(t, Tag::String(s) if s.to_string_lossy() == modifier)),
        _ => false,
    };
    let _ = host;
    match module["type"].as_str().unwrap_or("").trim_start_matches("tconstruct:") {
        // DualOptionInteraction: right click unless the modifier was set to attack.
        "dual_option_interaction" => (source == Source::RightClick) != in_set("tconstruct:attack_modifiers"),
        "toggleable_set_interaction" => {
            let f = &module["interact_modifiers"];
            f["modifier"].as_str() == Some(modifier) || in_set("tconstruct:interact_modifiers")
        }
        // Shields: their right click blocks; the modifiers act on the attack key.
        "attack_interaction" => source != Source::RightClick,
        _ => true,
    }
}

fn pressed_key(host: &dyn Host, uuid: u128) -> TipKey {
    let crouching = host.player(uuid).and_then(|p| p.entity().is_crouching(host)).unwrap_or(false);
    if crouching { TipKey::Shift } else { TipKey::Normal }
}

fn tell(host: &mut dyn ServerHost, uuid: u128, text: Text) {
    if let Some(p) = host.player(uuid) {
        let _ = p.action_bar(host, text);
    }
}

fn item_text(stack: &ItemStack) -> Text {
    let (ns, path) = sid(stack).split_once(':').unwrap_or(("minecraft", ""));
    let kind = if crate::smeltery::util::item_key(&format!("{ns}:{path}")).is_some() { "item" } else { "block" };
    tr(&format!("{kind}.{ns}.{path}"), &words(path), Vec::new())
}

fn modifier_text(id: &str) -> Text {
    let reg = md::cached().map(|(r, _)| r);
    let key = md::modifier_key(reg.as_deref(), id);
    tr(&key, &words(id.split(':').nth(1).unwrap_or(id)), Vec::new())
}

/// InventorySelectionModule.selectNext over the section of `modifier`: the next filled slot, past the last means none
/// (disabled). The new index, or None when nothing changed.
pub(crate) fn select_next(current: i32, contents: &[bool]) -> Option<i32> {
    let n = contents.len() as i32;
    let mut i = (current + 1) % (n + 1);
    while i < n && !contents[i as usize] {
        i += 1;
    }
    (i != current).then_some(i)
}

/// A selection module (sleeves, trick quiver) of the tool in `place`: moves to the next filled slot and says which.
fn cycle(host: &mut dyn ServerHost, uuid: u128, place: &ItemPlace, modifier: &str, key: &str, quiver: bool) -> bool {
    let Some(tool) = place.stack(host) else { return false };
    let layout = Layout::of(&tool);
    let Some(sec) = layout.sections.iter().find(|s| s.modifier == modifier) else { return false };
    let items: Vec<Option<ItemStack>> = (0..sec.count).map(|i| get(&*host, &tool, &layout, sec.start + i)).collect();
    let filled: Vec<bool> = items.iter().map(Option::is_some).collect();
    let current = md::persistent_int(&tool, key);
    let Some(next) = select_next(current, &filled) else { return false };
    let mut out = tool.clone();
    md::set_persistent(&mut out, key, Some(Tag::Int(next)));
    let ok = host.transaction(|host, tx| place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).map_err(|_| ()));
    if ok.is_err() {
        return false;
    }
    let text = match items.get(next as usize).cloned().flatten() {
        None if quiver => tr("modifier.tconstruct.trick_quiver.disabled", "%s: Disabled", vec![modifier_text(modifier)]),
        None => tr("modifier.tconstruct.sleeves.disabled", "Sleeves: Disabled", Vec::new()),
        Some(s) if quiver => tr("modifier.tconstruct.trick_quiver.select", "%s: Selected %s from slot %s", vec![modifier_text(modifier), item_text(&s), Text::literal((next + 1).to_string())]),
        Some(s) => tr("modifier.tconstruct.sleeves.selected", "Sleeves: Selected %s from slot %s", vec![item_text(&s), Text::literal((next + 1).to_string())]),
    };
    tell(host, uuid, text);
    true
}

/// GeneralInteractionModifierHook.onToolUse over the tool's modifiers in order, for the inventory modifiers: the
/// first that acts ends it. `slot` is the tool's slot in the player's inventory. Server side.
pub(crate) fn general_interact(host: &mut dyn ServerHost, uuid: u128, slot: i32, source: Source) -> bool {
    let place = tool_place(uuid, slot);
    let Some(tool) = place.stack(host) else { return false };
    if !tool_initialized(&tool) || tool_broken(&tool) {
        return false;
    }
    let key = pressed_key(&*host, uuid);
    for (id, _) in tool_modifiers(&tool) {
        let Some(m) = modifier_of(&id) else { continue };
        if !can_interact(&*host, &tool, &id, source) {
            continue;
        }
        for g in &m.general {
            match g {
                General::Menu(k) if k.accepts(key) => {
                    if try_open(host, uuid, slot) {
                        return true;
                    }
                }
                // TrickQuiverModule: not sneaking, the next arrow.
                General::Trick if key != TipKey::Shift => {
                    if cycle(host, uuid, &place, &id, TRICK_SELECTED, true) {
                        return true;
                    }
                }
                // SleevesModule: sneaking selects; else the selected throwable is used (no API to use an item as the
                // player: see the module's notes).
                General::Sleeves if key == TipKey::Shift => {
                    if cycle(host, uuid, &place, &id, SLEEVES_SELECTED, false) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// The same decision on the client (so the hand swings and the item's own use doesn't start), without acting.
pub(crate) fn general_would_act(host: &dyn Host, uuid: u128, tool: &ItemStack, source: Source) -> bool {
    if !tool_initialized(tool) || tool_broken(tool) {
        return false;
    }
    let key = pressed_key(host, uuid);
    let layout = Layout::of(tool);
    for (id, _) in tool_modifiers(tool) {
        let Some(m) = modifier_of(&id) else { continue };
        if !can_interact(host, tool, &id, source) {
            continue;
        }
        for g in &m.general {
            match g {
                General::Menu(k) if k.accepts(key) && (layout.total > 0 || Craft::of(tool) != Craft::None) => return true,
                General::Trick if key != TipKey::Shift => return true,
                General::Sleeves if key == TipKey::Shift => return true,
                _ => {}
            }
        }
    }
    false
}

/// InteractionHandler.startArmorInteract: the armor key for `armor_slot` (37 legs, 39 head) with `key` held.
pub(crate) fn armor_interact(host: &mut dyn ServerHost, uuid: u128, armor_slot: i32, key: TipKey) -> bool {
    if host.player(uuid).is_none_or(|p| p.is_spectator(&*host).unwrap_or(false)) {
        return false;
    }
    let place = tool_place(uuid, armor_slot);
    let Some(tool) = place.stack(host) else { return false };
    if !tool_initialized(&tool) || !crate::smeltery::casting_recipes::tag_items(&*host, "tconstruct:modifiable/armor").contains(sid(&tool)) {
        return false;
    }
    for (id, _) in tool_modifiers(&tool) {
        let Some(m) = modifier_of(&id) else { continue };
        for a in &m.armor {
            let acted = match a {
                Armor::Menu(k) if k.accepts(key) => try_open(host, uuid, armor_slot),
                Armor::ToolBelt(keys) if keys.contains(&key) => {
                    tool_belt(host, uuid, armor_slot, &id);
                    true
                }
                Armor::ShieldStrap(keys) if keys.contains(&key) => shield_strap(host, uuid, armor_slot, &id),
                _ => false,
            };
            if acted {
                return true;
            }
        }
    }
    // SlurpingModule.startInteract: the helmet's key alone starts a drink.
    armor_slot == 39 && key == TipKey::Normal && super::fluid_fx::slurp_key(host, uuid, &place)
}

fn equip_sound(host: &mut dyn ServerHost, uuid: u128) {
    let (Some(p), Some(level)) = (host.player(uuid), here(&*host)) else { return };
    let Some(at) = p.entity().position(&*host) else { return };
    let _ = level.play_sound(host, EQUIP_SOUND, at, SoundSource::Players, 1.0, 1.0, None);
}

/// ToolBeltModule.startInteract: the hotbar's first slots and the belt's swap (an item that can't go in stays).
fn tool_belt(host: &mut dyn ServerHost, uuid: u128, armor_slot: i32, modifier: &str) {
    let place = tool_place(uuid, armor_slot);
    let Some(tool) = place.stack(host) else { return };
    let layout = Layout::of(&tool);
    let Some(sec) = layout.sections.iter().find(|s| s.modifier == modifier).cloned() else { return };
    let n = sec.count.min(9);
    let mut out = tool.clone();
    let mut changed = false;
    let mut moves = Vec::new();
    for i in 0..n {
        let hot = tool_place(uuid, i as i32).stack(host);
        if hot.as_ref().is_some_and(|h| blacklisted(&*host, h)) {
            continue;
        }
        let belt = get(&*host, &tool, &layout, sec.start + i);
        set(&*host, &mut out, &layout, sec.start + i, hot.as_ref());
        // Java keeps only the last slot's answer.
        changed = hot.is_some() || belt.is_some();
        moves.push((i as i32, belt));
    }
    let ok = host.transaction(|host, tx| {
        for (i, belt) in &moves {
            if !replace(host, tx, &tool_place(uuid, *i), belt.as_ref()) {
                return Err(());
            }
        }
        if out != tool && place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).is_err() {
            return Err(());
        }
        Ok(())
    });
    if ok.is_ok() && changed {
        equip_sound(host, uuid);
    }
}

/// ShieldStrapModule.startInteract: the off hand goes to the strap's last slot, the strap's first slot to the off
/// hand, the rest move up one. False (not handled) when the off hand's item can't go in.
fn shield_strap(host: &mut dyn ServerHost, uuid: u128, armor_slot: i32, modifier: &str) -> bool {
    let place = tool_place(uuid, armor_slot);
    let off_place = tool_place(uuid, 40);
    let Some(tool) = place.stack(host) else { return false };
    let off = off_place.stack(host);
    if off.as_ref().is_some_and(|o| blacklisted(&*host, o)) {
        return false;
    }
    let layout = Layout::of(&tool);
    let Some(sec) = layout.sections.iter().find(|s| s.modifier == modifier).cloned() else { return false };
    let items: Vec<Option<ItemStack>> = (0..sec.count).map(|i| get(&*host, &tool, &layout, sec.start + i)).collect();
    let new_off = items.first().cloned().flatten();
    let mut out = tool.clone();
    for i in 1..sec.count {
        set(&*host, &mut out, &layout, sec.start + i - 1, items[i].as_ref());
    }
    set(&*host, &mut out, &layout, sec.start + sec.count - 1, off.as_ref());
    let ok = host.transaction(|host, tx| {
        if !replace(host, tx, &off_place, new_off.as_ref()) {
            return Err(());
        }
        if out != tool && place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).is_err() {
            return Err(());
        }
        Ok(())
    });
    if ok.is_ok() && (new_off.is_some() || off.is_some()) {
        equip_sound(host, uuid);
    }
    true
}

// ---- Quivers (BulkQuiverModule, TrickQuiverModule as BowAmmoModifierHook)

/// The quiver ammo the launcher in `place` shoots, by BowAmmoModifierHook.getAmmo's modifier order: a bulk quiver's
/// first arrow (passing when `check_standard_arrows` and the player has other ammo), a trick quiver's selected slot.
/// The tool's slot index and the stack.
pub(crate) fn quiver_ammo(host: &mut dyn ServerHost, place: &ItemPlace, standard_found: bool, arrows: &HashSet<String>) -> Option<(usize, ItemStack)> {
    let tool = place.stack(host)?;
    let layout = Layout::of(&tool);
    if layout.total == 0 {
        return None;
    }
    for (id, _) in tool_modifiers(&tool) {
        let Some(m) = modifier_of(&id) else { continue };
        let Some(sec) = layout.sections.iter().find(|s| s.modifier == id) else { continue };
        if let Some(check_standard) = m.bulk_quiver {
            if check_standard && standard_found {
                continue;
            }
            for i in 0..sec.count {
                if let Some(s) = get(&*host, &tool, &layout, sec.start + i).filter(|s| arrows.contains(sid(s))) {
                    return Some((sec.start + i, s));
                }
            }
        }
        if m.trick_quiver {
            let sel = md::persistent_int(&tool, TRICK_SELECTED);
            if sel >= 0
                && (sel as usize) < sec.count
                && let Some(s) = get(&*host, &tool, &layout, sec.start + sel as usize)
            {
                return Some((sec.start + sel as usize, s));
            }
        }
    }
    None
}

/// Takes one of the tool's slot `n` (shrinkAmmo); a bulk quiver remembers the slot (`quiver_last_selected`).
pub(crate) fn take_quiver(host: &mut dyn ServerHost, place: &ItemPlace, n: usize) -> Option<ItemStack> {
    let tool = place.stack(host)?;
    let layout = Layout::of(&tool);
    let have = get(&*host, &tool, &layout, n)?;
    let mut out = tool.clone();
    set(&*host, &mut out, &layout, n, with_count(&have, have.count() - 1).as_ref());
    if layout.at(n).is_some_and(|(s, _)| modifier_of(&s.modifier).is_some_and(|m| m.bulk_quiver.is_some())) {
        let local = layout.at(n).map_or(0, |(_, i)| i as i32);
        md::set_persistent(&mut out, QUIVER_LAST, Some(Tag::Int(local)));
    }
    let ok = host.transaction(|host, tx| place.edit(host, tx, |ed| ed.copy_component_from(&out, md::C_PERSISTENT)).map_err(|_| ()));
    ok.ok().and_then(|_| with_count(&have, 1))
}

// ---- Smelting (SmeltingModule.cookItems)

/// What one cook step does to an input's remaining time: `(new time, done)`. -1 means no recipe (left alone).
pub(crate) fn cook_step(time: i32, power: f32) -> (i32, bool) {
    if time < 0 {
        return (time, false);
    }
    if time as f32 > power { ((time as f32 - power) as i32, false) } else { (time, true) }
}

/// SmeltingModule.cookItems for the tool in `living`'s `hand`: `power × multiplier` ticks off each input; a finished
/// input moves its result to the output slot of the same index, with the recipe's experience.
pub(crate) fn cook_held(host: &mut dyn ServerHost, living: LivingRef, hand: Hand, power: f32) {
    let Some(tool) = living.hand_item(&*host, hand) else { return };
    if !tool_initialized(&tool) || !tool_modifiers(&tool).iter().any(|(id, _)| modifier_of(id).is_some_and(|m| m.smelting.is_some())) {
        return;
    }
    let layout = Layout::of(&tool);
    let mut out = tool.clone();
    let mut changed = false;
    let mut xp = 0.0f32;
    let mut cooked = false;
    for (id, _) in tool_modifiers(&tool) {
        let Some(m) = modifier_of(&id) else { continue };
        let Some((recipe_type, multiplier)) = &m.smelting else { continue };
        let (Some(input), Some(output)) = (m.inv.first().and_then(|i| layout.section_of(&id, &i.key)).cloned(), m.inv.get(1).and_then(|o| layout.section_of(&id, &o.key)).cloned()) else { continue };
        let total = power * multiplier;
        let mut p = md::persistent_compound(&out);
        let mut entries = list(&p, &input.module.key);
        let mut i = 0;
        while i < entries.len() {
            let slot = gi(&entries[i], "Slot", -1);
            if slot < 0 || slot as usize >= input.count {
                i += 1;
                continue;
            }
            let Some(stack) = decode(&*host, &entries[i]) else {
                i += 1;
                continue;
            };
            let mut time = gi(&entries[i], TIME_KEY, 0);
            let mut recipe = None;
            if time == 0 {
                recipe = smelt(&*host, living, recipe_type, &stack);
                time = recipe.as_ref().map_or(-1, |r| r.processing_time as i32);
                si(&mut entries[i], TIME_KEY, time);
                changed = true;
            }
            let (t, done) = cook_step(time, total);
            if !done {
                if t != time {
                    si(&mut entries[i], TIME_KEY, t);
                    changed = true;
                }
                i += 1;
                continue;
            }
            let out_stack = raw_get(&p, &output.module.key, slot as usize, output.count).and_then(|c| decode(&*host, &c));
            let out_limit = |s: &ItemStack| (output.module.limit(output.level as f32).max(0) as u32).min(max_stack(&*host, s));
            if out_stack.as_ref().is_some_and(|o| o.count() >= out_limit(o)) {
                si(&mut entries[i], TIME_KEY, 1);
                changed = true;
                i += 1;
                continue;
            }
            if recipe.is_none() {
                recipe = smelt(&*host, living, recipe_type, &stack);
            }
            let Some(r) = recipe else {
                si(&mut entries[i], TIME_KEY, -1);
                changed = true;
                i += 1;
                continue;
            };
            let result = r.output.clone();
            if let Some(o) = &out_stack
                && (o.count() + result.count() > out_limit(o) || !same_stack(o, &result))
            {
                si(&mut entries[i], TIME_KEY, 1);
                changed = true;
                i += 1;
                continue;
            }
            let merged = match &out_stack {
                None => Some(result.clone()),
                Some(o) => with_count(o, o.count() + result.count()),
            };
            raw_set(&mut p, &output.module.key, slot as usize, output.count, merged.and_then(|m| encode(&*host, &m)));
            xp += r.experience;
            cooked = true;
            changed = true;
            if stack.count() <= 1 {
                entries.remove(i);
            } else if let Some(mut c) = with_count(&stack, stack.count() - 1).and_then(|s| encode(&*host, &s)) {
                si(&mut c, "Slot", slot);
                si(&mut c, TIME_KEY, r.processing_time as i32);
                entries[i] = c;
                i += 1;
            } else {
                i += 1;
            }
        }
        if changed {
            p.insert(js(&input.module.key), Tag::List(entries.into_iter().map(Tag::Compound).collect()));
            for k in [&input.module.key, &output.module.key] {
                md::set_persistent(&mut out, k, p.get(&js(k)).cloned());
            }
        }
    }
    if out != tool {
        let _ = living.set_hand_item(host, hand, Some(out));
    }
    if cooked {
        let Some(at) = living.entity().position(&*host) else { return };
        if let Some(level) = here(&*host) {
            let _ = level.play_sound(host, "minecraft:block.fire.extinguish", at, SoundSource::Players, 1.0, 1.0, None);
        }
        // ExperienceOrb.award: the whole part, plus one more by the fraction's chance.
        let mut n = xp.floor() as i32;
        if md::rand_f32() < xp.fract() {
            n += 1;
        }
        if n > 0 {
            let dim = host.dimension();
            let mut nbt = Compound::new();
            si(&mut nbt, "Value", n);
            let _ = crate::compat::summon(host, dim, "minecraft:experience_orb", at, nbt);
        }
    }
}

fn smelt(host: &dyn Host, living: LivingRef, recipe_type: &str, stack: &ItemStack) -> Option<RecipeMatch> {
    let level = living.entity().level(host)?;
    let kind = Identifier::parse(recipe_type).ok()?;
    level.recipe_for(host, &kind, &RecipeInput::Single(with_count(stack, 1)?)).ok().flatten()
}

// ---- Client input: the armor keys, the empty-hand use, the left click

fn armor_channel() -> PayloadId {
    PayloadId("tconstruct:armor_interact".to_owned())
}

fn chest_channel() -> PayloadId {
    PayloadId("tconstruct:chestplate_interact".to_owned())
}

fn left_channel() -> PayloadId {
    PayloadId("tconstruct:left_click_interact".to_owned())
}

/// TinkerControlPacket: the helmet (39) or leggings (37) key, with the modifier key held.
struct ArmorKey;

impl IPayloadHandler for ArmorKey {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let b = payload.0;
        let (Some(&slot), Some(key)) = (b.first(), b.get(1).and_then(|k| TipKey::from_byte(*k))) else { return Err(PayloadHandleError::Failed("bad armor key".to_owned())) };
        let slot = match slot {
            0 => 39,
            1 => 37,
            _ => return Err(PayloadHandleError::Failed("bad armor slot".to_owned())),
        };
        let Ok(player) = cx.player() else { return Ok(()) };
        let Ok(host) = cx.server_host() else { return Ok(()) };
        let uuid = player.uuid();
        ensure_ids(&*host);
        armor_interact(host, uuid, slot, key);
        Ok(())
    }
}

/// The chestplate's use with an empty hand (InteractionHandler.onChestplateUse, ARMOR source).
struct ChestKey;

impl IPayloadHandler for ChestKey {
    fn handle(&self, _payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Ok(player) = cx.player() else { return Ok(()) };
        let Ok(host) = cx.server_host() else { return Ok(()) };
        let uuid = player.uuid();
        ensure_ids(&*host);
        // Only with the main hand empty, as the client's RightClickEmpty.
        if tool_place(uuid, host.player(uuid).and_then(|p| p.selected_slot(&*host)).map_or(0, |s| s as i32)).stack(host).is_some() {
            return Ok(());
        }
        general_interact(host, uuid, 38, Source::Armor);
        Ok(())
    }
}

/// InteractWithAirPacket.LEFT_CLICK: the main hand's left-click interaction.
struct LeftKey;

impl IPayloadHandler for LeftKey {
    fn handle(&self, _payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Ok(player) = cx.player() else { return Ok(()) };
        let Ok(host) = cx.server_host() else { return Ok(()) };
        let uuid = player.uuid();
        ensure_ids(&*host);
        left_click(host, uuid);
        Ok(())
    }
}

/// InteractionHandler.onLeftClickInteraction for a tool in `#tconstruct:modifiable/interactable/left`.
pub(crate) fn left_click(host: &mut dyn ServerHost, uuid: u128) -> bool {
    let Some(p) = host.player(uuid) else { return false };
    let slot = p.selected_slot(&*host).map_or(0, |s| s as i32);
    let Some(tool) = tool_place(uuid, slot).stack(host) else { return false };
    if !crate::smeltery::casting_recipes::tag_items(&*host, "tconstruct:modifiable/interactable/left").contains(sid(&tool)) {
        return false;
    }
    general_interact(host, uuid, slot, Source::LeftClick)
}

fn client_keys() -> &'static Mutex<[bool; 2]> {
    static K: Mutex<[bool; 2]> = Mutex::new([false; 2]);
    &K
}

fn held_key(host: &dyn ClientHost, bits: u32) -> TipKey {
    let shift = bits & 1 != 0 || shift_down(host);
    let control = bits & 2 != 0 || host.is_key_down("key.keyboard.left.control") || host.is_key_down("key.keyboard.right.control");
    let alt = bits & 4 != 0 || host.is_key_down("key.keyboard.left.alt") || host.is_key_down("key.keyboard.right.alt");
    if shift {
        TipKey::Shift
    } else if control {
        TipKey::Control
    } else if alt {
        TipKey::Alt
    } else {
        TipKey::Normal
    }
}

/// ToolClientEvents: a press of the helmet or leggings key sends it to the server with the modifier key held.
pub(crate) fn input_key(host: &mut dyn ClientHost, modifiers: u32) {
    if host.local_player().is_none() {
        return;
    }
    let mut was = client_keys().lock().unwrap_or_else(|e| e.into_inner());
    for (i, id) in ["helmet_interact", "leggings_interact"].into_iter().enumerate() {
        let down = host.mod_key_mapping("tconstruct", id).ok().and_then(|k| k.is_down(&*host).ok()).unwrap_or(false);
        if down && !was[i] {
            let key = held_key(&*host, modifiers);
            let _ = host.send_payload_to_server(&armor_channel(), PayloadBytes(vec![i as u8, key.byte()]));
        }
        was[i] = down;
    }
}

/// ClientInteractionHandler.chestplateToolUse: an empty-hand use with a chestplate that has an interaction.
pub(crate) fn right_click_empty(host: &mut dyn ClientHost, hand: Hand) {
    if hand != Hand::Main {
        return;
    }
    let Some(p) = host.local_player() else { return };
    let Some(chest) = LivingRef::new(p.entity()).equipment(&*host, EquipmentSlot::Chest) else { return };
    if !tool_initialized(&chest) {
        return;
    }
    let _ = host.send_payload_to_server(&chest_channel(), PayloadBytes(Vec::new()));
}

/// ClientInteractionHandler.leftClickAir: a tool that acts on left click tells the server.
pub(crate) fn left_click_empty(host: &mut dyn ClientHost) {
    let Some(p) = host.local_player() else { return };
    let Some(tool) = LivingRef::new(p.entity()).hand_item(&*host, Hand::Main) else { return };
    if !tool_initialized(&tool) || Layout::of(&tool).total == 0 {
        return;
    }
    let _ = host.send_payload_to_server(&left_channel(), PayloadBytes(Vec::new()));
}

/// The tool's use in hand (ModifiableItem.use's GeneralInteractionModifierHook, RIGHT_CLICK): on the server the menu
/// opens or the selection moves; the client answers the same so the hand swings and nothing else starts.
pub(crate) fn right_click_item(host: HostSide, uuid: u128, hand: Hand, stack: &ItemStack) -> Option<InteractionResult> {
    if !tool_initialized(stack) {
        return None;
    }
    match host {
        HostSide::Server(h) => {
            ensure_ids(&*h);
            if crate::smeltery::casting_recipes::tag_items(&*h, "tconstruct:modifiable/armor").contains(sid(stack)) || is_launcher(stack) {
                return None;
            }
            let slot = if hand == Hand::Off { 40 } else { h.player(uuid).and_then(|p| p.selected_slot(&*h)).map_or(-1, |s| s as i32) };
            general_interact(h, uuid, slot, Source::RightClick).then_some(InteractionResult::Success)
        }
        HostSide::Client(h) => {
            ensure_ids(&*h);
            if crate::smeltery::casting_recipes::tag_items(&*h, "tconstruct:modifiable/armor").contains(sid(stack)) || is_launcher(stack) {
                return None;
            }
            general_would_act(&*h, uuid, stack, Source::RightClick).then_some(InteractionResult::Success)
        }
    }
}

/// Bows and crossbows draw on use (ModifiableLauncherItem.use asks no interaction hooks).
fn is_launcher(stack: &ItemStack) -> bool {
    matches!(sid(stack), super::ranged::LONGBOW | super::ranged::CROSSBOW)
}

/// InventorySlotMenuModule.overrideOtherStackedOnMe: a right click with an empty cursor on a tool in the player's
/// inventory (in the inventory screen or a Tinkers menu) opens it, after the click. Server side, global phase.
pub(crate) fn stacked_on_other(host: &mut dyn ServerHost, click: &mut mod_api::item::menu::StackedOnOther<'_>) -> bool {
    if click.direction != mod_api::item::menu::StackedOnOtherDirection::Event || click.action != ClickAction::Secondary || click.carried().is_some() {
        return false;
    }
    let Some(uuid) = click.player else { return false };
    let Some(tool) = click.clicked().cloned() else { return false };
    if !tool_initialized(&tool) {
        return false;
    }
    let layout = Layout::of(&tool);
    let slot_menu = tool_modifiers(&tool).iter().any(|(id, _)| modifier_of(id).is_some_and(|m| m.slot_menu));
    if layout.total == 0 && !slot_menu {
        return false;
    }
    let Some(menu) = host.player(uuid).and_then(|p| p.container_menu(&*host)) else { return false };
    // InventorySlotMenuModule.isValidContainer: the inventory, or a menu in `#tconstruct:tool_inventory_replacements`.
    let kind = menu.kind(&*host).flatten();
    let ok = match kind.as_deref() {
        None => true,
        Some(k) => MENUS.contains(&k) || super::station::STATIONS.iter().any(|s| *s == k) || k.starts_with("tconstruct:"),
    };
    if !ok {
        return false;
    }
    let Some(MenuSlotBacking::Player(index)) = menu.slot_backing(&*host, click.slot) else { return false };
    queue_open(uuid, index as i32);
    click.handled = true;
    true
}

// ---- Registration

pub(crate) fn register(r: &mut dyn Registrar) {
    for m in MENUS {
        r.menu_part(m, ToolMenu);
        if let Err(e) = r.register_menu_screen(m, Arc::new(menu_screen)) {
            tlog(&format!("{m}: no screen ({e})"));
        }
    }
    let ids = super::data::tool_item_ids(&super::data::table().json);
    for id in ids {
        let id: &'static str = Box::leak(id.into_boxed_str());
        r.item_capability_before_game(&ITEM_ITEMS, id, |_, place: &ItemPlace| Some(Box::new(ToolItems { place: place.clone() }) as Box<dyn ResourceHandler<ItemResource>>));
    }
    r.payload_handlers().registrar("1").play_to_server(armor_channel(), Arc::new(ArmorKey)).play_to_server(chest_channel(), Arc::new(ChestKey)).play_to_server(left_channel(), Arc::new(LeftKey));
    for (id, key) in [("helmet_interact", "key.keyboard.z"), ("leggings_interact", "key.keyboard.i")] {
        r.register_key_mapping(KeyRegistration::new(id, key).label(&format!("key.tconstruct.{id}")).category("key.categories.tconstruct").context(KeyConflictContext::InGame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::serde_json::json;

    fn table_of(v: &Value) -> impl Fn(&str) -> Option<InvModifier> + '_ {
        move |id: &str| parse_modifier(id, &v[id])
    }

    fn item(id: &str, n: i32) -> Compound {
        let mut c = Compound::new();
        ss(&mut c, "id", id);
        si(&mut c, "count", n);
        c
    }

    fn slots_of(p: &Compound, key: &str) -> Vec<i32> {
        list(p, key).iter().map(|c| gi(c, "Slot", -1)).collect()
    }

    #[test]
    fn slot_counts_follow_the_level() {
        let t = &crate::tools::data::table().json["modifiers"];
        let pocket = parse_modifier("tconstruct:pocket", &t["tconstruct:pocket"]).expect("pocket");
        assert_eq!(pocket.inv[0].key, "tconstruct:pockets");
        assert_eq!(pocket.inv[0].slots(6.0), 18);
        assert_eq!(pocket.inv[0].limit(6.0), 64);
        let belt = parse_modifier("tconstruct:tool_belt", &t["tconstruct:tool_belt"]).expect("belt");
        assert_eq!((belt.inv[0].slots(1.0), belt.inv[0].slots(3.0), belt.inv[0].slots(0.0)), (4, 6, 0));
        assert_eq!(belt.armor, vec![Armor::ToolBelt(vec![TipKey::Normal, TipKey::Control]), Armor::Menu(TipKey::Shift)]);
        let frame = parse_modifier("tconstruct:item_frame", &t["tconstruct:item_frame"]).expect("frame");
        assert_eq!((frame.inv[0].slots(2.0), frame.inv[0].limit(2.0)), (6, 1));
        let trick = parse_modifier("tconstruct:trick_quiver", &t["tconstruct:trick_quiver"]).expect("trick");
        assert!(trick.inv[0].quiver && trick.trick_quiver);
        assert_eq!((trick.inv[0].slots(1.0), trick.inv[0].limit(1.0)), (3, 32));
        let smelting = parse_modifier("tconstruct:smelting", &t["tconstruct:smelting"]).expect("smelting");
        assert_eq!(smelting.inv.len(), 2);
        assert_eq!(smelting.inv[1].key, "tconstruct:smelting_output");
        assert_eq!(smelting.inv[1].filter, Filter::Nothing);
        assert_eq!(smelting.smelting, Some(("minecraft:smelting".to_owned(), 10.0)));
        let table = parse_modifier("tconstruct:crafting_table", &t["tconstruct:crafting_table"]).expect("table");
        assert!(table.slot_menu && table.inv.is_empty());
    }

    #[test]
    fn the_layout_counts_modifiers_in_reverse() {
        let t = &crate::tools::data::table().json["modifiers"];
        let mods = vec![("tconstruct:shield_strap".to_owned(), 2), ("tconstruct:tool_belt".to_owned(), 1), ("tconstruct:pocket".to_owned(), 1)];
        let l = Layout::from_mods(&mods, &table_of(t));
        let order: Vec<(&str, usize, usize)> = l.sections.iter().map(|s| (s.modifier.as_str(), s.start, s.count)).collect();
        assert_eq!(order, vec![("tconstruct:pocket", 0, 3), ("tconstruct:tool_belt", 3, 4), ("tconstruct:shield_strap", 7, 2)]);
        assert_eq!(l.total, 9);
        assert_eq!(l.at(5).map(|(s, i)| (s.modifier.as_str(), i)), Some(("tconstruct:tool_belt", 2)));
        assert!(l.at(9).is_none());
    }

    #[test]
    fn filters_follow_mantle() {
        let has = |t: &str, i: &str| t == "tconstruct:throwable" && i == "minecraft:snowball";
        let sleeves = Filter::parse(&json!({"type": "mantle:tag", "tag": "tconstruct:throwable"}));
        assert!(sleeves.test("minecraft:snowball", &has));
        assert!(!sleeves.test("minecraft:stone", &has));
        assert!(Filter::parse(&Value::Null).test("minecraft:stone", &has));
        let inv = Filter::parse(&json!({"type": "mantle:inverted", "inverted_type": "mantle:set", "items": ["minecraft:stone"]}));
        assert!(!inv.test("minecraft:stone", &has) && inv.test("minecraft:dirt", &has));
        let mut tags = Vec::new();
        sleeves.tags(&mut tags);
        assert_eq!(tags, vec!["tconstruct:throwable".to_owned()]);
    }

    #[test]
    fn storage_round_trips_in_slot_order() {
        let mut p = Compound::new();
        raw_set(&mut p, "tconstruct:pockets", 2, 3, Some(item("minecraft:stone", 5)));
        raw_set(&mut p, "tconstruct:pockets", 0, 3, Some(item("minecraft:dirt", 1)));
        raw_set(&mut p, "tconstruct:pockets", 1, 3, Some(item("minecraft:sand", 2)));
        assert_eq!(slots_of(&p, "tconstruct:pockets"), vec![0, 1, 2]);
        assert_eq!(raw_get(&p, "tconstruct:pockets", 2, 3).and_then(|c| gs(&c, "id")), Some("minecraft:stone".to_owned()));
        // Past the slots: nothing read or written.
        raw_set(&mut p, "tconstruct:pockets", 3, 3, Some(item("minecraft:gold_ingot", 1)));
        assert!(raw_get(&p, "tconstruct:pockets", 3, 3).is_none());
        assert!(raw_get(&p, "tconstruct:pockets", 2, 2).is_none());
        raw_set(&mut p, "tconstruct:pockets", 1, 3, Some(item("minecraft:gravel", 4)));
        assert_eq!(raw_get(&p, "tconstruct:pockets", 1, 3).map(|c| gi(&c, "count", 0)), Some(4));
        raw_set(&mut p, "tconstruct:pockets", 1, 3, None);
        assert_eq!(slots_of(&p, "tconstruct:pockets"), vec![0, 2]);
        // Emptying an absent key writes nothing.
        raw_set(&mut p, "tconstruct:other", 0, 1, None);
        assert!(!p.contains_key(&js("tconstruct:other")));
    }

    #[test]
    fn selection_cycles_through_filled_slots() {
        assert_eq!(select_next(0, &[true, false, true]), Some(2));
        assert_eq!(select_next(2, &[true, false, true]), Some(3));
        assert_eq!(select_next(3, &[true, false, true]), Some(0));
        assert_eq!(select_next(3, &[false, false, false]), None);
        assert_eq!(select_next(0, &[true]), Some(1));
    }

    #[test]
    fn geometry_matches_java() {
        let g = Geometry { craft: Craft::None, count: 18, offhand: false, tool_slot: 37 };
        let s = g.slot_places();
        assert_eq!(s[0], Some([8.0, 18.0]));
        assert_eq!(s[17], Some([152.0, 36.0]));
        assert_eq!(s[18], None);
        assert_eq!((g.height(), g.inventory_y()), (149.0, 67.0));
        let c = Geometry { craft: Craft::Full, count: 4, offhand: true, tool_slot: 37 };
        let s = c.slot_places();
        assert_eq!(s[0], Some([124.0, 23.0]));
        assert_eq!(s[1], Some([30.0, 5.0]));
        assert_eq!(s[10], Some([8.0, 72.0]));
        assert_eq!(s[c.offhand_slot()], Some([80.0, 72.0]));
        assert_eq!(c.height(), 113.0 + 18.0 + 54.0);
        let w = Geometry { craft: Craft::Inventory, count: 0, offhand: false, tool_slot: 0 };
        let s = w.slot_places();
        assert_eq!((s[0], s[1]), (Some([108.0, 28.0]), Some([52.0, 18.0])));
        assert_eq!(Craft::Full.container_slots(), 10 + MAX_SLOTS + 1);
    }

    #[test]
    fn extra_bytes_round_trip() {
        let g = Geometry { craft: Craft::Full, count: 3, offhand: true, tool_slot: 40 };
        let pats = vec![Some("tconstruct:tool_belt".to_owned()), None, Some("tconstruct:shield_plus".to_owned())];
        assert_eq!(decode_extra(&encode_extra(&g, &pats)), Some((g, pats)));
        assert!(decode_extra(&[2, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn cooking_counts_down() {
        assert_eq!(cook_step(200, 10.0), (190, false));
        assert_eq!(cook_step(10, 10.0), (10, true));
        assert_eq!(cook_step(-1, 10.0), (-1, false));
    }

    #[test]
    fn menu_files_match_the_geometry() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/tconstruct/sunrise/menu");
        for (m, c) in [(MENU_PLAIN, Craft::None), (MENU_WORKBENCH, Craft::Inventory), (MENU_CRAFTING, Craft::Full)] {
            let f = root.join(format!("{}.json", m.trim_start_matches("tconstruct:")));
            let doc: Value = mod_api::serde_json::from_str(&std::fs::read_to_string(&f).expect("menu file")).expect("menu json");
            assert_eq!(doc["slots"].as_u64(), Some(c.container_slots() as u64), "{m}");
            assert_eq!(doc["owned_slots"].as_array().map(Vec::len), Some(c.container_slots()), "{m}");
            assert!(doc.get("crafting").is_none(), "{m}: owned slots can't have a crafting grid");
        }
    }
}
