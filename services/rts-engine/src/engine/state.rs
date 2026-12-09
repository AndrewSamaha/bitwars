use std::collections::HashMap;

use tracing::debug;

use crate::content::{ContentPack, EntityTypeDef};
use crate::pb::{Entity, Vec2};
use crate::spawn_config::{
    is_system_owner, Loadout, NeutralNearSpawn, SpawnConfig, UNIVERSE_OWNER,
};

pub fn resource_amount(entity: &Entity, resource_type: &str) -> f64 {
    entity
        .resources
        .as_ref()
        .and_then(|inventory| inventory.resources.iter().find(|entry| entry.resource_type == resource_type))
        .map(|entry| entry.amount)
        .unwrap_or(0.0)
}

pub fn set_resource_amount(entity: &mut Entity, resource_type: &str, amount: f64) {
    let inventory = entity.resources.get_or_insert_with(Default::default);
    inventory.resources.retain(|entry| entry.resource_type != resource_type);
    if amount > f64::EPSILON {
        inventory.resources.push(crate::pb::ResourceAmount {
            resource_type: resource_type.to_string(),
            amount,
        });
        inventory.resources.sort_by(|left, right| left.resource_type.cmp(&right.resource_type));
    }
}

/// One-time inventory grant for a newly created entity, never restored stock.
pub(crate) fn initial_resource_inventory(definition: &EntityTypeDef) -> Option<crate::pb::ResourceInventory> {
    if definition.initial_resources.is_empty() {
        return None;
    }
    let mut resources: Vec<_> = definition.initial_resources.iter()
        .filter(|(_, amount)| **amount > f64::EPSILON)
        .map(|(resource_type, amount)| crate::pb::ResourceAmount {
            resource_type: resource_type.clone(),
            amount: *amount,
        })
        .collect();
    resources.sort_unstable_by(|left, right| left.resource_type.cmp(&right.resource_type));
    Some(crate::pb::ResourceInventory { resources })
}

/// Derived from the active Upgrade/Colonize slot on transitions and restore.
/// Reuse operating status for passive systems, never an independent cargo pool.
pub(super) fn channel_inactive(entity: &Entity) -> bool {
    entity.supply.as_ref().is_some_and(|s| matches!(s.waiting_for.as_str(), "upgrade" | "colonize"))
}

pub(super) fn set_channel(entity: &mut Entity, kind: Option<&str>) {
    if let Some(kind) = kind {
        let supply = entity.supply.get_or_insert_with(Default::default);
        supply.waiting_for = kind.into();
        supply.operational = false;
        if kind == "colonize" { supply.depot_id = 0; }
        entity.vel = Some(Vec2 { x: 0.0, y: 0.0 });
        entity.force = Some(Vec2 { x: 0.0, y: 0.0 });
    } else if channel_inactive(entity) {
        let supply = entity.supply.as_mut().unwrap();
        supply.waiting_for.clear();
        supply.operational = true;
    }
}

/// Shared by join-time conversion and colonization, independent of spawn config.
pub(super) fn convert_planet_in_place(entity: &mut Entity, target: &str, owner: &str, content: &ContentPack) {
    let position = entity.pos;
    let mut converted = neutral_entity(entity.id, target, 0.0, 0.0, content);
    converted.pos = position;
    converted.owner_player_id = owner.into();
    converted.resources.get_or_insert_with(Default::default);
    *entity = converted;
}

pub fn resource_capacity(content: &ContentPack, entity_type_id: &str, resource_type: &str) -> f64 {
    content
        .get(entity_type_id)
        .and_then(|definition| definition.max_capacity.get(resource_type))
        .copied()
        .unwrap_or(0.0) as f64
}

/// Fixed stock for scenarios, restoration and depletion replacements.
pub fn fixed_resource_deposit(id: &str, content: &ContentPack, config: Option<&SpawnConfig>) -> Option<crate::pb::ResourceDeposit> {
    let node = content.get(id)?.resource_node.as_ref()?;
    let amount = match config {
        Some(config) => config.initial_resource_amount(id, node),
        None => node.amount,
    }?;
    Some(crate::pb::ResourceDeposit { amount, remaining: amount })
}

