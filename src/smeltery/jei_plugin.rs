//! Tinkers' recipe cards through Sunrise's built-in JEI plugin event.

use super::{casting_jei, jei, jei_more, util::new_stack};
use ::jei::api::*;
use mod_api::{ClientHost, DrawContext, FluidStack, Text};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotRole {
    Input,
    Output,
    /// Shown but neither used up nor made (a fuel, a tool that stays).
    Other,
}

#[derive(Clone, Debug)]
pub struct SlotDef {
    pub x: f32,
    pub y: f32,
    pub role: SlotRole,
    /// Item ids and counts the slot cycles through.
    pub items: Vec<(String, u32)>,
}

#[derive(Clone, Debug)]
pub struct FluidDef {
    pub rect: [f32; 4],
    pub role: SlotRole,
    pub fluid: String,
    /// mB.
    pub amount: u32,
}

/// One recipe card: its size and parts, placed from its top left in GUI pixels.
#[derive(Clone, Debug)]
pub struct RecipeDef {
    pub id: String,
    pub slots: Vec<SlotDef>,
    pub fluids: Vec<FluidDef>,
    /// (where, text, ARGB colour). The text is a translation key or literal.
    pub texts: Vec<([f32; 2], String, u32)>,
    pub arrow: Option<[f32; 2]>,
    /// A GUI sprite under the card: (sprite, [u, v, w, h]).
    pub background: Option<(String, [f32; 4])>,
    /// Places with a tooltip of their own: [x, y, w, h] from the card's top left, and its lines (translation keys
    /// or text, `§` codes allowed).
    pub hovers: Vec<([f32; 4], Vec<String>)>,
    /// GUI sprites over the slots (a slot's empty icon, a status icon): (sprite, [u, v, w, h], [x, y] on the card).
    pub sprites: Vec<(String, [f32; 4], [f32; 2])>,
    /// Fluids drawn bare (no frame, no grey fill: the background has its own), each with an optional sprite part
    /// drawn over it (a tank's gauge): (index into `fluids`, overlay).
    pub bare_fluids: Vec<(usize, Option<(String, [f32; 4])>)>,
    /// Sprite parts revealed left to right over a period in ms, again and again (JEI's animated arrow):
    /// (sprite, [u, v, w, h], [x, y], period).
    pub animated: Vec<(String, [f32; 4], [f32; 2], u32)>,
    /// Lines centred on x: (where, text, ARGB colour), as `texts`.
    pub centered: Vec<([f32; 2], String, u32)>,
    /// No slot frames: the background draws its own (or none, as Java's cast slot).
    pub frameless: bool,
    /// GUI sprite parts drawn under the slots, over the background: as `sprites`.
    pub sprites_under: Vec<(String, [f32; 4], [f32; 2])>,
}

