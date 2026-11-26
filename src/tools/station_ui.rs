//! The tinker station's and the anvils' screen beyond the background (TinkerStationScreen, ToolTableScreen,
//! TinkerStationButtonsWidget, SlotButtonItem, InfoPanelScreen), and the part builder's material panel
//! (PartBuilderScreen.updateDisplay, PartInfoPanelScreen):
//!
//! - the layout buttons left of the screen: the station's own layout first, then every tool layout with a sort index
//!   (StationSlotLayoutLoader.getSortedSlots) that has no more inputs than the station, six a row; a click lays the
//!   slots out again (`set_screen_slot`) and tells the server (TinkerStationSelectionPacket), whose slot rules then
//!   take only what the layout's slots take (TinkerStationSlot.mayPlace);
//! - the two info panels right of the screen: the tool's name and stats and its modifiers (traits with Ctrl,
//!   upgrades with Shift), else the layout's name, description and components, else the error; they scroll;
//! - the name box (TinkerStationRenamePacket): the result is named on the server, applied on take, cleared after;
//! - the part builder's panel: the material's name, value and stats for each stat type, the pattern's cost.
//!
//! Drawing happens in the menu screen's draw callback (behind the slots, as Java's `renderBg`); the clicks, the wheel
//! and the typing reach invisible screen widgets mounted over the panels (`screen_init_post`); the panels' tooltips
//! are drawn after the screen (`screen_render_post`), as Java's module tooltips are.

use super::data::*;
use super::modifier as md;
use super::station::{self, PART_BUILDER, SCORCHED_ANVIL, TINKERS_ANVIL, TINKER_STATION};
use super::tool::*;
use crate::smeltery::util::*;
use mod_api::client::hud_layout::PoseOp;
use mod_api::client::widgets::EditKey;
use mod_api::text::TextStyle;
use mod_api::serde_json::Value;
use mod_api::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

// ---- Layouts (StationSlotLayout, LayoutSlot, LayoutIcon) as the screen needs them

/// LayoutIcon: a pattern sprite, or an item (a tool rendered in Java's `ui_render` materials).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Icon {
    None,
    Pattern(String),
    Item { item: String, materials: Vec<String> },
}

/// LayoutSlot: its place (-1, -1: hidden), its empty-slot pattern and its translation key.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct USlot {
    pub x: i32,
    pub y: i32,
    pub icon: Option<String>,
    pub key: String,
}

impl USlot {
    /// LayoutSlot.EMPTY: what a layout gives for a slot it doesn't have.
    fn empty() -> USlot {
        USlot { x: -1, y: -1, icon: None, key: String::new() }
    }
    /// LayoutSlot.isHidden.
    pub(crate) fn hidden(&self) -> bool {
        self.x == -1 && self.y == -1
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ULayout {
    pub id: String,
    pub key: String,
    pub sort: Option<i32>,
    pub icon: Icon,
    pub tool: USlot,
    pub inputs: Vec<USlot>,
}

impl ULayout {
    /// StationSlotLayout.EMPTY.
    fn empty() -> ULayout {
        ULayout { id: "tconstruct:empty".to_owned(), key: String::new(), sort: None, icon: Icon::None, tool: USlot::empty(), inputs: Vec::new() }
    }
    /// StationSlotLayout.getSlot: 0 the tool slot, then the inputs; EMPTY past them.
    pub(crate) fn slot(&self, i: usize) -> USlot {
        if i == 0 { self.tool.clone() } else { self.inputs.get(i - 1).cloned().unwrap_or_else(USlot::empty) }
    }
    pub(crate) fn input_count(&self) -> usize {
        self.inputs.len()
    }
}

pub(crate) struct Layouts {
    pub by_id: HashMap<String, ULayout>,
    /// StationSlotLayoutLoader.getSortedSlots: the non-main layouts by sort index.
    pub sorted: Vec<String>,
}

/// The `ui_render` materials of a layout's tool icon (assets/tconstruct/tinkering/materials/ui_render/*.json).
fn ui_render(m: &str) -> String {
    match m.rsplit('#').next().unwrap_or("") {
        "head" => "tconstruct:iron",
        "handle" => "tconstruct:wood",
        "extra" => "tconstruct:cobalt",
        "large" => "tconstruct:manyullyn",
        "extra_large" => "tconstruct:copper",
        _ => m,
    }
    .to_owned()
}

fn parse_icon(v: &Value) -> Icon {
    if let Some(p) = v["pattern"].as_str() {
        return Icon::Pattern(pattern_id(p));
    }
    let Some(item) = v["item"].as_str() else { return Icon::None };
    // The nbt's `tic_materials:["tconstruct:ui_render#head",...]`.
    let nbt = v["nbt"].as_str().unwrap_or("");
    let materials: Vec<String> = nbt
        .split_once("tic_materials:[")
        .map(|(_, rest)| rest.split(']').next().unwrap_or(""))
        .map(|list| list.split(',').map(|s| s.trim().trim_matches('"').to_owned()).filter(|s| !s.is_empty()).map(|s| ui_render(&s)).collect())
        .unwrap_or_default();
    Icon::Item { item: item.to_owned(), materials }
}

fn parse_slot(v: &Value) -> USlot {
    let int = |k: &str| v[k].as_i64().map_or(-1, |n| n.clamp(-1, 1000) as i32);
    USlot { x: int("x"), y: int("y"), icon: v["icon"].as_str().map(pattern_id), key: v["translation_key"].as_str().unwrap_or("").to_owned() }
}

pub(crate) fn parse_layouts(json: &Value) -> Layouts {
    let mut by_id = HashMap::new();
    for (id, doc) in json.as_object().into_iter().flatten() {
        let tool = if doc["tool_slot"].is_null() { USlot::empty() } else { parse_slot(&doc["tool_slot"]) };
        let inputs = doc["input_slots"].as_array().map(|a| a.iter().map(parse_slot).collect()).unwrap_or_default();
        by_id.insert(id.clone(), ULayout {
            id: id.clone(),
            key: doc["translation_key"].as_str().unwrap_or("").to_owned(),
            sort: doc["sortIndex"].as_i64().map(|n| n as i32),
            icon: parse_icon(&doc["icon"]),
            tool,
            inputs,
        });
    }
    let entries: Vec<(String, Option<i32>)> = by_id.values().map(|l| (l.id.clone(), l.sort)).collect();
    Layouts { sorted: sorted_layouts(&entries), by_id }
}

/// The layouts of the data, read once (they are compiled in, as `tooling` reads them).
pub(crate) fn layouts() -> &'static Layouts {
    static L: OnceLock<Layouts> = OnceLock::new();
    L.get_or_init(|| parse_layouts(&table().json["layouts"]))
}

fn layout(id: &str) -> ULayout {
    layouts().by_id.get(id).cloned().unwrap_or_else(ULayout::empty)
}

/// Java's `String.hashCode`.
pub(crate) fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

/// ResourceLocation.hashCode: `31 * namespace.hashCode() + path.hashCode()`.
pub(crate) fn rl_hash(id: &str) -> i32 {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    java_hash(ns).wrapping_mul(31).wrapping_add(java_hash(path))
}

/// The order a Java HashMap iterates `ids` inserted in this order (its table grown as `put` grows it): by bucket,
/// then by insertion. SimpleJsonResourceReloadListener puts the layouts in resource order (sorted ids), and the
/// loader keeps that map's order.
pub(crate) fn java_hashmap_order(ids: &[String]) -> Vec<String> {
    let mut cap = 16usize;
    while ids.len() > cap * 3 / 4 {
        cap *= 2;
    }
    let bucket = |id: &str| {
        let h = rl_hash(id);
        ((h ^ ((h as u32) >> 16) as i32) as u32 as usize) & (cap - 1)
    };
    let mut out: Vec<(usize, usize, String)> = ids.iter().enumerate().map(|(i, id)| (bucket(id), i, id.clone())).collect();
    out.sort_by_key(|(b, i, _)| (*b, *i));
    out.into_iter().map(|(_, _, id)| id).collect()
}

/// ResourceLocation's natural order (`compareTo`: the path, then the namespace).
fn rl_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| -> (String, String) {
        let (ns, path) = s.split_once(':').unwrap_or(("minecraft", s));
        (path.to_owned(), ns.to_owned())
    };
    split(a).cmp(&split(b))
}

/// StationSlotLayoutLoader.setSlots: the layouts that aren't main (they have a sort index), sorted by it (a stable
/// sort over the map's order).
pub(crate) fn sorted_layouts(entries: &[(String, Option<i32>)]) -> Vec<String> {
    let mut ids: Vec<String> = entries.iter().map(|(id, _)| id.clone()).collect();
    ids.sort_by(|a, b| rl_cmp(a, b));
    let sort: HashMap<&str, Option<i32>> = entries.iter().map(|(id, s)| (id.as_str(), *s)).collect();
    let mut out: Vec<String> = java_hashmap_order(&ids).into_iter().filter(|id| sort.get(id.as_str()).copied().flatten().is_some()).collect();
    out.sort_by_key(|id| sort.get(id.as_str()).copied().flatten().unwrap_or(255));
    out
}

/// TinkerStationScreen.init's button list: the station's own layout, then the sorted ones with no more inputs than
/// the station has.
pub(crate) fn station_buttons(default: &str, sorted: &[String], inputs: &dyn Fn(&str) -> usize, max_inputs: usize) -> Vec<String> {
    let mut out = vec![default.to_owned()];
    out.extend(sorted.iter().filter(|id| inputs(id) <= max_inputs).cloned());
    out
}

