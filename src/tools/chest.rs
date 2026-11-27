//! The Tinkers' chests (TinkerTables): the tinker's chest, the part chest and the cast chest.
//!
//! - Their block entities (TinkersChestBlockEntity, PartChestBlockEntity, CastChestBlockEntity) and item handlers:
//!   the tinker's chest 64 slots of 16 (TinkersChestItemHandler); the part chest 256 slots of 8 that take only
//!   `#tconstruct:chest_parts`, the cast chest 256 of 4 that take only `#tconstruct:casts` (ScalingChestItemHandler:
//!   an item already in one slot goes only to that slot, by item and components for parts, by item for casts).
//!   Hoppers and pipes reach them through `ITEMS` with these rules (AbstractChestBlockEntity's capability on every side).
//! - TinkerChestContainerMenu and TinkerChestScreen/ScalingChestScreen: the slots in 8 columns, 4 rows shown, a
//!   slider for more; the part and cast chests show their used slots and one more row's start (the visual size: the
//!   last filled slot plus two). The scroll is the client's own, as Java's slider.
//! - ChestBlock.use: a held item goes into the part or cast chest (ItemHandlerHelper.insertItem) when any fits, else
//!   the chest opens; the tinker's chest always opens.
//! - Breaking: the tinker's and part chests drop their items (ChestBlock's `dropsItems`); the cast chest keeps them
//!   in its item (its loot copies `Items` to `TinkerData.Items`) and gets them back when placed (setPlacedBy).
//! - The tinker's chest is dyeable (TinkersChestBlockItem is a DyeableLeatherItem): its colour goes to the block
//!   entity when placed and back to the dropped item. In the world it is drawn in the default colour: block tints
//!   can't read a block entity (BlockAndTintGetter has no block entity on ba1f24e).
//! - No comparator output: Java's chests have none.

use crate::smeltery::util::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) const TINKERS_CHEST: &str = "tconstruct:tinkers_chest";
pub(crate) const PART_CHEST: &str = "tconstruct:part_chest";
pub(crate) const CAST_CHEST: &str = "tconstruct:cast_chest";
pub(crate) const CHESTS: [&str; 3] = [TINKERS_CHEST, PART_CHEST, CAST_CHEST];
/// The tinker's chest's menu (64 slots) and the part and cast chests' (256): Java's one `tinker_chest` menu type
/// sized by its handler.
pub(crate) const TINKERS_MENU: &str = "tconstruct:tinkers_chest";
pub(crate) const SCALING_MENU: &str = "tconstruct:tinker_chest";
/// TinkersChestBlockEntity.DEFAULT_COLOR.
pub(crate) const DEFAULT_COLOR: u32 = 0x40_7686;

const BLANK: &str = "tconstruct:gui/blank_extra_row";
/// DynamicContainerScreen: 7, 17 into the window, 162 x (54 + 18); 8 columns of 18 beside the 12-wide slider.
const COLUMNS: usize = 8;
const ROWS: usize = 4;
const MODULE: [f32; 4] = [7.0, 17.0, 162.0, 72.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Tinkers,
    Part,
    Cast,
}

impl Kind {
    pub(crate) fn of_block(block: &str) -> Option<Kind> {
        match block {
            TINKERS_CHEST => Some(Kind::Tinkers),
            PART_CHEST => Some(Kind::Part),
            CAST_CHEST => Some(Kind::Cast),
            _ => None,
        }
    }

    fn of_entity(id: &str) -> Option<Kind> {
        Kind::of_block(id)
    }

    pub(crate) fn slots(self) -> usize {
        if self == Kind::Tinkers { 64 } else { 256 }
    }

    /// getSlotLimit.
    pub(crate) fn limit(self) -> u32 {
        match self {
            Kind::Tinkers => 16,
            Kind::Part => 8,
            Kind::Cast => 4,
        }
    }