/// Initialize missing restored deposits without resampling or refilling saved stock.
pub fn initialize_fixed_resource_deposits(entities: &mut [Entity], content: &ContentPack, config: &SpawnConfig) {
    for entity in entities {
        if entity.resource_deposit.is_none() {
            entity.resource_deposit = fixed_resource_deposit(&entity.entity_type_id, content, Some(config));
        }
    }
}

/// Initialize each generated finite deposit once; zero stock must never be refilled.
pub fn initialize_resource_deposits(
    entities: &mut [Entity],
    content: &ContentPack,
    spawn_config: Option<&SpawnConfig>,
    rng: &mut impl rand::Rng,
) {
    for entity in entities {
        if entity.resource_deposit.is_some() { continue; }
        let Some(node) = content.get(&entity.entity_type_id).and_then(|def| def.resource_node.as_ref()) else { continue; };
        let amount = spawn_config
            .and_then(|config| config.resource_amounts.get(&entity.entity_type_id))
            .map(|distribution| distribution.sample(rng))
            .or(node.amount);
        if let Some(amount) = amount {
            entity.resource_deposit = Some(crate::pb::ResourceDeposit { amount, remaining: amount });
        }
    }
}

/// Grow only living finite deposits, using each entity's sampled maximum.
pub fn regenerate_resource_deposits(entities: &mut [Entity], content: &ContentPack, dt: f64) {
    if !dt.is_finite() || dt <= 0.0 { return; }
    for entity in entities {
        let Some(regeneration) = content.get(&entity.entity_type_id)
            .and_then(|def| def.resource_node.as_ref())
            .and_then(|node| node.regeneration.as_ref()) else { continue; };
        let Some(deposit) = entity.resource_deposit.as_mut() else { continue; };
        if entity.health <= 0.0 || deposit.remaining <= 0.0 || deposit.amount <= 0.0 { continue; }
        let rate = regeneration.rate_per_second(deposit.remaining / deposit.amount);
        deposit.remaining = (deposit.remaining + rate * dt).min(deposit.amount);
    }
}

/// Grow existing spendable stock without creating resources from an empty inventory.
pub fn regenerate_inventory(entities: &mut [Entity], content: &ContentPack, dt: f64) {
    if !dt.is_finite() || dt <= 0.0 { return; }
    for entity in entities {
        if !entity.health.is_finite() || entity.health <= 0.0 || channel_inactive(entity) { continue; }
        let Some(definition) = content.get(&entity.entity_type_id) else { continue; };
        if definition.inventory_regeneration.is_empty() { continue; }
        let Some(inventory) = entity.resources.as_mut() else { continue; };
        for entry in &mut inventory.resources {
            let Some(regeneration) = definition.inventory_regeneration.get(&entry.resource_type) else { continue; };
            let capacity = definition.max_capacity.get(&entry.resource_type).copied().unwrap_or(0.0) as f64;
            if !entry.amount.is_finite() || entry.amount <= 0.0 || entry.amount >= capacity { continue; }
            let rate = regeneration.rate_per_second(entry.amount / capacity);
            entry.amount = (entry.amount + rate * dt).min(capacity);
        }
    }
}

/// Convert exhausted sources after collection, preserving identity and position.
/// The replacement gets its configured average stock, never the exhausted stock.
pub fn transform_depleted_resource_nodes(entities: &mut [Entity], content: &ContentPack, config: Option<&SpawnConfig>) -> Vec<u64> {
    let mut transformed = Vec::new();
    for entity in entities {
        if !entity.resource_deposit.as_ref().is_some_and(|deposit| deposit.remaining <= 0.0) {
            continue;
        }
        let Some(target_id) = content.get(&entity.entity_type_id)
            .and_then(|def| def.resource_node.as_ref())
            .and_then(|node| node.depleted_entity_type_id.as_ref()) else { continue; };
        let Some(target) = content.get(target_id) else { continue; };
        entity.entity_type_id = target_id.clone();
        entity.health = target.health;
        entity.resource_deposit = fixed_resource_deposit(target_id, content, config);
        transformed.push(entity.id);
    }
    transformed
}