impl RecipeDef {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            slots: Vec::new(),
            fluids: Vec::new(),
            texts: Vec::new(),
            arrow: None,
            background: None,
            hovers: Vec::new(),
            sprites: Vec::new(),
            bare_fluids: Vec::new(),
            animated: Vec::new(),
            centered: Vec::new(),
            frameless: false,
            sprites_under: Vec::new(),
        }
    }
    fn slot(mut self, x: f32, y: f32, role: SlotRole, items: &[(&str, u32)]) -> Self {
        self.slots.push(SlotDef {
            x,
            y,
            role,
            items: items.iter().map(|(i, n)| ((*i).to_owned(), *n)).collect(),
        });
        self
    }
    pub fn input(self, x: f32, y: f32, items: &[(&str, u32)]) -> Self {
        self.slot(x, y, SlotRole::Input, items)
    }
    pub fn output(self, x: f32, y: f32, items: &[(&str, u32)]) -> Self {
        self.slot(x, y, SlotRole::Output, items)
    }
    pub fn other(self, x: f32, y: f32, items: &[(&str, u32)]) -> Self {
        self.slot(x, y, SlotRole::Other, items)
    }
    pub fn fluid(
        mut self,
        rect: [f32; 4],
        role: SlotRole,
        fluid: &str,
        amount: u32,
        _capacity: u32,
    ) -> Self {
        self.fluids.push(FluidDef {
            rect,
            role,
            fluid: fluid.to_owned(),
            amount,
        });
        self
    }
    pub fn text(mut self, x: f32, y: f32, text: &str) -> Self {
        self.texts.push(([x, y], text.to_owned(), 0xFF40_4040));
        self
    }
    pub fn arrow(mut self, x: f32, y: f32) -> Self {
        self.arrow = Some([x, y]);
        self
    }
    /// A tooltip over `rect` ([x, y, w, h]): its lines are translation keys or text.
    pub fn hover(mut self, rect: [f32; 4], lines: &[&str]) -> Self {
        self.hovers
            .push((rect, lines.iter().map(|l| (*l).to_owned()).collect()));
        self
    }
    /// GUI sprite `sprite`'s part `uv` ([u, v, w, h] in its pixels) drawn at its own size at (x, y), over the
    /// slots and fluids and under the texts (added 2026-11-14; Tinkers' slot and requirement icons).
    pub fn sprite(mut self, sprite: &str, uv: [f32; 4], x: f32, y: f32) -> Self {
        self.sprites.push((sprite.to_owned(), uv, [x, y]));
        self
    }
    pub fn background(mut self, sprite: &str, uv: [f32; 4]) -> Self {
        self.background = Some((sprite.to_owned(), uv));
        self
    }
    /// The last `fluid` drawn bare (no frame or grey fill, for a background that draws its own), with sprite part
    /// `overlay` ([u, v, w, h], stretched over the fluid's rect) on top: a tank's gauge (added 2026-11-14).
    pub fn fluid_bare(mut self, overlay: Option<(&str, [f32; 4])>) -> Self {
        if !self.fluids.is_empty() {
            self.bare_fluids.push((
                self.fluids.len() - 1,
                overlay.map(|(s, uv)| (s.to_owned(), uv)),
            ));
        }
        self
    }
    /// Sprite part `uv` drawn at (x, y), revealed left to right over `period_ms`, then again (JEI's
    /// `buildAnimated(.., StartDirection.LEFT, false)`; added 2026-11-14).
    pub fn animated(mut self, sprite: &str, uv: [f32; 4], x: f32, y: f32, period_ms: u32) -> Self {
        self.animated
            .push((sprite.to_owned(), uv, [x, y], period_ms.max(1)));
        self
    }
    /// As `sprite`, but drawn under the slots (a slot frame of the mod's own; added 2026-11-14).
    pub fn sprite_under(mut self, sprite: &str, uv: [f32; 4], x: f32, y: f32) -> Self {
        self.sprites_under.push((sprite.to_owned(), uv, [x, y]));
        self
    }
    /// Slots drawn with no frame, for a background that has its own (added 2026-11-14).
    pub fn frameless(mut self) -> Self {
        self.frameless = true;
        self
    }
    /// A line centred on x, in `argb`: a literal, with `text_tr`'s arguments (added 2026-11-14).
    pub fn text_centered(mut self, x: f32, y: f32, text: &str, argb: u32) -> Self {
        self.centered.push(([x, y], text.to_owned(), argb));
        self
    }
}

#[derive(Clone, Debug)]
pub struct CategoryDef {
    pub id: String,
    /// A translation key or the text.
    pub title: String,
    pub icon: String,
    pub size: (i32, i32),
    pub catalysts: Vec<String>,
}

impl CategoryDef {
    pub fn new(id: &str, title: &str, icon: &str, size: (i32, i32)) -> Self {
        Self {
            id: id.to_owned(),
            title: title.to_owned(),
            icon: icon.to_owned(),
            size,
            catalysts: vec![icon.to_owned()],
        }
    }
    pub fn catalyst(mut self, item: &str) -> Self {
        if !self.catalysts.iter().any(|c| c == item) {
            self.catalysts.push(item.to_owned());
        }
        self
    }
}

pub(crate) struct TinkersPlugin;

fn categories() -> impl Iterator<Item = CategoryDef> {
    jei::categories()
        .into_iter()
        .chain(casting_jei::categories())
        .chain(jei_more::categories())
}

impl JeiPlugin for TinkersPlugin {
    fn plugin_uid(&self) -> String {
        "tconstruct:jei_plugin".into()
    }

    fn register_categories(&self, registration: &mut CategoryRegistration) {
        for category in categories() {
            registration.add_category(Arc::new(category));
        }
    }