    fn tag(self) -> Option<&'static str> {
        match self {
            Kind::Tinkers => None,
            Kind::Part => Some("tconstruct:chest_parts"),
            Kind::Cast => Some("tconstruct:casts"),
        }
    }

    fn menu(self) -> &'static str {
        if self == Kind::Tinkers { TINKERS_MENU } else { SCALING_MENU }
    }

    /// ScalingChestItemHandler.isItemValid's match: ItemStack.isSameItemSameTags for parts, isSameItem for casts.
    fn same(self, held: &ItemStack, offered: &ItemStack) -> bool {
        match self {
            Kind::Tinkers => false,
            Kind::Part => held.same_item(offered) && held.same_components(offered),
            Kind::Cast => held.same_item(offered),
        }
    }
}

/// IItemHandler.isItemValid: the tinker's chest takes anything; the part and cast chests an item already in a slot only
/// in that slot, else one in their tag (`tagged`).
pub(crate) fn may_hold(kind: Kind, items: &[Option<ItemStack>], slot: usize, stack: &ItemStack, tagged: bool) -> bool {
    if kind == Kind::Tinkers {
        return true;
    }
    admits(items.iter().position(|s| s.as_ref().is_some_and(|s| kind.same(s, stack))), slot, tagged)
}

/// ScalingChestItemHandler.isItemValid once the first slot holding the same item (`found`) is known.
pub(crate) fn admits(found: Option<usize>, slot: usize, tagged: bool) -> bool {
    match found {
        Some(i) => i == slot,
        None => tagged,
    }
}

/// IScalingContainer.getVisualSize: the tinker's chest all 64; a scaling chest its last filled slot plus two (one with
/// none), at most its slots (ScalingChestItemHandler.onLoad and updateVisualSize keep it so).
pub(crate) fn visual_size(kind: Kind, items: &[Option<ItemStack>]) -> usize {
    if kind == Kind::Tinkers {
        return kind.slots();
    }
    let last = items.iter().rposition(Option::is_some);
    last.map_or(1, |l| l + 2).min(kind.slots())
}

/// The slider's highest row (DynamicContainerScreen.updateSlider: `(count - 1) / columns - rows + 1`, none while
/// everything shows).
pub(crate) fn max_scroll(count: usize) -> usize {
    if count > COLUMNS * ROWS { (count - 1) / COLUMNS + 1 - ROWS } else { 0 }
}

/// Where slot `i` shows with the slider at `scroll` (updateSlots: one in from the module), None out of view.
pub(crate) fn slot_at(i: usize, scroll: usize, count: usize) -> Option<[f32; 2]> {
    let first = scroll.min(max_scroll(count)) * COLUMNS;
    let last = count.min(first + COLUMNS * ROWS);
    if i < first || i >= last {
        return None;
    }
    let k = i - first;
    Some([MODULE[0] + 1.0 + ((k % COLUMNS) * 18) as f32, MODULE[1] + 1.0 + ((k / COLUMNS) * 18) as f32])
}

fn in_tag(host: &dyn Host, stack: &ItemStack, tag: &str) -> bool {
    let Ok(id) = Identifier::parse(tag) else { return false };
    let tags = host.tags();
    tags.key(&id).and_then(|k| tags.is_in_tag(stack.item(), k.typed::<ItemKey>())).unwrap_or(false)
}

fn tagged(host: &dyn Host, kind: Kind, stack: &ItemStack) -> bool {
    kind.tag().is_none_or(|t| in_tag(host, stack, t))
}

pub(crate) fn container(block: &str) -> Option<ModContainer> {
    let kind = Kind::of_block(block)?;
    let n = kind.slots();
    let all: Vec<usize> = (0..n).collect();
    Some(ModContainer { slots: n, faces: std::array::from_fn(|_| all.clone()), inputs: all.clone(), outputs: all, insert_rules: Vec::new(), menu: Some(kind.menu().to_owned()) })
}

fn read_items(host: &dyn Host, entity: BlockEntityRef, n: usize) -> Vec<Option<ItemStack>> {
    (0..n).map(|i| entity.item_slot(host, i as u32).ok().flatten()).collect()
}

// ---- The item handler (hoppers, pipes)

struct ChestItems {
    entity: BlockEntityRef,
    kind: Kind,
}