/// Unlimited sources have no deposit. Finite sources debit exactly the amount granted.
pub fn take_from_deposit(entity: &mut Entity, requested: f64) -> f64 {
    let requested = requested.max(0.0);
    let Some(deposit) = entity.resource_deposit.as_mut() else { return requested; };
    let taken = requested.min(deposit.remaining.max(0.0));
    deposit.remaining = (deposit.remaining - taken).max(0.0);
    taken
}

const RADIATION_SPAWN_SAFETY_MULTIPLIER: f32 = 1.5;
const MAX_RADIATION_SOURCE_SPAWN_ATTEMPTS: usize = 64;

pub type PlayerTechnologies = HashMap<String, std::collections::HashSet<String>>;

#[derive(Clone)]
pub struct GameState {
    pub discovered_entities: super::discovery::Discoveries,
    pub generation: super::generation::GenerationState,
    pub tick: u64,
    pub entities: Vec<Entity>,
    /// Completed, player-owned technologies. Definitions remain immutable content.
    pub technologies: PlayerTechnologies,
}

impl GameState {
    /// Entity delta comparison must not clone persistent per-player history.
    pub fn clone_for_delta(&self) -> Self {
        Self {
            discovered_entities: Default::default(),
            generation: self.generation.clone(),
            tick: self.tick,
            entities: self.entities.clone(),
            technologies: self.technologies.clone(),
        }
    }
}

/// Initialise the game world (config-based only). No player entities at init; they spawn on join.
/// Caller must ensure spawn_config is valid; panics if not.
pub fn init_world(spawn_config: &SpawnConfig) -> GameState {
    assert!(
        spawn_config.is_valid(),
        "init_world requires valid spawn config (at least one loadout)"
    );
    GameState {
        discovered_entities: Default::default(),
        generation: super::generation::GenerationState { version: 1, ..Default::default() },
        tick: 0,
        entities: Vec::new(),
        technologies: PlayerTechnologies::new(),
    }
}

/// Creates the fixed neutral celestial field once, before any players join.
pub fn spawn_celestial_field(
    entities: &mut Vec<Entity>,
    content: &ContentPack,
    spawn_config: &SpawnConfig,
    rng: &mut impl rand::Rng,
) {
    super::generation::generate_world(entities, content, spawn_config, rng);
}

/// Samples independent normal X/Y coordinates around an origin using Box-Muller.
pub(super) fn sample_normal_position(
    origin_x: f32,
    origin_y: f32,
    standard_deviation: f32,
    rng: &mut impl rand::Rng,
) -> (f32, f32) {
    // Never let u1 be zero: ln(0) would produce an infinite sample.
    let u1 = rng.gen_range(f32::MIN_POSITIVE..1.0);
    let u2 = rng.gen_range(0.0..1.0);
    let radius = (-2.0 * u1.ln()).sqrt() * standard_deviation;
    let angle = std::f32::consts::TAU * u2;
    (
        origin_x + radius * angle.cos(),
        origin_y + radius * angle.sin(),
    )
}

/// Transient projectiles use a separate ID range so their removals never alias a unit spawn.
pub(crate) fn next_unit_id(entities: &[Entity]) -> u64 {
    entities.iter().filter(|entity| entity.projectile.is_none())
        .map(|entity| entity.id).max().unwrap_or(0).saturating_add(1)
}

