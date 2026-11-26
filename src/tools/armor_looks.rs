//! Worn armor looks (MultilayerArmorModel, `assets/tconstruct/tinkering/armor_models/*.json`): each layer of the
//! plate armor, the slimesuit and the traveler's gear draws the texture of the stack's material in that layer's slot.
//!
//! The equipment assets (`assets/tconstruct/equipment/{plate,slime,travelers}.json`) give the layers in Java's order,
//! with the base textures under `textures/entity/equipment/` as the fallback a refused stack draws. A
//! [`ClientItemExtensions`] provider per armor item swaps each layer's texture for the material's
//! (`textures/tinker_armor/<kind>/<layer>_<armor|leggings>_<material>.png`, put on the block atlas by
//! `assets/minecraft/atlases/blocks.json`). A material without its own texture draws the layer's base texture in the
//! material's render colour (MaterialRenderInfo's vertex colour), as Java does.
//!
//! Not ported yet: Java's `tconstruct:dyed` options (the dyed modifier isn't ported, so its layers fall through to the
//! material, as Java's `first_present` does for an undyed piece), the slimeskull's head and the slimelytra's wings.

use super::data::table;
use mod_api::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// The `tconstruct:materials` component, read from a borrowed stack.
struct Materials;

impl Component for Materials {
    type Value = Vec<String>;

    fn id(&self) -> &str {
        super::tool::C_MATERIALS
    }

    fn decode(&self, value: &Tag) -> Option<Vec<String>> {
        match value {
            Tag::List(l) => Some(l.iter().map(|t| if let Tag::String(s) = t { s.to_string_lossy().to_string() } else { String::new() }).collect()),
            _ => None,
        }
    }

    fn encode(&self, value: Vec<String>) -> Tag {
        Tag::List(value.iter().map(|m| Tag::String(crate::smeltery::util::js(m))).collect())
    }
}

/// One layer of an armor model: the stack's material slot it draws (-1: fixed), its base textures and the
/// material textures the generator found (armor and leggings).
struct Layer {
    index: i32,
    base: [Option<String>; 2],
    materials: [HashMap<String, String>; 2],
}

/// The armor models by kind (`plate`, `slime`, `travelers`), their layers in the equipment asset's order.
fn models() -> &'static HashMap<String, Vec<Layer>> {
    static M: OnceLock<HashMap<String, Vec<Layer>>> = OnceLock::new();
    M.get_or_init(|| {
        let json = &table().json["armor_models"];
        let mut out = HashMap::new();
        for (kind, layers) in json.as_object().into_iter().flatten() {
            let list = layers
                .as_array()
                .into_iter()
                .flatten()
                .map(|l| {
                    let textures = if l["fixed"].is_object() { &l["fixed"] } else { &l["base"] };
                    let s = |v: &Value| v.as_str().map(str::to_owned);
                    let m = |k: &str| l["materials"][k].as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect()).unwrap_or_default();
                    Layer {
                        index: l["index"].as_i64().unwrap_or(-1) as i32,
                        base: [s(&textures["armor"]), s(&textures["leggings"])],
                        materials: [m("armor"), m("leggings")],
                    }
                })
                .collect::<Vec<_>>();
            out.insert(kind.clone(), list);
        }
        out
    })
}

/// The armor model each Tinkers armor item wears (Java's `ArmorModelManager` names).
pub(crate) const PIECES: [(&str, &str); 11] = [
    ("tconstruct:plate_helmet", "plate"),
    ("tconstruct:plate_chestplate", "plate"),
    ("tconstruct:plate_leggings", "plate"),
    ("tconstruct:plate_boots", "plate"),
    ("tconstruct:slimy_chestplate", "slime"),
    ("tconstruct:slime_leggings", "slime"),
    ("tconstruct:slime_boots", "slime"),
    ("tconstruct:travelers_helmet", "travelers"),
    ("tconstruct:travelers_chestplate", "travelers"),
    ("tconstruct:travelers_leggings", "travelers"),
    ("tconstruct:travelers_boots", "travelers"),
];

/// The texture a layer draws for `materials` (armor or leggings) and whether it takes the material's colour: the
/// material's own texture, else the base tinted (`Some(colour)`).
fn choose<'a>(layer: &'a Layer, legs: usize, materials: &[String]) -> Option<(&'a str, Option<u32>)> {
    let base = layer.base[legs].as_deref().or(layer.base[0].as_deref())?;
    if layer.index < 0 {
        return Some((base, None));
    }
    let Some(material) = materials.get(layer.index as usize).filter(|m| !m.is_empty()) else { return Some((base, None)) };
    let plain = material.split('#').next().unwrap_or(material);
    if let Some(t) = layer.materials[legs].get(material).or_else(|| layer.materials[legs].get(plain)) {
        return Some((t, None));
    }
    let render = &table().render;
    Some((base, render.get(material).or_else(|| render.get(plain)).map(|c| c | 0xFF00_0000)))
}

