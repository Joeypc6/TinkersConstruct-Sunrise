//! The crafting station's and the part builder's side inventory (TabbedContainerMenu.addChestSideInventory,
//! SideInventoryContainer, SideInventoryScreen): the first container beside the table, its slots in a panel on the
//! screen's left that scrolls when its rows don't all show.
//!
//! - The menus declare linked slots (`links` in their menu files: the crafting station's 10..64, the part builder's
//!   3..57) and `menu_links` names the container behind them each tick, so the slots ARE the container's (the engine
//!   reads, writes and syncs them; nothing is copied).
//! - Java looks at the four horizontal neighbours (north, east, south, west) for the first block entity in
//!   `#tconstruct:side_inventories` with an item handler. A chest's handler is the whole double chest (the `right`
//!   half first, as ChestBlock.getContainer's CompoundContainer). The client's menu made the same search on its own
//!   level, and so does the client here: block menus carry no opening payload, and the search reads only blocks.
//! - The tag's other entries are optional other mods' chests (Iron Chests, Immersive Engineering's crate); none is
//!   ported, so the vanilla ones are recognised by their blocks.
//! - The screen: the panel is part of the mod screen (its left `width` pixels), the table's window right of it. The
//!   scroll is the client's own (Java's SliderWidget): slots out of view are hidden locally (`set_screen_slot`).

use crate::smeltery::util::*;
use mod_api::*;
use std::sync::Mutex;

use super::station::{CRAFTING_STATION, PART_BUILDER};

/// The menus' linked ranges (their menu files' `links`).
pub(crate) const CRAFTING_LINKS: (usize, usize) = (10, 54);
pub(crate) const PART_BUILDER_LINKS: (usize, usize) = (3, 54);

const GENERIC: &str = "tconstruct:gui/generic";
/// GenericScreen: border 7, slot 18 x 18, the name's strip 10 high, the slider 12 wide.
const BORDER: f32 = 7.0;
const SLOT: usize = 18;
const NAME_H: f32 = 10.0;
const SLIDER_W: f32 = 12.0;
const LABEL: u32 = 0xFF40_4040;

/// `(first linked slot, count)` of a menu with a side inventory.
pub(crate) fn links_of(menu: &str) -> Option<(usize, usize)> {
    match menu {
        CRAFTING_STATION => Some(CRAFTING_LINKS),
        PART_BUILDER => Some(PART_BUILDER_LINKS),
        _ => None,
    }
}

/// The main window's height (the module's cap is it less 10).
fn parent_height(menu: &str) -> usize {
    if menu == PART_BUILDER { 184 } else { 166 }
}

// ---- Which block, how many slots

/// One side of a container in `#tconstruct:side_inventories`: its slots (a single chest's 27).
pub(crate) fn container_slots(block: &str) -> Option<usize> {
    let path = block.strip_prefix("minecraft:")?;
    match path {
        "chest" | "trapped_chest" | "barrel" => Some(27),
        "dispenser" | "dropper" => Some(9),
        "hopper" => Some(5),
        p if p == "shulker_box" || p.ends_with("_shulker_box") => Some(27),
        _ => None,
    }
}

/// The container's name (MenuProvider.getDisplayName of the block entity found: a double chest's half says "Chest").
fn container_name(block: &str) -> (&'static str, &'static str) {
    match block.strip_prefix("minecraft:").unwrap_or(block) {
        "barrel" => ("container.barrel", "Barrel"),
        "dispenser" => ("container.dispenser", "Dispenser"),
        "dropper" => ("container.dropper", "Dropper"),
        "hopper" => ("container.hopper", "Item Hopper"),
        p if p.ends_with("shulker_box") => ("container.shulkerBox", "Shulker Box"),
        _ => ("container.chest", "Chest"),
    }
}