    fn register_recipe_catalysts(&self, registration: &mut CatalystRegistration) {
        for category in categories() {
            for item in category.catalysts {
                if let Some(stack) = new_stack(&item, 1) {
                    registration.add_item_catalyst(RecipeTypeId::new(&category.id), stack);
                }
            }
        }
    }

    fn register_recipes(&self, host: &dyn ClientHost, registration: &mut RecipeRegistration) {
        let cards = jei::cards(host)
            .into_iter()
            .chain(casting_jei::cards(host))
            .chain(jei_more::cards(host));
        for (category, mut card) in cards {
            let mut layout = RecipeLayoutBuilder::default();
            for slot in &card.slots {
                let target = layout.add_slot(slot.role.into(), slot.x as i32, slot.y as i32);
                target.add_item_stacks(
                    slot.items
                        .iter()
                        .filter_map(|(id, count)| new_stack(id, *count)),
                );
                target.set_background(!card.frameless);
            }
            for (i, fluid) in card.fluids.iter().enumerate() {
                let Some(key) = host.fluid_key(&fluid.fluid) else {
                    continue;
                };
                let [x, y, width, height] = fluid.rect;
                let target = layout.add_slot(fluid.role.into(), x as i32, y as i32);
                target.width = width as i32;
                target.height = height as i32;
                target.set_background(!card.bare_fluids.iter().any(|(index, _)| *index == i));
                target.add_fluid_stack(FluidStack::new(key, fluid.amount));
            }
            let mut under_slots = Vec::new();
            if let Some((sprite, uv)) = card.background.take() {
                clip_under_slots(&mut under_slots, &sprite, uv, [0.0, 0.0], &layout.slots);
            }
            for (sprite, uv, at) in card.sprites_under.drain(..) {
                clip_under_slots(&mut under_slots, &sprite, uv, at, &layout.slots);
            }
            registration.add_recipe_with_id(
                RecipeTypeId::new(category),
                card.id.clone(),
                Card {
                    recipe: card,
                    layout,
                    under_slots,
                },
            );
        }
    }

    fn register_recipe_transfer_handlers(&self, registration: &mut TransferRegistration) {
        for menu in [
            crate::tools::station::TINKER_STATION,
            crate::tools::station::TINKERS_ANVIL,
        ] {
            registration.add_transfer_handler(Arc::new(ModifierTransfer(menu)));
        }
    }
}