impl ResourceHandler<ItemResource> for ChestItems {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.kind.slots()
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        let s = self.entity.item_slot(&*host, index as u32).ok().flatten()?;
        Some(ItemResource::of(&s))
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u32 {
        self.entity.item_slot(&*host, index as u32).ok().flatten().map_or(0, |s| s.count())
    }
    fn capacity(&self, host: &mut dyn ServerHost, _index: usize, resource: Option<&ItemResource>) -> u32 {
        // ItemStackHandler.getStackLimit: the slot's limit and the item's own.
        let Some(resource) = resource else { return self.kind.limit() };
        max_stack(&*host, resource.as_stack()).min(self.kind.limit())
    }
    fn insert_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        Ok((|| {
            let stack = resource.as_stack();
            if index >= self.kind.slots() || amount == 0 {
                return 0;
            }
            let items = if self.kind == Kind::Tinkers { Vec::new() } else { read_items(&*host, self.entity, self.kind.slots()) };
            if !may_hold(self.kind, &items, index, stack, tagged(&*host, self.kind, stack)) {
                return 0;
            }
            let max = max_stack(&*host, stack).min(self.kind.limit());
            let have = self.entity.item_slot(&*host, index as u32).ok().flatten();
            let (now, k) = match &have {
                None => (0, amount.min(max)),
                Some(h) if resource.matches(h) => (h.count(), amount.min(max.saturating_sub(h.count()))),
                Some(_) => return 0,
            };
            if k == 0 {
                return 0;
            }
            let Some(new) = resource.to_stack(now + k) else { return 0 };
            if self.entity.set_item_slot(host, tx, index as u32, Some(new)).unwrap_or(false) { k } else { 0 }
        })())
    }
    fn extract_at(&self, host: &mut dyn ServerHost, tx: &TransactionContext, index: usize, resource: &ItemResource, amount: u32) -> Result<u32, TransactionError<Overanswered>> {
        Ok((|| {
            if index >= self.kind.slots() || amount == 0 {
                return 0;
            }
            let Some(s) = self.entity.item_slot(&*host, index as u32).ok().flatten() else { return 0 };
            if !resource.matches(&s) {
                return 0;
            }
            let n = s.count().min(amount);
            let rest = s.clone().shrink(n);
            if self.entity.set_item_slot(host, tx, index as u32, rest).unwrap_or(false) { n } else { 0 }
        })())
    }
}

fn chest_items(level: &dyn LevelHost, _at: BlockSide, state: BlockState, entity: BlockEntityRef, offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<ItemResource>>) {
    let Some(kind) = level.state_block(state).and_then(Kind::of_block) else { return };
    offer.offer(move || Box::new(ChestItems { entity, kind }));
}

/// ItemHandlerHelper.insertItem: `stack` into the chest's slots in order; what is left.
fn insert_all(host: &mut dyn ServerHost, kind: Kind, entity: BlockEntityRef, stack: ItemStack) -> Option<ItemStack> {
    let handler = ChestItems { entity, kind };
    let resource = ItemResource::of(&stack);
    let mut left = stack.count();
    for i in 0..kind.slots() {
        if left == 0 {
            break;
        }
        let moved = host.transaction(|host, tx| match handler.insert_at(host, tx, i, &resource, left) {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(()),
        });
        if let Ok(n) = moved {
            left -= n;
        }
    }
    with_count(&stack, left)
}

// ---- Keeping the cast chest's items and the tinker's chest's colour in the dropped item

#[derive(Default)]
struct Kept {
    items: Vec<Compound>,
    color: Option<i32>,
}

/// What `pre_remove_side_effects` saw, for the drop that follows (`block_drops`), by position.
static KEPT: Mutex<Option<HashMap<Pos, Kept>>> = Mutex::new(None);