/// Direction.Plane.HORIZONTAL's order.
const HORIZONTAL: [[i32; 3]; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

fn offset(p: Pos, d: [i32; 3]) -> Pos {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

/// ChestBlock.getConnectedDirection: a `left` half's other half is clockwise of its facing, a `right` half's
/// counter-clockwise.
pub(crate) fn chest_partner(facing: &str, kind: &str) -> Option<[i32; 3]> {
    let i = ["north", "east", "south", "west"].iter().position(|f| *f == facing)?;
    match kind {
        "left" => Some(HORIZONTAL[(i + 1) % 4]),
        "right" => Some(HORIZONTAL[(i + 3) % 4]),
        _ => None,
    }
}

/// The container beside the table at `pos`: the block positions in slot order, its slot count and its block.
pub(crate) fn find(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<(Vec<Pos>, usize, String)> {
    for d in HORIZONTAL {
        let at = offset(pos, d);
        let block = block_id(host, level, at);
        let Some(n) = container_slots(&block) else { continue };
        if block == "minecraft:chest" || block == "minecraft:trapped_chest" {
            let kind = level.block_property(host, at, "type").unwrap_or("single").to_owned();
            let facing = level.block_property(host, at, "facing").unwrap_or("north").to_owned();
            if let Some(pd) = chest_partner(&facing, &kind) {
                let other = offset(at, pd);
                let joined = block_id(host, level, other) == block
                    && level.block_property(host, other, "facing") == Some(facing.as_str())
                    && level.block_property(host, other, "type") == Some(if kind == "left" { "right" } else { "left" });
                if joined {
                    // CompoundContainer(first, second): the `right` half first.
                    let order = if kind == "right" { vec![at, other] } else { vec![other, at] };
                    return Some((order, 2 * n, block));
                }
            }
        }
        return Some((vec![at], n, block));
    }
    None
}

/// `menu_links`: the container beside the crafting station or part builder.
pub(crate) fn menu_links(host: &mut dyn ServerHost, event: &mut MenuLinksEvent<'_>) {
    if links_of(event.menu).is_none() {
        return;
    }
    let Some(level) = host.player(event.player).and_then(|p| p.level(&*host)) else { return };
    if let Some((at, _, _)) = find(&*host, level, event.pos) {
        event.links.extend(at);
    }
}

// ---- The panel's geometry (SideInventoryScreen)

/// What the panel shows for `slots` slots under a main window `parent_h` high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Panel {
    pub slots: usize,
    pub columns: usize,
    pub rows: usize,
    /// The rows that show at once.
    pub shown: usize,
    pub width: f32,
    pub height: f32,
}

impl Panel {
    /// TabbedContainerMenu: `clamp((slots - 1) / 9 + 1, 3, 6)` columns; SideInventoryScreen.calcCappedYSize (rows
    /// dropped while the panel is taller than the window less 10) and updatePosition (the slider's width when they
    /// don't all show).
    pub(crate) fn new(slots: usize, parent_h: usize) -> Panel {
        let columns = ((slots.max(1) - 1) / 9 + 1).clamp(3, 6);
        let rows = slots.div_ceil(columns);
        let cap = parent_h.saturating_sub(10);
        let mut h = rows * SLOT + 2 * BORDER as usize + NAME_H as usize;
        while h > cap && h >= SLOT {
            h -= SLOT;
        }
        let shown = (h.saturating_sub(2 * BORDER as usize + NAME_H as usize)) / SLOT;
        let slider = shown < rows;
        let width = (columns * SLOT) as f32 + 2.0 * BORDER + if slider { SLIDER_W } else { 0.0 };
        Panel { slots, columns, rows, shown, width, height: h as f32 }
    }

    pub(crate) fn max_scroll(&self) -> usize {
        self.rows.saturating_sub(self.shown)
    }

    /// Where linked slot `i` shows with the slider at `scroll` (updateSlots: border + 1 in, the name's strip under the
    /// top border), None while out of view.
    pub(crate) fn slot_at(&self, i: usize, scroll: usize) -> Option<[f32; 2]> {
        let first = scroll.min(self.max_scroll()) * self.columns;
        if i >= self.slots || i < first || i >= first + self.shown * self.columns {
            return None;
        }
        let k = i - first;
        Some([BORDER + 1.0 + ((k % self.columns) * SLOT) as f32, BORDER + NAME_H + 1.0 + ((k / self.columns) * SLOT) as f32])
    }

    /// The slider's rectangle in the panel.
    fn slider(&self) -> [f32; 4] {
        [BORDER + (self.columns * SLOT) as f32, BORDER + NAME_H, SLIDER_W, self.height - 2.0 * BORDER - NAME_H]
    }
}

// ---- The client

#[derive(Clone)]
struct Open {
    menu: String,
    panel: Panel,
    name: (&'static str, &'static str),
    scroll: usize,
    drag: bool,
    /// The screen's top left, as the last frame drew it.
    origin: [f32; 2],
}

static CLIENT: Mutex<Option<Open>> = Mutex::new(None);

fn client<R>(f: impl FnOnce(&mut Option<Open>) -> R) -> R {
    f(&mut CLIENT.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The panel the screen being made for `menu` at `pos` has (None without a container beside it), remembered for its
/// frames. Called from the screen factory.
pub(crate) fn open_screen(host: &dyn Host, menu: &str, pos: Option<Pos>) -> Option<Panel> {
    let found = links_of(menu).and(pos).and_then(|p| here(host).and_then(|l| find(host, l, p)));
    let open = found.map(|(_, n, block)| {
        let (_, count) = links_of(menu).unwrap_or((0, 0));
        Open { menu: menu.to_owned(), panel: Panel::new(n.min(count), parent_height(menu)), name: container_name(&block), scroll: 0, drag: false, origin: [0.0, 0.0] }
    });
    let panel = open.as_ref().map(|o| o.panel);
    client(|c| *c = open);
    panel
}

/// The layout as opened with the panel (scroll 0): the table's own slots and its inventory shifted right by the
/// panel's width, the linked slots in the panel (hidden past the container's slots or the rows in view).
pub(crate) fn lay_out(menu: &str, layout: &mut MenuScreenLayout, panel: Option<Panel>) {
    let Some((from, count)) = links_of(menu) else { return };
    let w = panel.map_or(0.0, |p| p.width);
    for s in layout.slots.iter_mut().flatten() {
        s.position[0] += w;
    }
    if layout.slots.len() < from + count {
        layout.slots.resize(from + count, None);
    }
    for i in 0..count {
        layout.slots[from + i] = panel.and_then(|p| p.slot_at(i, 0)).map(crate::slot_at);
    }
    layout.width += w;
    layout.inventory_x += w;
    if let Some(p) = panel {
        layout.height = layout.height.max(p.height);
    }
}

/// Whether slot `slot` of `menu` is one of its linked slots (the server's rules leave them to the engine).
pub(crate) fn is_linked(menu: &str, slot: usize) -> bool {
    links_of(menu).is_some_and(|(from, count)| slot >= from && slot < from + count)
}

pub(crate) fn tile(draw: &mut dyn DrawContext, uv: [f32; 4], at: [f32; 4]) {
    // ScalableElementScreen.drawScaledX/Y: the element repeated, the last one cut.
    let mut y = 0.0;
    while y < at[3] {
        let h = uv[3].min(at[3] - y);
        let mut x = 0.0;
        while x < at[2] {
            let w = uv[2].min(at[2] - x);
            draw.sprite(GENERIC, [uv[0], uv[1], w, h], [at[0] + x, at[1] + y, w, h], None);
            x += uv[2];
        }
        y += uv[3];
    }
}

/// SliderWidget.draw (GenericScreen's pieces): its top, bar and bottom 12 wide at `at`, `h` high, the knob at `frac`
/// of the way down (the high knob while dragged).
pub(crate) fn draw_slider(draw: &mut dyn DrawContext, at: [f32; 2], h: f32, frac: f32, drag: bool) {
    let [sx, sy] = at;
    tile(draw, [43.0, 7.0, 12.0, 1.0], [sx, sy, 12.0, 1.0]);
    tile(draw, [43.0, 8.0, 12.0, 30.0], [sx, sy + 1.0, 12.0, h - 2.0]);
    tile(draw, [43.0, 38.0, 12.0, 1.0], [sx, sy + h - 1.0, 12.0, 1.0]);
    let ky = sy + (h - 15.0) * frac.clamp(0.0, 1.0);
    let uv = if drag { [27.0, 25.0, 10.0, 15.0] } else { [7.0, 25.0, 10.0, 15.0] };
    tile(draw, uv, [sx + 1.0, ky, 10.0, 15.0]);
}

/// SideInventoryScreen.renderBg / renderLabels, and its slots' places for the slider's value. `o` is the screen's
/// top left (the panel's).
pub(crate) fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext, o: [f32; 2]) {
    let Some(open) = client(|c| {
        if let Some(open) = c.as_mut() {
            open.origin = o;
        }
        c.clone()
    }) else {
        return;
    };
    let p = open.panel;
    let (w, h) = (p.width, p.height);
    // BorderWidget: GenericScreen's corners and borders; the side against the table uses the overlap pieces.
    let b = BORDER;
    let pieces: [([f32; 4], [f32; 4]); 8] = [
        ([0.0, 0.0, 7.0, 7.0], [0.0, 0.0, b, b]),
        ([7.0, 0.0, 50.0, 7.0], [b, 0.0, w - 2.0 * b, b]),
        ([14.0, 40.0, 7.0, 7.0], [w - b, 0.0, b, b]),
        ([0.0, 7.0, 7.0, 50.0], [0.0, b, b, h - 2.0 * b]),
        ([21.0, 45.0, 7.0, 14.0], [w - b, b, b, h - 2.0 * b]),
        ([0.0, 57.0, 7.0, 7.0], [0.0, h - b, b, b]),
        ([7.0, 57.0, 50.0, 7.0], [b, h - b, w - 2.0 * b, b]),
        ([14.0, 47.0, 7.0, 7.0], [w - b, h - b, b, b]),
    ];
    for (uv, at) in pieces {
        tile(draw, uv, [o[0] + at[0], o[1] + at[1], at[2], at[3]]);
    }
    let inner = w - 2.0 * b;
    tile(draw, [25.0, 7.0, 18.0, 10.0], [o[0] + b, o[1] + b, inner, NAME_H]);
    // drawSlots: full rows, then the last one's slots and the empty rest.
    let first = open.scroll.min(p.max_scroll()) * p.columns;
    let last = p.slots.min(first + p.shown * p.columns);
    let full = (last - first) / p.columns;
    let row_w = (p.columns * SLOT) as f32;
    let y0 = o[1] + b + NAME_H;
    for r in 0..full {
        tile(draw, [7.0, 7.0, 18.0, 18.0], [o[0] + b, y0 + (r * SLOT) as f32, row_w, SLOT as f32]);
    }
    let rest = (last - first) % p.columns;
    if rest > 0 {
        let y = y0 + (full * SLOT) as f32;
        let used = (rest * SLOT) as f32;
        tile(draw, [7.0, 7.0, 18.0, 18.0], [o[0] + b, y, used, SLOT as f32]);
        tile(draw, [25.0, 7.0, 18.0, 18.0], [o[0] + b + used, y, row_w - used, SLOT as f32]);
    }
    // SliderWidget: its top, bar and bottom, the knob at the value.
    if p.shown < p.rows {
        let [sx, sy, _, sh] = p.slider();
        draw_slider(draw, [o[0] + sx, o[1] + sy], sh, open.scroll.min(p.max_scroll()) as f32 / p.max_scroll().max(1) as f32, open.drag);
    }
    draw.text(&lang(host, open.name.0, open.name.1), [o[0] + b, o[1] + b - 1.0], LABEL, false);
    // updateSlots: the rows in view at their places, the others hidden.
    if let Some((from, count)) = links_of(&open.menu) {
        for i in 0..count {
            let _ = host.set_screen_slot(&open.menu, from + i, p.slot_at(i, open.scroll));
        }
    }
}

/// `screen_closing`: the panel goes with its screen.
pub(crate) fn screen_closing(menu: Option<&str>) {
    if menu.is_some_and(|m| links_of(m).is_some()) {
        client(|c| *c = None);
    }
}

/// `screen_init_post`: the slider's wheel and drags.
pub(crate) fn screen_init(screen: &ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    if screen.menu.is_some_and(|m| links_of(m).is_some()) && client(|c| c.is_some()) {
        client(|c| {
            if let Some(o) = c.as_mut() {
                o.origin = [screen.rect[0], screen.rect[1]];
            }
        });
        widgets.add_widget(Box::new(Slider));
    }
}

fn set_from(open: &mut Open, y: f32) {
    let [_, sy, _, sh] = open.panel.slider();
    let max = open.panel.max_scroll();
    let t = ((y - open.origin[1] - sy - 7.5) / (sh - 15.0).max(1.0)).clamp(0.0, 1.0);
    open.scroll = (t * max as f32).round() as usize;
}

/// The slider over the panel: a click on the bar moves it, the wheel over the panel scrolls (SliderWidget,
/// SideInventoryScreen.mouseScrolled). Clicks on the slots fall through.
struct Slider;

impl ScreenWidget for Slider {
    fn bounds(&self) -> [f32; 4] {
        client(|c| c.as_ref().map_or([0.0; 4], |o| [o.origin[0], o.origin[1], o.panel.width, o.panel.height]))
    }

    fn mouse_clicked(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32, _double: bool) -> bool {
        client(|c| {
            let Some(open) = c.as_mut() else { return false };
            if button != 0 || open.panel.shown >= open.panel.rows {
                return false;
            }
            let [x, y, w, h] = open.panel.slider();
            let (x, y) = (open.origin[0] + x, open.origin[1] + y);
            if mouse[0] < x || mouse[0] >= x + w || mouse[1] < y || mouse[1] >= y + h {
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

    fn mouse_scrolled(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], scroll: [f64; 2], _modifiers: u32) -> bool {
        client(|c| {
            let Some(open) = c.as_mut() else { return false };
            let [x, y, w, h] = [open.origin[0], open.origin[1], open.panel.width, open.panel.height];
            if open.panel.shown >= open.panel.rows || mouse[0] < x || mouse[0] >= x + w || mouse[1] < y || mouse[1] >= y + h {
                return false;
            }
            if scroll[1] > 0.0 {
                open.scroll = open.scroll.saturating_sub(1);
            } else if scroll[1] < 0.0 {
                open.scroll = (open.scroll + 1).min(open.panel.max_scroll());
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_rows_and_cap_follow_side_inventory_screen() {
        // A single chest beside the crafting station: 3 columns, 9 rows, 7 shown under 166 - 10.
        let p = Panel::new(27, 166);
        assert_eq!((p.columns, p.rows, p.shown), (3, 9, 7));
        assert_eq!(p.width, 3.0 * 18.0 + 14.0 + 12.0);
        assert_eq!(p.height, (7 * 18 + 24) as f32);
        // A double chest: 6 columns, 9 rows; the part builder's window (184) shows 8.
        let p = Panel::new(54, 184);
        assert_eq!((p.columns, p.rows, p.shown), (6, 9, 8));
        // A hopper: 3 columns, 2 rows, all shown, no slider.
        let p = Panel::new(5, 166);
        assert_eq!((p.columns, p.rows, p.shown), (3, 2, 2));
        assert_eq!(p.width, 3.0 * 18.0 + 14.0);
        assert_eq!(p.max_scroll(), 0);
        // A dispenser: 3 x 3.
        assert_eq!(Panel::new(9, 166).rows, 3);
    }

    #[test]
    fn slots_show_in_rows_from_the_scroll() {
        let p = Panel::new(27, 166);
        assert_eq!(p.slot_at(0, 0), Some([8.0, 18.0]));
        assert_eq!(p.slot_at(4, 0), Some([26.0, 36.0]));
        assert_eq!(p.slot_at(21, 0), None);
        assert_eq!(p.slot_at(0, 1), None);
        assert_eq!(p.slot_at(3, 1), Some([8.0, 18.0]));
        // Past the end the scroll stops at the last full view.
        assert_eq!(p.slot_at(26, 99), Some([44.0, 18.0 + 6.0 * 18.0]));
        assert_eq!(p.slot_at(27, 0), None);
        let h = Panel::new(5, 166);
        assert_eq!(h.slot_at(4, 0), Some([26.0, 36.0]));
        assert_eq!(h.slot_at(5, 0), None);
    }

    #[test]
    fn containers_and_double_chests() {
        assert_eq!(container_slots("minecraft:chest"), Some(27));
        assert_eq!(container_slots("minecraft:red_shulker_box"), Some(27));
        assert_eq!(container_slots("minecraft:hopper"), Some(5));
        assert_eq!(container_slots("minecraft:dropper"), Some(9));
        assert_eq!(container_slots("minecraft:crafting_table"), None);
        assert_eq!(container_slots("tconstruct:tinkers_chest"), None);
        // A left half facing north joins the chest to its east; a right half the one to its west.
        assert_eq!(chest_partner("north", "left"), Some([1, 0, 0]));
        assert_eq!(chest_partner("north", "right"), Some([-1, 0, 0]));
        assert_eq!(chest_partner("east", "left"), Some([0, 0, 1]));
        assert_eq!(chest_partner("north", "single"), None);
    }

    #[test]
    fn layout_shifts_the_table_and_places_the_linked_slots() {
        let mut places = vec![None; 64];
        places[0] = Some([30.0, 17.0]);
        places[9] = Some([124.0, 35.0]);
        let mut layout = MenuScreenLayout { width: 176.0, height: 166.0, slots: crate::screen_slots(places), inventory_x: 8.0, ..MenuScreenLayout::default() };
        let p = Panel::new(27, 166);
        lay_out(CRAFTING_STATION, &mut layout, Some(p));
        let at = |l: &MenuScreenLayout, i: usize| l.slots[i].as_ref().map(|s| s.position);
        assert_eq!(at(&layout, 0), Some([30.0 + p.width, 17.0]));
        assert_eq!(at(&layout, 10), Some([8.0, 18.0]));
        assert_eq!(at(&layout, 10 + 20), Some([44.0, 18.0 + 6.0 * 18.0]));
        assert_eq!(at(&layout, 10 + 21), None);
        assert_eq!((layout.width, layout.inventory_x), (176.0 + p.width, 8.0 + p.width));
        let mut places = vec![None; 57];
        places[0] = Some([29.0, 43.0]);
        let mut none = MenuScreenLayout { width: 176.0, height: 184.0, slots: crate::screen_slots(places), ..MenuScreenLayout::default() };
        lay_out(PART_BUILDER, &mut none, None);
        assert_eq!(at(&none, 0), Some([29.0, 43.0]));
        assert!(none.slots[3..].iter().all(Option::is_none));
        assert!(is_linked(PART_BUILDER, 3) && is_linked(PART_BUILDER, 56) && !is_linked(PART_BUILDER, 2));
        assert!(!is_linked(CRAFTING_STATION, 9) && is_linked(CRAFTING_STATION, 63));
    }
}