pub(super) fn neutral_entity(id: u64, entity_type_id: &str, x: f32, y: f32, content: &ContentPack) -> Entity {
    let definition = content.get(entity_type_id);
    Entity {
        id,
        entity_type_id: entity_type_id.to_string(),
        pos: Some(Vec2 { x, y }),
        vel: Some(Vec2 { x: 0.0, y: 0.0 }),
        force: Some(Vec2 { x: 0.0, y: 0.0 }),
        owner_player_id: UNIVERSE_OWNER.to_string(),
        health: definition.map(|def| def.health.max(0.0)).unwrap_or(0.0),
        supply: None,
        resource_deposit: None,
        projectile: None,
        resources: definition.and_then(initial_resource_inventory),
    }
}

/// Spawns all entities for one player at their spawn location (player-owned units + optional neutrals nearby).
/// Returns the next free entity id after spawning.
pub fn on_player_spawn(
    entities: &mut Vec<Entity>,
    next_id: u64,
    player_id: &str,
    spawn_x: f32,
    spawn_y: f32,
    loadout: &Loadout,
    min_entity_spawn_distance: f32,
    max_entity_spawn_distance: f32,
    neutrals_near_spawn: &[NeutralNearSpawn],
    content: &ContentPack,
    rng: &mut impl rand::Rng,
) -> u64 {
    let mut id = next_id;
    let min_entity_distance = min_entity_spawn_distance.max(0.0);
    let max_entity_distance = max_entity_spawn_distance.max(min_entity_distance);
    let mut placed_player_positions: Vec<Vec2> = Vec::new();

    // Player-owned units: each new unit is placed at a random distance from already placed units.
    let mut types: Vec<_> = loadout.iter().collect();
    types.sort_by_key(|(id, _)| *id);
    for (type_id, count) in types {
        for _ in 0..*count {
            let (x, y) = if placed_player_positions.is_empty() {
                (spawn_x, spawn_y)
            } else {
                sample_player_unit_spawn_position(
                    &placed_player_positions,
                    min_entity_distance,
                    max_entity_distance,
                    rng,
                )
            };
            let mut entity = neutral_entity(id, type_id, x, y, content);
            entity.owner_player_id = player_id.to_string();
            entity.resources.get_or_insert_with(Default::default);
            entities.push(entity);
            placed_player_positions.push(Vec2 { x, y });
            id += 1;
        }
    }

    // Server-owned neutrals near this spawn point
    for neutral in neutrals_near_spawn {
        for _ in 0..neutral.count {
            let min_distance = neutral.min_distance_from_spawn.max(0.0);
            let max_distance = neutral.max_distance_from_spawn.max(min_distance);
            let (x, y) = if radiation_spawn_clearance(&neutral.entity_type_id, content) > 0.0 {
                let Some(position) = sample_radiation_source_spawn_position(
                    spawn_x,
                    spawn_y,
                    min_distance,
                    max_distance,
                    &neutral.entity_type_id,
                    entities,
                    content,
                    rng,
                ) else {
                    // The configured annulus cannot satisfy the radiation
                    // exclusion zone; do not violate the spawn rule.
                    continue;
                };
                position
            } else {
                sample_position_in_annulus(spawn_x, spawn_y, min_distance, max_distance, rng)
            };
            entities.push(neutral_entity(id, &neutral.entity_type_id, x, y, content));
            id += 1;
        }
    }

    id
}

/// Largest player-exclusion radius of this type's radiation sources.
fn radiation_spawn_clearance(entity_type_id: &str, content: &ContentPack) -> f32 {
    content
        .get(entity_type_id)
        .map(|definition| {
            definition
                .radiation_sources
                .iter()
                .map(|source| {
                    source.max_effective_distance.max(0.0) * RADIATION_SPAWN_SAFETY_MULTIPLIER
                })
                .fold(0.0, f32::max)
        })
        .unwrap_or(0.0)
}

