
use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct ContentPack {
    pub entity_types: HashMap<String, EntityTypeDef>,
    pub resource_types: HashMap<String, ResourceTypeDef>,
    pub technologies: HashMap<String, TechnologyDef>,
    pub content_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntityTypeDef {
    pub fog_memory: FogMemory,
    pub speed: f32,
    pub stop_radius: f32,
    pub mass: f32,
    pub health: f32,
    #[serde(default)]
    pub max_capacity: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub initial_resources: HashMap<String, f64>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub inventory_regeneration: HashMap<String, ResourceRegenerationDef>,
    #[serde(default)]
    pub depot: bool,
    #[serde(default)]
    pub depot_range: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shareable_with_hub: Vec<String>,
    #[schemars(extend("deprecated" = true))]
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub resource_reserves: HashMap<String, f64>,
    #[schemars(extend("deprecated" = true))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_sharing: Option<ResourceSharingDef>,
    #[serde(default)]
    pub hull_radius: f32,
    #[serde(default)]
    pub combat: Option<CombatDef>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub combat_targetable: bool,
    #[serde(default, skip_serializing_if = "VisualDef::is_default")]
    pub visual: VisualDef,
    #[serde(default, skip_serializing_if = "is_default_z_index")]
    pub z_index: i32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppress_hover: bool,
    #[serde(default)]
    pub collector: Option<CollectorDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<RepairDef>,
    #[serde(default)]
    pub resource_node: Option<ResourceNodeDef>,
    #[schemars(extend("deprecated" = true))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refinery: Option<RefineryDef>,
    #[serde(default)]
    pub radiation_sources: Vec<RadiationSourceDef>,
    #[serde(default)]
    pub radiation_shielding: HashMap<String, RadiationShieldingDef>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub build_cost: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub maintenance_cost_per_minute: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor: Option<SensorDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_range: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub builds: Vec<BuildOptionDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrades: Vec<UpgradeOptionDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colonizes: Option<ColonizeOptionDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_technologies: Option<TechnologyRequirement>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub researches: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceSharingDef {
    #[schemars(extend("deprecated" = true))]
    pub range: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(extend("deprecated" = true))]
    pub wireless_receives: Vec<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    #[schemars(extend("deprecated" = true))]
    pub resources: HashMap<String, ResourceSharingPolicy>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceSharingPolicy {
    #[schemars(extend("deprecated" = true))]
    pub priority: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("deprecated" = true))]
    pub overflow_priority: Option<i32>,
    #[schemars(extend("deprecated" = true))]
    pub refill_below: f64,
    #[schemars(extend("deprecated" = true))]
    pub fill_to: f64,
    #[schemars(extend("deprecated" = true))]
    pub reserve: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TechnologyRequirement {
    Technology(String),
    All {
        all: Vec<TechnologyRequirement>,
    },
    Any {
        any: Vec<TechnologyRequirement>,
    },
}

impl TechnologyRequirement {
    pub fn is_satisfied_by(&self, owned: &HashSet<String>) -> bool {
        match self {
            Self::Technology(id) => owned.contains(id),
            Self::All { all } => all
                .iter()
                .all(|requirement| requirement.is_satisfied_by(owned)),
            Self::Any { any } => any
                .iter()
                .any(|requirement| requirement.is_satisfied_by(owned)),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TechnologyDef {
    pub display_name: String,
    #[serde(default)]
    pub granted_on_spawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<TechnologyRequirement>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub research_cost: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub research_rates: HashMap<String, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<TechnologyEffect>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TechnologyEffect {
    pub target: String,
    pub operation: TechnologyEffectOperation,
    pub value: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TechnologyEffectOperation {
    Add,
    Multiply,
    Set,
    Cap,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollectionEffect {
    SolarProximity,
    MineralTransport,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FogMemory {
    RetainLastKnown,
    #[default]
    ForgetWhenHidden,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CombatDef {
    pub acquisition_range: f32,
    #[serde(default)]
    pub on_near_enemy_strategy: NearEnemyStrategy,
    pub attacks: Vec<AttackDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend(
    "if" = serde_json::json!({"properties": {"type": {"const": "kinetic"}}}),
    "then" = serde_json::json!({
        "required": ["range", "projectile"],
        "properties": {
            "range": {"exclusiveMinimum": 0},
            "damage": {"exclusiveMinimum": 0},
            "projectile": {"type": "object"}
        }
    }),
    "else" = serde_json::json!({"not": {"required": ["projectile"]}})
))]
pub struct AttackDef {
    pub id: String,
    #[serde(rename = "type")]
    pub attack_type: AttackType,
    #[serde(default)]
    pub range: f32,
    pub damage: f32,
    pub cooldown_ticks: u64,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub contact_tolerance: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projectile: Option<ProjectileDef>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectileDef {
    pub entity_type_id: String,
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub speed: f32,
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub max_travel_distance: f32,
    #[serde(default)]
    #[schemars(extend("minimum" = 0))]
    pub error_radians: f32,
}

impl<'de> Deserialize<'de> for ProjectileDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawProjectileDef {
            #[serde(default)]
            entity_type_id: String,
            speed: f32,
            max_travel_distance: f32,
            #[serde(default)]
            error_radians: f32,
        }
        let raw = RawProjectileDef::deserialize(deserializer)?;
        Ok(Self {
            entity_type_id: raw.entity_type_id,
            speed: raw.speed,
            max_travel_distance: raw.max_travel_distance,
            error_radians: raw.error_radians,
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AttackType {
    Laser,
    Kinetic,
    Dismantle,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NearEnemyStrategy {
    #[default]
    Approach,
    Flee,
    Stay,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuildOptionDef {
    pub entity_type_id: String,
    #[schemars(extend("deprecated" = true))]
    #[serde(default)]
    pub spend_rates: HashMap<String, f32>,
    #[serde(default)]
    pub duration_seconds: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpgradeOptionDef {
    pub entity_type_id: String,
    #[schemars(extend("deprecated" = true))]
    #[serde(default)]
    pub spend_rates: HashMap<String, f32>,
    #[serde(default)]
    pub duration_seconds: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColonizeOptionDef {
    pub becomes: String,
    pub entity_type_id: String,
    pub duration_seconds: f32,
    pub range: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VisualDef {
    #[serde(
        default = "default_visual_scale",
        skip_serializing_if = "is_default_visual_scale"
    )]
    pub scale: f32,
    #[serde(default, skip_serializing_if = "is_default_rotate_deg")]
    pub rotate_deg: f32,
}

impl Default for VisualDef {
    fn default() -> Self {
        Self {
            scale: default_visual_scale(),
            rotate_deg: 0.0,
        }
    }
}

impl VisualDef {
    fn is_default(visual: &Self) -> bool {
        is_default_visual_scale(&visual.scale) && is_default_rotate_deg(&visual.rotate_deg)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SensorDef {
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub cost_per_minute: HashMap<String, f32>,
    pub range: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepairDef {
    pub range: f32,
    pub cost_per_min: HashMap<String, f32>,
    pub efficiency: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceTypeDef {
    pub display_name: String,
    #[serde(default)]
    pub order: i32,
}

fn default_visual_scale() -> f32 {
    1.0
}

fn is_default_visual_scale(scale: &f32) -> bool {
    *scale == default_visual_scale()
}

fn is_default_rotate_deg(rotate_deg: &f32) -> bool {
    *rotate_deg == 0.0
}

fn is_default_z_index(z_index: &i32) -> bool {
    *z_index == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CollectionMode {
    Transport,
    Proximity,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CollectorDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vfx: Option<CollectionEffect>,
    #[serde(default)]
    pub collects: Vec<String>,
    #[serde(default = "default_transport_rate_per_second")]
    pub transport_rate_per_second: f32,
    #[serde(default = "default_proximity_rate_per_second")]
    pub proximity_rate_per_second: f32,
    #[schemars(extend("deprecated" = true))]
    #[serde(default)]
    pub deposit_entity_types: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_distance: Option<MinimumDistanceDef>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MinimumDistanceDef {
    pub value: f32,
    pub entity_types: Vec<String>,
    pub retry_after_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceNodeDef {
    #[schemars(extend("deprecated" = true))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regeneration: Option<ResourceRegenerationDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depleted_entity_type_id: Option<String>,
    pub resource_type: String,
    pub collection_mode: CollectionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_simultaneous_collectors: Option<u32>,
    #[serde(default)]
    pub min_effective_distance: f32,
    #[serde(default = "default_max_effective_distance")]
    pub max_effective_distance: f32,
}

pub fn proximity_collection_efficiency(distance: f32, min_distance: f32, max_distance: f32) -> f32 {
    if distance < min_distance || distance >= max_distance || max_distance <= min_distance {
        return 0.0;
    }
    ((max_distance - distance) / (max_distance - min_distance)).clamp(0.0, 1.0)
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "model", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResourceRegenerationDef {
    Hill {
        #[schemars(extend("exclusiveMinimum" = 0))]
        max_rate_per_second: f64,
        #[schemars(range(max = 1.0), extend("exclusiveMinimum" = 0))]
        half_saturation_fraction: f64,
        #[schemars(extend("exclusiveMinimum" = 0))]
        exponent: f64,
    },
}

impl ResourceRegenerationDef {
    fn is_valid(&self) -> bool {
        match *self {
            Self::Hill { max_rate_per_second, half_saturation_fraction, exponent } => {
                max_rate_per_second.is_finite() && max_rate_per_second > 0.0
                    && half_saturation_fraction.is_finite()
                    && half_saturation_fraction > 0.0 && half_saturation_fraction <= 1.0
                    && exponent.is_finite() && exponent > 0.0
            }
        }
    }

    pub fn rate_per_second(&self, fraction: f64) -> f64 {
        match *self {
            Self::Hill { max_rate_per_second, half_saturation_fraction, exponent } => {
                let x = fraction.clamp(0.0, 1.0);
                if x <= 0.0 { return 0.0; }
                max_rate_per_second * (1.0 + half_saturation_fraction.powf(exponent))
                    / (1.0 + (half_saturation_fraction / x).powf(exponent))
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefineryDef {
    #[schemars(extend("deprecated" = true))]
    #[serde(default)]
    pub accepts: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RadiationSourceDef {
    pub radiation_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_effective_distance_border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_effective_distance_fill_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_damage_distance_border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_damage_distance_fill_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_effective_distance_border_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_effective_distance_fill_color: Option<String>,
    #[serde(default)]
    pub min_effective_distance: f32,
    #[serde(default = "default_max_effective_distance")]
    pub max_effective_distance: f32,
    #[serde(default)]
    pub full_damage_distance: f32,
    #[serde(default)]
    pub damage_per_second: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RadiationShieldingDef {
    #[serde(default)]
    pub distance_offset: f32,
    #[serde(default = "default_damage_multiplier")]
    pub damage_multiplier: f32,
}

fn default_transport_rate_per_second() -> f32 {
    8.0
}

fn default_proximity_rate_per_second() -> f32 {
    6.0
}

fn default_max_effective_distance() -> f32 {
    120.0
}

fn default_damage_multiplier() -> f32 {
    1.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentFile {
    entity_types: HashMap<String, EntityTypeDef>,
    #[serde(default)]
    resource_types: HashMap<String, ResourceTypeDef>,
    #[serde(default)]
    technologies: HashMap<String, TechnologyDef>,
}

pub(crate) fn migrate_legacy_projectile_ids(
    definitions: &mut serde_json::Value,
) -> Result<()> {
    const LEGACY_PROJECTILE_TYPE: &str = "kinetic_projectile";
    let Some(entity_types) = definitions.get_mut("entity_types")
        .and_then(serde_json::Value::as_object_mut) else { return Ok(()); };
    let mut missing = false;
    for definition in entity_types.values() {
        let Some(attacks) = definition.get("combat").and_then(|combat| combat.get("attacks"))
            .and_then(serde_json::Value::as_array) else { continue; };
        for attack in attacks {
            if attack.get("type").and_then(serde_json::Value::as_str) == Some("kinetic")
                && attack.get("projectile").and_then(serde_json::Value::as_object)
                    .is_some_and(|projectile| !projectile.contains_key("entity_type_id"))
            {
                missing = true;
            }
        }
    }
    if !missing {
        return Ok(());
    }
    anyhow::ensure!(entity_types.contains_key(LEGACY_PROJECTILE_TYPE),
        "kinetic attacks without projectile.entity_type_id require a {LEGACY_PROJECTILE_TYPE} entity type; republish content before restart");
    for definition in entity_types.values_mut() {
        let Some(attacks) = definition.get_mut("combat").and_then(|combat| combat.get_mut("attacks"))
            .and_then(serde_json::Value::as_array_mut) else { continue; };
        for attack in attacks {
            if attack.get("type").and_then(serde_json::Value::as_str) != Some("kinetic") { continue; }
            let Some(projectile) = attack.get_mut("projectile").and_then(serde_json::Value::as_object_mut) else { continue; };
            projectile.entry("entity_type_id").or_insert_with(|| {
                serde_json::Value::String(LEGACY_PROJECTILE_TYPE.to_string())
            });
        }
    }
    Ok(())
}

impl ContentPack {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read content pack: {}", path.display()))?;
        let definitions: serde_json::Value = serde_yaml::from_str(&raw)
            .with_context(|| format!("failed to parse content pack YAML: {}", path.display()))?;
        Self::from_definitions(definitions)
    }

    pub fn from_definitions(definitions: serde_json::Value) -> Result<Self> {
        if let Some(entities) = definitions.get("entity_types").and_then(serde_json::Value::as_object) {
            for (id, definition) in entities {
                if let Some(option) = definition.get("colonizes").filter(|value| !value.is_null()) {
                    anyhow::ensure!(option.get("becomes").is_some(),
                        "entity {id}: colonizes missing required field becomes");
                }
            }
        }
        let file: ContentFile = serde_json::from_value(definitions)
            .context("invalid content definitions")?;

        validate_resource_content(&file.entity_types, &file.resource_types)?;
        validate_upgrades(&file.entity_types)?;
        validate_technologies(&file.entity_types, &file.technologies)?;
        validate_gameplay_content(&file.entity_types, &file.resource_types, &file.technologies)?;

        let content_hash =
            canonical_hash(&file.entity_types, &file.resource_types, &file.technologies)?;

        Ok(Self {
            entity_types: file.entity_types,
            resource_types: file.resource_types,
            technologies: file.technologies,
            content_hash,
        })
    }

    pub fn to_json(&self) -> Result<String> {
        let wrapper = serde_json::json!({
            "entity_types": &self.entity_types,
            "resource_types": &self.resource_types,
            "technologies": &self.technologies,
        });
        Ok(serde_json::to_string_pretty(&wrapper)?)
    }

    pub fn get(&self, entity_type_id: &str) -> Option<&EntityTypeDef> {
        self.entity_types.get(entity_type_id)
    }

    pub fn technology(&self, id: &str) -> Option<&TechnologyDef> {
        self.technologies.get(id)
    }

    pub fn get_resource_type(&self, resource_type_id: &str) -> Option<&ResourceTypeDef> {
        self.resource_types.get(resource_type_id)
    }

    pub fn projectile_entity_type_ids(&self) -> HashSet<&str> {
        self.entity_types
            .values()
            .filter_map(|definition| definition.combat.as_ref())
            .flat_map(|combat| combat.attacks.iter())
            .filter_map(|attack| attack.projectile.as_ref())
            .map(|projectile| projectile.entity_type_id.as_str())
            .collect()
    }
}

fn validate_resource_content(
    entity_types: &HashMap<String, EntityTypeDef>,
    resource_types: &HashMap<String, ResourceTypeDef>,
) -> Result<()> {
    for (id, def) in entity_types {
        if !def.depot_range.is_finite() || def.depot_range < 0.0 || (def.depot && def.depot_range <= 0.0) {
            anyhow::bail!("entity type {id} depot requires a positive finite depot_range");
        }
        if def.max_capacity.keys().any(|resource| !resource_types.contains_key(resource)) {
            anyhow::bail!("entity type {id} max_capacity contains an unknown resource");
        }
        if !def.shareable_with_hub.is_empty() && !def.depot {
            anyhow::bail!("entity type {id} shareable_with_hub requires depot=true");
        }
        let mut shared = HashSet::new();
        for resource in &def.shareable_with_hub {
            if !resource_types.contains_key(resource)
                || !shared.insert(resource)
                || !def.max_capacity.get(resource).is_some_and(|capacity| capacity.is_finite() && *capacity > 0.0)
            {
                anyhow::bail!("entity type {id} shareable_with_hub.{resource} requires a distinct known resource with positive finite max_capacity");
            }
        }
        for duration in def.builds.iter().map(|o| o.duration_seconds).chain(def.upgrades.iter().map(|o| o.duration_seconds)) {
            if duration.is_some_and(|d| !d.is_finite() || d <= 0.0) {
                anyhow::bail!("entity type {id} duration_seconds must be positive and finite");
            }
        }
        if def.max_capacity.values().any(|capacity| !capacity.is_finite() || *capacity < 0.0) {
            anyhow::bail!("entity type {id} has an invalid max_capacity");
        }
        for (resource, amount) in &def.initial_resources {
            let capacity = def.max_capacity.get(resource).copied().map(f64::from);
            if !resource_types.contains_key(resource) || !amount.is_finite() || *amount < 0.0
                || capacity.is_none_or(|capacity| !capacity.is_finite() || *amount > capacity) {
                anyhow::bail!("entity type {id} initial_resources.{resource} requires a known resource with finite capacity and 0 <= amount <= capacity");
            }
        }
        for (resource, regeneration) in &def.inventory_regeneration {
            let capacity = def.max_capacity.get(resource).copied().unwrap_or(0.0);
            if !resource_types.contains_key(resource) || !capacity.is_finite() || capacity <= 0.0 {
                anyhow::bail!("entity type {id} inventory_regeneration.{resource} requires a known resource with positive finite capacity");
            }
            if !regeneration.is_valid() {
                anyhow::bail!("entity type {id} inventory_regeneration.{resource} has invalid regeneration parameters");
            }
        }
        for (resource, reserve) in &def.resource_reserves {
            let capacity = def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64;
            if !resource_types.contains_key(resource) || capacity <= 0.0
                || !reserve.is_finite() || *reserve < 0.0 || *reserve > capacity {
                anyhow::bail!("entity type {id} resource_reserves.{resource} requires a known resource, positive capacity and 0 <= reserve <= capacity");
            }
        }
        if let Some(sharing) = &def.resource_sharing {
            if !sharing.range.is_finite() || sharing.range < 0.0 {
                anyhow::bail!("entity type {id} has an invalid resource_sharing.range");
            }
            for resource in &sharing.wireless_receives {
                if !resource_types.contains_key(resource) {
                    anyhow::bail!("entity type {id} wireless_receives unknown resource {resource}");
                }
                if !def.max_capacity.contains_key(resource) {
                    anyhow::bail!("entity type {id} wireless_receives {resource} without capacity");
                }
            }
            for (resource, policy) in &sharing.resources {
                let capacity = def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64;
                if !resource_types.contains_key(resource) || capacity <= 0.0 {
                    anyhow::bail!("entity type {id} sharing policy {resource} needs a known resource with positive capacity");
                }
                if !policy.refill_below.is_finite() || !policy.fill_to.is_finite() || !policy.reserve.is_finite()
                    || policy.refill_below < 0.0 || policy.refill_below > policy.fill_to || policy.fill_to > capacity
                    || policy.reserve < 0.0 || policy.reserve > capacity {
                    anyhow::bail!("entity type {id} sharing policy {resource} requires 0 <= refill_below <= fill_to <= capacity and 0 <= reserve <= capacity");
                }
            }
        }
    }
    Ok(())
}

fn validate_requirement(
    requirement: &TechnologyRequirement,
    technologies: &HashMap<String, TechnologyDef>,
) -> Result<()> {
    match requirement {
        TechnologyRequirement::Technology(id) if !technologies.contains_key(id) => {
            anyhow::bail!("technology requirement references unknown technology {id}")
        }
        TechnologyRequirement::Technology(_) => Ok(()),
        TechnologyRequirement::All { all } => {
            if all.is_empty() {
                anyhow::bail!("technology all requirement cannot be empty");
            }
            for child in all {
                validate_requirement(child, technologies)?;
            }
            Ok(())
        }
        TechnologyRequirement::Any { any } => {
            if any.is_empty() {
                anyhow::bail!("technology any requirement cannot be empty");
            }
            for child in any {
                validate_requirement(child, technologies)?;
            }
            Ok(())
        }
    }
}

fn validate_technologies(
    entity_types: &HashMap<String, EntityTypeDef>,
    technologies: &HashMap<String, TechnologyDef>,
) -> Result<()> {
    for (id, technology) in technologies {
        if technology.granted_on_spawn && !technology.research_cost.is_empty() {
            anyhow::bail!("spawn-granted technology {id} cannot have a research cost");
        }
        if let Some(requirement) = &technology.requires {
            validate_requirement(requirement, technologies)?;
        }
        for effect in &technology.effects {
            if effect.target != "entity.sensor.range" {
                anyhow::bail!(
                    "technology {id} has unsupported effect target {}",
                    effect.target
                );
            }
            if !effect.value.is_finite() {
                anyhow::bail!("technology {id} has a non-finite effect value");
            }
        }
    }
    for (entity_id, entity) in entity_types {
        if let Some(node) = entity.resource_node.as_ref() {
            if node.amount.is_some_and(|amount| !amount.is_finite() || amount < 0.0) {
                anyhow::bail!("entity type {entity_id} has an invalid resource node amount");
            }
            if let Some(regeneration) = &node.regeneration {
                if node.amount.is_some_and(|amount| amount <= 0.0) || !regeneration.is_valid() {
                    anyhow::bail!("entity type {entity_id} has invalid regeneration parameters or maximum stock");
                }
            }
            if let Some(target) = &node.depleted_entity_type_id {
                if !entity_types.contains_key(target) || target == entity_id {
                    anyhow::bail!("entity type {entity_id} has invalid depleted entity type {target}");
                }
            }
            if let Some(limit) = node.max_simultaneous_collectors {
                if limit == 0 || node.collection_mode != CollectionMode::Transport {
                    anyhow::bail!(
                        "entity type {entity_id} needs a positive transport collector limit"
                    );
                }
            }
        }
        if let Some(requirement) = &entity.requires_technologies {
            validate_requirement(requirement, technologies)?;
        }
        for technology_id in &entity.researches {
            if !technologies.contains_key(technology_id) {
                anyhow::bail!(
                    "entity type {entity_id} researches unknown technology {technology_id}"
                );
            }
        }
        if let Some(minimum_distance) = entity
            .collector
            .as_ref()
            .and_then(|collector| collector.minimum_distance.as_ref())
        {
            if !minimum_distance.value.is_finite() || minimum_distance.value <= 0.0 {
                anyhow::bail!("entity type {entity_id} has an invalid collector minimum distance");
            }
            if minimum_distance.entity_types.is_empty() {
                anyhow::bail!("entity type {entity_id} minimum distance requires entity types");
            }
            if minimum_distance.retry_after_ms == 0 {
                anyhow::bail!(
                    "entity type {entity_id} minimum distance requires a positive retry delay"
                );
            }
            for other_type in &minimum_distance.entity_types {
                if !entity_types.contains_key(other_type) {
                    anyhow::bail!(
                        "entity type {entity_id} minimum distance references unknown entity type {other_type}"
                    );
                }
            }
        }
    }
    Ok(())
}

fn validate_upgrades(entity_types: &HashMap<String, EntityTypeDef>) -> Result<()> {
    for (source_id, source) in entity_types {
        let mut targets = HashSet::new();
        for option in &source.upgrades {
            if option.entity_type_id == *source_id {
                anyhow::bail!("entity type {source_id} cannot upgrade to itself");
            }
            if !entity_types.contains_key(&option.entity_type_id) {
                anyhow::bail!(
                    "entity type {source_id} upgrades to unknown type {}",
                    option.entity_type_id
                );
            }
            if !targets.insert(&option.entity_type_id) {
                anyhow::bail!(
                    "entity type {source_id} declares duplicate upgrade target {}",
                    option.entity_type_id
                );
            }
            if option
                .spend_rates
                .values()
                .any(|rate| !rate.is_finite() || *rate <= 0.0)
            {
                anyhow::bail!("entity type {source_id} has an invalid upgrade spend rate");
            }
        }
    }

    fn visit(
        id: &str,
        entity_types: &HashMap<String, EntityTypeDef>,
        visiting: &mut HashSet<String>,
        visited: &mut HashSet<String>,
    ) -> Result<()> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_string()) {
            anyhow::bail!("upgrade graph contains a cycle at entity type {id}");
        }
        let source = entity_types
            .get(id)
            .expect("upgrade targets are validated before cycle detection");
        for option in &source.upgrades {
            visit(&option.entity_type_id, entity_types, visiting, visited)?;
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        Ok(())
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for id in entity_types.keys() {
        visit(id, entity_types, &mut visiting, &mut visited)?;
    }
    Ok(())
}

fn canonical_hash(
    entity_types: &HashMap<String, EntityTypeDef>,
    resource_types: &HashMap<String, ResourceTypeDef>,
    technologies: &HashMap<String, TechnologyDef>,
) -> Result<String> {
    crate::content_revision::hash_json(&serde_json::json!({
        "entity_types": entity_types, "resource_types": resource_types, "technologies": technologies
    }))
}

fn validate_gameplay_content(
    entities: &HashMap<String, EntityTypeDef>,
    resources: &HashMap<String, ResourceTypeDef>,
    technologies: &HashMap<String, TechnologyDef>,
) -> Result<()> {
    anyhow::ensure!(!entities.is_empty(), "entity_types must not be empty");
    for id in resources.keys().chain(technologies.keys()) {
        anyhow::ensure!(crate::content_revision::valid_id(id), "invalid definition ID {id}");
    }
    let costs = |values: &HashMap<String, f32>, path: &str| -> Result<()> {
        for (id, value) in values {
            anyhow::ensure!(resources.contains_key(id) && value.is_finite() && *value >= 0.0,
                "{path}.{id}: expected known resource and finite nonnegative value");
        }
        Ok(())
    };
    for (id, def) in entities {
        anyhow::ensure!(crate::content_revision::valid_id(id), "invalid entity ID {id}");
        anyhow::ensure!(def.health.is_finite() && def.health > 0.0 && def.mass.is_finite() && def.mass > 0.0,
            "entity {id}: health and mass must be positive and finite");
        anyhow::ensure!(!def.combat_targetable || (def.hull_radius.is_finite() && def.hull_radius > 0.0),
            "entity {id}: combat_targetable requires a positive hull_radius");
        anyhow::ensure!([def.speed, def.stop_radius, def.hull_radius, def.visual.scale].iter().all(|v| v.is_finite() && *v >= 0.0),
            "entity {id}: invalid movement or visual dimensions");
        costs(&def.build_cost, &format!("{id}.build_cost"))?;
        costs(&def.maintenance_cost_per_minute, &format!("{id}.maintenance"))?;
        let mut targets = HashSet::new();
        for option in &def.builds {
            anyhow::ensure!(entities.contains_key(&option.entity_type_id) && targets.insert(&option.entity_type_id),
                "entity {id}: unknown or duplicate build target {}", option.entity_type_id);
            costs(&option.spend_rates, &format!("{id}.build.spend_rates"))?;
        }
        for option in &def.upgrades { costs(&option.spend_rates, &format!("{id}.upgrade.spend_rates"))?; }
        if let Some(colonizes) = &def.colonizes {
            anyhow::ensure!(entities.contains_key(&colonizes.entity_type_id),
                "entity {id}: colonizes unknown type {}", colonizes.entity_type_id);
            anyhow::ensure!(colonizes.entity_type_id != *id,
                "entity {id}: cannot colonize itself");
            anyhow::ensure!(colonizes.duration_seconds.is_finite() && colonizes.duration_seconds > 0.0,
                "entity {id}: colonize duration_seconds must be positive and finite");
            anyhow::ensure!(colonizes.range.is_finite() && colonizes.range > 0.0,
                "entity {id}: colonize range must be positive and finite");
            anyhow::ensure!(entities.contains_key(&colonizes.becomes),
                "entity {id}: colonizes.becomes unknown type {}", colonizes.becomes);
            anyhow::ensure!(colonizes.becomes != *id && colonizes.becomes != colonizes.entity_type_id,
                "entity {id}: colonizes.becomes {} must differ from acting and target types", colonizes.becomes);
        }
        if let Some(node) = &def.resource_node {
            anyhow::ensure!(resources.contains_key(&node.resource_type), "entity {id}: unknown resource node type");
            anyhow::ensure!([node.min_effective_distance, node.max_effective_distance].iter().all(|v| v.is_finite() && *v >= 0.0),
                "entity {id}: invalid gathering band");
        }
        if let Some(collector) = &def.collector {
            anyhow::ensure!(collector.collects.iter().all(|r| resources.contains_key(r)), "entity {id}: unknown collected resource");
            anyhow::ensure!([collector.transport_rate_per_second, collector.proximity_rate_per_second].iter().all(|v| v.is_finite() && *v >= 0.0),
                "entity {id}: invalid collection rate");
        }
        if let Some(sensor) = &def.sensor {
            anyhow::ensure!(sensor.range.is_finite() && sensor.range >= 0.0, "entity {id}: invalid sensor range");
            costs(&sensor.cost_per_minute, &format!("{id}.sensor.cost"))?;
        }
        if let Some(repair) = &def.repair {
            anyhow::ensure!(repair.range.is_finite() && repair.range >= 0.0 && repair.efficiency.is_finite() && repair.efficiency > 0.0,
                "entity {id}: invalid repair");
            costs(&repair.cost_per_min, &format!("{id}.repair.cost"))?;
        }
        if let Some(combat) = &def.combat {
            anyhow::ensure!(combat.acquisition_range.is_finite() && combat.acquisition_range >= 0.0, "entity {id}: invalid acquisition range");
            let mut weapons = HashSet::new();
            for attack in &combat.attacks {
                anyhow::ensure!(!attack.id.is_empty() && weapons.insert(&attack.id)
                    && [attack.range, attack.damage, attack.contact_tolerance].iter().all(|v| v.is_finite()),
                    "entity {id}: invalid or duplicate weapon");
                match (&attack.attack_type, &attack.projectile) {
                    (AttackType::Kinetic, Some(projectile)) => {
                        anyhow::ensure!(
                            !projectile.entity_type_id.is_empty()
                                && entities.contains_key(&projectile.entity_type_id)
                                && [attack.range, attack.damage, projectile.speed, projectile.max_travel_distance]
                                    .iter().all(|value| value.is_finite() && *value > 0.0)
                                && projectile.error_radians.is_finite() && projectile.error_radians >= 0.0,
                            "entity {id}: kinetic weapon {} requires positive range, damage, projectile speed, travel distance, a defined projectile entity_type_id, and non-negative finite aim error",
                            attack.id,
                        );
                    }
                    (AttackType::Kinetic, None) => anyhow::bail!("entity {id}: kinetic weapon {} requires projectile parameters", attack.id),
                    (_, Some(_)) => anyhow::bail!("entity {id}: only kinetic weapons can define projectile parameters"),
                    (_, None) => {}
                }
            }
        }
        for radiation in &def.radiation_sources {
            anyhow::ensure!(!radiation.radiation_type.is_empty()
                && [radiation.min_effective_distance, radiation.max_effective_distance, radiation.full_damage_distance, radiation.damage_per_second]
                    .iter().all(|v| v.is_finite() && *v >= 0.0), "entity {id}: invalid radiation");
        }
    }
    let mut projectile_ids: Vec<&str> = entities.values()
        .filter_map(|def| def.combat.as_ref())
        .flat_map(|combat| combat.attacks.iter())
        .filter_map(|attack| attack.projectile.as_ref())
        .map(|projectile| projectile.entity_type_id.as_str())
        .filter(|id| !id.is_empty())
        .collect();
    projectile_ids.sort_unstable();
    projectile_ids.dedup();
    anyhow::ensure!(projectile_ids.len() <= 1,
        "kinetic attacks must reference one projectile entity_type_id; found: {}",
        projectile_ids.join(", "));
    for (id, technology) in technologies {
        costs(&technology.research_cost, &format!("{id}.research_cost"))?;
        costs(&technology.research_rates, &format!("{id}.research_rates"))?;
        anyhow::ensure!(technology.research_rates.values().all(|v| *v > 0.0), "technology {id}: research rates must be positive");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_resources_validate_known_resources_finite_amounts_and_capacity() {
        let mut def: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\n",
        ).unwrap();
        assert!(def.initial_resources.is_empty());
        assert!(serde_json::to_value(&def).unwrap().get("initial_resources").is_none());
        let resources = HashMap::from([("food".into(), ResourceTypeDef {
            display_name: "Food".into(), order: 0,
        })]);
        let validate = |def: &EntityTypeDef| validate_resource_content(
            &HashMap::from([("worker".into(), def.clone())]), &resources);
        def.max_capacity.insert("food".into(), 50.0);
        for amount in [0.0, 5.0, 50.0] {
            def.initial_resources = HashMap::from([("food".into(), amount)]);
            assert!(validate(&def).is_ok());
        }
        let restored: EntityTypeDef = serde_json::from_value(serde_json::to_value(&def).unwrap()).unwrap();
        assert_eq!(restored.initial_resources["food"], 50.0);
        for (resource, amount) in [
            ("food", -1.0), ("food", 51.0), ("food", f64::NAN),
            ("food", f64::INFINITY), ("food", f64::NEG_INFINITY), ("unknown", 0.0),
        ] {
            def.initial_resources = HashMap::from([(resource.into(), amount)]);
            assert!(validate(&def).is_err());
        }
        def.initial_resources = HashMap::from([("food".into(), 0.0)]);
        for capacity in [None, Some(-1.0), Some(f32::NAN), Some(f32::INFINITY)] {
            def.max_capacity.remove("food");
            if let Some(capacity) = capacity { def.max_capacity.insert("food".into(), capacity); }
            assert!(validate(&def).is_err());
        }
        def.max_capacity.insert("food".into(), 0.0);
        assert!(validate(&def).is_ok());
    }

    #[test]
    fn shareable_storage_requires_depot_unique_known_resources_and_positive_capacity() {
        let resources = HashMap::from([
            ("quartz".into(), ResourceTypeDef { display_name: "Quartz".into(), order: 0 }),
            ("water".into(), ResourceTypeDef { display_name: "Water".into(), order: 1 }),
        ]);
        let mut def: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\n",
        ).unwrap();
        let validate = |def: &EntityTypeDef| validate_resource_content(
            &HashMap::from([("vault".into(), def.clone())]), &resources);
        assert!(def.shareable_with_hub.is_empty());
        assert!(serde_json::to_value(&def).unwrap().get("shareable_with_hub").is_none());
        def.depot = true;
        def.depot_range = 100.0;
        def.max_capacity = HashMap::from([("quartz".into(), 50.0), ("water".into(), 80.0)]);
        def.shareable_with_hub = vec!["quartz".into(), "water".into()];
        assert!(validate(&def).is_ok());
        let json = serde_json::to_value(&def).unwrap();
        assert_eq!(json["shareable_with_hub"], serde_json::json!(["quartz", "water"]));
        assert_eq!(serde_json::from_value::<EntityTypeDef>(json).unwrap().shareable_with_hub, def.shareable_with_hub);
        def.depot = false;
        assert!(validate(&def).unwrap_err().to_string().contains("depot=true"));
        def.depot = true;
        def.shareable_with_hub.push("quartz".into());
        assert!(validate(&def).unwrap_err().to_string().contains("distinct"));
        def.shareable_with_hub = vec!["unknown".into()];
        assert!(validate(&def).unwrap_err().to_string().contains("known resource"));
        def.shareable_with_hub = vec!["quartz".into()];
        for capacity in [None, Some(0.0), Some(-1.0), Some(f32::NAN), Some(f32::INFINITY)] {
            def.max_capacity.remove("quartz");
            if let Some(capacity) = capacity { def.max_capacity.insert("quartz".into(), capacity); }
            assert!(validate(&def).is_err());
        }
    }

    #[test]
    fn inventory_regeneration_validates_resources_capacity_and_hill_parameters() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut def = content.get("worker").unwrap().clone();
        let valid = ResourceRegenerationDef::Hill {
            max_rate_per_second: 2.0, half_saturation_fraction: 0.5, exponent: 4.0,
        };
        def.inventory_regeneration = HashMap::from([("food".into(), valid.clone())]);
        let validate = |def: &EntityTypeDef| validate_resource_content(
            &HashMap::from([("worker".into(), def.clone())]), &content.resource_types);
        assert!(validate(&def).is_ok());
        for capacity in [None, Some(0.0), Some(-1.0), Some(f32::NAN), Some(f32::INFINITY)] {
            def.max_capacity.remove("food");
            if let Some(capacity) = capacity { def.max_capacity.insert("food".into(), capacity); }
            assert!(validate(&def).is_err());
        }
        def.max_capacity.insert("food".into(), 50.0);
        def.max_capacity.insert("unknown".into(), 50.0);
        def.inventory_regeneration = HashMap::from([("unknown".into(), valid)]);
        assert!(validate(&def).is_err());
        def.max_capacity.remove("unknown");
        for (rate, fraction, exponent) in [
            (0.0, 0.5, 4.0), (-1.0, 0.5, 4.0),
            (f64::NAN, 0.5, 4.0), (f64::INFINITY, 0.5, 4.0),
            (2.0, 0.0, 4.0), (2.0, -0.1, 4.0), (2.0, 1.1, 4.0),
            (2.0, f64::NAN, 4.0), (2.0, f64::INFINITY, 4.0),
            (2.0, 0.5, 0.0), (2.0, 0.5, -1.0),
            (2.0, 0.5, f64::NAN), (2.0, 0.5, f64::INFINITY),
        ] {
            def.inventory_regeneration = HashMap::from([("food".into(), ResourceRegenerationDef::Hill {
                max_rate_per_second: rate, half_saturation_fraction: fraction, exponent,
            })]);
            assert!(validate(&def).is_err());
        }
        def.inventory_regeneration = HashMap::from([("food".into(), ResourceRegenerationDef::Hill {
            max_rate_per_second: 2.0, half_saturation_fraction: 1.0, exponent: 0.5,
        })]);
        assert!(validate(&def).is_ok());
    }

    #[test]
    fn inventory_regeneration_is_optional_and_round_trips_without_empty_fields() {
        let mut def: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\n",
        ).unwrap();
        assert!(def.inventory_regeneration.is_empty());
        assert!(serde_json::to_value(&def).unwrap().get("inventory_regeneration").is_none());
        def.max_capacity.insert("food".into(), 100.0);
        def.inventory_regeneration.insert("food".into(), ResourceRegenerationDef::Hill {
            max_rate_per_second: 2.0, half_saturation_fraction: 0.5, exponent: 4.0,
        });
        let restored: EntityTypeDef = serde_json::from_value(serde_json::to_value(&def).unwrap()).unwrap();
        assert_eq!(restored.inventory_regeneration["food"].rate_per_second(1.0), 2.0);
    }

    #[test]
    fn validates_inventory_reserves_against_known_resources_and_capacity() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut def = content.get("worker").unwrap().clone();
        for (resource, amount) in [("food", -1.0), ("food", 51.0), ("food", f64::NAN), ("food", f64::INFINITY), ("unknown", 5.0)] {
            def.resource_reserves = HashMap::from([(resource.into(), amount)]);
            assert!(validate_resource_content(&HashMap::from([("worker".into(), def.clone())]), &content.resource_types).is_err());
        }
        for amount in [0.0, 5.0, 50.0] {
            def.resource_reserves = HashMap::from([("food".into(), amount)]);
            assert!(validate_resource_content(&HashMap::from([("worker".into(), def.clone())]), &content.resource_types).is_ok());
        }
        def.max_capacity.remove("food");
        assert!(validate_resource_content(&HashMap::from([("worker".into(), def)]), &content.resource_types).is_err());
    }

    #[test]
    fn sharing_policy_validation_rejects_invalid_targets_and_resources() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut def = content.get("habitat").unwrap().clone();
        for (refill_below, fill_to, reserve) in [(-1.0, 900.0, 900.0), (901.0, 900.0, 900.0),
            (700.0, 1001.0, 900.0), (700.0, 900.0, -1.0), (700.0, 900.0, 1001.0), (f64::NAN, 900.0, 900.0)] {
            def.resource_sharing.get_or_insert_with(|| ResourceSharingDef { range: 1000.0, wireless_receives: Vec::new(), resources: HashMap::new() }).resources.insert("energy".into(), ResourceSharingPolicy {
                priority: 10, overflow_priority: None, refill_below, fill_to, reserve,
            });
            assert!(validate_resource_content(&HashMap::from([("habitat".into(), def.clone())]), &content.resource_types).is_err());
        }
        let policy = def.resource_sharing.as_mut().unwrap().resources.remove("energy").unwrap();
        def = content.get("habitat").unwrap().clone();
        def.resource_sharing = Some(ResourceSharingDef { range: 1000.0, wireless_receives: Vec::new(), resources: HashMap::new() });
        def.resource_sharing.as_mut().unwrap().resources.insert("unknown".into(), policy);
        assert!(validate_resource_content(&HashMap::from([("habitat".into(), def)]), &content.resource_types).is_err());
    }

    #[test]
    fn rejects_unknown_entity_and_nested_combat_fields() {
        let entity_error = serde_yaml::from_str::<EntityTypeDef>(
            "fog_memory: forget_when_hidden\nspeed: 1\nstop_radius: 1\nmass: 1\nhealth: 1\nnot_a_real_field: true\n",
        )
        .unwrap_err();
        assert!(entity_error.to_string().contains("not_a_real_field"));

        let combat_error = serde_yaml::from_str::<EntityTypeDef>(
            "fog_memory: forget_when_hidden\nspeed: 1\nstop_radius: 1\nmass: 1\nhealth: 1\ncombat:\n  acquisition_range: 100\n  attacks:\n    - id: laser\n      type: laser\n      damage: 1\n      cooldown_ticks: 1\n      not_a_real_attack_field: true\n",
        )
        .unwrap_err();
        assert!(combat_error.to_string().contains("not_a_real_attack_field"));
    }

    #[test]
    fn content_hash_is_deterministic() {
        let mut types = HashMap::new();
        types.insert(
            "worker".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 90.0,
                stop_radius: 0.75,
                mass: 1.0,
                health: 100.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );
        types.insert(
            "scout".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 140.0,
                stop_radius: 0.5,
                mass: 0.6,
                health: 60.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );

        let empty_resources: HashMap<String, ResourceTypeDef> = HashMap::new();
        let empty_technologies: HashMap<String, TechnologyDef> = HashMap::new();
        let h1 = canonical_hash(&types, &empty_resources, &empty_technologies).unwrap();
        let h2 = canonical_hash(&types, &empty_resources, &empty_technologies).unwrap();
        assert_eq!(h1, h2, "hash must be deterministic across calls");
        assert_eq!(h1.len(), 64, "hex SHA256 should be 64 chars");
    }

    #[test]
    fn content_hash_ignores_insertion_order() {
        let mut types_a = HashMap::new();
        types_a.insert(
            "worker".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 90.0,
                stop_radius: 0.75,
                mass: 1.0,
                health: 100.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );
        types_a.insert(
            "scout".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 140.0,
                stop_radius: 0.5,
                mass: 0.6,
                health: 60.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );

        let mut types_b = HashMap::new();
        types_b.insert(
            "scout".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 140.0,
                stop_radius: 0.5,
                mass: 0.6,
                health: 60.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );
        types_b.insert(
            "worker".into(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: FogMemory::ForgetWhenHidden,
                speed: 90.0,
                stop_radius: 0.75,
                mass: 1.0,
                health: 100.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: HashMap::new(),
                visual: VisualDef::default(),
                z_index: 0,
                suppress_hover: false,
                build_cost: HashMap::new(),
                maintenance_cost_per_minute: HashMap::new(),
                sensor: None,
                visibility_range: None,
                builds: Vec::new(),
                upgrades: Vec::new(),
                requires_technologies: None,
                researches: Vec::new(),
                colonizes: None,
            },
        );

        let empty_resources: HashMap<String, ResourceTypeDef> = HashMap::new();
        assert_eq!(
            canonical_hash(&types_a, &empty_resources, &HashMap::new()).unwrap(),
            canonical_hash(&types_b, &empty_resources, &HashMap::new()).unwrap(),
            "hash must be independent of insertion order"
        );
    }

    #[test]
    fn regeneration_schema_rejects_invalid_parameters_and_depletion_targets() {
        let pack = ContentPack::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        for (rate, fraction, exponent, amount) in [
            (0.0, 0.5, 4.0, Some(2000.0)),
            (f64::NAN, 0.5, 4.0, Some(2000.0)),
            (8.0, 0.0, 4.0, Some(2000.0)),
            (8.0, 1.1, 4.0, Some(2000.0)),
            (8.0, 0.5, f64::INFINITY, Some(2000.0)),
            (8.0, 0.5, -1.0, Some(2000.0)),
            (8.0, 0.5, 4.0, Some(0.0)),
        ] {
            let mut types = pack.entity_types.clone();
            let node = types.get_mut("planet_blue").unwrap().resource_node.as_mut().unwrap();
            node.amount = amount;
            node.regeneration = Some(ResourceRegenerationDef::Hill {
                max_rate_per_second: rate, half_saturation_fraction: fraction, exponent,
            });
            assert!(validate_technologies(&types, &pack.technologies).is_err());
        }
        let mut types = pack.entity_types.clone();
        types.get_mut("planet_blue").unwrap().resource_node.as_mut().unwrap()
            .depleted_entity_type_id = Some("missing_planet".into());
        assert!(validate_technologies(&types, &pack.technologies).is_err());
        let node = pack.get("planet_blue").unwrap().resource_node.as_ref().unwrap();
        let mut json = serde_json::to_value(node).unwrap();
        json["regeneration"]["model"] = serde_json::json!("unknown");
        assert!(serde_json::from_value::<ResourceNodeDef>(json).is_err());
    }

    #[test]
    fn loads_explicit_fog_memory_policy() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let pack =
            ContentPack::load(&manifest_dir.join("../../packages/content/entities.yaml")).unwrap();

        assert_eq!(
            pack.entity_types["planet_blue"].fog_memory,
            FogMemory::RetainLastKnown
        );
        assert_eq!(
            pack.entity_types["raider"].fog_memory,
            FogMemory::ForgetWhenHidden
        );
    }

    fn validate_entity(def: &EntityTypeDef) -> Result<()> {
        ContentPack::from_definitions(serde_json::json!({
            "entity_types": { "target": def },
        })).map(|_| ())
    }

    fn validate_colonize(actor: &EntityTypeDef, pack: &ContentPack) -> Result<()> {
        let mut entity_types = pack.entity_types.clone();
        entity_types.insert("actor".into(), actor.clone());
        validate_gameplay_content(&entity_types, &pack.resource_types, &pack.technologies)
    }

    #[test]
    fn habitat_colonize_option_loads_and_planet_builds_do_not_offer_conversion() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let pack =
            ContentPack::load(&manifest_dir.join("../../packages/content/entities.yaml")).unwrap();

        let colonizes = pack.entity_types["habitat"].colonizes.as_ref().unwrap();
        assert_eq!(colonizes.entity_type_id, "planet_blue");
        assert_eq!(colonizes.becomes, "planet_blue_inhabitated");
        assert_eq!(colonizes.duration_seconds, 120.0);
        assert_eq!(colonizes.range, 50.0);
        assert!(
            pack.entity_types.values().filter(|def| def.colonizes.is_some()).count() == 1,
            "only the habitat declares colonization in this version"
        );

        let planet_builds: Vec<&str> = pack.entity_types["planet_blue"]
            .builds
            .iter()
            .map(|option| option.entity_type_id.as_str())
            .collect();
        assert!(!planet_builds.contains(&"planet_blue_inhabitated"));
        assert!(planet_builds.contains(&"planet_ice"));
        assert!(planet_builds.contains(&"dead_planet_blue"));

        let plain: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\n",
        ).unwrap();
        assert!(plain.colonizes.is_none());
        assert!(serde_json::to_value(&plain).unwrap().get("colonizes").is_none());
    }

    #[test]
    fn colonize_option_requires_a_distinct_known_target_and_positive_finite_timing() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let pack =
            ContentPack::load(&manifest_dir.join("../../packages/content/entities.yaml")).unwrap();
        let habitat = pack.entity_types["habitat"].clone();
        assert!(validate_colonize(&habitat, &pack).is_ok(), "shipped habitat is valid");

        let mut invalid = habitat.clone();
        invalid.colonizes.as_mut().unwrap().entity_type_id = "missing_planet".into();
        let error = validate_colonize(&invalid, &pack).unwrap_err().to_string();
        assert!(error.contains("colonizes unknown type"), "unexpected error: {error}");

        let mut invalid = habitat.clone();
        invalid.colonizes.as_mut().unwrap().entity_type_id = "actor".into();
        let error = validate_colonize(&invalid, &pack).unwrap_err().to_string();
        assert!(error.contains("cannot colonize itself"), "unexpected error: {error}");

        for duration in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut invalid = habitat.clone();
            invalid.colonizes.as_mut().unwrap().duration_seconds = duration;
            let error = validate_colonize(&invalid, &pack).unwrap_err().to_string();
            assert!(error.contains("duration_seconds"), "unexpected error: {error}");
        }
        for range in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut invalid = habitat.clone();
            invalid.colonizes.as_mut().unwrap().range = range;
            let error = validate_colonize(&invalid, &pack).unwrap_err().to_string();
            assert!(error.contains("colonize range"), "unexpected error: {error}");
        }
    }

    #[test]
    fn colonize_result_is_required_and_validated_on_load() {
        let pack = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let valid = serde_json::json!({"entity_types": pack.entity_types, "resource_types": pack.resource_types, "technologies": pack.technologies});
        assert!(ContentPack::from_definitions(valid.clone()).is_ok());
        for becomes in [None, Some("missing_result"), Some("planet_blue"), Some("habitat")] {
            let mut definitions = valid.clone();
            let option = definitions["entity_types"]["habitat"]["colonizes"].as_object_mut().unwrap();
            if let Some(id) = becomes { option.insert("becomes".into(), serde_json::json!(id)); }
            else { option.remove("becomes"); }
            let error = format!("{:#}", ContentPack::from_definitions(definitions).unwrap_err());
            assert!(error.contains("becomes"), "{error}");
            assert!(error.contains(becomes.unwrap_or("habitat")), "{error}");
        }
    }

    #[test]
    fn colonize_option_is_required_fields_only_and_fails_content_load() {
        let missing_duration = serde_yaml::from_str::<EntityTypeDef>(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\ncolonizes:\n  entity_type_id: target\n  becomes: result\n  range: 100\n",
        );
        assert!(missing_duration.is_err(), "duration_seconds is required");
        let missing_range = serde_yaml::from_str::<EntityTypeDef>(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\ncolonizes:\n  entity_type_id: target\n  becomes: result\n  duration_seconds: 5\n",
        );
        assert!(missing_range.is_err(), "range is required");
        let unknown_field = serde_yaml::from_str::<EntityTypeDef>(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\ncolonizes:\n  entity_type_id: target\n  becomes: result\n  duration_seconds: 5\n  range: 100\n  extra: true\n",
        );
        assert!(unknown_field.is_err(), "colonize options reject unknown fields");

        let actor: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\ncolonizes:\n  entity_type_id: planet_blue\n  becomes: planet_blue_inhabitated\n  duration_seconds: 5\n  range: 100\n",
        )
        .unwrap();
        let target: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\n",
        )
        .unwrap();
        let definitions = |actor: &EntityTypeDef| serde_json::json!({
            "entity_types": { "actor": actor, "planet_blue": &target, "planet_blue_inhabitated": &target },
        });
        assert!(ContentPack::from_definitions(definitions(&actor)).is_ok());
        let mut invalid = actor.clone();
        invalid.colonizes.as_mut().unwrap().entity_type_id = "missing_planet".into();
        let error = format!("{:#}", ContentPack::from_definitions(definitions(&invalid)).unwrap_err());
        assert!(error.contains("colonizes unknown type"), "unexpected error: {error}");
    }

    #[test]
    fn combat_targetable_requires_a_positive_hull_radius() {
        let mut def: EntityTypeDef = serde_yaml::from_str(
            "fog_memory: forget_when_hidden\nspeed: 0\nstop_radius: 1\nmass: 1\nhealth: 1\ncombat_targetable: true\nhull_radius: 10\n",
        ).unwrap();
        assert!(validate_entity(&def).is_ok());
        for radius in [0.0, -1.0] {
            def.hull_radius = radius;
            let error = validate_entity(&def).unwrap_err().to_string();
            assert!(error.contains("hull_radius"), "unexpected error: {error}");
        }
        for radius in [f32::NAN, f32::INFINITY] {
            def.hull_radius = radius;
            let error = validate_gameplay_content(
                &HashMap::from([("target".to_string(), def.clone())]),
                &HashMap::new(), &HashMap::new(),
            ).unwrap_err().to_string();
            assert!(error.contains("hull_radius"), "unexpected error: {error}");
        }
        def.hull_radius = 0.0;
        def.combat_targetable = false;
        assert!(validate_entity(&def).is_ok(), "non-targetable scenery may have a zero radius");
    }

    #[test]
    fn kinetic_attacks_use_the_authored_projectile_entity_type() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let pack =
            ContentPack::load(&manifest_dir.join("../../packages/content/entities.yaml")).unwrap();
        let projectile_ids = pack.projectile_entity_type_ids();
        assert_eq!(projectile_ids.len(), 1);
        let projectile_id = *projectile_ids.iter().next().unwrap();
        assert!(pack.get(projectile_id).is_some());
        let fighter = pack.get("kinetic_fighter").unwrap();
        let kinetic = fighter.combat.as_ref().unwrap().attacks.iter()
            .find(|attack| attack.attack_type == AttackType::Kinetic).unwrap();
        assert_eq!(kinetic.projectile.as_ref().unwrap().entity_type_id, projectile_id);

        let mut types = pack.entity_types.clone();
        types.get_mut("kinetic_fighter").unwrap().combat.as_mut().unwrap()
            .attacks.iter_mut().find(|attack| attack.attack_type == AttackType::Kinetic).unwrap()
            .projectile.as_mut().unwrap().entity_type_id = "missing_projectile".into();
        let error = validate_gameplay_content(&types, &pack.resource_types, &pack.technologies)
            .unwrap_err().to_string();
        assert!(error.contains("projectile entity_type_id"), "unexpected error: {error}");

        let mut split = pack.entity_types.clone();
        let second = {
            let fighter = split.get_mut("kinetic_fighter").unwrap();
            let combat = fighter.combat.as_mut().unwrap();
            let mut second = combat.attacks.iter()
                .find(|attack| attack.attack_type == AttackType::Kinetic).unwrap().clone();
            second.id = "kinetic_2".into();
            second.projectile.as_mut().unwrap().entity_type_id = "scout".into();
            second
        };
        split.get_mut("kinetic_fighter").unwrap().combat.as_mut().unwrap()
            .attacks.push(second);
        let error = validate_gameplay_content(&split, &pack.resource_types, &pack.technologies)
            .unwrap_err().to_string();
        assert!(error.contains("one projectile entity_type_id"), "unexpected error: {error}");
    }

    #[test]
    fn kinetic_aim_error_must_be_finite_and_non_negative() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let pack =
            ContentPack::load(&manifest_dir.join("../../packages/content/entities.yaml")).unwrap();
        let mut types = pack.entity_types.clone();
        let attack_index = types.get("kinetic_fighter").unwrap().combat.as_ref().unwrap()
            .attacks.iter().position(|attack| attack.attack_type == AttackType::Kinetic).unwrap();
        for invalid in [-0.001, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            types.get_mut("kinetic_fighter").unwrap().combat.as_mut().unwrap()
                .attacks[attack_index].projectile.as_mut().unwrap().error_radians = invalid;
            let error = validate_gameplay_content(&types, &pack.resource_types, &pack.technologies)
                .unwrap_err().to_string();
            assert!(error.contains("aim error"), "unexpected error: {error}");
        }
        types.get_mut("kinetic_fighter").unwrap().combat.as_mut().unwrap()
            .attacks[attack_index].projectile.as_mut().unwrap().error_radians = 0.25;
        assert!(validate_gameplay_content(&types, &pack.resource_types, &pack.technologies).is_ok());

        let legacy: ProjectileDef = serde_yaml::from_str(
            "entity_type_id: shot\nspeed: 1\nmax_travel_distance: 1\n",
        ).unwrap();
        assert_eq!(legacy.error_radians, 0.0, "retained manifests default to no spread");
    }

    #[test]
    fn authored_kinetic_content_requires_projectile_entity_type() {
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let yaml = std::fs::read_to_string(manifest_dir.join("../../packages/content/entities.yaml")).unwrap();
        let mut definitions: serde_json::Value = serde_yaml::from_str(&yaml).unwrap();
        let attacks = definitions["entity_types"]["kinetic_fighter"]["combat"]["attacks"]
            .as_array_mut().unwrap();
        for attack in attacks {
            if attack["type"] == "kinetic" {
                attack["projectile"].as_object_mut().unwrap().remove("entity_type_id");
            }
        }
        let error = ContentPack::from_definitions(definitions).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("entity_type_id"), "unexpected error: {message}");
    }
}