fn kept<R>(f: impl FnOnce(&mut HashMap<Pos, Kept>) -> R) -> R {
    f(KEPT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// One stack as ItemStackHandler.serializeNBT's entry (`Slot`, then the item as the game's codec writes it).
fn encode(slot: usize, s: &ItemStack) -> Option<Compound> {
    let id = key_id(s.item());
    if id.is_empty() {
        return None;
    }
    let mut c = Compound::new();
    c.insert(js("Slot"), Tag::Int(slot as i32));
    c.insert(js("id"), Tag::String(js(id)));
    c.insert(js("count"), Tag::Int(s.count() as i32));
    let mut patch = s.components().map(|p| p.as_nbt().clone()).unwrap_or_default();
    if s.damage() > 0 {
        patch.insert(js("minecraft:damage"), Tag::Int(s.damage() as i32));
    }
    if !patch.is_empty() {
        c.insert(js("components"), Tag::Compound(patch));
    }
    Some(c)
}

fn color_of(stack: &ItemStack) -> Option<i32> {
    match component(stack, "minecraft:dyed_color")? {
        Tag::Int(c) => Some(c),
        Tag::Compound(c) => match c.get(&js("rgb")) {
            Some(Tag::Int(v)) => Some(*v),
            _ => None,
        },
        _ => None,
    }
}

/// `block_drops`: the cast chest's items into its item (`TinkerData.Items`), the tinker's chest's colour
/// (`dyed_color`).
pub(crate) fn block_drops(level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) {
    let Some(block) = level.state_block(event.state).map(str::to_owned) else { return };
    if Kind::of_block(&block).is_none() {
        return;
    }
    let Some(k) = kept(|m| m.remove(&[event.pos.x, event.pos.y, event.pos.z])) else { return };
    for i in 0..event.drops.len() {
        let Some(mut d) = event.drops.get_mut(i) else { continue };
        if !d.stack().is_some_and(|s| key_id(s.item()) == block) {
            continue;
        }
        let Some(mut stack) = d.stack().and_then(|s| s.project()) else { continue };
        if !k.items.is_empty() {
            let mut data = custom_data(&stack);
            let mut tinker = gc(&data, "TinkerData").cloned().unwrap_or_default();
            tinker.insert(js("Items"), Tag::List(k.items.iter().cloned().map(Tag::Compound).collect()));
            data.insert(js("TinkerData"), Tag::Compound(tinker));
            set_custom_data(&mut stack, data);
        }
        if let Some(c) = k.color {
            set_component(&mut stack, "minecraft:dyed_color", Some(Tag::Int(c)));
        }
        let _ = d.set_stack(stack);
        break;
    }
}

// ---- The client: the chest's screen

#[derive(Clone)]
struct Open {
    menu: String,
    kind: Kind,
    scroll: usize,
    drag: bool,
    origin: [f32; 2],
    count: usize,
}

static CLIENT: Mutex<Option<Open>> = Mutex::new(None);

fn client<R>(f: impl FnOnce(&mut Option<Open>) -> R) -> R {
    f(&mut CLIENT.lock().unwrap_or_else(|e| e.into_inner()))
}

fn menu_screen(host: &dyn ClientHost, open: MenuScreenOpen<'_>) -> Option<MenuScreen> {
    let block = open.block?.to_owned();
    let kind = Kind::of_block(&block)?;
    let _ = host;
    let n = kind.slots();
    let count = if kind == Kind::Tinkers { n } else { COLUMNS * ROWS };
    let slots = (0..n).map(|i| slot_at(i, 0, count).map(crate::slot_at)).collect();
    client(|c| *c = Some(Open { menu: open.menu.to_owned(), kind, scroll: 0, drag: false, origin: [0.0, 0.0], count }));
    // TinkerChestScreen: 176 x 184 (BLANK_BACK_PLUS_1), the inventory at 102 (getInventoryYOffset); the title and
    // the inventory's name where MultiModuleScreen puts them.
    let layout = MenuScreenLayout {
        width: 176.0,
        height: 184.0,
        slots,
        inventory_y: 102.0,
        inventory_x: 8.0,
        title_label: Some([8.0, 6.0]),
        inventory_label: Some([8.0, 90.0]),
        own_background: true,
        ..MenuScreenLayout::default()
    };
    Some(MenuScreen::new(layout).with_draw(|host, frame, draw| draw_screen(host, draw, frame.origin)))
}

fn draw_screen(host: &dyn ClientHost, draw: &mut dyn DrawContext, o: [f32; 2]) {
    let Some(mut open) = client(|c| c.clone()) else { return };
    // ScalingChestScreen.update: the visual size from the menu's slots as the server sent them.
    if open.kind != Kind::Tinkers {
        let menu = host.local_player().and_then(|p| p.container_menu(host));
        let items: Vec<Option<ItemStack>> = (0..open.kind.slots()).map(|i| menu.and_then(|m| m.slot(host, i)).flatten()).collect();
        open.count = visual_size(open.kind, &items);
    }
    open.scroll = open.scroll.min(max_scroll(open.count));
    open.origin = o;
    client(|c| {
        if let Some(c) = c.as_mut() {
            c.count = open.count;
            c.scroll = open.scroll;
            c.origin = o;
        }
    });
    draw.sprite(BLANK, [0.0, 0.0, 176.0, 184.0], [o[0], o[1], 176.0, 184.0], None);
    // DynamicContainerScreen.renderBg: full rows, then the last one's slots and the empty rest.
    let first = open.scroll * COLUMNS;
    let last = open.count.min(first + COLUMNS * ROWS);
    let full = (last - first) / COLUMNS;
    let row_w = (COLUMNS * 18) as f32;
    let (mx, my) = (o[0] + MODULE[0], o[1] + MODULE[1]);
    for r in 0..full {
        super::side_inv::tile(draw, [7.0, 7.0, 18.0, 18.0], [mx, my + (r * 18) as f32, row_w, 18.0]);
    }
    let rest = (last - first) % COLUMNS;
    if rest > 0 {
        let y = my + (full * 18) as f32;
        let used = (rest * 18) as f32;
        super::side_inv::tile(draw, [7.0, 7.0, 18.0, 18.0], [mx, y, used, 18.0]);
        super::side_inv::tile(draw, [25.0, 7.0, 18.0, 18.0], [mx + used, y, row_w - used, 18.0]);
    }
    let max = max_scroll(open.count);
    if max > 0 {
        super::side_inv::draw_slider(draw, [mx + MODULE[2] - 12.0, my], MODULE[3], open.scroll as f32 / max as f32, open.drag);
    }
    for i in 0..open.kind.slots() {
        let _ = host.set_screen_slot(&open.menu, i, slot_at(i, open.scroll, open.count));
    }
}

pub(crate) fn screen_closing(menu: Option<&str>) {
    if matches!(menu, Some(TINKERS_MENU | SCALING_MENU)) {
        client(|c| *c = None);
    }
}

pub(crate) fn screen_init(screen: &ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    if !matches!(screen.menu, Some(TINKERS_MENU | SCALING_MENU)) || client(|c| c.is_none()) {
        return;
    }
    client(|c| {
        if let Some(o) = c.as_mut() {
            o.origin = [screen.rect[0], screen.rect[1]];
        }
    });
    widgets.add_widget(Box::new(Slider));
}

fn set_from(open: &mut Open, y: f32) {
    let max = max_scroll(open.count);
    let t = ((y - open.origin[1] - MODULE[1] - 7.5) / (MODULE[3] - 15.0)).clamp(0.0, 1.0);
    open.scroll = (t * max as f32).round() as usize;
}

/// The slider (DynamicContainerScreen.handleMouseClicked / ClickMove / Released / Scrolled): clicks on the bar move
/// it, the wheel over the slots scrolls; clicks on the slots fall through.
struct Slider;

impl ScreenWidget for Slider {
    fn bounds(&self) -> [f32; 4] {
        client(|c| c.as_ref().map_or([0.0; 4], |o| [o.origin[0] + MODULE[0], o.origin[1] + MODULE[1], MODULE[2], MODULE[3]]))
    }

    fn mouse_clicked(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32, _double: bool) -> bool {
        client(|c| {
            let Some(open) = c.as_mut() else { return false };
            let x = open.origin[0] + MODULE[0] + MODULE[2] - 12.0;
            let y = open.origin[1] + MODULE[1];
            if button != 0 || max_scroll(open.count) == 0 || mouse[0] < x || mouse[0] >= x + 12.0 || mouse[1] < y || mouse[1] >= y + MODULE[3] {
                return false;
            }
            open.drag = true;
            set_from(open, mouse[1]);
            true
        })
    }

    fn mouse_released(&mut self, _host: &mut dyn ClientHost, _mouse: [f32; 2], _button: i32, _modifiers: u32) -> bool {
        client(|c| c.as_mut().is_some_and(|o| std::mem::take(&mut o.drag)))
    }

    fn mouse_dragged(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], _button: i32, _delta: [f32; 2], _modifiers: u32) -> bool {
        client(|c| {
            let Some(open) = c.as_mut().filter(|o| o.drag) else { return false };
            set_from(open, mouse[1]);
            true
        })
    }

    fn mouse_scrolled(&mut self, _host: &mut dyn ClientHost, _mouse: [f32; 2], scroll: [f64; 2], _modifiers: u32) -> bool {
        client(|c| {
            let Some(open) = c.as_mut() else { return false };
            let max = max_scroll(open.count);
            if max == 0 {
                return false;
            }
            if scroll[1] > 0.0 {
                open.scroll = open.scroll.saturating_sub(1);
            } else if scroll[1] < 0.0 {
                open.scroll = (open.scroll + 1).min(max);
            }
            true
        })
    }
}

// ---- Registration and the parts

#[derive(Default)]
pub(crate) struct Chests;

pub(crate) fn register(r: &mut dyn Registrar) {
    for block in CHESTS {
        let key = r.block_entity_type(block).blocks(&[block]).build();
        r.block_entity_part(&key, Chests).expect("the chests' block entity types are native");
        r.block_entity_capability_before_game(&ITEMS, &key, chest_items);
    }
    for m in [TINKERS_MENU, SCALING_MENU] {
        r.menu_part(m, Chests);
        if let Err(e) = r.register_menu_screen(m, std::sync::Arc::new(menu_screen)) {
            tlog(&format!("{m}: no screen ({e})"));
        }
    }
}

fn open_chest(host: &mut dyn ServerHost, player: u128, pos: Pos) -> Option<InteractionResult> {
    let p = host.player(player)?;
    let level = p.level(&*host)?;
    let entity = host.block_entity(level, pos)?;
    let block = block_id(&*host, level, pos);
    pad_slots(host, entity, &block);
    match p.open_menu(host, entity) {
        Ok(true) => Some(InteractionResult::Success),
        _ => None,
    }
}

#[mod_api::sunrise_part]
impl BlockPart for Chests {
    fn use_without_item(&self, side: HostSide<'_>, event: &mut UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        // Opens on the server; the client answers SUCCESS too, so it never predicts placing anything.
        let host = match side {
            HostSide::Server(host) => host,
            HostSide::Client(_) => return Some(InteractionResult::Success),
        };
        open_chest(host, event.click.player, event.click.pos)
    }

    /// ChestBlock.use: a held item into the part or cast chest if any of it fits, else (and always for the tinker's
    /// chest) the chest opens. The part and cast chests answer SUCCESS on both sides (the server inserts or opens),
    /// the tinker's chest goes on to `use_without_item`; nothing is placed.
    fn use_item_on(&self, side: HostSide<'_>, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let host = match side {
            HostSide::Server(host) => host,
            HostSide::Client(host) => {
                let block = here(&*host).map(|l| block_id(&*host, l, event.click.pos)).unwrap_or_default();
                return Some(if Kind::of_block(&block) == Some(Kind::Tinkers) { InteractionResult::TryWithEmptyHand } else { InteractionResult::Success });
            }
        };
        ensure_ids(&*host);
        let level = here(&*host)?;
        let pos = event.click.pos;
        let block = block_id(&*host, level, pos);
        let kind = Kind::of_block(&block)?;
        if kind == Kind::Tinkers {
            return Some(InteractionResult::TryWithEmptyHand);
        }
        if let Some(held) = event.click.stack.cloned()
            && let Some(entity) = host.block_entity(level, pos)
        {
            pad_slots(host, entity, &block);
            let before = held.count();
            let left = insert_all(host, kind, entity, held);
            if left.as_ref().map_or(0, ItemStack::count) < before {
                if let Some(p) = host.player(event.click.player) {
                    let _ = LivingRef::new(p.entity()).set_hand_item(host, event.click.hand, left);
                }
                return Some(InteractionResult::Success);
            }
        }
        open_chest(host, event.click.player, pos).or(Some(InteractionResult::Success))
    }

    /// ChestBlock.setPlacedBy: the item's `TinkerData.Items` into the chest; TinkersChestBlockItem's colour.
    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut SetPlacedByEvent<'_>) {
        let Some(stack) = event.stack.cloned() else { return };
        ensure_ids(&*host);
        let Some(entity) = host.block_entity(event.level, event.pos) else { return };
        let block = block_id(&*host, event.level, event.pos);
        let Some(kind) = Kind::of_block(&block) else { return };
        if kind == Kind::Tinkers
            && let Some(c) = color_of(&stack)
        {
            let mut n = Compound::new();
            si(&mut n, "color", c);
            let _ = entity.merge_data(host, n);
        }
        let data = custom_data(&stack);
        let Some(Tag::List(list)) = gc(&data, "TinkerData").and_then(|t| t.get(&js("Items"))).cloned() else { return };
        pad_slots(host, entity, &block);
        for t in list {
            let Tag::Compound(c) = t else { continue };
            let slot = gi(&c, "Slot", -1);
            if slot < 0 || slot as usize >= kind.slots() {
                continue;
            }
            if let Some(s) = ItemStack::from_nbt(&*host, &c) {
                let _ = host.transaction(|host, tx| if entity.set_item_slot(host, tx, slot as u32, Some(s)).unwrap_or(false) { Ok(()) } else { Err(()) });
            }
        }
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for Chests {
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        pad_on_load(&mut event.subject);
    }

    fn block_entity(&self, _level: LevelSide, _event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    /// The world's inserts without a handler (`STORAGE`, commands): the same rules, tags from the last host read.
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        let kind = Kind::of_entity(event.entity.id())?;
        if kind == Kind::Tinkers {
            return Some(true);
        }
        let tagged = TAGGED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|t| t.get(&(kind as u8, event.stack.item())).copied().unwrap_or(false));
        Some(may_hold(kind, &event.entity.items, event.slot, event.stack, tagged))
    }

    /// InventoryBlock.onRemove with ChestBlock's `dropsItems`: the cast chest keeps its items (for its loot); the
    /// tinker's chest's colour goes to its drop.
    fn pre_remove_side_effects(&self, _level: &mut dyn LevelRandomHost, event: &mut PreRemoveSideEffectsEvent<'_>) {
        let Some(kind) = Kind::of_entity(event.entity.id()) else { return };
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let mut k = Kept::default();
        if kind == Kind::Cast {
            event.effects.set_keep_contents(true);
            k.items = (0..event.entity.item_slots().min(kind.slots())).filter_map(|i| event.entity.copy_item_slot(i as u32).and_then(|s| encode(i, &s))).collect();
        }
        if kind == Kind::Tinkers
            && let Some(Tag::Int(c)) = event.entity.nbt().get(&js("color"))
        {
            k.color = Some(*c);
        }
        kept(|m| {
            if m.len() > 64 {
                m.clear();
            }
            m.insert(pos, k);
        });
    }
}