/// Samples a radiation source position that stays outside the source's safety
/// radius from every player-owned entity. Player loadout spacing is unchanged.
fn sample_radiation_source_spawn_position(
    spawn_x: f32,
    spawn_y: f32,
    min_distance: f32,
    max_distance: f32,
    entity_type_id: &str,
    entities: &[Entity],
    content: &ContentPack,
    rng: &mut impl rand::Rng,
) -> Option<(f32, f32)> {
    let clearance = radiation_spawn_clearance(entity_type_id, content);
    let clearance_sq = clearance * clearance;

    for _ in 0..MAX_RADIATION_SOURCE_SPAWN_ATTEMPTS {
        let (x, y) = sample_position_in_annulus(spawn_x, spawn_y, min_distance, max_distance, rng);
        let is_clear = entities.iter().all(|entity| {
            if is_system_owner(&entity.owner_player_id) {
                return true;
            }
            entity.pos.as_ref().is_none_or(|position| {
                squared_distance(x, y, position.x, position.y) >= clearance_sq
            })
        });
        if is_clear {
            return Some((x, y));
        }
    }

    None
}

fn sample_position_in_annulus(
    origin_x: f32,
    origin_y: f32,
    min_distance: f32,
    max_distance: f32,
    rng: &mut impl rand::Rng,
) -> (f32, f32) {
    let angle = rng.gen_range(0.0..std::f32::consts::TAU);
    let distance = if max_distance > min_distance {
        rng.gen_range(min_distance..=max_distance)
    } else {
        min_distance
    };
    (
        origin_x + angle.cos() * distance,
        origin_y + angle.sin() * distance,
    )
}

fn sample_player_unit_spawn_position(
    placed_positions: &[Vec2],
    min_distance: f32,
    max_distance: f32,
    rng: &mut impl rand::Rng,
) -> (f32, f32) {
    let min_sq = min_distance * min_distance;
    const MAX_ATTEMPTS: usize = 24;

    for _ in 0..MAX_ATTEMPTS {
        let anchor = &placed_positions[rng.gen_range(0..placed_positions.len())];
        let angle = rng.gen_range(0.0..std::f32::consts::TAU);
        let distance = if max_distance > min_distance {
            rng.gen_range(min_distance..=max_distance)
        } else {
            min_distance
        };
        let x = anchor.x + angle.cos() * distance;
        let y = anchor.y + angle.sin() * distance;
        if min_distance <= 0.0
            || placed_positions
                .iter()
                .all(|p| squared_distance(x, y, p.x, p.y) >= min_sq)
        {
            return (x, y);
        }
    }

    let anchor = &placed_positions[rng.gen_range(0..placed_positions.len())];
    let angle = rng.gen_range(0.0..std::f32::consts::TAU);
    let distance = if max_distance > min_distance {
        rng.gen_range(min_distance..=max_distance)
    } else {
        min_distance
    };
    (
        anchor.x + angle.cos() * distance,
        anchor.y + angle.sin() * distance,
    )
}

#[inline]
fn squared_distance(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x1 - x2;
    let dy = y1 - y2;
    dx * dx + dy * dy
}