/// SideButtonsWidgetPaged: at most 8 rows of 6 on a page (the port has no second page: Java's 23 layouts fit one).
pub(crate) const COLUMNS: usize = 6;
const MAX_BUTTONS: usize = COLUMNS * 8;
/// SideButtonsWidget.size(6, 18): the panel's width.
const BUTTONS_WIDTH: f32 = 6.0 * 18.0 + 4.0 * 5.0;
/// `cornerX - width - 2`, `cornerY + centerBeam.h + buttonDecorationTop.h`.
const BUTTONS_LEFT: f32 = -BUTTONS_WIDTH - 2.0;
const BUTTONS_TOP: f32 = 7.0 + 2.0;

/// SideButtonsWidget.setButtonPositions: button `i`'s top left, from the screen's corner.
pub(crate) fn button_pos(i: usize) -> [f32; 2] {
    [BUTTONS_LEFT + (i % COLUMNS) as f32 * 22.0, BUTTONS_TOP + (i / COLUMNS) as f32 * 22.0]
}

fn buttons_area(count: usize) -> [f32; 4] {
    let rows = count.div_ceil(COLUMNS).clamp(1, 8) as f32;
    [BUTTONS_LEFT, BUTTONS_TOP, BUTTONS_WIDTH, rows * 18.0 + (rows - 1.0) * 4.0]
}

/// TinkerStationScreen.updateLayout: each station slot (0 the tool, then the inputs) at its layout place; a slot the
/// layout hides goes to the "still filled" row (112 - 18k, 62), shown only while it holds an item (a dormant empty
/// slot is neither drawn nor hovered).
pub(crate) fn slot_places(lay: &ULayout, max_inputs: usize, filled: &[bool]) -> Vec<Option<[f32; 2]>> {
    let mut still = 0;
    (0..=max_inputs)
        .map(|i| {
            let s = lay.slot(i);
            if s.hidden() {
                let at = [112.0 - 18.0 * still as f32, 62.0];
                still += 1;
                filled.get(i).copied().unwrap_or(false).then_some(at)
            } else {
                Some([s.x as f32, s.y as f32])
            }
        })
        .collect()
}

/// TinkerStationScreen.updateDisplay's name box: shown for a result when the station has more than four inputs (the
/// anvils) or its tool slot is empty (a new tool); hidden (and emptied) otherwise.
pub(crate) fn name_box_shown(has_result: bool, max_inputs: usize, tool_filled: bool) -> bool {
    has_result && (max_inputs > 4 || !tool_filled)
}

/// The rename the server takes (TinkerStationRenamePacket reads a string of at most 32767 characters).
pub(crate) fn rename_ok(name: &str) -> bool {
    name.encode_utf16().count() <= 32767
}

/// A layout id the selection packet can carry (a ResourceLocation).
pub(crate) fn layout_id_ok(id: &str) -> bool {
    let Some((ns, path)) = id.split_once(':') else { return false };
    !ns.is_empty()
        && !path.is_empty()
        && id.len() <= 256
        && ns.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c))
        && path.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-/".contains(c))
}

// ---- The server's side: the selected layout, the name (TinkerStationContainerMenu.setToolSelection,
// TinkerStationBlockEntity.setItemName)

type SelKey = (Pos, u128);
/// Each viewer's selected layout ("" the station's own), set when they open the station and by their packets.
static SELECTION: Mutex<Option<HashMap<SelKey, String>>> = Mutex::new(None);
/// Each station's name for its result (TinkerStationBlockEntity.itemName), by position.
static NAMES: Mutex<Option<HashMap<Pos, String>>> = Mutex::new(None);