/// The layer an equipment sprite stands for: `tconstruct:entity/equipment/<type>/<kind>_<n>` gives layer n.
fn layer_of(texture: &str) -> Option<usize> {
    texture.rsplit('/').next()?.rsplit('_').next()?.parse().ok()
}

struct Provider {
    kind: &'static str,
    textures: Arc<HashMap<String, ArmorTextureRef>>,
}

impl Provider {
    fn pick(&self, stack: &ItemStackView<'_>, legs: usize, layer: &EquipmentLayer<'_>) -> Option<(&'static str, Option<u32>)> {
        let layers = models().get(self.kind)?;
        let l = layers.get(layer_of(layer.texture)?)?;
        let materials = stack.get(&Materials).unwrap_or_default();
        choose(l, legs, &materials)
    }
}

impl ClientItemExtensions for Provider {
    fn armor_layer_tint_color(&self, _host: &dyn ClientHost, stack: &ItemStackView<'_>, layer: &EquipmentLayer<'_>, _index: u32, _dye: u32) -> u32 {
        // The leggings pass asks with the same layer list; their tint matches the armor's.
        let legs = usize::from(layer.texture.contains("/humanoid_leggings/"));
        self.pick(stack, legs, layer).and_then(|(_, c)| c).unwrap_or(0xFFFF_FFFF)
    }

    fn armor_texture(&self, _host: &dyn ClientHost, stack: &ItemStackView<'_>, layer_type: EquipmentLayerType, layer: &EquipmentLayer<'_>, _default_texture: &str) -> ArmorTextureRef {
        let legs = usize::from(layer_type == EquipmentLayerType::HumanoidLeggings);
        self.pick(stack, legs, layer).and_then(|(t, _)| self.textures.get(t).copied()).unwrap_or(ArmorTextureRef::DEFAULT)
    }
}

/// `register_client_item_extensions`: binds every armor sprite the models name and attaches a provider to each
/// armor item.
pub(crate) fn register(extensions: &mut dyn ClientItemExtensionsRegistrar) {
    let mut textures = HashMap::new();
    let mut refused = 0;
    for layers in models().values() {
        for l in layers {
            let names = l.base.iter().flatten().chain(l.materials.iter().flat_map(|m| m.values()));
            for name in names {
                if textures.contains_key(name) {
                    continue;
                }
                match extensions.register_texture(name) {
                    Ok(r) => {
                        textures.insert(name.clone(), r);
                    }
                    Err(_) => refused += 1,
                }
            }
        }
    }
    let textures = Arc::new(textures);
    let mut attached = 0;
    for (item, kind) in PIECES {
        let Some(key) = crate::smeltery::util::item_key(item) else { continue };
        if extensions.client_item_extensions(key, Arc::new(Provider { kind, textures: textures.clone() })).is_ok() {
            attached += 1;
        }
    }
    crate::smeltery::util::tlog(&format!("armor looks: {} textures bound, {refused} refused, {attached} pieces", textures.len()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_layer_has_a_base_and_the_pieces_exist() {
        for kind in ["plate", "slime", "travelers"] {
            let layers = models().get(kind).unwrap_or_else(|| panic!("no armor model {kind}"));
            assert!(!layers.is_empty());
            for l in layers {
                assert!(l.base[0].is_some(), "{kind}: a layer without a base texture");
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for (item, _) in PIECES {
            let path = root.join("data/tconstruct/sunrise/item").join(format!("{}.json", item.trim_start_matches("tconstruct:")));
            assert!(path.exists(), "{item} isn't declared");
        }
    }

    #[test]
    fn every_named_texture_is_shipped() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/tconstruct/textures");
        let mut missing = Vec::new();
        for layers in models().values() {
            for l in layers {
                for name in l.base.iter().flatten().chain(l.materials.iter().flat_map(|m| m.values())) {
                    let path = root.join(format!("{}.png", name.trim_start_matches("tconstruct:")));
                    if !path.exists() {
                        missing.push(name.clone());
                    }
                }
            }
        }
        assert!(missing.is_empty(), "armor textures not shipped: {missing:?}");
    }

    #[test]
    fn a_material_without_a_texture_tints_the_base() {
        let plate = &models()["plate"][0];
        let (t, c) = choose(plate, 0, &["tconstruct:iron".to_owned()]).expect("iron plating");
        assert!(t.ends_with("plating_armor_tconstruct_iron") && c.is_none(), "{t} {c:?}");
        let (t, _) = choose(plate, 0, &["tconstruct:no_such_material".to_owned()]).expect("base");
        assert!(t.ends_with("plate/plating_armor"), "{t}");
        assert_eq!(layer_of("tconstruct:entity/equipment/humanoid/plate_1"), Some(1));
    }
}