pub fn log_sample(state: &GameState) {
    let mut out = String::new();
    for e in state.entities.iter().take(3) {
        if let (Some(p), Some(v)) = (&e.pos, &e.vel) {
            out.push_str(&format!(
                "id:{} pos=({:.1},{:.1}) vel=({:.1},{:.1}); ",
                e.id, p.x, p.y, v.x, v.y
            ));
        }
    }
    debug!("tick={} | {}", state.tick, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn fresh_worker_and_scout_loadouts_start_full_without_filling_other_types() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut entities = Vec::new();
        let loadout = [("worker".into(), 1), ("scout".into(), 1), ("habitat".into(), 1)].into();
        on_player_spawn(&mut entities, 1, "alice", 0.0, 0.0, &loadout,
            0.0, 0.0, &[], &content, &mut rand::rngs::StdRng::seed_from_u64(42));
        for entity in &entities {
            assert_eq!(entity.owner_player_id, "alice");
            if entity.entity_type_id == "habitat" {
                assert!(entity.resources.as_ref().unwrap().resources.is_empty());
                continue;
            }
            let definition = content.get(&entity.entity_type_id).unwrap();
            assert_eq!(entity.resources.as_ref().unwrap().resources.len(), 3);
            for resource in ["energy", "food", "minerals"] {
                assert_eq!(resource_amount(entity, resource), 50.0);
                assert_eq!(resource_amount(entity, resource), definition.max_capacity[resource] as f64);
            }
        }
    }

    #[test]
    fn fresh_neutral_entities_receive_only_explicit_initial_resources() {
        let mut content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        content.entity_types.get_mut("minerals").unwrap().initial_resources =
            [("energy".into(), 7.5)].into();
        let entity = neutral_entity(1, "minerals", 0.0, 0.0, &content);
        assert_eq!(resource_amount(&entity, "energy"), 7.5);
        assert_eq!(entity.resources.as_ref().unwrap().resources.len(), 1);
        assert!(neutral_entity(2, "habitat", 0.0, 0.0, &content).resources.is_none());
    }

    #[test]
    fn finite_deposits_are_sampled_once_and_cannot_be_overdrawn_or_refilled() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut content = ContentPack::load(&root.join("packages/content/entities.yaml")).unwrap();
        let config = SpawnConfig::load(&root.join("services/rts-engine/config/spawn.yaml")).unwrap();
        let mut rng = rand::rngs::StdRng::seed_from_u64(42);
        let mut entities = vec![neutral_entity(1, "minerals", 0.0, 0.0, &content), neutral_entity(2, "star_yellow", 0.0, 0.0, &content)];
        initialize_resource_deposits(&mut entities, &content, Some(&config), &mut rng);
        let initial = entities[0].resource_deposit.clone().unwrap();
        let distribution = &config.resource_amounts["minerals"];
        assert!((distribution.min..=distribution.max).contains(&initial.amount));
        assert_eq!(initial.amount, initial.remaining);
        assert_eq!(take_from_deposit(&mut entities[0], 3.5), 3.5);
        assert_eq!(take_from_deposit(&mut entities[0], initial.amount), initial.amount - 3.5);
        assert_eq!(take_from_deposit(&mut entities[0], 1.0), 0.0);
        initialize_resource_deposits(&mut entities, &content, Some(&config), &mut rng);
        assert_eq!(entities[0].resource_deposit.as_ref().unwrap().remaining, 0.0);
        assert_eq!(entities[0].resource_deposit.as_ref().unwrap().amount, initial.amount);
        assert!(entities[1].resource_deposit.is_none());
        assert_eq!(take_from_deposit(&mut entities[1], 100.0), 100.0);
        // Restored saved stock, including zero, wins over changed configuration.
        initialize_fixed_resource_deposits(&mut entities, &content, &config);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 0.0);
        assert_eq!(entities[0].resource_deposit.unwrap().amount, initial.amount);
        let mut restored = vec![neutral_entity(4, "minerals", 0.0, 0.0, &content)];
        initialize_fixed_resource_deposits(&mut restored, &content, &config);
        assert_eq!(restored[0].resource_deposit.unwrap().amount, distribution.average);

        let mut fixed = vec![neutral_entity(3, "planet_blue", 0.0, 0.0, &content)];
        content.entity_types.get_mut("planet_blue").unwrap().resource_node.as_mut().unwrap().amount = Some(2000.0);
        initialize_resource_deposits(&mut fixed, &content, None, &mut rng);
        assert_eq!(fixed[0].resource_deposit.as_ref().unwrap().amount, 2000.0);
    }

    #[test]
    fn renewable_deposits_use_sampled_caps_and_depletion_is_irreversible() {
        let content = ContentPack::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut entities = vec![
            neutral_entity(1, "planet_blue", 20.0, 30.0, &content),
            neutral_entity(2, "minerals", 0.0, 0.0, &content),
            neutral_entity(3, "star_yellow", 0.0, 0.0, &content),
        ];
        let config = SpawnConfig::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config/spawn.yaml")).unwrap();
        initialize_resource_deposits(&mut entities, &content, Some(&config), &mut rand::thread_rng());
        // Regeneration uses the saved maximum rather than resampling spawn stock.
        entities[0].resource_deposit = Some(crate::pb::ResourceDeposit { amount: 10000.0, remaining: 5000.0 });
        let nonrenewable = entities[1].resource_deposit;
        regenerate_resource_deposits(&mut entities, &content, 0.25);
        let rate = content.get("planet_blue").unwrap().resource_node.as_ref().unwrap()
            .regeneration.as_ref().unwrap().rate_per_second(0.5);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 5000.0 + rate * 0.25);
        assert_eq!(entities[1].resource_deposit, nonrenewable);
        assert!(entities[2].resource_deposit.is_none());
        regenerate_resource_deposits(&mut entities, &content, 100000.0);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 10000.0);
        let original_pos = entities[0].pos;
        let original_owner = entities[0].owner_player_id.clone();
        assert_eq!(take_from_deposit(&mut entities[0], 20000.0), 10000.0);
        regenerate_resource_deposits(&mut entities, &content, 100.0);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 0.0);
        assert_eq!(transform_depleted_resource_nodes(&mut entities, &content, Some(&config)), vec![1]);
        assert_eq!(entities[0].entity_type_id, "dead_planet_blue");
        assert_eq!(entities[0].id, 1);
        assert_eq!(entities[0].pos, original_pos);
        assert_eq!(entities[0].owner_player_id, original_owner);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 1000.0);
        regenerate_resource_deposits(&mut entities, &content, 100.0);
        assert_eq!(entities[0].resource_deposit.unwrap().remaining, 1000.0);
        assert!(transform_depleted_resource_nodes(&mut entities, &content, Some(&config)).is_empty());
        take_from_deposit(&mut entities[1], f64::MAX);
        assert!(transform_depleted_resource_nodes(&mut entities, &content, Some(&config)).is_empty());
        assert_eq!(entities[1].entity_type_id, "minerals");
    }

    #[test]
    fn inventory_regeneration_grows_spendable_stock_without_touching_deposits() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let kind = "planet_blue_inhabitated";
        let def = content.get(kind).unwrap();
        let capacity = def.max_capacity["food"] as f64;
        let mut entities = vec![
            neutral_entity(1, kind, 0.0, 0.0, &content),
            neutral_entity(2, "planet_blue", 0.0, 0.0, &content),
        ];
        entities[0].owner_player_id = "me".into();
        set_resource_amount(&mut entities[0], "food", capacity / 2.0);
        set_resource_amount(&mut entities[0], "energy", 5.0);
        set_resource_amount(&mut entities[1], "food", 50.0);
        entities[1].resource_deposit = Some(crate::pb::ResourceDeposit { amount: 2000.0, remaining: 1000.0 });
        let ordinary_planet = entities[1].clone();
        let rate = def.inventory_regeneration["food"].rate_per_second(0.5);
        regenerate_inventory(&mut entities, &content, 0.25);
        assert_eq!(resource_amount(&entities[0], "food"), capacity / 2.0 + rate * 0.25);
        assert_eq!(resource_amount(&entities[0], "energy"), 5.0);
        assert!(entities[0].resource_deposit.is_none());
        assert_eq!(entities[1], ordinary_planet);
        regenerate_inventory(&mut entities, &content, f64::MAX);
        assert_eq!(resource_amount(&entities[0], "food"), capacity);
        let full = entities.clone();
        regenerate_inventory(&mut entities, &content, 100.0);
        assert_eq!(entities, full);
        set_resource_amount(&mut entities[0], "food", 0.0);
        regenerate_inventory(&mut entities, &content, 100.0);
        assert_eq!(resource_amount(&entities[0], "food"), 0.0);
    }

    #[test]
    fn inventory_regeneration_requires_positive_time_life_and_existing_stock() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut living = neutral_entity(1, "planet_blue_inhabitated", 0.0, 0.0, &content);
        set_resource_amount(&mut living, "food", 100.0);
        for dt in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut entities = vec![living.clone()];
            regenerate_inventory(&mut entities, &content, dt);
            assert_eq!(entities[0], living);
        }
        let mut dead = living.clone();
        dead.health = 0.0;
        let mut destroyed = living.clone();
        destroyed.health = -1.0;
        let mut missing = living.clone();
        missing.resources = None;
        let mut empty = living.clone();
        empty.resources = Some(Default::default());
        let mut zero = living.clone();
        zero.resources.as_mut().unwrap().resources[0].amount = 0.0;
        let mut negative = living.clone();
        negative.resources.as_mut().unwrap().resources[0].amount = -1.0;
        let mut entities = vec![dead, destroyed, missing, empty, zero, negative];
        let before = entities.clone();
        regenerate_inventory(&mut entities, &content, 100.0);
        assert_eq!(entities, before);
        for amount in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut entity = living.clone();
            entity.resources.as_mut().unwrap().resources[0].amount = amount;
            regenerate_inventory(std::slice::from_mut(&mut entity), &content, 100.0);
            let after = resource_amount(&entity, "food");
            assert!(if amount.is_nan() { after.is_nan() } else { after == amount });
        }
    }

    #[test]
    fn celestial_field_preserves_configured_source_counts() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = ContentPack::load(&root.join("packages/content/entities.yaml")).unwrap();
        let config =
            SpawnConfig::load(&root.join("services/rts-engine/config/spawn.yaml")).unwrap();
        let star_count = config
            .global_neutral_fields
            .iter()
            .find(|field| field.entity_type_id == "star_yellow")
            .unwrap()
            .count;
        let mut entities = Vec::new();
        spawn_celestial_field(
            &mut entities,
            &content,
            &config,
            &mut rand::rngs::StdRng::seed_from_u64(1),
        );

        assert_eq!(
            entities
                .iter()
                .filter(|entity| entity.entity_type_id == "star_yellow")
                .count(),
            star_count
        );
        for kind in ["theta", "minerals", "asteroid"] {
            let configured = config.global_neutral_fields.iter().filter(|f| f.entity_type_id == kind).map(|f| f.count).sum::<usize>();
            let actual = entities.iter().filter(|e| e.entity_type_id == kind).count();
            if kind == "theta" { assert_eq!(actual, configured); } else { assert!(actual >= configured); }
        }
        assert!(entities.iter().any(|e| e.entity_type_id == "planet_ice"));
        assert!(entities.iter().any(|e| e.entity_type_id == "planet_inhospitable"));
    }

    #[test]
    fn normal_star_position_sampler_is_centered_with_requested_standard_deviation() {
        const SAMPLE_COUNT: usize = 10_000;
        let mut rng = rand::rngs::StdRng::seed_from_u64(2);
        let positions: Vec<_> = (0..SAMPLE_COUNT)
            .map(|_| sample_normal_position(0.0, 0.0, 50_000.0, &mut rng))
            .collect();
        let mean_x = positions.iter().map(|(x, _)| x).sum::<f32>() / SAMPLE_COUNT as f32;
        let mean_y = positions.iter().map(|(_, y)| y).sum::<f32>() / SAMPLE_COUNT as f32;
        let standard_deviation_x = (positions
            .iter()
            .map(|(x, _)| (x - mean_x).powi(2))
            .sum::<f32>()
            / SAMPLE_COUNT as f32)
            .sqrt();
        let standard_deviation_y = (positions
            .iter()
            .map(|(_, y)| (y - mean_y).powi(2))
            .sum::<f32>()
            / SAMPLE_COUNT as f32)
            .sqrt();

        assert!(mean_x.abs() < 2_000.0);
        assert!(mean_y.abs() < 2_000.0);
        assert!((48_000.0..=52_000.0).contains(&standard_deviation_x));
        assert!((48_000.0..=52_000.0).contains(&standard_deviation_y));
    }
}