struct ModifierTransfer(&'static str);

impl RecipeTransferHandler for ModifierTransfer {
    fn menu_type(&self) -> Option<&str> {
        Some(self.0)
    }

    fn recipe_type(&self) -> RecipeTypeId {
        RecipeTypeId::new(crate::tools::transfer::MODIFIERS)
    }

    fn check_transfer(
        &self,
        _host: &mut dyn ClientHost,
        recipe: &RegisteredRecipe,
        _slots: &[RecipeSlot],
    ) -> Result<(), RecipeTransferError> {
        recipe
            .id
            .as_ref()
            .map(|_| ())
            .ok_or(RecipeTransferError::Internal)
    }

    fn transfer(
        &self,
        host: &mut dyn ClientHost,
        recipe: &RegisteredRecipe,
        _slots: &[RecipeSlot],
        max: bool,
    ) -> Result<(), RecipeTransferError> {
        let id = recipe.id.as_deref().ok_or(RecipeTransferError::Internal)?;
        host.transfer_recipe_id(id, max);
        Ok(())
    }
}

impl From<SlotRole> for RecipeIngredientRole {
    fn from(role: SlotRole) -> Self {
        match role {
            SlotRole::Input => Self::Input,
            SlotRole::Output => Self::Output,
            SlotRole::Other => Self::RenderOnly,
        }
    }
}

struct Underlay {
    sprite: String,
    uv: [f32; 4],
    at: [f32; 2],
}

struct Card {
    under_slots: Vec<Underlay>,
    recipe: RecipeDef,
    layout: RecipeLayoutBuilder,
}

impl RecipeCategory for CategoryDef {
    fn recipe_type(&self) -> RecipeTypeId {
        RecipeTypeId::new(&self.id)
    }

    fn title(&self) -> Text {
        Text::translate(&self.title, vec![])
    }

    fn icon(&self) -> Option<CategoryIcon> {
        new_stack(&self.icon, 1).map(|stack| CategoryIcon::Ingredient(TypedIngredient::Item(stack)))
    }

    fn width(&self) -> i32 {
        self.size.0
    }

    fn height(&self) -> i32 {
        self.size.1
    }

    fn set_recipe(
        &self,
        builder: &mut RecipeLayoutBuilder,
        recipe: &RegisteredRecipe,
        _focuses: &FocusGroup,
    ) {
        if let Some(card) = recipe.downcast_ref::<Card>() {
            builder.slots.clone_from(&card.layout.slots);
        }
    }

    fn draw(
        &self,
        recipe: &RegisteredRecipe,
        _slots: &[RecipeSlot],
        draw: &mut dyn DrawContext,
        origin: [f32; 2],
        _mouse: [f32; 2],
        ticks: i32,
    ) {
        let Some(card) = recipe.downcast_ref::<Card>() else {
            return;
        };
        for Underlay { sprite, uv, at: [x, y] } in &card.under_slots {
            draw.sprite(sprite, *uv, [origin[0] + x, origin[1] + y, uv[2], uv[3]], None);
        }
        let card = &card.recipe;
        for (sprite, uv, [x, y]) in &card.sprites {
            draw.sprite(
                sprite,
                *uv,
                [origin[0] + x, origin[1] + y, uv[2], uv[3]],
                None,
            );
        }
        for &(i, ref overlay) in &card.bare_fluids {
            let Some((sprite, uv)) = overlay else {
                continue;
            };
            let [x, y, w, h] = card.fluids[i].rect;
            draw.sprite(sprite, *uv, [origin[0] + x, origin[1] + y, w, h], None);
        }
        for (sprite, [u, v, w, h], [x, y], period) in &card.animated {
            let elapsed = (i64::from(ticks) * 50).rem_euclid(i64::from(*period)) as f32;
            let width = (w * elapsed / *period as f32).floor();
            if width > 0.0 {
                draw.sprite(
                    sprite,
                    [*u, *v, width, *h],
                    [origin[0] + x, origin[1] + y, width, *h],
                    None,
                );
            }
        }
        if let Some([x, y]) = card.arrow {
            draw.text("→", [origin[0] + x, origin[1] + y], 0xFF40_4040, false);
        }
        for ([x, y], text, color) in &card.texts {
            draw.text(text, [origin[0] + x, origin[1] + y], *color, false);
        }
        for ([x, y], text, color) in &card.centered {
            draw.text(
                text,
                [origin[0] + x - draw.text_width(text) / 2.0, origin[1] + y],
                *color,
                false,
            );
        }
    }

    fn tooltip(
        &self,
        recipe: &RegisteredRecipe,
        _slots: &[RecipeSlot],
        [x, y]: [f32; 2],
    ) -> Vec<Text> {
        let Some(card) = recipe.downcast_ref::<Card>() else {
            return Vec::new();
        };
        card.recipe
            .hovers
            .iter()
            .filter(|([left, top, w, h], _)| x >= *left && x < left + w && y >= *top && y < top + h)
            .flat_map(|(_, lines)| lines.iter().map(Text::literal))
            .collect()
    }
}

// Preserve the viewer's 18 px slots by clipping the underlays when recipes are indexed.
fn clip_under_slots(
    output: &mut Vec<Underlay>,
    sprite: &str,
    [u, v, width, height]: [f32; 4],
    [x, y]: [f32; 2],
    slots: &[RecipeSlot],
) {
    let mut visible = vec![[x, y, x + width, y + height]];
    for slot in slots {
        let [sx, sy] = [slot.x as f32, slot.y as f32];
        visible = visible
            .into_iter()
            .flat_map(|[left, top, right, bottom]| {
                let [l, t, r, b] = [
                    left.max(sx),
                    top.max(sy),
                    right.min(sx + 18.0),
                    bottom.min(sy + 18.0),
                ];
                if l >= r || t >= b {
                    return [[left, top, right, bottom], [0.0; 4], [0.0; 4], [0.0; 4]];
                }
                [
                    [left, top, right, t],
                    [left, b, right, bottom],
                    [left, t, l, b],
                    [r, t, right, b],
                ]
            })
            .filter(|[l, t, r, b]| l < r && t < b)
            .collect();
    }
    for [l, t, r, b] in visible {
        let [w, h] = [r - l, b - t];
        output.push(Underlay {
            sprite: sprite.to_owned(),
            uv: [u + l - x, v + t - y, w, h],
            at: [l, t],
        });
    }
}