fn selection_map<R>(f: impl FnOnce(&mut HashMap<SelKey, String>) -> R) -> R {
    f(SELECTION.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

fn names<R>(f: impl FnOnce(&mut HashMap<Pos, String>) -> R) -> R {
    f(NAMES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// A player opened (or closed) a station: Java's new menu selects the block's own layout and clears the name.
pub(crate) fn station_opened(pos: Pos, player: u128, open: bool) {
    selection_map(|m| if open { m.insert((pos, player), String::new()) } else { m.remove(&(pos, player)) });
    if open {
        names(|m| m.remove(&pos));
    }
}

/// The station's name for its result ("" none).
pub(crate) fn name_at(pos: Pos) -> String {
    names(|m| m.get(&pos).cloned().unwrap_or_default())
}

/// TinkerStationBlockEntity.onCraft: the name is used once.
pub(crate) fn clear_name(pos: Pos) {
    names(|m| m.remove(&pos));
}

/// The layout a player's slot rules follow: the server's record of their selection, else (on a client with no server
/// in it) the screen's own, else the block's layout.
fn selected_layout(block: &str, pos: Option<Pos>, player: Option<u128>) -> ULayout {
    let own = |s: String| if s.is_empty() { block.to_owned() } else { s };
    let server = pos.zip(player).and_then(|k| selection_map(|m| m.get(&k).cloned()));
    let id = server.map(own).or_else(|| pos.and_then(client_selection)).unwrap_or_else(|| block.to_owned());
    layout(&id)
}

/// TinkerStationSlot.mayPlace for station slot `slot` (0 the tool, then the inputs): a slot the selected layout hides
/// takes nothing; a shown one what its filter takes (anything without one). Taking out is always allowed.
pub(crate) fn slot_rule(host: &dyn Host, block: &str, event: &mut MenuSlotRulesEvent<'_>, item: &str) {
    let lay = selected_layout(block, event.context.pos, event.context.player);
    let ls = lay.slot(event.slot);
    if ls.hidden() {
        event.may_place = false;
        return;
    }
    let tools = tooling(host);
    let filter = tools.layouts.get(&lay.id).and_then(|l| if event.slot == 0 { l.tool.as_ref() } else { l.inputs.get(event.slot - 1) }).and_then(|s| s.filter.as_ref());
    if let Some(f) = filter {
        event.may_place &= f.contains(item);
    }
}

/// The station (tinker station or anvil) whose menu `player` has open.
fn open_station(host: &dyn Host, player: u128) -> Option<Pos> {
    let menu = host.player(player)?.container_menu(host)?;
    let kind = menu.kind(host).flatten()?;
    if kind != TINKER_STATION && kind != TINKERS_ANVIL {
        return None;
    }
    let pos = station::station_viewed_by(player)?;
    let level = here(host)?;
    matches!(block_id(host, level, pos).as_str(), TINKER_STATION | TINKERS_ANVIL | SCORCHED_ANVIL).then_some(pos)
}

fn select_channel() -> PayloadId {
    PayloadId("tconstruct:tinker_station_selection".to_owned())
}

fn rename_channel() -> PayloadId {
    PayloadId("tconstruct:tinker_station_rename".to_owned())
}

/// TinkerStationSelectionPacket.handle: a player with a tinker station's menu open selects a layout by name (an
/// unknown one is EMPTY: every slot hidden, as Java's loader gives).
struct Select;

impl IPayloadHandler for Select {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Ok(id) = String::from_utf8(payload.0) else { return Err(PayloadHandleError::Failed("not a layout id".to_owned())) };
        if !layout_id_ok(&id) {
            return Err(PayloadHandleError::Failed("not a layout id".to_owned()));
        }
        let Ok(player) = cx.player() else { return Ok(()) };
        let Ok(host) = cx.server_host() else { return Ok(()) };
        let uuid = player.uuid();
        ensure_ids(&*host);
        if let Some(pos) = open_station(&*host, uuid) {
            selection_map(|m| m.insert((pos, uuid), id));
        }
        Ok(())
    }
}

/// TinkerStationRenamePacket.handle: the station of the player's open tinker station menu takes the name for its
/// result (no other check, as Java's).
struct Rename;

impl IPayloadHandler for Rename {
    fn handle(&self, payload: PayloadBytes, cx: &mut dyn IPayloadContext) -> Result<(), PayloadHandleError> {
        let Ok(name) = String::from_utf8(payload.0) else { return Err(PayloadHandleError::Failed("not a name".to_owned())) };
        if !rename_ok(&name) {
            return Err(PayloadHandleError::Failed("name too long".to_owned()));
        }
        let Ok(player) = cx.player() else { return Ok(()) };
        let Ok(host) = cx.server_host() else { return Ok(()) };
        let uuid = player.uuid();
        ensure_ids(&*host);
        if let Some(pos) = open_station(&*host, uuid) {
            names(|m| if name.is_empty() { m.remove(&pos) } else { m.insert(pos, name) });
        }
        Ok(())
    }
}

/// The two serverbound channels (call from `register`).
pub(crate) fn register(r: &mut dyn Registrar) {
    r.payload_handlers().registrar("1").play_to_server(select_channel(), Arc::new(Select)).play_to_server(rename_channel(), Arc::new(Rename));
}

/// TooltipUtil.setDisplayName with a name: the result shows it as its name (Java's `tic_name`, not italic).
pub(crate) fn apply_name(host: &dyn Host, stack: &mut ItemStack, name: &str) {
    if name.is_empty() {
        return;
    }
    let mut style = TextStyle::default();
    style.italic = Some(false);
    let _ = stack.set_custom_name(host, Some(&Text::literal(name).with_style(style)));
}

// ---- The client's side: the open screen

/// An info panel's content (InfoPanelScreen's caption, text and tooltips; PartInfoPanelScreen's two extra lines).
#[derive(Clone, Default)]
pub(crate) struct Content {
    caption: Option<Text>,
    extra: Vec<Text>,
    text: Vec<Text>,
    tooltips: Option<Vec<Text>>,
}

/// An info panel laid out (InfoPanelScreen.getTotalLines, updateSliderParameters).
#[derive(Clone, Default)]
struct View {
    /// From the screen's corner: x, y, width, height.
    rect: [f32; 4],
    scale: f32,
    /// The texture's offset in panel.png (wood, metal or plain) and the slider's.
    shift: [f32; 2],
    slider_shift: f32,
    content: Content,
    lines: Vec<Text>,
    /// The first wrapped line of each text entry (`tooltipLines`).
    starts: Vec<usize>,
    /// The slider's highest value; None while it is hidden.
    max: Option<i32>,
}

impl View {
    fn font_h(&self) -> i32 {
        (9.0 * self.scale).ceil() as i32
    }
    fn head(&self) -> f32 {
        let per = (self.font_h() + 3) as f32;
        let mut h = 0.0;
        if self.content.caption.is_some() {
            h += per;
        }
        h + per * self.content.extra.len() as f32
    }
    /// The slider's rectangle (SliderWidget at `guiRight - border.w - 2`, `top + border.h + 12`).
    fn slider_rect(&self) -> [f32; 4] {
        [self.rect[0] + self.rect[2] - 6.0, self.rect[1] + 16.0, 3.0, self.rect[3] - 22.0]
    }
}

/// The open station screen's state (one at a time on a client).
#[derive(Default)]
struct Ui {
    open: bool,
    menu: String,
    block: String,
    pos: Option<Pos>,
    origin: [f32; 2],
    /// The pointer, absolute, as the last frame saw it.
    mouse: [f32; 2],
    max_inputs: usize,
    selected: String,
    buttons: Vec<String>,
    views: Vec<View>,
    scroll: Vec<i32>,
    drag: Option<usize>,
    key: String,
    name: Option<TextEdit>,
    name_shown: bool,
    name_editable: bool,
    name_sent: String,
    name_focused: bool,
    /// Serverbound sends waiting for a host that can send (a tick).
    outbox: Vec<(PayloadId, Vec<u8>)>,
}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    f(UI.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Ui::default))
}

/// The screen's selection for the station at `pos`, while one is open on this client.
fn client_selection(pos: Pos) -> Option<String> {
    let g = UI.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().filter(|u| u.open && u.pos == Some(pos) && !u.selected.is_empty()).map(|u| u.selected.clone())
}

fn is_ours(menu: Option<&str>) -> bool {
    matches!(menu, Some(TINKER_STATION | TINKERS_ANVIL | PART_BUILDER))
}

fn max_inputs(block: &str) -> usize {
    station::tinker_inputs(block)
}

/// `screen_init_post`: a new opening starts from the block's own layout (TinkerStationScreen's constructor); a
/// re-init (a resize) keeps the selection, the scroll and the name. The widgets catch the panels' input.
pub(crate) fn screen_init(host: &dyn ClientHost, screen: &ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    if !is_ours(screen.menu) {
        return;
    }
    ensure_ids(host);
    let menu = screen.menu.unwrap_or_default().to_owned();
    let pos = host.screen_pos();
    let block = pos.and_then(|p| here(host).map(|l| block_id(host, l, p))).filter(|b| station::is_station(b)).unwrap_or_else(|| menu.clone());
    let tinker = menu != PART_BUILDER;
    ui(|u| {
        if !(u.open && u.pos == pos && u.menu == menu && u.block == block) {
            let n = max_inputs(&block);
            let lays = layouts();
            let buttons = if tinker { station_buttons(&block, &lays.sorted, &|id| layout(id).input_count(), n) } else { Vec::new() };
            *u = Ui { open: true, menu: menu.clone(), block: block.clone(), pos, max_inputs: n, selected: block.clone(), buttons, scroll: vec![0; 2], outbox: std::mem::take(&mut u.outbox), ..Ui::default() };
            u.name = Some(TextEdit::new(50));
        }
        u.origin = [screen.rect[0], screen.rect[1]];
    });
    if tinker {
        widgets.add_widget(Box::new(Region::Buttons));
        widgets.add_widget(Box::new(Region::Panel(0)));
        widgets.add_widget(Box::new(Region::Panel(1)));
        widgets.add_widget(Box::new(NameBox));
    } else {
        widgets.add_widget(Box::new(Region::Panel(0)));
    }
}

/// `screen_closing`: the opening ends.
pub(crate) fn screen_closing(screen: &ScreenView<'_>) {
    if is_ours(screen.menu) {
        ui(|u| u.open = false);
    }
}

/// `client_tick_pre`: the packets the screen queued go out.
pub(crate) fn client_tick(host: &mut dyn ClientHost) {
    let out = ui(|u| std::mem::take(&mut u.outbox));
    for (id, bytes) in out {
        let _ = host.send_payload_to_server(&id, PayloadBytes(bytes));
    }
}

fn menu_stacks(host: &dyn ClientHost, n: usize) -> Vec<Option<ItemStack>> {
    let menu = host.local_player().and_then(|p| p.container_menu(host));
    (0..n).map(|i| menu.and_then(|m| m.slot(host, i)).flatten()).collect()
}

fn hit(p: [f32; 2], r: [f32; 4]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

// ---- Text helpers

fn styled(t: Text, color: Option<u32>, underline: bool) -> Text {
    let mut style = TextStyle::default();
    style.color = color.map(|c| format!("#{:06X}", c & 0xFF_FFFF));
    if underline {
        style.underlined = Some(true);
    }
    t.with_style(style)
}

fn named_color(t: Text, color: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    t.with_style(style)
}

fn tl(key: &str) -> Text {
    Text::translate(key, Vec::new())
}

/// DecimalFormat's HALF_EVEN rounding of `v` to a whole number.
fn half_even(v: f64) -> f64 {
    let f = v.floor();
    match v - f {
        d if d > 0.5 => f + 1.0,
        d if d < 0.5 => f,
        _ if f % 2.0 == 0.0 => f,
        _ => f + 1.0,
    }
}

/// Util.COMMA_FORMAT (`#,###,###.##`).
pub(crate) fn comma_format(v: f32) -> String {
    let hundredths = half_even(f64::from(v).abs() * 100.0) as i64;
    let neg = v < 0.0;
    let whole = hundredths / 100;
    let frac = hundredths % 100;
    let mut s = commas(whole);
    if frac > 0 {
        let f = format!("{frac:02}");
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    if neg && (whole != 0 || frac != 0) { format!("-{s}") } else { s }
}

/// Util.PERCENT_BOOST_FORMAT (`#%`, `+` before a positive).
pub(crate) fn percent_boost(v: f32) -> String {
    let p = (half_even(f64::from(v).abs() * 100.0) as i64) * if v < 0.0 { -1 } else { 1 };
    if p >= 0 { format!("+{p}%") } else { format!("{p}%") }
}

/// Util.BONUS_FORMAT (`#.##`, `+` before a positive).
pub(crate) fn bonus(v: f32) -> String {
    let s = comma_format(v);
    if v >= 0.0 { format!("+{s}") } else { s }
}

/// Mth.hsvToRgb.
fn hsv(h: f32, s: f32, v: f32) -> u32 {
    let i = ((h * 6.0) as i32).rem_euclid(6);
    let f = h * 6.0 - (h * 6.0).floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let c = |x: f32| ((x * 255.0) as u32).min(255);
    (c(r) << 16) | (c(g) << 8) | c(b)
}

/// IToolStat.formatColored: the prefix, then the value coloured from red to green by `offset + value`.
fn colored(prefix: &str, value: f32, text: String) -> Text {
    let hue = (0.5 + value).rem_euclid(2.0);
    tl(prefix).append(styled(Text::literal(text), Some(hsv(hue / 1.5, 1.0, 0.75)), false))
}

/// IToolStat.formatNumber: the stat's name and its value in the stat's colour.
fn number(key: &str, color: u32, v: f32) -> Text {
    tl(key).append(styled(Text::literal(comma_format(v)), Some(color), false))
}

const C_DURABILITY: u32 = 0x47CC47;
const C_DAMAGE: u32 = 0xD76464;
const C_SPEED: u32 = 0x8547CC;
const C_MINING: u32 = 0x78A0CD;

fn tier_text(t: usize) -> Text {
    let id = TIERS[t.min(5)];
    tl("tool_stat.tconstruct.harvest_tier").append(tl(&format!("stat.tconstruct.harvest_tier.{}", id.replace(':', "."))))
}

// ---- The tinker station's panels (TinkerStationScreen.updateDisplay, ToolTableScreen.updateToolPanel/ModifierPanel)

/// ITinkerStationDisplay.getStatInformation (TooltipUtil.getDefaultStats / getArmorStats): the stats the tool shows.
fn tool_stats(host: &dyn ClientHost, stack: &ItemStack) -> Vec<Text> {
    let id = sid(stack);
    let tools = tooling(host);
    let tag = |t: &str| crate::smeltery::casting_recipes::tag_items(host, t).contains(id);
    let mut out = Vec::new();
    if !tool_initialized(stack) {
        out.push(tl("tooltip.tconstruct.uninitialized"));
        return out;
    }
    if tools.durability.contains(id) {
        let max = tool_durability(stack);
        if tool_broken(stack) {
            out.push(tl("tool_stat.tconstruct.durability").append(named_color(tl("tooltip.tconstruct.tool.broken"), "red")));
        } else {
            let cur = (max - stack.damage() as i32).max(0);
            out.push(tl("tool_stat.tconstruct.durability").append(styled(Text::literal(format!("{} / {}", commas(i64::from(cur)), commas(i64::from(max)))), Some(C_DURABILITY), false)));
        }
    }
    let armor = tag("tconstruct:modifiable/armor");
    let primary = tools.melee_primary.contains(id);
    if primary {
        out.push(number("tool_stat.tconstruct.attack_damage", C_DAMAGE, tool_stat(stack, ST_ATTACK_DAMAGE) + 1.0));
        out.push(number("tool_stat.tconstruct.attack_speed", C_SPEED, tool_stat(stack, ST_ATTACK_SPEED)));
    }
    if tag("tconstruct:modifiable/ranged") {
        out.push(number("tool_stat.tconstruct.draw_speed", C_SPEED, tool_stat(stack, "tconstruct:draw_speed")));
        out.push(number("tool_stat.tconstruct.velocity", C_MINING, tool_stat(stack, "tconstruct:velocity")));
        if tag("tconstruct:modifiable/ranged/launcher") {
            out.push(number("tool_stat.tconstruct.projectile_damage", C_DAMAGE, tool_stat(stack, "tconstruct:projectile_damage")));
            out.push(number("tool_stat.tconstruct.accuracy", C_SPEED, tool_stat(stack, "tconstruct:accuracy")));
        }
    }
    if !primary && tools.melee_weapon.contains(id) {
        out.push(number("tool_stat.tconstruct.attack_damage", C_DAMAGE, tool_stat(stack, ST_ATTACK_DAMAGE) + 1.0));
        out.push(number("tool_stat.tconstruct.attack_speed", C_SPEED, tool_stat(stack, ST_ATTACK_SPEED)));
    }
    if tools.harvest.contains(id) {
        if tools.harvest_primary.contains(id) {
            out.push(tier_text(tool_tier(stack)));
        }
        out.push(number("tool_stat.tconstruct.mining_speed", C_MINING, tool_stat(stack, ST_MINING_SPEED)));
    }
    if armor {
        out.push(number("tool_stat.tconstruct.armor", C_SPEED, tool_stat(stack, "tconstruct:armor")));
        let t = tool_stat(stack, "tconstruct:armor_toughness");
        if t != 0.0 {
            out.push(number("tool_stat.tconstruct.armor_toughness", C_SPEED, t));
        }
        let k = tool_stat(stack, "tconstruct:knockback_resistance");
        if k != 0.0 {
            out.push(number("tool_stat.tconstruct.knockback_resistance", C_SPEED, k * 10.0));
        }
    }
    // TooltipBuilder.addAllFreeSlots.
    for slot in ["upgrades", "abilities", "defense", "souls"] {
        let n = md::free_slots(stack, slot);
        if n > 0 {
            let key = format!("stat.tconstruct.slot.prefix.{slot}");
            let color = text_color(&key);
            out.push(styled(tl(&key), color, false).append(Text::literal(n.to_string())));
        }
    }
    out
}

/// ToolTableScreen.updateModifierPanel: the tool's modifiers (traits with Ctrl, upgrades with Shift) and their
/// descriptions as the tooltips.
fn modifier_panel(host: &dyn ClientHost, stack: &ItemStack, ctrl: bool, shift: bool) -> Content {
    let reg = md::registry(host);
    let all = md::entries_of(stack, C_MODIFIERS);
    let ups = md::entries_of(stack, md::C_UPGRADES);
    let (caption, list): (&str, Vec<(String, i32)>) = if ctrl {
        let up: HashMap<&str, i32> = ups.iter().map(|e| (e.id.as_str(), e.level)).collect();
        ("gui.tconstruct.tinker_station.traits", all.iter().filter_map(|e| Some((e.id.clone(), e.level - up.get(e.id.as_str()).copied().unwrap_or(0))).filter(|(_, l)| *l > 0)).collect())
    } else if shift {
        ("gui.tconstruct.tinker_station.upgrades", ups.iter().map(|e| (e.id.clone(), e.level)).collect())
    } else {
        ("gui.tconstruct.tinker_station.modifiers", all.iter().map(|e| (e.id.clone(), e.level)).collect())
    };
    let mut text = Vec::new();
    let mut tips = Vec::new();
    for (id, level) in list {
        let Some(m) = reg.get(&id) else { continue };
        if m.tips & md::TIP_STATION == 0 {
            continue;
        }
        let (name, color) = md::level_name(host, &reg, &id, level);
        text.push(styled(Text::literal(name), Some(color), false));
        tips.push(tl(&format!("{}.description", m.key)));
    }
    Content { caption: Some(tl(caption)), extra: Vec::new(), text, tooltips: Some(tips) }
}

/// TinkerStationScreen.ASCII_ANVIL.
fn ascii_anvil() -> Text {
    named_color(Text::literal("\n\n       .\n     /( _________\n     |  >:=========`\n     )(  \n     \"\""), "dark_gray")
}

/// The two panels for what the station shows (TinkerStationScreen.updateDisplay, after the error check).
fn tinker_panels(host: &dyn ClientHost, lay: &ULayout, max_inputs: usize, stacks: &[Option<ItemStack>], error: Option<String>) -> [Content; 2] {
    if let Some(e) = error {
        // TinkerStationScreen.error.
        return [Content { caption: Some(tl("gui.tconstruct.error")), extra: Vec::new(), text: vec![Text::literal(e)], tooltips: None }, Content { caption: None, extra: Vec::new(), text: vec![Text::literal("")], tooltips: None }];
    }
    let result = stacks.get(max_inputs + 1).cloned().flatten();
    let shown = result.or_else(|| stacks.first().cloned().flatten());
    let tools = tooling(host);
    if let Some(stack) = shown.filter(|s| tools.modifiable.contains(sid(s))) {
        let (ns, path) = sid(&stack).split_once(':').unwrap_or(("minecraft", ""));
        let info = Content { caption: Some(tl(&format!("item.{ns}.{path}"))), extra: Vec::new(), text: tool_stats(host, &stack), tooltips: None };
        let ctrl = host.is_key_down("key.keyboard.left.control") || host.is_key_down("key.keyboard.right.control");
        return [info, modifier_panel(host, &stack, ctrl, shift_down(host))];
    }
    let info = Content { caption: Some(tl(&lay.key)), extra: Vec::new(), text: vec![tl(&format!("{}.description", lay.key))], tooltips: None };
    // The components: each shown, named slot of the layout, red while it doesn't hold what it takes.
    let active = lay.input_count().min(max_inputs);
    let filters = tools.layouts.get(&lay.id);
    let mut parts = Text::literal("");
    let mut any = false;
    for i in 0..=active {
        let s = lay.slot(i);
        if s.hidden() || s.key.is_empty() {
            continue;
        }
        any = true;
        let filter = filters.and_then(|l| if i == 0 { l.tool.as_ref() } else { l.inputs.get(i - 1) }).and_then(|f| f.filter.as_ref());
        let valid = stacks.get(i).cloned().flatten().is_some_and(|st| filter.is_none_or(|f| f.contains(sid(&st))));
        let mut entry = Text::literal(" * ");
        if !valid {
            entry = named_color(entry, "red");
        }
        parts = parts.append(entry.append(tl(&s.key)).append(Text::literal("\n")));
    }
    let components = if any { Content { caption: Some(tl("gui.tconstruct.tinker_station.components")), extra: Vec::new(), text: vec![parts], tooltips: None } } else { Content { caption: None, extra: Vec::new(), text: vec![ascii_anvil()], tooltips: None } };
    [info, components]
}

// ---- The part builder's panel (PartBuilderScreen.updateDisplay / setDisplayForMaterial)

/// IMaterialStats.getLocalizedInfo for one stat type.
fn stat_info(stats: &Stats) -> Vec<Text> {
    let d = "tool_stat.tconstruct.durability";
    match stats {
        Stats::Head { durability, mining_speed, tier, attack } => vec![
            number(d, C_DURABILITY, *durability as f32),
            tier_text(*tier),
            number("tool_stat.tconstruct.mining_speed", C_MINING, *mining_speed),
            number("tool_stat.tconstruct.attack_damage", C_DAMAGE, *attack),
        ],
        Stats::Handle { durability, mining_speed, melee_speed, melee_damage } => vec![
            colored(d, *durability, percent_boost(*durability)),
            colored("tool_stat.tconstruct.attack_damage", *melee_damage, percent_boost(*melee_damage)),
            colored("tool_stat.tconstruct.attack_speed", *melee_speed, percent_boost(*melee_speed)),
            colored("tool_stat.tconstruct.mining_speed", *mining_speed, percent_boost(*mining_speed)),
        ],
        Stats::Limb { durability, draw_speed, velocity, accuracy } => vec![
            number(d, C_DURABILITY, *durability as f32),
            colored("tool_stat.tconstruct.draw_speed", *draw_speed, bonus(*draw_speed)),
            colored("tool_stat.tconstruct.velocity", *velocity, bonus(*velocity)),
            colored("tool_stat.tconstruct.accuracy", *accuracy, bonus(*accuracy)),
        ],
        Stats::Grip { durability, accuracy, melee_damage } => vec![
            colored(d, *durability, percent_boost(*durability)),
            colored("tool_stat.tconstruct.accuracy", *accuracy, bonus(*accuracy)),
            number("tool_stat.tconstruct.attack_damage", C_DAMAGE, *melee_damage),
        ],
        Stats::Plating { durability, armor, toughness, knockback } => {
            let mut v = vec![number(d, C_DURABILITY, *durability as f32), number("tool_stat.tconstruct.armor", C_SPEED, *armor)];
            if *toughness != 0.0 {
                v.push(number("tool_stat.tconstruct.armor_toughness", C_SPEED, *toughness));
            }
            if *knockback != 0.0 {
                v.push(number("tool_stat.tconstruct.knockback_resistance", C_SPEED, *knockback * 10.0));
            }
            v
        }
        Stats::Slime { durability, overslime } => vec![number(d, C_DURABILITY, *durability as f32), number("tool_stat.tconstruct.overslime", C_DURABILITY, *overslime as f32)],
        Stats::Skull { durability, armor } => vec![number(d, C_DURABILITY, *durability as f32), number("tool_stat.tconstruct.armor", C_SPEED, *armor as f32)],
        Stats::Repair { .. } | Stats::Statless => Vec::new(),
    }
}

/// The part builder's panel for its slots and the buttons the server sent.
fn part_panel(host: &dyn ClientHost, stacks: &[Option<ItemStack>], data: &[i32]) -> Content {
    let material = stacks.first().cloned().flatten();
    let recipes = material_recipes(host);
    let buttons: Vec<usize> = station::part_buttons(data);
    let selected = usize::try_from(station::data_slot(data, 0)).ok().and_then(|i| buttons.get(i)).and_then(|&r| recipes.part_builder.get(r));
    let first = buttons.first().and_then(|&r| recipes.part_builder.get(r));
    let mut c = Content::default();
    match material.as_ref().and_then(|m| material_value(host, m).map(|v| (m, v))) {
        Some((stack, value)) => {
            let mats = materials(host);
            let key = material_key(&value.material.0, "");
            c.caption = Some(styled(tl(&key), text_color(&key), false));
            // IMaterialValue.getMaterialValue: count × value / needed, dark red below the selected part's cost.
            let amount = stack.count() as f32 * value.value as f32 / value.needed.max(1) as f32;
            let mut v = Text::literal(comma_format(amount));
            if selected.is_some_and(|r| amount < r.cost as f32) {
                v = named_color(v, "dark_red");
            }
            c.extra.push(styled(Text::translate("gui.tconstruct.part_builder.material_value", vec![v]), Some(0x7F_FFFF), false));
            let mut text = Vec::new();
            let mut tips = Vec::new();
            if let Some(m) = mats.get(&value.material.0) {
                if !m.craftable && !selected.or(first).is_some_and(|r| matches!(r.output, PartOutput::Part { allow_uncraftable: true, .. })) {
                    text.push(named_color(tl("gui.tconstruct.part_builder.uncraftable"), "red"));
                    tips.push(tl("gui.tconstruct.part_builder.uncraftable.tooltip"));
                    text.push(Text::literal(""));
                    tips.push(Text::literal(""));
                }
                let reg = md::registry(host);
                let mut types: Vec<&String> = m.stats.keys().collect();
                types.sort_by(|a, b| rl_cmp(a, b));
                for t in types {
                    if t == "tconstruct:repair_kit" {
                        continue;
                    }
                    let info = stat_info(&m.stats[t]);
                    if info.is_empty() {
                        continue;
                    }
                    let (ns, path) = t.split_once(':').unwrap_or(("tconstruct", t));
                    text.push(styled(tl(&format!("stat.{ns}.{path}")), None, true));
                    tips.push(Text::literal(""));
                    let descs = info.len();
                    text.extend(info);
                    tips.extend((0..descs).map(|_| Text::literal("")));
                    for (tid, level) in m.traits(t) {
                        let Some(md_) = reg.get(tid) else { continue };
                        if md_.tips & !(md::TIP_TOOL | md::TIP_STATION) == 0 {
                            continue;
                        }
                        let (name, color) = md::level_name(host, &reg, tid, *level);
                        text.push(styled(Text::literal(name), Some(color), false));
                        tips.push(tl(&format!("{}.description", md_.key)));
                    }
                    text.push(Text::literal(""));
                    tips.push(Text::literal(""));
                }
                if host.text_string(text.last().unwrap_or(&Text::literal("x"))).is_empty() {
                    text.pop();
                    tips.pop();
                }
            }
            c.text = text;
            c.tooltips = Some(tips);
        }
        None => {
            c.caption = Some(tl("block.tconstruct.part_builder"));
            c.text = vec![tl("gui.tconstruct.part_builder.info")];
        }
    }
    // The pattern's cost, for a selected part.
    if let Some(r) = selected.filter(|r| r.cost > 0) {
        c.extra.insert(0, named_color(Text::translate("gui.tconstruct.part_builder.cost", vec![Text::literal(r.cost.to_string())]), "gold"));
    }
    c
}

// ---- Layout of a panel's text (InfoPanelScreen.getTotalLines, calcNeededHeight, updateSliderParameters)

fn lay_out(host: &dyn ClientHost, content: Content, rect: [f32; 4], scale: f32, shift: [f32; 2], slider_shift: f32) -> View {
    let mut v = View { rect, scale, shift, slider_shift, content, ..View::default() };
    let font_h = v.font_h();
    let wrap = |narrow: bool| -> (Vec<Text>, Vec<usize>) {
        let mut w = rect[2] as i32 - 4 * 2 + 2;
        if narrow {
            w -= 3 + 3;
        }
        let w = (w as f32 / scale) as i32;
        let mut lines = Vec::new();
        let mut starts = Vec::new();
        for t in &v.content.text {
            starts.push(lines.len());
            if host.text_string(t).is_empty() {
                lines.push(Text::literal(""));
            } else {
                lines.extend(host.text_split(t, w));
            }
        }
        (lines, starts)
    };
    let needed = |n: usize| (v.head() + (font_h as f32 + 0.5) * n as f32) as i32;
    let avail = rect[3] as i32 - 10;
    let (lines, starts) = wrap(false);
    if needed(lines.len()) <= avail {
        v.lines = lines;
        v.starts = starts;
        return v;
    }
    let (lines, starts) = wrap(true);
    let over = needed(lines.len()) - avail;
    v.max = Some(over / font_h + i32::from(over % font_h > 0));
    v.lines = lines;
    v.starts = starts;
    v
}

const PANEL: &str = "tconstruct:gui/panel";
const TINKER: &str = "tconstruct:gui/tinker";
const ICONS: &str = "tconstruct:gui/icons";
const TEXT_COLOR: u32 = 0xFFF0_F0F0;

fn sprite(draw: &mut dyn DrawContext, tex: &str, o: [f32; 2], at: [f32; 2], uv: [f32; 4], tint: Option<u32>) {
    draw.sprite(tex, uv, [o[0] + at[0], o[1] + at[1], uv[2], uv[3]], tint);
}

/// ScalableElementScreen: a texture piece repeated over `w` × `h`.
fn tiled(draw: &mut dyn DrawContext, tex: &str, at: [f32; 2], uv: [f32; 4], w: f32, h: f32) {
    let mut y = 0.0;
    while y < h {
        let ph = uv[3].min(h - y);
        let mut x = 0.0;
        while x < w {
            let pw = uv[2].min(w - x);
            draw.sprite(tex, [uv[0], uv[1], pw, ph], [at[0] + x, at[1] + y, pw, ph], None);
            x += pw;
        }
        y += ph;
    }
}

/// InfoPanelScreen.renderBg: the border and background, the "?", the caption (and the part builder's two lines,
/// centred), the text from the slider's line, the slider.
fn draw_panel(host: &dyn ClientHost, draw: &mut dyn DrawContext, o: [f32; 2], v: &View, scroll: i32, mouse: [f32; 2]) {
    let [x, y, w, h] = [o[0] + v.rect[0], o[1] + v.rect[1], v.rect[2], v.rect[3]];
    let [sx, sy] = v.shift;
    if h == 83.0 {
        draw.sprite(PANEL, [sx, sy, 126.0, 83.0], [x, y, w, h], None);
    } else {
        // BorderWidget around BACKGROUND, stretched by repeating.
        draw.sprite(PANEL, [sx, sy, 4.0, 4.0], [x, y, 4.0, 4.0], None);
        draw.sprite(PANEL, [sx + 122.0, sy, 4.0, 4.0], [x + w - 4.0, y, 4.0, 4.0], None);
        draw.sprite(PANEL, [sx, sy + 79.0, 4.0, 4.0], [x, y + h - 4.0, 4.0, 4.0], None);
        draw.sprite(PANEL, [sx + 122.0, sy + 79.0, 4.0, 4.0], [x + w - 4.0, y + h - 4.0, 4.0, 4.0], None);
        tiled(draw, PANEL, [x + 4.0, y], [sx + 4.0, sy, 118.0, 4.0], w - 8.0, 4.0);
        tiled(draw, PANEL, [x + 4.0, y + h - 4.0], [sx + 4.0, sy + 79.0, 118.0, 4.0], w - 8.0, 4.0);
        tiled(draw, PANEL, [x, y + 4.0], [sx, sy + 4.0, 4.0, 75.0], 4.0, h - 8.0);
        tiled(draw, PANEL, [x + w - 4.0, y + 4.0], [sx + 122.0, sy + 4.0, 4.0, 75.0], 4.0, h - 8.0);
        tiled(draw, PANEL, [x + 4.0, y + 4.0], [sx + 4.0, sy + 4.0, 118.0, 75.0], w - 8.0, h - 8.0);
    }
    let font_h = v.font_h() as f32;
    let mut ty = y + 5.0;
    if v.content.tooltips.as_ref().is_some_and(|t| !t.is_empty()) {
        draw.text("?", [x + w - 4.0 - draw.text_width("?") / 2.0, ty], 0xFF5F_5F5F, false);
    }
    let centred: Vec<&Text> = v.content.caption.iter().chain(v.content.extra.iter()).collect();
    let mut head: Vec<(Text, [f32; 2])> = Vec::new();
    for (i, t) in centred.into_iter().enumerate() {
        let t = if i == 0 && v.content.caption.is_some() { styled(Text::literal("").append(t.clone()), None, true) } else { t.clone() };
        let tw = host.text_width(&t) as f32;
        head.push((t, [(x + (w / 2.0).floor() - (tw / 2.0).floor()), ty]));
        ty += font_h + 3.0;
    }
    let s = v.scale;
    let line_h = 9.0 + 0.5;
    let bottom = (y + h - 5.0) / s;
    let mut body: Vec<(Text, [f32; 2])> = Vec::new();
    let mut ly = ty / s;
    for line in v.lines.iter().skip(scroll.max(0) as usize) {
        if ly + line_h - 0.5 > bottom {
            break;
        }
        body.push((line.clone(), [(x + 5.0) / s, ly]));
        ly += line_h;
    }
    let _ = draw.draw_gui(&mut |c| {
        for (t, at) in &head {
            let _ = c.text(t, *at, TEXT_COLOR, true);
        }
        c.scope(&[PoseOp::Scale(s, s)], None, &mut |c| {
            for (t, at) in &body {
                let _ = c.text(t, *at, TEXT_COLOR, true);
            }
            Ok(())
        })
    });
    // SliderWidget: the bar between its caps, the knob at the value.
    if let Some(max) = v.max {
        let r = v.slider_rect();
        let (bx, by) = (o[0] + r[0], o[1] + r[1]);
        let ssx = v.slider_shift;
        draw.sprite(PANEL, [ssx + 3.0, 88.0, 3.0, 4.0], [bx, by, 3.0, 4.0], None);
        tiled(draw, PANEL, [bx, by + 4.0], [ssx, 88.0, 3.0, 8.0], 3.0, r[3] - 8.0);
        draw.sprite(PANEL, [ssx + 3.0, 92.0, 3.0, 4.0], [bx, by + r[3] - 4.0, 3.0, 4.0], None);
        let knob_y = by + if max > 0 { (r[3] - 5.0) * scroll.clamp(0, max) as f32 / max as f32 } else { 0.0 };
        let hover = hit(mouse, [bx, knob_y, 3.0, 5.0]);
        draw.sprite(PANEL, [ssx + if hover { 3.0 } else { 0.0 }, 83.0, 3.0, 5.0], [bx, knob_y, 3.0, 5.0], None);
    }
}

/// The hovered panel's tooltip (InfoPanelScreen.renderTooltip): the "?" hint, or the hovered entry's tooltip (Java's
/// lookup: the entries that start before the hovered line are counted, so a wrapped entry's later lines show the
/// next entry's).
fn panel_tooltip(host: &dyn ClientHost, o: [f32; 2], v: &View, scroll: i32, mouse: [f32; 2], gui_w: f32) -> Option<(Vec<Text>, [f32; 2])> {
    let tips = v.content.tooltips.as_ref()?;
    let [x, y, w, h] = [o[0] + v.rect[0], o[1] + v.rect[1], v.rect[2], v.rect[3]];
    if mouse[0] < x || mouse[0] > x + w {
        return None;
    }
    let font_h = v.font_h() as f32;
    let q = host.text_width(&Text::literal("?")) as f32;
    if mouse[0] >= x + w - 4.0 - (q / 2.0).floor() && mouse[0] < x + w && mouse[1] > y + 5.0 && mouse[1] < y + 5.0 + font_h {
        let lines = host.text_split(&tl("gui.tconstruct.general.hover"), 150);
        return Some((lines, [mouse[0] - 155.0, mouse[1]]));
    }
    let mut ty = y + 5.0 + v.head();
    let line_h = 9.5 * v.scale;
    let bottom = y + h - 5.0;
    let mut hovered = None;
    for i in scroll.max(0) as usize..v.lines.len() {
        if ty + line_h > bottom {
            break;
        }
        if mouse[1] > ty && mouse[1] <= ty + line_h {
            hovered = Some(i);
            break;
        }
        ty += line_h;
    }
    let hovered = hovered?;
    let entry = v.starts.iter().take_while(|&&s| hovered > s).count();
    let tip = tips.get(entry).filter(|t| !host.text_string(t).is_empty())?;
    let mut mx = mouse[0];
    let mut width = (gui_w - mx - 12.0).clamp(0.0, 200.0);
    if width < 100.0 {
        mx -= 100.0 - width;
        width = 100.0;
    }
    let lines = host.text_split(tip, width as i32);
    let at = [mx, mouse[1] - (lines.len() as f32 * font_h / 2.0).floor()];
    Some((lines, at))
}

// ---- Drawing the tinker station (TinkerStationScreen.renderBg)

fn render_icon(draw: &mut dyn DrawContext, icon: &Icon, at: [f32; 2], size: f32) {
    match icon {
        Icon::Pattern(p) => {
            let (ns, path) = p.split_once(':').unwrap_or(("tconstruct", p));
            draw.sprite(&format!("{ns}:gui/tinker_pattern/{path}"), [0.0, 0.0, 16.0, 16.0], [at[0], at[1], size, size], None);
        }
        Icon::Item { item, materials } => {
            if let Some(mut stack) = new_stack(item, 1) {
                if !materials.is_empty() {
                    set_component(&mut stack, C_MATERIALS, Some(Tag::List(materials.iter().map(|m| Tag::String(js(m))).collect())));
                }
                draw.item_stack(&stack, at, size);
            }
        }
        Icon::None => {}
    }
}

/// Everything the tinker station and the anvils draw behind their slots, and the panels; the slots laid out for the
/// selected layout; the name box shown or hidden.
pub(crate) fn draw_tinker(host: &dyn ClientHost, block: &str, data: &[i32], draw: &mut dyn DrawContext, o: [f32; 2]) {
    let n = max_inputs(block);
    let metal = n > 3;
    let menu = if block == TINKER_STATION { TINKER_STATION } else { TINKERS_ANVIL };
    let stacks = menu_stacks(host, n + 2);
    let filled: Vec<bool> = stacks.iter().map(Option::is_some).collect();
    let (selected, buttons, mouse) = ui(|u| {
        if !u.open || u.block != block {
            // No init seen (no widgets): draw the station's own layout.
            return (block.to_owned(), station_buttons(block, &layouts().sorted, &|id| layout(id).input_count(), n), [f32::MIN; 2]);
        }
        u.origin = o;
        (u.selected.clone(), u.buttons.clone(), u.mouse)
    });
    let lay = layout(&selected);
    let places = slot_places(&lay, n, &filled);
    for (i, p) in places.iter().enumerate() {
        let _ = host.set_screen_slot(menu, i, *p);
    }
    let code = [station::data_slot(data, 0), station::data_slot(data, 1), station::data_slot(data, 2), station::data_slot(data, 3)];
    let error = super::modrecipe::error_text(host, code);
    // The name box (updateDisplay): untouched while there is an error.
    if error.is_none() {
        let show = name_box_shown(stacks.get(n + 1).is_some_and(Option::is_some), n, filled.first().copied().unwrap_or(false));
        ui(|u| {
            if !show {
                u.name_editable = false;
                u.name_shown = false;
                if let Some(t) = u.name.as_mut() {
                    t.set_value("");
                }
            } else if !u.name_editable {
                u.name_editable = true;
                u.name_shown = true;
                if let Some(t) = u.name.as_mut() {
                    t.set_value("");
                }
            }
            let now = u.name.as_ref().map(|t| t.value.clone()).unwrap_or_default();
            if now != u.name_sent {
                u.name_sent = now.clone();
                u.outbox.push((rename_channel(), now.into_bytes()));
            }
        });
    }
    // The panels, made again when what they show changes.
    let ctrl = host.is_key_down("key.keyboard.left.control") || host.is_key_down("key.keyboard.right.control");
    let key = format!("{selected}|{code:?}|{ctrl}|{}|{}", shift_down(host), stacks.iter().map(|s| station::stack_key(s)).collect::<Vec<_>>().join(";"));
    let fresh = ui(|u| u.key != key);
    if fresh {
        let [a, b] = tinker_panels(host, &lay, n, &stacks, error);
        let shift = if metal { [126.0, 83.0] } else { [126.0, 0.0] };
        let ss = if metal { 12.0 } else { 6.0 };
        let views = vec![lay_out(host, a, [178.0, 11.0, 126.0, 83.0], 8.0 / 9.0, shift, ss), lay_out(host, b, [178.0, 98.0, 126.0, 83.0], 7.0 / 9.0, shift, ss)];
        ui(|u| {
            u.key = key;
            for (i, v) in views.iter().enumerate() {
                if let Some(s) = u.scroll.get_mut(i) {
                    *s = (*s).clamp(0, v.max.unwrap_or(0));
                }
            }
            u.views = views;
        });
    }
    let (views, scroll) = ui(|u| (u.views.clone(), u.scroll.clone()));

    // The background, the layout's icon under its cover, the slots' backgrounds and borders.
    sprite(draw, TINKER, o, [0.0, 0.0], [0.0, 0.0, 176.0, 184.0], None);
    render_icon(draw, &lay.icon, [o[0] + 12.5, o[1] + 22.0], 16.0 * 3.7);
    sprite(draw, TINKER, o, [7.0, 18.0], [176.0, 18.0, 70.0, 64.0], Some(0xD1FF_FFFF));
    let active = lay.input_count().min(n);
    for i in 0..=active {
        if i == 0 && lay.tool.hidden() {
            continue;
        }
        if let Some(p) = places.get(i).copied().flatten() {
            sprite(draw, TINKER, o, [p[0] - 1.0, p[1] - 1.0], [176.0, 0.0, 18.0, 18.0], Some(0x47FF_FFFF));
        }
    }
    for p in places.iter().flatten() {
        sprite(draw, TINKER, o, [p[0] - 1.0, p[1] - 1.0], [194.0, 0.0, 18.0, 18.0], None);
    }
    // The beams over the buttons and the panels.
    let beam_v = if metal { 209.0 } else { 202.0 };
    let beam = |draw: &mut dyn DrawContext, left: f32, width: f32| {
        sprite(draw, TINKER, o, [left - 2.0, 0.0], [0.0, beam_v, 2.0, 7.0], None);
        sprite(draw, TINKER, o, [left, 0.0], [2.0, beam_v, width.min(129.0), 7.0], None);
        sprite(draw, TINKER, o, [left + width, 0.0], [131.0, beam_v, 2.0, 7.0], None);
    };
    beam(&mut *draw, BUTTONS_LEFT, BUTTONS_WIDTH);
    beam(&mut *draw, 178.0, 126.0);
    let deco = if metal { 36.0 } else { 18.0 };
    let shown = buttons.len().min(MAX_BUTTONS);
    for i in 0..shown {
        let p = button_pos(i);
        sprite(draw, TINKER, o, [p[0], p[1] - 2.0], [deco, 198.0, 18.0, 2.0], None);
        if i + COLUMNS < shown {
            sprite(draw, TINKER, o, [p[0], p[1] + 18.0], [deco, 196.0, 18.0, 2.0], None);
        }
    }
    for v in &views {
        let [x, y, w, _] = v.rect;
        sprite(draw, TINKER, o, [x + 5.0, y - 4.0], [deco, 196.0, 5.0, 4.0], None);
        sprite(draw, TINKER, o, [x + w - 5.0 - 9.0, y - 4.0], [deco + 9.0, 196.0, 9.0, 4.0], None);
    }
    // The empty slots' patterns.
    for (i, p) in places.iter().enumerate() {
        let (Some(p), false) = (p, filled.get(i).copied().unwrap_or(false)) else { continue };
        if let Some(icon) = lay.slot(i).icon.filter(|_| !lay.slot(i).hidden()) {
            render_icon(draw, &Icon::Pattern(icon), [o[0] + p[0], o[1] + p[1]], 16.0);
        }
    }
    // The panels.
    for (i, v) in views.iter().enumerate() {
        draw_panel(host, draw, o, v, scroll.get(i).copied().unwrap_or(0), mouse);
    }
    // The buttons (SlotButtonItem: pressed, hovered or normal, then the icon).
    let style_v = if metal { 216.0 - 18.0 } else { 216.0 - 36.0 };
    for (i, id) in buttons.iter().take(shown).enumerate() {
        let p = button_pos(i);
        let at = [o[0] + p[0], o[1] + p[1]];
        let u = if *id == selected {
            144.0
        } else if hit(mouse, [at[0], at[1], 18.0, 18.0]) {
            216.0
        } else {
            180.0
        };
        draw.sprite(ICONS, [u, style_v, 18.0, 18.0], [at[0], at[1], 18.0, 18.0], None);
        render_icon(draw, &layout(id).icon, [at[0] + 1.0, at[1] + 1.0], 16.0);
    }
    // The titles (drawContainerName at 8, 8), and the name box's frame.
    let title = lang(host, &format!("block.{}", block.replace(':', ".")), &words(block.split(':').nth(1).unwrap_or("")));
    draw.text(&title, [o[0] + 8.0, o[1] + 8.0], 0xFF40_4040, false);
    draw.text(&lang(host, "container.inventory", "Inventory"), [o[0] + 8.0, o[1] + 90.0], 0xFF40_4040, false);
    if ui(|u| u.name_shown) {
        sprite(draw, TINKER, o, [79.0, 5.0], [0.0, 244.0, 90.0, 12.0], None);
    }
}

/// The part builder's panel, right of its screen (PartInfoPanelScreen: 126 wide, the screen's height).
pub(crate) fn draw_part_builder(host: &dyn ClientHost, data: &[i32], draw: &mut dyn DrawContext, o: [f32; 2]) {
    let stacks = menu_stacks(host, 3);
    let key = format!("{data:?}|{}", stacks.iter().map(|s| station::stack_key(s)).collect::<Vec<_>>().join(";"));
    let mouse = ui(|u| {
        if u.open && u.menu == PART_BUILDER {
            u.origin = o;
        }
        u.mouse
    });
    if ui(|u| u.key != key) {
        let v = lay_out(host, part_panel(host, &stacks, data), [176.0, 0.0, 126.0, 184.0], 7.0 / 9.0, [0.0, 0.0], 0.0);
        ui(|u| {
            u.key = key;
            if let Some(s) = u.scroll.get_mut(0) {
                *s = (*s).clamp(0, v.max.unwrap_or(0));
            }
            u.views = vec![v];
        });
    }
    let (views, scroll) = ui(|u| (u.views.clone(), u.scroll.clone()));
    if let Some(v) = views.first() {
        draw_panel(host, draw, o, v, scroll.first().copied().unwrap_or(0), mouse);
    }
}

/// `screen_render_post`: the pointer for the next frame, and the hovered panel's tooltip over everything.
pub(crate) fn render_post(host: &dyn ClientHost, draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
    if !is_ours(screen.menu) {
        return;
    }
    let gui_w = draw.size()[0];
    let (views, scroll, o) = ui(|u| {
        u.mouse = screen.mouse;
        (u.views.clone(), u.scroll.clone(), u.origin)
    });
    for (i, v) in views.iter().enumerate() {
        if let Some((lines, at)) = panel_tooltip(host, o, v, scroll.get(i).copied().unwrap_or(0), screen.mouse, gui_w) {
            let _ = draw.gui_tooltip(&lines, at);
            break;
        }
    }
}

// ---- The widgets: the buttons, the panels' clicks and wheel, the name box

/// An invisible widget over a region of the screen that takes its clicks (so they never fall through as a click
/// outside the screen, as Java's module areas don't) and acts on them.
enum Region {
    Buttons,
    Panel(usize),
}

impl Region {
    fn rect(&self) -> [f32; 4] {
        ui(|u| {
            let r = match self {
                Region::Buttons => buttons_area(u.buttons.len().min(MAX_BUTTONS)),
                Region::Panel(i) => u.views.get(*i).map_or([0.0; 4], |v| v.rect),
            };
            [u.origin[0] + r[0], u.origin[1] + r[1], r[2], r[3]]
        })
    }
}

fn set_from_slider(u: &mut Ui, i: usize, y: f32) {
    let Some(v) = u.views.get(i) else { return };
    let Some(max) = v.max else { return };
    let r = v.slider_rect();
    let f = ((y - u.origin[1] - r[1] - 2.5) / (r[3] - 5.0)).clamp(0.0, 1.0);
    if let Some(s) = u.scroll.get_mut(i) {
        *s = (f * max as f32).round() as i32;
    }
}

impl ScreenWidget for Region {
    fn bounds(&self) -> [f32; 4] {
        self.rect()
    }

    fn mouse_clicked(&mut self, host: &mut dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32, _double: bool) -> bool {
        if !hit(mouse, self.rect()) {
            return false;
        }
        match self {
            Region::Buttons => {
                if button != 0 {
                    return true;
                }
                // TinkerStationButtonsWidget's press: the layout is selected here and on the server.
                let picked = ui(|u| {
                    let i = (0..u.buttons.len().min(MAX_BUTTONS)).find(|&i| {
                        let p = button_pos(i);
                        hit(mouse, [u.origin[0] + p[0], u.origin[1] + p[1], 18.0, 18.0])
                    })?;
                    u.selected = u.buttons[i].clone();
                    u.key.clear();
                    Some(u.selected.clone())
                });
                if let Some(id) = picked {
                    let _ = host.send_payload_to_server(&select_channel(), PayloadBytes(id.into_bytes()));
                    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
                }
            }
            Region::Panel(i) => {
                let i = *i;
                ui(|u| {
                    let Some(v) = u.views.get(i) else { return };
                    let r = v.slider_rect();
                    if button == 0 && v.max.is_some() && hit(mouse, [u.origin[0] + r[0], u.origin[1] + r[1], r[2] + 1.0, r[3] + 1.0]) {
                        u.drag = Some(i);
                        set_from_slider(u, i, mouse[1]);
                    }
                });
            }
        }
        true
    }

    fn mouse_released(&mut self, _host: &mut dyn ClientHost, _mouse: [f32; 2], _button: i32, _modifiers: u32) -> bool {
        ui(|u| u.drag.take()).is_some()
    }

    fn mouse_dragged(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], _button: i32, _delta: [f32; 2], _modifiers: u32) -> bool {
        let Region::Panel(i) = self else { return false };
        ui(|u| {
            if u.drag != Some(*i) {
                return false;
            }
            set_from_slider(u, *i, mouse[1]);
            true
        })
    }

    fn mouse_scrolled(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], scroll: [f64; 2], _modifiers: u32) -> bool {
        let Region::Panel(i) = *self else { return false };
        let i = &i;
        if !hit(mouse, self.rect()) {
            return false;
        }
        ui(|u| {
            let Some(max) = u.views.get(*i).and_then(|v| v.max) else { return false };
            let Some(s) = u.scroll.get_mut(*i) else { return false };
            let step = if scroll[1] > 0.0 { -1 } else if scroll[1] < 0.0 { 1 } else { 0 };
            *s = (*s + step).clamp(0, max);
            true
        })
    }
}

/// The name box (TinkerStationScreen's EditBox: 82 × 9 at 80, 7, no border, white, at most 50 characters).
struct NameBox;

impl NameBox {
    fn changed(host: &mut dyn ClientHost) {
        let send = ui(|u| {
            let now = u.name.as_ref().map(|t| t.value.clone()).unwrap_or_default();
            (now != u.name_sent).then(|| {
                u.name_sent = now.clone();
                now
            })
        });
        if let Some(name) = send {
            let _ = host.send_payload_to_server(&rename_channel(), PayloadBytes(name.into_bytes()));
        }
    }
}

impl ScreenWidget for NameBox {
    fn bounds(&self) -> [f32; 4] {
        ui(|u| [u.origin[0] + 80.0, u.origin[1] + 7.0, 82.0, 9.0])
    }

    fn visible(&self) -> bool {
        ui(|u| u.name_shown)
    }

    fn active(&self) -> bool {
        ui(|u| u.name_shown && u.name_editable)
    }

    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, _mouse: [f32; 2], _hovered: bool, focused: bool, _partial: f32) {
        let (text, cursor, at) = ui(|u| {
            let t = u.name.clone().unwrap_or_default();
            (t.value.clone(), t.cursor, [u.origin[0] + 80.0, u.origin[1] + 7.0])
        });
        // EditBox's view: the text from the start, cut to the box; the cursor while focused.
        let mut shown = String::new();
        for c in text.chars() {
            let mut next = shown.clone();
            next.push(c);
            if draw.text_width(&next) > 82.0 {
                break;
            }
            shown = next;
        }
        draw.text(&shown, at, 0xFFFF_FFFF, true);
        let _ = host;
        if focused {
            let before: String = text.chars().take(cursor).collect();
            let cx = at[0] + draw.text_width(&before).min(82.0);
            if cursor >= text.chars().count() {
                draw.text("_", [cx, at[1]], 0xFFFF_FFFF, true);
            } else {
                draw.fill([cx, at[1] - 1.0, 1.0, 10.0], 0xFFD0_D0D0);
            }
        }
    }

    fn mouse_clicked(&mut self, _host: &mut dyn ClientHost, mouse: [f32; 2], button: i32, _modifiers: u32, _double: bool) -> bool {
        button == 0 && ui(|u| u.name_shown && u.name_editable) && hit(mouse, self.bounds())
    }

    fn key_pressed(&mut self, host: &mut dyn ClientHost, key: &str, _repeat: bool, modifiers: u32) -> bool {
        if !ui(|u| u.name_focused && u.name_editable) {
            return false;
        }
        let ctrl = modifiers & 2 != 0;
        let shift = modifiers & 1 != 0;
        let edit = match key {
            "key.keyboard.backspace" => Some(EditKey::Backspace),
            "key.keyboard.delete" => Some(EditKey::Delete),
            "key.keyboard.left" => Some(EditKey::Left),
            "key.keyboard.right" => Some(EditKey::Right),
            "key.keyboard.home" => Some(EditKey::Home),
            "key.keyboard.end" => Some(EditKey::End),
            "key.keyboard.a" if ctrl => Some(EditKey::SelectAll),
            "key.keyboard.escape" => return false,
            _ => None,
        };
        if let Some(k) = edit {
            ui(|u| {
                if let Some(t) = u.name.as_mut() {
                    t.key(k, ctrl, shift);
                }
            });
            Self::changed(host);
        }
        // EditBox.canConsumeInput: a focused box takes every other key (the inventory key types, not closes).
        true
    }

    fn char_typed(&mut self, host: &mut dyn ClientHost, c: char, _modifiers: u32) -> bool {
        if !ui(|u| u.name_focused && u.name_editable) {
            return false;
        }
        if mod_api::client::widgets::is_allowed_chat_character(c) {
            ui(|u| {
                if let Some(t) = u.name.as_mut() {
                    t.insert_text(&c.to_string());
                }
            });
            Self::changed(host);
        }
        true
    }

    fn captures_input(&self) -> bool {
        ui(|u| u.name_focused && u.name_shown)
    }

    fn set_focused(&mut self, focused: bool) {
        ui(|u| u.name_focused = focused);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lay(id: &str, sort: Option<i32>, inputs: usize, tool: bool) -> ULayout {
        let slot = |x: i32| USlot { x, y: 10, icon: None, key: String::new() };
        ULayout { id: id.to_owned(), key: String::new(), sort, icon: Icon::None, tool: if tool { slot(53) } else { USlot::empty() }, inputs: (0..inputs).map(|i| slot(10 + 20 * i as i32)).collect() }
    }

    #[test]
    fn java_hashes() {
        assert_eq!(java_hash(""), 0);
        assert_eq!(java_hash("a"), 97);
        assert_eq!(java_hash("tconstruct"), "tconstruct".bytes().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c))));
        assert_eq!(rl_hash("tconstruct:pickaxe"), java_hash("tconstruct").wrapping_mul(31).wrapping_add(java_hash("pickaxe")));
    }

    #[test]
    fn sorted_by_index_main_layouts_left_out() {
        let e = vec![
            ("tconstruct:sword".to_owned(), Some(3)),
            ("tconstruct:tinker_station".to_owned(), None),
            ("tconstruct:pickaxe".to_owned(), Some(6)),
            ("tconstruct:dagger".to_owned(), Some(3)),
            ("tconstruct:plate_armor".to_owned(), Some(15)),
        ];
        let s = sorted_layouts(&e);
        assert_eq!(s.len(), 4);
        assert!(!s.contains(&"tconstruct:tinker_station".to_owned()));
        assert_eq!(s.last().map(String::as_str), Some("tconstruct:plate_armor"));
        assert_eq!(s[2], "tconstruct:pickaxe");
        // The same input in another order gives the same list (the map's order comes from the ids alone).
        let mut r = e.clone();
        r.reverse();
        assert_eq!(sorted_layouts(&r), s);
    }

    #[test]
    fn the_data_layouts() {
        let l = parse_layouts(&table().json["layouts"]);
        assert_eq!(l.by_id.len(), 23);
        // The three station layouts are main; the 20 tool layouts are sorted by their index.
        assert_eq!(l.sorted.len(), 20);
        let idx: Vec<i32> = l.sorted.iter().map(|id| l.by_id[id].sort.unwrap_or(255)).collect();
        assert!(idx.windows(2).all(|w| w[0] <= w[1]), "{idx:?}");
        let station = &l.by_id["tconstruct:tinker_station"];
        assert_eq!(station.input_count(), 3);
        assert!(!station.tool.hidden());
        assert_eq!(station.icon, Icon::Pattern("tconstruct:button_repair".to_owned()));
        let pick = &l.by_id["tconstruct:pickaxe"];
        assert!(pick.tool.hidden());
        assert_eq!(pick.inputs[0].key, "item.tconstruct.pick_head");
        assert_eq!(pick.icon, Icon::Item { item: "tconstruct:pickaxe".to_owned(), materials: vec!["tconstruct:iron".into(), "tconstruct:wood".into(), "tconstruct:cobalt".into(), "tconstruct:manyullyn".into(), "tconstruct:copper".into()] });
        // The tinker station lists only the layouts of three inputs or fewer; the anvils all of them.
        let inputs = |id: &str| l.by_id.get(id).map_or(0, ULayout::input_count);
        let small = station_buttons("tconstruct:tinker_station", &l.sorted, &inputs, 3);
        let big = station_buttons("tconstruct:tinkers_anvil", &l.sorted, &inputs, 5);
        assert_eq!(small[0], "tconstruct:tinker_station");
        assert_eq!(big[0], "tconstruct:tinkers_anvil");
        assert!(small.iter().skip(1).all(|id| inputs(id) <= 3));
        assert_eq!(big.len(), 21);
        assert!(small.len() < big.len());
    }

    #[test]
    fn buttons_six_a_row_left_of_the_screen() {
        assert_eq!(button_pos(0), [-130.0, 9.0]);
        assert_eq!(button_pos(5), [-130.0 + 5.0 * 22.0, 9.0]);
        assert_eq!(button_pos(6), [-130.0, 31.0]);
        // The last column ends 2 pixels left of the screen.
        assert_eq!(button_pos(5)[0] + 18.0, -2.0);
        assert_eq!(buttons_area(7), [-130.0, 9.0, 128.0, 40.0]);
    }

    #[test]
    fn slots_follow_the_layout() {
        let station = lay("a", None, 3, true);
        let p = slot_places(&station, 3, &[false; 5]);
        assert_eq!(p, vec![Some([53.0, 10.0]), Some([10.0, 10.0]), Some([30.0, 10.0]), Some([50.0, 10.0])]);
        // A two-part tool on the anvil: the tool slot and inputs 3..5 are hidden; a filled one goes to the row.
        let tool = lay("b", Some(1), 2, false);
        let p = slot_places(&tool, 5, &[false, false, false, true, false, true]);
        assert_eq!(p[0], None);
        assert_eq!(p[1], Some([10.0, 10.0]));
        assert_eq!(p[3], Some([112.0 - 18.0, 62.0]));
        assert_eq!(p[4], None);
        assert_eq!(p[5], Some([112.0 - 54.0, 62.0]));
    }

    #[test]
    fn rename_rules() {
        // The tinker station names new tools only; the anvils any result.
        assert!(name_box_shown(true, 3, false));
        assert!(!name_box_shown(true, 3, true));
        assert!(name_box_shown(true, 5, true));
        assert!(!name_box_shown(false, 5, false));
        assert!(rename_ok(&"x".repeat(32767)));
        assert!(!rename_ok(&"x".repeat(32768)));
        assert!(layout_id_ok("tconstruct:pickaxe"));
        assert!(!layout_id_ok("Pickaxe"));
        assert!(!layout_id_ok("tconstruct:"));
    }

    #[test]
    fn selection_per_viewer() {
        let pos = [1, 2, 3];
        station_opened(pos, 7, true);
        assert_eq!(selected_layout("tconstruct:tinker_station", Some(pos), Some(7)).id, "tconstruct:tinker_station");
        selection_map(|m| m.insert((pos, 7), "tconstruct:pickaxe".to_owned()));
        assert_eq!(selected_layout("tconstruct:tinker_station", Some(pos), Some(7)).id, "tconstruct:pickaxe");
        selection_map(|m| m.insert((pos, 7), "tconstruct:nothing".to_owned()));
        assert!(selected_layout("tconstruct:tinker_station", Some(pos), Some(7)).slot(0).hidden());
        names(|m| m.insert(pos, "Bob".to_owned()));
        station_opened(pos, 8, true);
        assert_eq!(name_at(pos), "");
        station_opened(pos, 7, false);
        assert!(selection_map(|m| !m.contains_key(&(pos, 7))));
    }

    #[test]
    fn number_formats() {
        assert_eq!(comma_format(1234.5), "1,234.5");
        assert_eq!(comma_format(2.0), "2");
        assert_eq!(comma_format(0.125), "0.12");
        assert_eq!(comma_format(0.135), "0.14");
        assert_eq!(comma_format(-1.5), "-1.5");
        assert_eq!(percent_boost(0.1), "+10%");
        assert_eq!(percent_boost(-0.05), "-5%");
        assert_eq!(bonus(0.25), "+0.25");
        assert_eq!(hsv(0.0, 1.0, 1.0), 0xFF_0000);
    }
}