/// Whether an item is in a scaling chest's tag, by (kind, item), as the last host-side check found it (for
/// `can_place_item`, which gets no host).
static TAGGED: Mutex<Option<HashMap<(u8, ItemKey), bool>>> = Mutex::new(None);

fn remember_tag(kind: Kind, item: ItemKey, v: bool) {
    TAGGED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert((kind as u8, item), v);
}

#[mod_api::sunrise_part]
impl MenuPart for Chests {
    /// SmartItemHandlerSlot over the chest's handler: its isItemValid and getSlotLimit.
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if !matches!(event.container, MenuContainer::Main) {
            return;
        }
        let kind = if event.menu == TINKERS_MENU {
            Kind::Tinkers
        } else {
            let block = event.context.pos.and_then(|p| here(host).map(|l| block_id(host, l, p)));
            match block.as_deref().and_then(Kind::of_block) {
                Some(k) => k,
                None => return,
            }
        };
        event.max_stack = event.max_stack.min(kind.limit());
        if kind == Kind::Tinkers {
            return;
        }
        let tagged = tagged(host, kind, event.stack);
        remember_tag(kind, event.stack.item(), tagged);
        let items: Vec<Option<ItemStack>> = (0..kind.slots()).map(|i| event.context.slot(MenuContainer::Main, i)).collect();
        event.may_place &= may_hold(kind, &items, event.slot, event.stack, tagged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_size_is_the_last_filled_slot_plus_two() {
        assert_eq!(visual_size(Kind::Part, &[]), 1);
        assert_eq!(visual_size(Kind::Part, &vec![None; 256]), 1);
        assert_eq!(visual_size(Kind::Tinkers, &vec![None; 64]), 64);
        assert_eq!(max_scroll(1), 0);
        assert_eq!(max_scroll(32), 0);
        assert_eq!(max_scroll(33), 1);
        assert_eq!(max_scroll(64), 4);
        assert_eq!(max_scroll(256), 28);
    }

    #[test]
    fn slots_show_eight_by_four_from_the_scroll() {
        assert_eq!(slot_at(0, 0, 64), Some([8.0, 18.0]));
        assert_eq!(slot_at(9, 0, 64), Some([26.0, 36.0]));
        assert_eq!(slot_at(31, 0, 64), Some([8.0 + 7.0 * 18.0, 18.0 + 3.0 * 18.0]));
        assert_eq!(slot_at(32, 0, 64), None);
        assert_eq!(slot_at(8, 1, 64), Some([8.0, 18.0]));
        assert_eq!(slot_at(7, 1, 64), None);
        // A part chest with 3 slots shown: only those.
        assert_eq!(slot_at(2, 0, 3), Some([44.0, 18.0]));
        assert_eq!(slot_at(3, 0, 3), None);
        // The scroll is held to the last full view.
        assert_eq!(slot_at(63, 99, 64), Some([8.0 + 7.0 * 18.0, 18.0 + 3.0 * 18.0]));
    }

    #[test]
    fn kinds_follow_the_java_handlers() {
        assert_eq!((Kind::Tinkers.slots(), Kind::Tinkers.limit()), (64, 16));
        assert_eq!((Kind::Part.slots(), Kind::Part.limit()), (256, 8));
        assert_eq!((Kind::Cast.slots(), Kind::Cast.limit()), (256, 4));
        assert_eq!(Kind::of_block("tconstruct:cast_chest"), Some(Kind::Cast));
        assert_eq!(Kind::Part.menu(), SCALING_MENU);
        assert_eq!(Kind::Tinkers.menu(), TINKERS_MENU);
        // New and untagged: refused; new and tagged: any slot; already held: only its own slot, tagged or not.
        assert!(!admits(None, 1, false));
        assert!(admits(None, 1, true));
        assert!(admits(Some(4), 4, false));
        assert!(!admits(Some(4), 5, true));
    }

    #[test]
    fn container_matches_the_menu_size() {
        for (block, n) in [(TINKERS_CHEST, 64), (PART_CHEST, 256), (CAST_CHEST, 256)] {
            let c = container(block).expect("a chest");
            assert_eq!(c.slots, n);
            assert!(c.faces.iter().all(|f| f.len() == n));
        }
        assert!(container("tconstruct:crafting_station").is_none());
        let menus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/tconstruct/sunrise/menu");
        for (menu, n) in [("tinkers_chest", 64), ("tinker_chest", 256)] {
            let text = std::fs::read_to_string(menus.join(format!("{menu}.json"))).expect("the menu file");
            assert!(text.contains(&format!("\"slots\": {n}")), "{menu}: {text}");
        }
    }
}
