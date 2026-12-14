mod collection_routes;
pub(crate) mod colonize;
pub(crate) mod discovery;
mod resupply;
pub mod intent;
mod logistics;
mod convoy;
mod escort;
mod formation;
mod sentry;
mod navigation;
pub mod state;
pub mod generation;
mod scenario;
mod content_reload;
#[cfg(test)]
mod initial_resources_tests;
#[cfg(test)]
mod collection_capacity_tests;

use std::collections::{HashMap, HashSet};

use anyhow::{anyhow, bail, Context, Result};
use rand::Rng;
use tokio::time::{interval, Duration, Instant};
use tracing::{error, info, warn};
use uuid::{Uuid, Version};

use crate::combat::CombatSystem;
use crate::config::GameConfig;
use crate::content::{
    AttackType, CollectionMode, ContentPack, EntityTypeDef, MinimumDistanceDef, RadiationShieldingDef,
    RepairDef, TechnologyRequirement,
};
use crate::delta::compute_delta;
use crate::engine::intent::{format_uuid, IntentManager, IntentMetadata};
use crate::io::redis::{
    CollectorUiState, CombatEffectUiState, ConstructionProgressUpdate, GameplayBuildRejectionDetail,
    GameplayBuildResourceShortfall, GameplayCollectionRejectionDetail, GameplayEntityRef, GameplayEvent,
    GameplayEventKind, GameplayIntentRejection, IntentPoint, RedisClient,
};
use crate::io::telemetry::{summarize_tick_durations, Telemetry};
use crate::io::host_metrics::HostSampler;
use crate::npc_scripting::{NpcCommands, RaiderScript};
use crate::pb::{self, intent_envelope};
use crate::physics::integrate;
use crate::spatial::SpatialIndex;
use crate::spawn_config::{is_player_owner, SpawnConfig, RAIDERS_OWNER, UNIVERSE_OWNER};
use prost::Message;
use state::{initial_resource_inventory, take_from_deposit, init_world, log_sample, resource_amount, resource_capacity, set_resource_amount, spawn_celestial_field, GameState};

pub const ENGINE_PROTOCOL_MAJOR: u32 = 24;
const TICK_TIMING_WINDOW_SECS: usize = 10;
const DEDUPE_TTL_SECS: usize = 600;
const DEPOSIT_DISTANCE: f32 = 80.0;
const COLLECTOR_ACTIVITY_IDLE: &str = "idle";
const COLLECTOR_ACTIVITY_MOVING_TO_SOURCE: &str = "moving_to_source";
const COLLECTOR_ACTIVITY_GATHERING: &str = "gathering";
const COLLECTOR_ACTIVITY_MOVING_TO_DROPOFF: &str = "moving_to_dropoff";
const COLLECTOR_ACTIVITY_DELIVERING: &str = "delivering";
const COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING: &str = "proximity_collecting";
const COLLECTOR_ACTIVITY_WAITING_FOR_TURN: &str = "waiting_for_turn";

fn current_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default().as_millis() as u64
}

fn retry_delay_ticks(retry_after_ms: u64, tps: u32) -> u64 {
    (retry_after_ms
        .saturating_mul(tps as u64)
        .saturating_add(999)
        / 1000)
        .max(1)
}

/// A transient view derived from the entity inventory, never stored as a balance.
#[derive(Clone, Debug)]
struct CollectionLoad {
    resource_type: String,
    amount: f64,
}

/// Cargo is entirely available to explicit shipping and collection delivery.
fn transferable_resource(entity: &pb::Entity, _def: &EntityTypeDef, resource: &str) -> f64 {
    resource_amount(entity, resource)
}
fn collection_transferable_resource(
    entity: &pb::Entity,
    def: &EntityTypeDef,
    resource: &str,
) -> f64 {
    transferable_resource(entity, def, resource)
}
fn depot_free_capacity(entity: &pb::Entity, def: &EntityTypeDef, resource: &str) -> f64 {
    if !def.depot {
        return 0.0;
    }
    (def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64
        - resource_amount(entity, resource))
    .max(0.0)
}
fn deposit_collection_inventory(
    actor: &mut pb::Entity,
    actor_def: &EntityTypeDef,
    recipient: &mut pb::Entity,
    recipient_def: &EntityTypeDef,
    resource: &str,
) {
    let amount = collection_transferable_resource(actor, actor_def, resource)
        .min(depot_free_capacity(recipient, recipient_def, resource));
    if amount <= 0.0 {
        return;
    }
    set_resource_amount(actor, resource, resource_amount(actor, resource) - amount);
    set_resource_amount(
        recipient,
        resource,
        resource_amount(recipient, resource) + amount,
    );
}

fn collection_load<'a>(entity: &pb::Entity, def: &EntityTypeDef,
    resources: impl IntoIterator<Item = &'a str>) -> Option<CollectionLoad> {
    let collector = def.collector.as_ref()?;
    if collector.transport_rate_per_second <= 0.0 { return None; }
    resources.into_iter()
        .filter(|resource| collector.collects.iter().any(|kind| kind == resource))
        .find_map(|resource| {
            let amount = collection_transferable_resource(entity, def, resource);
            (amount > f64::EPSILON).then(|| CollectionLoad { resource_type: resource.into(), amount })
        })
}

fn collection_entity_index(entities: &[pb::Entity]) -> HashMap<u64, usize> {
    entities.iter().enumerate().map(|(index, entity)| (entity.id, index)).collect()
}

#[inline]
fn collection_entity<'a>(
    entities: &'a [pb::Entity],
    entity_id: u64,
    by_id: &HashMap<u64, usize>,
) -> Option<&'a pb::Entity> {
    by_id.get(&entity_id).and_then(|index| entities.get(*index))
}

#[inline]
fn collection_entity_mut<'a>(
    entities: &'a mut [pb::Entity],
    entity_id: u64,
    by_id: &HashMap<u64, usize>,
) -> Option<&'a mut pb::Entity> {
    by_id.get(&entity_id).and_then(|index| entities.get_mut(*index))
}

fn gather_transport_inventory(entities: &mut [pb::Entity], actor_id: u64, node_id: u64,
    def: &EntityTypeDef, resource: &str, requested: f64,
    by_id: &HashMap<u64, usize>) -> f64 {
    if actor_id == node_id { return 0.0; }
    let Some(actor) = collection_entity(entities, actor_id, by_id) else { return 0.0; };
    let current = resource_amount(actor, resource);
    let capacity = def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64;
    let requested = requested.max(0.0).min((capacity - current).max(0.0));
    let gathered = collection_entity_mut(entities, node_id, by_id)
        .map(|entity| take_from_deposit(entity, requested)).unwrap_or(0.0);
    if let Some(actor) = collection_entity_mut(entities, actor_id, by_id) {
        set_resource_amount(actor, resource, current + gathered);
    }
    gathered
}

/// Delivery moves physical cargo and retains anything that does not fit.
fn deliver_resources(actor: &mut pb::Entity, actor_def: &EntityTypeDef,
    recipient: &mut pb::Entity, recipient_def: &EntityTypeDef, resource_types: &[String]) {
    for resource in resource_types {
        let current = resource_amount(recipient, resource);
        let room = (recipient_def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64 - current).max(0.0);
        let amount = transferable_resource(actor, actor_def, resource).min(room);
        if amount <= 0.0 { continue; }
        set_resource_amount(actor, resource, resource_amount(actor, resource) - amount);
        set_resource_amount(recipient, resource, current + amount);
    }
}

/// Each resource uses its own inventory capacity; there is no separate shipment quota.
fn load_transfer_resources(actor: &mut pb::Entity, donor: &mut pb::Entity, recipient: &pb::Entity,
    actor_def: &EntityTypeDef, donor_def: &EntityTypeDef, recipient_def: &EntityTypeDef, resources: &[String]) {
    for resource in resources {
        let aboard = resource_amount(actor, resource);
        let carrier_room = (actor_def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64 - aboard).max(0.0);
        let recipient_room = (recipient_def.max_capacity.get(resource).copied().unwrap_or(0.0) as f64
            - resource_amount(recipient, resource) - transferable_resource(actor, actor_def, resource)).max(0.0);
        let amount = transferable_resource(donor, donor_def, resource).min(carrier_room).min(recipient_room);
        if amount > 0.0 {
            set_resource_amount(donor, resource, resource_amount(donor, resource) - amount);
            set_resource_amount(actor, resource, aboard + amount);
        }
    }
}

#[derive(Clone)]
struct ResourceNodeSnapshot {
    id: u64,
    x: f32,
    y: f32,
    resource_type: String,
    mode: CollectionMode,
    max_simultaneous_collectors: Option<u32>,
    min_effective_distance: f32,
    max_effective_distance: f32,
}

#[derive(Clone)]
struct DepotSnapshot {
    id: u64,
    entity_type_id: String,
    owner_player_id: String,
    x: f32,
    y: f32,
    accepts: Vec<String>,
    max_capacity: HashMap<String, f32>,
}

#[derive(Clone)]
struct CollectorSnapshot {
    id: u64,
    entity_type_id: String,
    owner_player_id: String,
    x: f32,
    y: f32,
}

fn claim_transport_slot(node: &ResourceNodeSnapshot, gathering_by_node: &mut HashMap<u64, u32>) -> bool {
    let gathering = gathering_by_node.entry(node.id).or_default();
    if node.max_simultaneous_collectors.is_some_and(|limit| *gathering >= limit) {
        return false;
    }
    *gathering += 1;
    true
}

fn collection_order_key(previous_activity: Option<&str>, waiting_since: Option<u64>, entity_id: u64) -> (u8, u64, u64) {
    let priority = if matches!(previous_activity, Some(COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING | COLLECTOR_ACTIVITY_GATHERING)) {
        0
    } else if waiting_since.is_some() {
        1
    } else {
        2
    };
    (priority, waiting_since.unwrap_or(u64::MAX), entity_id)
}

fn repair_tick(repair: &RepairDef, dt: f32, missing_health: f32) -> (f32, HashMap<String, f32>) {
    let desired = repair.cost_per_min.values().sum::<f32>() * repair.efficiency * dt / 60.0;
    let restored = desired.min(missing_health);
    if desired <= 0.0 || restored <= 0.0 {
        return (0.0, HashMap::new());
    }
    let scale = restored / desired;
    let costs = repair
        .cost_per_min
        .iter()
        .map(|(resource, per_minute)| (resource.clone(), per_minute * dt / 60.0 * scale))
        .collect();
    (restored, costs)
}

/// Exactly one depot (with its linked storage when a hub), or remote carrier cargo.
fn resource_donor_ids(
    entities: &[pb::Entity],
    content: Option<&ContentPack>,
    actor_id: u64,
    player_id: &str,
) -> Vec<u64> {
    content
        .and_then(|c| logistics::funding_source(entities, c, actor_id, player_id))
        .into_iter()
        .collect()
}
fn pay_resources_from_donors(
    entities: &mut [pb::Entity],
    content: Option<&ContentPack>,
    donor_ids: &[u64],
    costs: &HashMap<String, f32>,
) -> bool {
    if donor_ids.len() > 1 { return false; }
    let Some(content) = content else { return false; };
    logistics::pay(entities, content, donor_ids.first().copied(), costs)
}

#[cfg(test)]
mod repair_tests {
    use super::*;

    #[test]
    fn repair_borrows_from_in_range_friendly_habitat_and_is_atomic() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = ContentPack::load(&root.join("packages/content/entities.yaml")).unwrap();
        let repair = content.get("worker").unwrap().repair.as_ref().unwrap();
        let make_entity = |id, kind: &str, owner: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: owner.into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut entities = vec![make_entity(2, "worker", "me", 0.0), make_entity(1, "habitat", "me", 114.0)];
        set_resource_amount(&mut entities[0], "energy", 50.0);
        set_resource_amount(&mut entities[1], "energy", 5.0);
        set_resource_amount(&mut entities[1], "minerals", 5.0);
        let (health, costs) = repair_tick(repair, 1.0, 323.0);
        let donors = resource_donor_ids(&entities, Some(&content), 2, "me");
        assert_eq!(donors, vec![1]);
        assert!(pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
        assert_eq!(health, 1.0);
        assert_eq!(resource_amount(&entities[1], "energy"), 4.0);
        assert_eq!(resource_amount(&entities[1], "minerals"), 4.0);
        assert_eq!(resource_amount(&entities[0], "energy"), 50.0);
        assert_eq!(resource_amount(&entities[0], "minerals"), 0.0);

        entities[1].pos.as_mut().unwrap().x = 4001.0;
        let donors = resource_donor_ids(&entities, Some(&content), 2, "me");
        assert_eq!(donors, vec![2]);
        let before = entities.clone();
        assert!(!pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
        assert_eq!(entities, before);
        entities[1].pos.as_mut().unwrap().x = 114.0;
        entities[1].owner_player_id = "other".into();
        assert_eq!(resource_donor_ids(&entities, Some(&content), 2, "me"), vec![2]);
        entities[1].owner_player_id = "me".into();
        set_resource_amount(&mut entities[1], "minerals", 0.0);
        let donors = resource_donor_ids(&entities, Some(&content), 2, "me");
        let before = entities.clone();
        assert!(!pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
        assert_eq!(entities, before);
    }

    #[test]
    fn efficiency_converts_each_resource_unit_to_health() {
        let repair = RepairDef {
            range: 150.0,
            cost_per_min: HashMap::from([
                ("energy".to_string(), 60.0),
                ("minerals".to_string(), 60.0),
            ]),
            efficiency: 1.0,
        };
        let (health, costs) = repair_tick(&repair, 1.0, 100.0);
        assert_eq!(health, 2.0);
        assert_eq!(costs["energy"], 1.0);
        assert_eq!(costs["minerals"], 1.0);
        let (health, costs) = repair_tick(&repair, 1.0, 0.5);
        assert_eq!(health, 0.5);
        assert_eq!(costs["energy"], 0.25);
        assert_eq!(costs["minerals"], 0.25);
    }
}

#[cfg(test)]
mod action_resource_tests {
    use super::*;

    #[test]
    fn regenerated_planet_inventory_funds_nearby_actions_but_not_remote_consumers() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let planet = content.get("planet_blue_inhabitated").unwrap();
        let make_entity = |id, kind: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut entities = vec![
            make_entity(1, "planet_blue_inhabitated", 0.0),
            make_entity(2, "scout", planet.depot_range),
        ];
        set_resource_amount(&mut entities[0], "food", 10.0);
        let costs = HashMap::from([("food".into(), 11.0)]);
        let source = logistics::funding_source(&entities, &content, 2, "me");
        assert_eq!(source, Some(1));
        assert!(!logistics::pay(&mut entities, &content, source, &costs));
        state::regenerate_inventory(&mut entities, &content, 1_000_000_000.0);
        let grown = resource_amount(&entities[0], "food");
        assert!(grown > 11.0);
        assert!(logistics::pay(&mut entities, &content, source, &costs));
        assert_eq!(resource_amount(&entities[0], "food"), grown - 11.0);
        assert_eq!(resource_amount(&entities[1], "food"), 0.0);
        entities[1].pos.as_mut().unwrap().x = planet.depot_range + 1.0;
        let source = logistics::funding_source(&entities, &content, 2, "me");
        assert!(source.is_none());
        let before = entities.clone();
        assert!(!logistics::pay(&mut entities, &content, source, &costs));
        assert_eq!(entities, before);
    }

    #[test]
    fn inhabited_planet_can_pay_upfront_for_worker_and_scout_construction() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let planet = content.get("planet_blue_inhabitated").unwrap();
        for blueprint in ["worker", "scout"] {
            assert!(planet.builds.iter().any(|option| option.entity_type_id == blueprint));
            let costs = &content.get(blueprint).unwrap().build_cost;
            let mut entities = vec![pb::Entity {
                id: 1, entity_type_id: "planet_blue_inhabitated".into(),
                owner_player_id: "me".into(), health: planet.health,
                pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default()
            }];
            for resource in costs.keys() {
                set_resource_amount(&mut entities[0], resource, planet.max_capacity[resource] as f64);
            }
            let before = entities[0].clone();
            let source = logistics::funding_source(&entities, &content, 1, "me");
            assert_eq!(source, Some(1));
            assert_eq!(logistics::charge_construction(
                &mut entities, &content, source, 1, costs, blueprint.as_bytes(), 0.5,
            ), Some(true));
            for (resource, amount) in costs {
                assert_eq!(resource_amount(&entities[0], resource),
                    resource_amount(&before, resource) - *amount as f64);
            }
            let paid = entities[0].resources.clone();
            assert_eq!(logistics::charge_construction(
                &mut entities, &content, source, 1, costs, blueprint.as_bytes(), 1.0,
            ), Some(false));
            assert_eq!(entities[0].resources, paid);
        }
    }

    #[test]
    fn upgrades_and_research_spend_local_inventories_atomically() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let content = ContentPack::load(&root.join("packages/content/entities.yaml")).unwrap();
        let make_entity = |id, kind: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        for actor_type in ["collector_solar", "science_vessel"] {
            let mut entities = vec![make_entity(2, actor_type, 0.0), make_entity(1, "habitat", 300.0)];
            set_resource_amount(&mut entities[0], "energy", 50.0);
            set_resource_amount(&mut entities[1], "energy", 1000.0);
            set_resource_amount(&mut entities[1], "minerals", 1000.0);
            let costs = HashMap::from([("energy".into(), 1.5), ("minerals".into(), 2.5)]);
            let donors = resource_donor_ids(&entities, Some(&content), 2, "me");
            assert!(pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
            assert_eq!(resource_amount(&entities[1], "energy"), 998.5);
            assert_eq!(resource_amount(&entities[1], "minerals"), 997.5);
            assert_eq!(resource_amount(&entities[0], "energy"), 50.0);

            set_resource_amount(&mut entities[1], "minerals", 0.0);
            let before = entities.clone();
            assert!(!pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
            assert_eq!(entities, before);

            entities[1].pos.as_mut().unwrap().x = 4001.0;
            let donors = resource_donor_ids(&entities, Some(&content), 2, "me");
            assert!(donors.is_empty());
            assert!(!pay_resources_from_donors(&mut entities, Some(&content), &donors, &costs));
        }
    }
}

#[cfg(test)]
mod wireless_collection_tests {
    use super::*;

    fn setup(x: f32) -> (ContentPack, Vec<pb::Entity>, ResourceNodeSnapshot) {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let entity = |id, kind: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), health: 100.0, owner_player_id: "me".into(),
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut entities = vec![entity(1, "collector_solar", x), entity(2, "habitat", 3000.0),
            entity(3, "star_yellow", 0.0)];
        entities[0].supply = Some(pb::DepotSupply { depot_id: 2, delivery_depot_id: 2, ..Default::default() });
        let source = content.get("star_yellow").unwrap().resource_node.as_ref().unwrap();
        let node = ResourceNodeSnapshot { id: 3, x: 0.0, y: 0.0, resource_type: "energy".into(),
            mode: CollectionMode::Proximity, max_simultaneous_collectors: None,
            min_effective_distance: source.min_effective_distance, max_effective_distance: source.max_effective_distance };
        (content, entities, node)
    }

    fn advance(content: &ContentPack, entities: &mut [pb::Entity], node: &ResourceNodeSnapshot)
        -> (&'static str, f32, Option<u64>) {
        let pos = entities[0].pos.unwrap();
        let collector = CollectorSnapshot { id: 1, entity_type_id: "collector_solar".into(),
            owner_player_id: "me".into(), x: pos.x, y: pos.y };
        let by_id = collection_entity_index(entities);
        let depots = logistics::CollectionDepots::new(entities, content);
        Engine::advance_wireless_collection(entities, content, &collector, node,
            content.get("collector_solar").unwrap(), 1.0, None, &depots, &by_id, None)
    }

    #[test]
    fn moves_toward_radiation_source_even_when_wireless_depot_is_full() {
        let (content, mut entities, node) = setup(16000.0);
        entities[1].pos.as_mut().unwrap().x = 17000.0;
        set_resource_amount(&mut entities[1], "energy", 1000.0);
        assert_eq!(advance(&content, &mut entities, &node), (COLLECTOR_ACTIVITY_MOVING_TO_SOURCE, 0.0, None));
        // The star is to the left; the receiving depot is to the right.
        assert!(entities[0].vel.unwrap().x < 0.0);
        assert_eq!(resource_amount(&entities[1], "energy"), 1000.0);
    }

    #[test]
    fn solar_cooldown_keeps_source_range_and_resumes_after_wait() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let (content, mut entities, node) = setup(10.0);
            entities[0].entity_type_id = kind.into();
            let by_id = collection_entity_index(&entities);
            let depots = logistics::CollectionDepots::new(&entities, &content);
            let mut next = 20;
            let mut active = Some(2);
            for (tick, x, expected_activity) in [
                (1, 16000.0, COLLECTOR_ACTIVITY_MOVING_TO_SOURCE),
                (2, 10.0, "waiting_for_depot_capacity"),
                (19, 10.0, "waiting_for_depot_capacity"),
                (20, 10.0, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
            ] {
                entities[0].pos.as_mut().unwrap().x = x;
                set_resource_amount(&mut entities[1], "energy", if tick < 20 { 600.0 } else { 0.0 });
                let collector = CollectorSnapshot { id: 1, entity_type_id: kind.into(),
                    owner_player_id: "me".into(), x, y: 0.0 };
                let (activity, rate, recipient) = Engine::advance_wireless_collection(
                    &mut entities, &content, &collector, &node, content.get(kind).unwrap(),
                    0.05, active, &depots, &by_id, Some((&mut next, tick, 20)));
                assert_eq!(activity, expected_activity);
                if tick < 20 { assert_eq!(rate, 0.0); }
                else { assert!(rate > 0.0); }
                active = recipient;
            }
        }
    }

    #[test]
    fn transmits_wirelessly_from_source_band_without_travel_or_cargo() {
        let (content, mut entities, node) = setup(10.0);
        let pos = entities[0].pos;
        let (activity, rate, recipient) = advance(&content, &mut entities, &node);
        assert_eq!(activity, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING);
        assert_eq!(rate, 3.0);
        assert_eq!(recipient, Some(2));
        assert_eq!(resource_amount(&entities[1], "energy"), 3.0);
        assert_eq!(resource_amount(&entities[0], "energy"), 0.0);
        assert_eq!(entities[0].pos, pos);
        assert_eq!(entities[0].vel.unwrap(), pb::Vec2 { x: 0.0, y: 0.0 });
    }

    #[test]
    fn full_or_unavailable_wireless_destination_waits_at_source_then_resumes() {
        let (content, mut entities, node) = setup(10.0);
        entities.push(pb::Entity { id: 4, entity_type_id: "habitat".into(), health: 100.0,
            owner_player_id: "me".into(), pos: Some(pb::Vec2 { x: 2000.0, y: 0.0 }), ..Default::default() });
        set_resource_amount(&mut entities[1], "energy", 600.0);
        assert_eq!(advance(&content, &mut entities, &node), (COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING, 3.0, Some(4)));
        assert_eq!(resource_amount(&entities[3], "energy"), 3.0);
        assert_eq!(entities[0].vel.unwrap(), pb::Vec2 { x: 0.0, y: 0.0 });
        set_resource_amount(&mut entities[3], "energy", 600.0);
        assert_eq!(advance(&content, &mut entities, &node), ("waiting_for_depot_capacity", 0.0, Some(2)));
        entities[1].pos.as_mut().unwrap().x = 5000.0;
        entities[3].pos.as_mut().unwrap().x = 5000.0;
        assert_eq!(advance(&content, &mut entities, &node), ("waiting_for_depot", 0.0, None));
        assert_eq!(entities[0].vel.unwrap(), pb::Vec2 { x: 0.0, y: 0.0 });
        entities[1].pos.as_mut().unwrap().x = 3000.0;
        set_resource_amount(&mut entities[1], "energy", 590.0);
        assert_eq!(advance(&content, &mut entities, &node), (COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING, 3.0, Some(2)));
        assert_eq!(resource_amount(&entities[1], "energy"), 593.0);
    }

    #[test]
    fn wireless_fallback_is_retained_across_ticks_and_capacity_waits() {
        let (content, mut entities, node) = setup(10.0);
        entities.push(pb::Entity { id: 4, entity_type_id: "habitat".into(), health: 100.0,
            owner_player_id: "me".into(), pos: Some(pb::Vec2 { x: 2000.0, y: 0.0 }), ..Default::default() });
        let by_id = collection_entity_index(&entities);
        let depots = logistics::CollectionDepots::new(&entities, &content);
        let collector = CollectorSnapshot { id: 1, entity_type_id: "collector_solar".into(),
            owner_player_id: "me".into(), x: 10.0, y: 0.0 };
        let mut active = None;
        for (preferred_stock, fallback_stock, expected, activity) in [
            (600.0, 0.0, 4, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
            (0.0, 3.0, 4, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
            (600.0, 600.0, 4, "waiting_for_depot_capacity"),
            (590.0, 600.0, 2, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
        ] {
            set_resource_amount(&mut entities[1], "energy", preferred_stock);
            set_resource_amount(&mut entities[3], "energy", fallback_stock);
            let result = Engine::advance_wireless_collection(&mut entities, &content, &collector,
                &node, content.get("collector_solar").unwrap(), 1.0, active, &depots, &by_id, None);
            assert_eq!(result.0, activity);
            assert_eq!(result.2, Some(expected));
            active = result.2;
        }
    }

    #[test]
    fn proximity_falloff_credits_scaled_energy_and_stops_at_source_boundaries() {
        for kind in ["collector_solar", "habitat", "planet_blue_inhabitated"] {
            let (content, _, node) = setup(0.0);
            let min = node.min_effective_distance;
            let max = node.max_effective_distance;
            for (distance, strength, activity) in [
                (min - 1.0, 0.0, COLLECTOR_ACTIVITY_MOVING_TO_SOURCE),
                (min, 1.0, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
                ((min + max) / 2.0, 0.5, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING),
                (max, 0.0, COLLECTOR_ACTIVITY_IDLE),
                (max + 1.0, 0.0, COLLECTOR_ACTIVITY_MOVING_TO_SOURCE),
            ] {
                let (_, mut entities, _) = setup(distance);
                entities[0].entity_type_id = kind.into();
                entities[0].supply.as_mut().unwrap().delivery_depot_id = 0;
                entities[1].pos.as_mut().unwrap().x = distance + 100.0;
                let collector = CollectorSnapshot {
                    id: 1, entity_type_id: kind.into(), owner_player_id: "me".into(),
                    x: distance, y: 0.0,
                };
                let def = content.get(kind).unwrap();
                let expected = def.collector.as_ref().unwrap().proximity_rate_per_second * strength;
                let by_id = collection_entity_index(&entities);
                let depots = logistics::CollectionDepots::new(&entities, &content);
                let (actual_activity, rate, recipient) = Engine::advance_wireless_collection(
                    &mut entities, &content, &collector, &node, def, 2.0, None, &depots, &by_id, None);
                assert_eq!(actual_activity, activity, "{kind} at {distance}");
                assert!((rate - expected).abs() < 1e-6, "{kind} at {distance}: {rate}");
                let target = if def.depot { 1 } else { 2 };
                let total = resource_amount(&entities[0], "energy") + resource_amount(&entities[1], "energy");
                assert!((total - expected as f64 * 2.0).abs() < 1e-6);
                if strength > 0.0 {
                    assert_eq!(recipient, Some(target));
                } else {
                    assert_eq!(recipient, None);
                }
                assert_eq!(entities[0].pos.unwrap().x, distance);
                if def.speed == 0.0 {
                    assert_eq!(entities[0].vel.unwrap(), pb::Vec2 { x: 0.0, y: 0.0 });
                }
            }
        }
    }

    #[test]
    fn zero_width_proximity_band_has_no_production() {
        let (content, mut entities, mut node) = setup(10.0);
        node.max_effective_distance = node.min_effective_distance;
        assert_eq!(advance(&content, &mut entities, &node), (COLLECTOR_ACTIVITY_IDLE, 0.0, None));
        assert_eq!(resource_amount(&entities[1], "energy"), 0.0);
    }
}

#[cfg(test)]
mod collection_distance_tests {
    use super::*;

    #[test]
    fn proximity_collection_requires_distance_from_listed_same_owner_types() {
        let collector = CollectorSnapshot {
            id: 1,
            entity_type_id: "collector_solar".to_string(),
            owner_player_id: "p1".to_string(),
            x: 0.0,
            y: 0.0,
        };
        let rule = MinimumDistanceDef {
            value: 250.0,
            entity_types: vec!["collector_solar".to_string()],
            retry_after_ms: 1000,
        };
        let entity = |id, entity_type_id: &str, owner_player_id: &str, x| pb::Entity {
            id,
            entity_type_id: entity_type_id.to_string(),
            owner_player_id: owner_player_id.to_string(),
            pos: Some(pb::Vec2 { x, y: 0.0 }),
            ..Default::default()
        };

        let violation = Engine::minimum_distance_violation(
            &collector,
            &[entity(2, "collector_solar", "p1", 249.0)],
            &rule,
            &HashSet::from([2]),
        )
        .expect("nearby same-owner collector should block collection");
        assert_eq!(violation.blocking_entity_id, 2);
        assert_eq!(violation.required_distance, 250.0);
        assert_eq!(violation.actual_distance, 249.0);
        assert!(Engine::minimum_distance_violation(
            &collector,
            &[
                entity(2, "collector_solar", "p2", 1.0),
                entity(3, "worker", "p1", 1.0),
                entity(4, "collector_solar", "p1", 250.0),
            ],
            &rule,
            &HashSet::from([2, 3, 4]),
        )
        .is_none());
        assert!(Engine::minimum_distance_violation(
            &collector,
            &[entity(2, "collector_solar", "p1", 10.0)],
            &rule,
            &HashSet::new(),
        )
        .is_none());
    }

    #[test]
    fn retry_delay_rounds_up_to_a_tick() {
        assert_eq!(retry_delay_ticks(1000, 60), 60);
        assert_eq!(retry_delay_ticks(1001, 60), 61);
        assert_eq!(retry_delay_ticks(1, 60), 1);
    }
}

#[cfg(test)]
mod transport_capacity_tests {
    use super::*;

    #[test]
    fn collection_uses_nearest_depot_and_never_a_factory() {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let collector = CollectorSnapshot {
            id: 1,
            entity_type_id: "worker".into(),
            owner_player_id: "me".into(),
            x: 0.0,
            y: 0.0,
        };
        let refinery = |id, kind: &str, x| DepotSnapshot {
            id,
            entity_type_id: kind.into(),
            owner_player_id: "me".into(),
            x,
            y: 0.0,
            accepts: vec!["minerals".into()],
            max_capacity: HashMap::from([("minerals".into(), 100.0)]),
        };
        let refineries = [
            refinery(2, "factory", 1.0),
            refinery(3, "habitat", 100.0),
            refinery(4, "processor", 200.0),
        ];
        let mut entities: Vec<_> = refineries
            .iter()
            .map(|r| pb::Entity {
                id: r.id,
                health: 100.0,
                ..Default::default()
            })
            .collect();
        entities.push(pb::Entity { id: 1, supply: Some(pb::DepotSupply { delivery_depot_id: 4, ..Default::default() }), ..Default::default() });
        assert_eq!(Engine::pick_collection_depot(&collector, &refineries, &entities,
            &collection_entity_index(&entities), "minerals", &content).map(|r| r.id), Some(4));
        set_resource_amount(&mut entities[2], "minerals", 100.0);
        assert!(Engine::pick_collection_depot(&collector, &refineries, &entities,
            &collection_entity_index(&entities), "minerals", &content).is_none());
        entities[2].health = 0.0;
        assert!(Engine::pick_collection_depot(&collector, &refineries, &entities,
            &collection_entity_index(&entities), "minerals", &content).is_none());
        entities[2].health = 100.0;
        set_resource_amount(&mut entities[2], "minerals", 0.0);
        entities[3].supply.as_mut().unwrap().delivery_depot_id = 0;
        let pick = |entities: &[pb::Entity]| {
            Engine::pick_collection_depot(
                &collector,
                &refineries,
                entities,
                &collection_entity_index(entities),
                "minerals",
                &content,
            )
            .map(|r| r.id)
        };
        assert_eq!(pick(&entities), Some(3));
        set_resource_amount(&mut entities[1], "minerals", 100.0);
        assert_eq!(pick(&entities), Some(4));
        set_resource_amount(&mut entities[2], "minerals", 100.0);
        assert_eq!(pick(&entities), None);
        set_resource_amount(&mut entities[1], "minerals", 99.0);
        assert_eq!(pick(&entities), Some(3));
        entities[1].health = 0.0;
        assert_eq!(pick(&entities), None);
    }

    #[test]
    fn collection_delivery_fills_capacity_and_retains_excess_without_reserves() {
        let mut content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        content.entity_types.get_mut("habitat").unwrap().max_capacity.insert("minerals".into(), 1000.0);
        let mut depot = pb::Entity::default();
        let mut worker = pb::Entity::default();
        set_resource_amount(&mut depot, "minerals", 990.0);
        set_resource_amount(&mut worker, "minerals", 50.0);
        deposit_collection_inventory(
            &mut worker,
            content.get("worker").unwrap(),
            &mut depot,
            content.get("habitat").unwrap(),
            "minerals",
        );
        assert_eq!(resource_amount(&depot, "minerals"), 1000.0);
        assert_eq!(resource_amount(&worker, "minerals"), 40.0);
        deposit_collection_inventory(
            &mut worker,
            content.get("worker").unwrap(),
            &mut depot,
            content.get("habitat").unwrap(),
            "minerals",
        );
        assert_eq!(resource_amount(&worker, "minerals"), 40.0);
    }

    #[test]
    fn depleted_planet_preserves_last_food_load_for_delivery() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let worker_def = content.get("worker").unwrap();
        let mut entities = vec![
            pb::Entity { id: 1, entity_type_id: "worker".into(), health: 100.0, ..Default::default() },
            pb::Entity { id: 2, entity_type_id: "planet_blue".into(), health: 100.0,
                resource_deposit: Some(pb::ResourceDeposit { amount: 2000.0, remaining: 3.0 }),
                ..Default::default() },
        ];
        let index = collection_entity_index(&entities);
        assert_eq!(gather_transport_inventory(&mut entities, 1, 2, worker_def, "food", 8.0, &index), 3.0);
        let config = SpawnConfig::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("config/spawn.yaml")).unwrap();
        assert_eq!(state::transform_depleted_resource_nodes(&mut entities, &content, Some(&config)), vec![2]);
        assert_eq!(entities[1].entity_type_id, "dead_planet_blue");
        assert_eq!(resource_amount(&entities[0], "food"), 3.0);
        assert_eq!(resource_amount(&entities[0], "minerals"), 0.0);
        let mut depot = pb::Entity::default();
        deposit_collection_inventory(&mut entities[0], worker_def, &mut depot,
            content.get("habitat").unwrap(), "food");
        assert_eq!(resource_amount(&depot, "food"), 3.0);
        assert_eq!(resource_amount(&entities[0], "food"), 0.0);
        assert_eq!(entities[1].resource_deposit.unwrap().remaining, 1000.0);
    }

    #[test]
    fn content_configures_transport_node_capacity() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml");
        let content = ContentPack::load(&path).unwrap();
        for entity_type in ["minerals", "planet_blue"] {
            assert_eq!(content.get(entity_type).unwrap().resource_node.as_ref().unwrap().max_simultaneous_collectors, Some(1));
        }
    }

    #[test]
    fn capacity_is_per_resource_entity() {
        let node = ResourceNodeSnapshot {
            id: 10,
            x: 0.0,
            y: 0.0,
            resource_type: "minerals".into(),
            mode: CollectionMode::Transport,
            max_simultaneous_collectors: Some(1),
            min_effective_distance: 20.0,
            max_effective_distance: 50.0,
        };
        let mut gathering = HashMap::new();
        assert!(claim_transport_slot(&node, &mut gathering));
        assert!(!claim_transport_slot(&node, &mut gathering));
        assert!(claim_transport_slot(&ResourceNodeSnapshot { id: 11, ..node.clone() }, &mut gathering));
        gathering.clear(); // A full worker has started its delivery trip.
        assert!(claim_transport_slot(&node, &mut gathering));
    }

    #[test]
    fn incumbent_then_longest_waiting_then_new_arrival() {
        let mut workers = [
            (1, None, None),
            (7, Some("waiting_for_turn"), Some(3)),
            (9, Some("gathering"), None),
            (2, Some("waiting_for_turn"), Some(5)),
            (4, Some("waiting_for_turn"), Some(3)),
        ];
        workers.sort_by_key(|(id, activity, since)| collection_order_key(*activity, *since, *id));
        assert_eq!(workers.map(|(id, _, _)| id), [9, 4, 7, 2, 1]);
    }

    #[test]
    fn undiscovered_sources_are_ineligible_even_when_nearest_or_previously_bound() {
        let collector = CollectorSnapshot { id: 1, entity_type_id: "worker".into(), owner_player_id: "alice".into(), x: 0.0, y: 0.0 };
        let node = ResourceNodeSnapshot { id: 10, x: 100.0, y: 0.0, resource_type: "minerals".into(), mode: CollectionMode::Transport,
            max_simultaneous_collectors: Some(1), min_effective_distance: 20.0, max_effective_distance: 50.0 };
        let world = [node.clone(), ResourceNodeSnapshot { id: 11, x: 10.0, ..node }];
        let collects = vec!["minerals".into()];
        let capacities = HashMap::from([("minerals".into(), 50.0)]);
        let (known, indexes) = discovered_resource_nodes(&world, &[10].into());
        assert_eq!(Engine::pick_transport_node(&collector, &known, Some(11), &indexes, None, "minerals", false, &collects, &capacities).unwrap().id, 10);
        assert_eq!(Engine::pick_transport_node(&collector, &known, None, &indexes, None, "", true, &collects, &capacities).unwrap().id, 10);
        let (empty, indexes) = discovered_resource_nodes(&world, &Default::default());
        assert!(Engine::pick_transport_node(&collector, &empty, Some(11), &indexes, None, "minerals", false, &collects, &capacities).is_none());
        let proximity: Vec<_> = world.iter().cloned().map(|node| ResourceNodeSnapshot { mode: CollectionMode::Proximity, ..node }).collect();
        let (known, _) = discovered_resource_nodes(&proximity, &[10].into());
        assert_eq!(Engine::pick_best_node(&collector, &known, CollectionMode::Proximity, &collects).unwrap().id, 10);
    }

    #[test]
    fn collector_stays_bound_to_its_node_across_trips() {
        let collector = CollectorSnapshot {
            id: 1,
            entity_type_id: "worker".into(),
            owner_player_id: "p1".into(),
            x: 0.0,
            y: 0.0,
        };
        let far = ResourceNodeSnapshot {
            id: 10,
            x: 100.0,
            y: 0.0,
            resource_type: "minerals".into(),
            mode: CollectionMode::Transport,
            max_simultaneous_collectors: Some(1),
            min_effective_distance: 20.0,
            max_effective_distance: 50.0,
        };
        let nodes = [far.clone(), ResourceNodeSnapshot { id: 11, x: 10.0, ..far }];
        let collects = vec!["minerals".to_string()];
        let capacities = HashMap::from([("minerals".into(), 50.0)]);
        let node_by_id = nodes.iter().enumerate().map(|(index, node)| (node.id, index)).collect();
        assert_eq!(Engine::pick_transport_node(&collector, &nodes, Some(10), &node_by_id, None, "minerals", false, &collects, &capacities).unwrap().id, 10);
        assert_eq!(Engine::pick_transport_node(&collector, &nodes, Some(99), &node_by_id, None, "minerals", false, &collects, &capacities).unwrap().id, 11);
    }
}

#[derive(Clone)]
struct RadiationSourceSnapshot {
    entity_id: u64,
    x: f32,
    y: f32,
    radiation_type: String,
    min_effective_distance: f32,
    max_effective_distance: f32,
    full_damage_distance: f32,
    damage_per_second: f32,
}

fn record_tick_phase(
    samples: Option<&mut HashMap<bool, HashMap<&'static str, Vec<Duration>>>>,
    raider_ai_spatial_index_enabled: bool,
    phase: &'static str,
    started: &mut Option<Instant>,
) {
    if let (Some(samples), Some(phase_started)) = (samples, started.as_mut()) {
        samples
            .entry(raider_ai_spatial_index_enabled)
            .or_default()
            .entry(phase)
            .or_default()
            .push(phase_started.elapsed());
        *phase_started = Instant::now();
    }
}

fn record_tick_phase_duration(
    samples: Option<&mut HashMap<bool, HashMap<&'static str, Vec<Duration>>>>,
    raider_ai_spatial_index_enabled: bool,
    phase: &'static str,
    duration: Duration,
) {
    if let Some(samples) = samples {
        samples
            .entry(raider_ai_spatial_index_enabled)
            .or_default()
            .entry(phase)
            .or_default()
            .push(duration);
    }
}

fn record_tick_subphase(
    samples: Option<&mut HashMap<bool, HashMap<&'static str, Vec<Duration>>>>,
    raider_ai_spatial_index_enabled: bool,
    phase: &'static str,
    started: Option<Instant>,
) {
    if let Some(started) = started {
        record_tick_phase_duration(
            samples,
            raider_ai_spatial_index_enabled,
            phase,
            started.elapsed(),
        );
    }
}

fn count_percentiles(samples: &mut [usize]) -> (f64, f64) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    samples.sort_unstable();
    let percentile =
        |percent: usize| samples[((samples.len() * percent + 99) / 100).saturating_sub(1)] as f64;
    (percentile(50), percentile(95))
}

fn ensure_uuid_v7(bytes: &[u8], field: &str) -> Result<()> {
    if bytes.len() != 16 {
        bail!("{field} must be 16 bytes (UUIDv7)");
    }

    let uuid = Uuid::from_slice(bytes)
        .with_context(|| format!("{field} must contain valid UUID bytes"))?;

    if uuid.get_version() != Some(Version::SortRand) {
        let version = uuid
            .get_version()
            .map(|v| format!("{:?}", v))
            .unwrap_or_else(|| "unknown".to_string());
        bail!("{field} must be a UUIDv7 (found version {version})");
    }

    Ok(())
}

#[cfg(test)]
mod uuid_tests {
    use super::*;

    #[test]
    fn ensure_uuid_v7_accepts_valid_uuid() {
        let uuid = Uuid::now_v7();
        ensure_uuid_v7(uuid.as_bytes(), "test-field").expect("valid UUIDv7 should pass");
    }

    #[test]
    fn ensure_uuid_v7_rejects_wrong_length() {
        let err =
            ensure_uuid_v7(&[0u8; 15], "test-field").expect_err("length mismatch should fail");
        assert!(err.to_string().contains("16 bytes"));
    }

    #[test]
    fn ensure_uuid_v7_rejects_wrong_version() {
        let uuid_nil = Uuid::nil();
        let err = ensure_uuid_v7(uuid_nil.as_bytes(), "test-field")
            .expect_err("wrong version should fail");
        assert!(err.to_string().contains("UUIDv7"));
    }
}

#[cfg(test)]
mod radiation_tests {
    use super::*;
    use crate::content::{RadiationShieldingDef, RadiationSourceDef, VisualDef};

    fn make_content() -> ContentPack {
        let mut entity_types = HashMap::new();
        entity_types.insert(
            "star_yellow".to_string(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: Default::default(),
                speed: 0.0,
                stop_radius: 1.0,
                mass: 500.0,
                health: 100.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: vec![RadiationSourceDef {
                    radiation_type: "stellar_heat".to_string(),
                    min_effective_distance_border_color: None,
                    min_effective_distance_fill_color: None,
                    full_damage_distance_border_color: None,
                    full_damage_distance_fill_color: None,
                    max_effective_distance_border_color: None,
                    max_effective_distance_fill_color: None,
                    min_effective_distance: 0.0,
                    max_effective_distance: 180.0,
                    full_damage_distance: 80.0,
                    damage_per_second: 24.0,
                }],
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

        let mut collector_shielding = HashMap::new();
        collector_shielding.insert(
            "stellar_heat".to_string(),
            RadiationShieldingDef {
                distance_offset: 90.0,
                damage_multiplier: 0.35,
            },
        );
        entity_types.insert(
            "collector_solar".to_string(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: Default::default(),
                speed: 20.0,
                stop_radius: 1.0,
                mass: 500.0,
                health: 100.0,
                hull_radius: 0.0,
                combat: None,
                combat_targetable: false,
                collector: None,
                repair: None,
                resource_node: None,
                refinery: None,
                radiation_sources: Vec::new(),
                radiation_shielding: collector_shielding,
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
        entity_types.insert(
            "worker".to_string(),
            EntityTypeDef {
                initial_resources: HashMap::new(),
                inventory_regeneration: HashMap::new(),
                max_capacity: HashMap::new(),
                resource_reserves: HashMap::new(),
                depot: false,
                depot_range: 0.0,
                shareable_with_hub: Vec::new(),
                resource_sharing: None,
                fog_memory: Default::default(),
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

        ContentPack {
            entity_types,
            resource_types: HashMap::new(),
            technologies: HashMap::new(),
            content_hash: "test".to_string(),
        }
    }

    #[test]
    fn shielding_creates_safe_collection_band_but_not_safe_core() {
        let content = make_content();
        let star = pb::Entity {
            supply: None,
            projectile: None,
            resource_deposit: None,
            resources: None,
            id: 1,
            entity_type_id: "star_yellow".to_string(),
            pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
            vel: None,
            force: None,
            owner_player_id: UNIVERSE_OWNER.to_string(),
            health: 100.0,
        };
        let collector_safe = pb::Entity {
            supply: None,
            projectile: None,
            resource_deposit: None,
            resources: None,
            id: 2,
            entity_type_id: "collector_solar".to_string(),
            pos: Some(pb::Vec2 { x: 120.0, y: 0.0 }),
            vel: None,
            force: None,
            owner_player_id: "p1".to_string(),
            health: 100.0,
        };
        let collector_too_close = pb::Entity {
            supply: None,
            projectile: None,
            resource_deposit: None,
            resources: None,
            id: 3,
            entity_type_id: "collector_solar".to_string(),
            pos: Some(pb::Vec2 { x: 20.0, y: 0.0 }),
            vel: None,
            force: None,
            owner_player_id: "p1".to_string(),
            health: 100.0,
        };
        let worker_same_distance = pb::Entity {
            supply: None,
            projectile: None,
            resource_deposit: None,
            resources: None,
            id: 4,
            entity_type_id: "worker".to_string(),
            pos: Some(pb::Vec2 { x: 120.0, y: 0.0 }),
            vel: None,
            force: None,
            owner_player_id: "p1".to_string(),
            health: 100.0,
        };
        let state = GameState { discovered_entities: Default::default(), generation: Default::default(),
            tick: 0,
            entities: vec![
                star,
                collector_safe,
                collector_too_close,
                worker_same_distance,
            ],
            technologies: HashMap::new(),
        };

        let damage = Engine::compute_radiation_damage(&state, &content);
        assert_eq!(damage.get(&2).copied().unwrap_or(0.0), 0.0);
        assert!(damage.get(&3).copied().unwrap_or(0.0) > 0.0);
        assert!(damage.get(&4).copied().unwrap_or(0.0) > 0.0);
    }

    #[test]
    fn overlapping_sources_stack_damage() {
        let content = make_content();
        let state = GameState { discovered_entities: Default::default(), generation: Default::default(),
            tick: 0,
            entities: vec![
                pb::Entity {
                    supply: None,
                    projectile: None,
                    resource_deposit: None,
                    resources: None,
                    id: 1,
                    entity_type_id: "star_yellow".to_string(),
                    pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                    vel: None,
                    force: None,
                    owner_player_id: UNIVERSE_OWNER.to_string(),
                    health: 100.0,
                },
                pb::Entity {
                    supply: None,
                    projectile: None,
                    resource_deposit: None,
                    resources: None,
                    id: 2,
                    entity_type_id: "star_yellow".to_string(),
                    pos: Some(pb::Vec2 { x: 60.0, y: 0.0 }),
                    vel: None,
                    force: None,
                    owner_player_id: UNIVERSE_OWNER.to_string(),
                    health: 100.0,
                },
                pb::Entity {
                    supply: None,
                    projectile: None,
                    resource_deposit: None,
                    resources: None,
                    id: 3,
                    entity_type_id: "worker".to_string(),
                    pos: Some(pb::Vec2 { x: 40.0, y: 0.0 }),
                    vel: None,
                    force: None,
                    owner_player_id: "p1".to_string(),
                    health: 100.0,
                },
            ],
            technologies: HashMap::new(),
        };

        let damage = Engine::compute_radiation_damage(&state, &content);
        let worker_damage = damage.get(&3).copied().unwrap_or(0.0);
        assert!(
            worker_damage > 24.0,
            "expected stacked damage, got {worker_damage}"
        );
    }

    #[test]
    fn radiation_grid_finds_sources_across_cell_boundaries() {
        let content = make_content();
        let state = GameState { discovered_entities: Default::default(), generation: Default::default(),
            tick: 0,
            entities: vec![
                pb::Entity {
                    id: 1,
                    entity_type_id: "star_yellow".to_string(),
                    pos: Some(pb::Vec2 { x: 950.0, y: 0.0 }),
                    health: 100.0,
                    ..Default::default()
                },
                pb::Entity {
                    id: 2,
                    entity_type_id: "worker".to_string(),
                    pos: Some(pb::Vec2 { x: 1_050.0, y: 0.0 }),
                    health: 100.0,
                    ..Default::default()
                },
            ],
            technologies: HashMap::new(),
        };

        assert!(Engine::compute_radiation_damage(&state, &content)[&2] > 0.0);
    }

    #[test]
    fn self_destruct_requires_ownership_and_publishes_removal() {
        let entity = pb::Entity { id: 42, owner_player_id: "me".into(), health: 100.0, ..Default::default() };
        let mut entities = vec![entity];
        let previous = GameState { discovered_entities: Default::default(), entities: entities.clone(), generation: Default::default(), tick: 0, technologies: HashMap::new() };
        assert_eq!(self_destruct_entity(&mut entities, "other", 42), Err(pb::LifecycleReason::NotOwned));
        assert_eq!(self_destruct_entity(&mut entities, "me", 99), Err(pb::LifecycleReason::InvalidTarget));
        assert_eq!(entities.len(), 1);
        assert_eq!(self_destruct_entity(&mut entities, "me", 42), Ok(()));
        let current = GameState { entities, ..previous.clone() };
        let delta = compute_delta(&previous, &current,
            &HashMap::new(), &HashMap::new(), &HashMap::new(), &HashMap::new(),
            0.0, 0.0, &HashMap::new(), &HashSet::new());
        assert_eq!(delta.removed_entity_ids, vec![42]);
        assert!(should_publish_delta(&delta));
        let mut entities = current.entities;
        assert_eq!(self_destruct_entity(&mut entities, "me", 42), Err(pb::LifecycleReason::InvalidTarget));
    }

    #[test]
    fn zero_health_entities_are_removed_after_radiation_resolution() {
        let mut entities = vec![
            pb::Entity {
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: None,
                id: 1,
                entity_type_id: "worker".to_string(),
                pos: None,
                vel: None,
                force: None,
                owner_player_id: "p1".to_string(),
                health: 0.0,
            },
            pb::Entity {
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: None,
                id: 2,
                entity_type_id: "worker".to_string(),
                pos: None,
                vel: None,
                force: None,
                owner_player_id: "p1".to_string(),
                health: 1.0,
            },
        ];

        assert_eq!(remove_zero_health_entities(&mut entities), vec![1]);
        assert_eq!(entities.len(), 1);
        assert_eq!(entities[0].id, 2);
    }

    #[test]
    fn removal_only_deltas_are_published() {
        let delta = pb::Delta {
            removed_entity_ids: vec![42],
            ..Default::default()
        };
        assert!(should_publish_delta(&delta));
        assert!(!should_publish_delta(&pb::Delta::default()));
    }
}

/// Load spawn config from cfg.spawn_config_path. Exits the process if path is empty or load fails.
fn load_spawn_config_or_exit(cfg: &GameConfig) -> SpawnConfig {
    if cfg.spawn_config_path.is_empty() {
        eprintln!("FATAL: SPAWN_CONFIG_PATH is not set. The engine requires a spawn config (config-based init only).");
        std::process::exit(1);
    }
    match SpawnConfig::load(std::path::Path::new(&cfg.spawn_config_path)) {
        Ok(sc) => {
            if !sc.is_valid() {
                eprintln!(
                    "FATAL: Spawn config at {} is invalid (e.g. no loadouts).",
                    cfg.spawn_config_path
                );
                std::process::exit(1);
            }
            info!(spawn_config = ?sc, "spawn config loaded");
            sc
        }
        Err(e) => {
            eprintln!(
                "FATAL: Failed to load spawn config from {}: {}",
                cfg.spawn_config_path, e
            );
            std::process::exit(1);
        }
    }
}

fn discovered_resource_nodes(
    nodes: &[ResourceNodeSnapshot], known: &std::collections::BTreeSet<u64>,
) -> (Vec<ResourceNodeSnapshot>, HashMap<u64, usize>) {
    let nodes: Vec<_> = nodes.iter().filter(|node| known.contains(&node.id)).cloned().collect();
    let indexes = nodes.iter().enumerate().map(|(i, node)| (node.id, i)).collect();
    (nodes, indexes)
}

pub struct Engine {
    cfg: GameConfig,
    content: Option<ContentPack>,
    spawn_config: SpawnConfig,
    state: GameState,
    prev_state: GameState,
    last_delta_id: Option<String>,
    redis: RedisClient,
    intents: IntentManager,
    last_intent_id: String,
    player_last_seq: HashMap<String, u64>,
    lifecycle_emitted: HashSet<(Vec<u8>, pb::LifecycleState)>,
    last_build_progress_publish_at: Instant,
    build_progress_stamps: HashMap<u64, (String, f32, u64)>,
    previous_build_progress_owners: HashSet<String>,
    telemetry: Option<Telemetry>,
    /// M6: Players that have already been given a spawn (idempotency).
    joined_players: HashSet<String>,
    /// Transport collectors stay bound to one resource entity across delivery trips.
    transport_node_by_entity: HashMap<u64, u64>,
    /// First tick spent waiting at a full resource entity; used for FIFO admission.
    transport_wait_since_tick_by_entity: HashMap<u64, u64>,
    /// Fractional per-entity upkeep accumulated between whole-unit inventory debits.
    /// Cumulative successful resource spending, published for economy diagnostics.
    resource_spend_total: HashMap<(String, String), f64>,
    resource_gain_total: HashMap<(String, String), f64>,
    /// Per-collector runtime telemetry published through authoritative snapshots and deltas.
    collector_ui_state_by_entity: HashMap<u64, CollectorUiState>,
    /// Next tick when a spacing-blocked collector may try gathering again.
    collection_retry_tick_by_entity: HashMap<u64, u64>,
    /// Runtime-only destination retry deadlines; no countdown is sent to clients.
    solar_destination_retry_tick_by_entity: HashMap<u64, u64>,
    /// Previous telemetry state used to emit sparse authoritative delta updates.
    prev_collector_ui_state_by_entity: HashMap<u64, CollectorUiState>,
    /// Per-attacker continuous combat effects, streamed for presentation.
    combat_effect_ui_state_by_entity: HashMap<u64, CombatEffectUiState>,
    prev_combat_effect_ui_state_by_entity: HashMap<u64, CombatEffectUiState>,
    /// Runtime-only cooldown tracking for autonomous combatants.
    combat: CombatSystem,
    raider_script: RaiderScript,
    scenario_runtime: scenario::ScenarioRuntime,
    loaded_scenario: Option<(scenario::Scenario, std::collections::BTreeMap<String, String>)>,
}

/// An accepted non-movement order must not inherit velocity from an idle combat return.
fn cancel_idle_return_on_order(
    combat: &mut CombatSystem, entities: &mut [pb::Entity], entity_id: u64, is_move: bool,
) {
    if combat.cancel_return(entity_id) && !is_move {
        if let Some(entity) = entities.iter_mut().find(|entity| entity.id == entity_id) {
            entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
            entity.force = Some(pb::Vec2 { x: 0.0, y: 0.0 });
        }
    }
}

#[cfg(test)]
mod idle_combat_return_tests {
    use super::*;

    #[test]
    fn build_accepted_during_return_stops_worker_before_physics() {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        ).unwrap();
        let mut state = GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            technologies: HashMap::new(),
            entities: vec![
                pb::Entity {
                    id: 1, entity_type_id: "worker".into(), owner_player_id: "me".into(),
                    pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), health: 200.0,
                    ..Default::default()
                },
                pb::Entity {
                    id: 2, entity_type_id: "worker".into(), owner_player_id: "enemy".into(),
                    pos: Some(pb::Vec2 { x: 200.0, y: 0.0 }), health: 200.0,
                    ..Default::default()
                },
            ],
        };
        let cfg = GameConfig { friction: 0.0, ..Default::default() };
        let mut combat = CombatSystem::default();
        assert_eq!(combat.tick(&mut state.entities, &content, 0, 1.0).engagements.get(&1), Some(&2));
        integrate(&cfg, &mut state, 1.0);
        let position = state.entities[0].pos.unwrap();
        assert!(position.x > 0.0);
        assert_eq!(combat.return_positions_for_snapshot()[0].position, Some(pb::Vec2 { x: 0.0, y: 0.0 }));

        state.entities.retain(|entity| entity.id == 1);
        assert!(combat.tick(&mut state.entities, &content, 1, 0.5).engagements.is_empty());
        assert!(state.entities[0].vel.unwrap().x < 0.0, "worker is returning");

        let mut intents = IntentManager::new(content.entity_types.clone(), 0.75, 90.0);
        let outcome = intents.try_activate(
            pb::Intent { kind: Some(pb::intent::Kind::Build(pb::BuildIntent {
                entity_id: 1, blueprint_id: "waypoint".into(), ..Default::default()
            })) },
            IntentMetadata {
                entity_id: 1, intent_id: vec![], client_cmd_id: vec![],
                player_id: "me".into(), protocol_version: ENGINE_PROTOCOL_MAJOR,
                server_tick: 1, policy: pb::IntentPolicy::ReplaceActive,
            },
            "worker",
        );
        assert!(outcome.started.is_some());
        cancel_idle_return_on_order(&mut combat, &mut state.entities, 1, false);
        assert!(combat.return_positions_for_snapshot().is_empty());
        assert_eq!(state.entities[0].vel.unwrap().x, 0.0);

        for tick in 1..=2 {
            let commanded = intents.active_intents().keys().copied().collect();
            combat.tick_with_player_orders(&mut state.entities, &content, tick, 1.0, &commanded);
            integrate(&cfg, &mut state, 1.0);
            assert_eq!(state.entities[0].pos, Some(position));
        }
    }
}

#[cfg(test)]
mod kinetic_engine_tests {
    use super::*;
    use crate::combat::CombatSystem;
    use crate::pb::{Entity, ProjectileState, Snapshot, Vec2};
    use prost::Message;

    fn content() -> ContentPack {
        ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        ).unwrap()
    }

    fn entity(id: u64, kind: &str, owner: &str, x: f32, y: f32, health: f32) -> Entity {
        Entity {
            id,
            entity_type_id: kind.into(),
            owner_player_id: owner.into(),
            pos: Some(Vec2 { x, y }),
            vel: Some(Vec2 { x: 0.0, y: 0.0 }),
            health,
            ..Default::default()
        }
    }

    fn state(entities: Vec<Entity>) -> GameState {
        GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            technologies: HashMap::new(),
            entities,
        }
    }

    fn live_shot(projectile_type: &str, id: u64, attacker_id: u64, attacker_owner: &str, damage: f32, x: f32, y: f32) -> Entity {
        Entity {
            id,
            entity_type_id: projectile_type.into(),
            pos: Some(Vec2 { x, y }),
            vel: Some(Vec2 { x: 1_600.0, y: 0.0 }),
            health: 1.0,
            projectile: Some(ProjectileState {
                attacker_id,
                attacker_entity_type_id: "kinetic_fighter".into(),
                attacker_owner_player_id: attacker_owner.into(),
                damage,
                remaining_distance: 1_400.0,
                precise_x: Some(f64::from(x)),
                precise_y: Some(f64::from(y)),
            }),
            ..Default::default()
        }
    }

    fn advance_tick(
        state: &mut GameState,
        content: &ContentPack,
        combat: &mut CombatSystem,
        dt: f32,
        spawns: &mut Vec<Entity>,
        collectors: &mut HashMap<u64, CollectorUiState>,
    ) -> KineticSweep {
        let cfg = GameConfig { friction: 0.0, ..Default::default() };
        let motion = begin_combat_motion(state, Some(content), dt, &HashMap::new());
        integrate(&cfg, state, dt);
        finish_combat_motion(
            state, Some(content), combat, &motion, dt, spawns, collectors,
        )
    }

    fn collector_state() -> CollectorUiState {
        CollectorUiState {
            activity: "collecting".into(),
            resource_type: "minerals".into(),
            effective_rate_per_second: 1.0,
            assigned_resource_type: "minerals".into(),
            assigned_nearest_compatible: false,
            receiving_entity_id: None,
            route_block_code: String::new(),
            updated_tick: 0,
        }
    }

    #[test]
    fn kinetic_fighter_spawns_flies_hits_once_and_publishes_witnessed_removals() {
        let content = content();
        let mut combat = CombatSystem::default();
        let mut state = state(vec![
            entity(1, "kinetic_fighter", "alice", 0.0, 0.0, 80.0),
            entity(2, "worker", "bob", 300.0, 0.0, 10.0),
        ]);
        let dt = 1.0 / 20.0;
        let mut collectors = HashMap::from([(2, collector_state())]);

        let spawn = combat.tick(&mut state.entities, &content, 0, dt);
        assert_eq!(spawn.projectile_spawns.len(), 1);
        let mut spawns = spawn.projectile_spawns;

        let mut saw_flight = false;
        let mut outcome = KineticSweep::default();
        let mut previous = state.clone_for_delta();
        let mut last_x = None;
        for _ in 0..10 {
            previous = state.clone_for_delta();
            outcome = advance_tick(&mut state, &content, &mut combat, dt, &mut spawns, &mut collectors);
            let shot = state.entities.iter().find(|entity| entity.projectile.is_some());
            if let Some(shot) = shot {
                assert_eq!(shot.id, 1 << 63, "the tick path assigned the first projectile ID");
                let x = shot.pos.unwrap().x;
                if let Some(previous_x) = last_x {
                    assert!(x > previous_x, "the shot advances each tick");
                }
                last_x = Some(x);
                saw_flight = true;
            }
            if !outcome.dead.is_empty() { break; }
        }
        let shot_id = (1 << 63) | 0;

        assert!(saw_flight, "the projectile flew before impact");
        assert_eq!(outcome.dead, vec![2]);
        assert_eq!(outcome.destructions.len(), 1, "the first valid hit destroys the victim once");
        assert!(state.entities.iter().all(|entity| entity.id != 2 && entity.id != shot_id));
        assert!(!collectors.contains_key(&2), "the tick path clears casualty collector telemetry");
        let death = &outcome.destructions[0];
        assert_eq!(death.destruction.victim.id, 2);
        assert_eq!(death.destruction.attacker_id, 1);
        assert_eq!(death.destruction.cause, AttackType::Kinetic);
        assert!(death.attacker_witnessed_destruction, "the attacker's sensor covers the impact");
        let event = combat_destruction_event(
            1, 0, &death.destruction, death.attacker_witnessed_destruction,
        ).expect("a witnessed kill publishes an event");
        assert_eq!(
            event.recipients,
            vec!["bob".to_string(), "alice".to_string()],
            "a witnessed impact delivers the kill event to the attacker",
        );

        let victim_removal = outcome.removals.iter().find(|removal| removal.entity_id == 2).unwrap();
        assert_eq!(victim_removal.witness_player_ids, vec!["alice".to_string(), "bob".to_string()]);
        let shot_removal = outcome.removals.iter().find(|removal| removal.entity_id == shot_id).unwrap();
        assert_eq!(shot_removal.witness_player_ids, vec!["alice".to_string(), "bob".to_string()]);

        let mut delta = compute_delta(
            &previous, &state,
            &HashMap::new(), &HashMap::new(), &HashMap::new(), &HashMap::new(),
            0.0, 0.0, &HashMap::new(), &HashSet::new(),
        );
        // Production helper used by the tick path; the test never assigns the
        // witness list itself.
        apply_kinetic_sweep(&mut delta, outcome);
        let published = delta.kinetic_removals.iter().find(|removal| removal.entity_id == 2)
            .expect("the published delta carries the kinetic victim removal");
        assert_eq!(published.witness_player_ids, vec!["alice".to_string(), "bob".to_string()]);
        assert!(should_publish_delta(&delta));
        let mut witness_only = pb::Delta::default();
        apply_kinetic_removals(&mut witness_only, delta.kinetic_removals.clone());
        assert!(should_publish_delta(&witness_only),
            "witness metadata alone must not be suppressed as a no-op delta");
    }

    #[test]
    fn sandbox_matches_the_production_laser_and_kinetic_phases() {
        use crate::battle::{Battle, Bounds};

        let content = content();
        let cfg = GameConfig::default();
        let dt = 1.0 / cfg.tps as f32;
        for (attacker, target, cause) in [
            ("fighter_v1", "worker", "laser"),
            ("kinetic_fighter", "fighter_v1", "kinetic"),
        ] {
            let entities = vec![
                entity(1, attacker, "battle-a", -400.0, 0.0, 80.0),
                entity(2, target, "battle-b", 400.0, 0.0, 10.0),
            ];
            let mut live = state(entities.clone());
            let mut live_combat = CombatSystem::default();
            let mut sandbox = Battle::new(&content, Bounds { width: 12_000.0, height: 8_000.0 }, entities, &cfg);
            let mut laser_ticks = Vec::new();
            let mut casualty_tick = None;
            for tick in 0..180 {
                let mut instant = live_combat.tick(&mut live.entities, &content, tick, dt);
                live.entities.retain(|e| !instant.dead_entity_ids.contains(&e.id));
                let motion = begin_combat_motion(&live, Some(&content), dt, &HashMap::new());
                integrate(&cfg, &mut live, dt);
                let kinetic = finish_combat_motion(&mut live, Some(&content), &mut live_combat,
                    &motion, dt, &mut instant.projectile_spawns, &mut HashMap::new());
                sandbox.step(tick as u32 + 1).unwrap();
                assert_eq!(sandbox.entities, live.entities, "{cause}, step {tick}");
                if cause == "kinetic" && tick == 0 {
                    // Appended after integration: flight cannot start until step 1.
                    assert_eq!(sandbox.entities.last().unwrap().pos.unwrap().x, -400.0);
                }
                let events = sandbox.events_json();
                let events = events.as_array().unwrap();
                assert_eq!(events.iter().filter(|e| e["kind"] == "laser").count(), instant.laser_shots.len());
                if !instant.laser_shots.is_empty() { laser_ticks.push(tick); }
                let deaths: Vec<_> = events.iter().filter(|e| e["kind"] == "casualty").collect();
                assert_eq!(deaths.len(), instant.destructions.len() + kinetic.destructions.len());
                if !deaths.is_empty() {
                    assert_eq!(deaths.len(), 1);
                    assert_eq!(deaths[0]["attacker"], 1);
                    assert_eq!(deaths[0]["victim"], 2);
                    assert_eq!(deaths[0]["cause"], cause);
                    casualty_tick = Some(tick);
                    break;
                }
            }
            assert!(casualty_tick.is_some(), "{cause} never killed the fixture");
            if cause == "laser" {
                assert!(laser_ticks[0] > 0, "fighter pursued before firing");
                assert_eq!(laser_ticks.len(), 3);
                assert!(laser_ticks.windows(2).all(|pair| pair[1] - pair[0] == 25));
            } else {
                assert!(casualty_tick.unwrap() > 1);
            }
        }
    }

    #[test]
    fn kinetic_destruction_event_is_withheld_when_the_attacker_cannot_see_the_impact() {
        let mut content = content();
        content.entity_types.get_mut("kinetic_fighter").unwrap()
            .sensor.as_mut().unwrap().range = 10.0;
        let mut combat = CombatSystem::default();
        let mut state = state(vec![
            entity(1, "kinetic_fighter", "alice", 0.0, 0.0, 80.0),
            entity(2, "worker", "bob", 300.0, 0.0, 10.0),
        ]);
        let projectile_type = *content.projectile_entity_type_ids().iter().next().unwrap();
        state.entities.push(live_shot(projectile_type, 9, 1, "alice", 12.0, 240.0, 0.0));

        let outcome = advance_tick(
            &mut state, &content, &mut combat, 1.0 / 20.0,
            &mut Vec::new(), &mut HashMap::new(),
        );

        assert_eq!(outcome.dead, vec![2]);
        assert!(!outcome.destructions[0].attacker_witnessed_destruction,
            "an uncovered attacker does not receive the kill event");
        let event = combat_destruction_event(
            1, 0, &outcome.destructions[0].destruction,
            outcome.destructions[0].attacker_witnessed_destruction,
        ).expect("the victim still receives the destruction event");
        assert_eq!(
            event.recipients,
            vec!["bob".to_string()],
            "only the victim owner receives an unwitnessed destruction",
        );
        let victim_removal = outcome.removals.iter().find(|removal| removal.entity_id == 2).unwrap();
        assert!(!victim_removal.witness_player_ids.contains(&"alice".to_string()));
    }

    #[test]
    fn destruction_event_includes_the_attacker_only_when_witnessed() {
        let destruction = crate::combat::CombatDestruction {
            victim: entity(2, "worker", "bob", 0.0, 0.0, 10.0),
            attacker_id: 1,
            attacker_entity_type_id: "kinetic_fighter".into(),
            attacker_owner_player_id: "alice".into(),
            cause: AttackType::Kinetic,
            impact: None,
        };
        let witnessed = combat_destruction_event(7, 0, &destruction, true).unwrap();
        assert_eq!(witnessed.recipients,
            vec!["bob".to_string(), "alice".to_string()]);
        assert_eq!(witnessed.server_tick, 7);
        let unwitnessed = combat_destruction_event(7, 0, &destruction, false).unwrap();
        assert_eq!(unwitnessed.recipients, vec!["bob".to_string()]);
    }

    #[test]
    fn prior_visibility_still_reports_a_kill_at_the_impact_boundary() {
        let mut content = content();
        content.entity_types.get_mut("kinetic_fighter").unwrap()
            .sensor.as_mut().unwrap().range = 10.0;
        content.entity_types.get_mut("worker").unwrap().visibility_range = Some(1_000.0);
        let mut combat = CombatSystem::default();
        let victim_start = 900.0_f64;
        let hull_radius = f64::from(content.get("worker").unwrap().hull_radius);
        let shot_speed = 1_600.0_f64;
        // Solve for the hull speed that places the interpolated impact two
        // units outside the 1,000-unit max(sensor range, visibility range).
        let expected_impact = 1_002.0_f64;
        let offset = expected_impact - victim_start;
        let hull_speed = shot_speed * offset / (victim_start - hull_radius + offset);
        let mut state = state(vec![
            entity(1, "kinetic_fighter", "alice", 0.0, 0.0, 80.0),
            entity(2, "worker", "bob", victim_start as f32, 0.0, 10.0),
            // Observer whose 10-unit sensor cannot see the victim at tick start
            // (1,002 units away), but sits 900 units from the impact: only the
            // victim's 1,000-unit visibility range, combined with max(), covers
            // it. A min() or an undersized target range would omit carol.
            entity(3, "worker", "carol", 1_902.0, 0.0, 10.0),
        ]);
        state.entities[1].vel = Some(Vec2 { x: hull_speed as f32, y: 0.0 });
        crate::engine::discovery::observe(&mut state, &content);
        assert!(crate::engine::discovery::prior_visibility_witnesses(&state, 2).contains("alice"));
        assert!(!crate::engine::discovery::prior_visibility_witnesses(&state, 2).contains("carol"),
            "carol's sensor did not cover the victim at tick start");
        let projectile_type = *content.projectile_entity_type_ids().iter().next().unwrap();
        state.entities.push(live_shot(projectile_type, 9, 1, "alice", 12.0, 0.0, 0.0));
        let cfg = GameConfig { friction: 0.0, ..Default::default() };
        let motion = begin_combat_motion(&state, Some(&content), 1.0, &HashMap::new());
        integrate(&cfg, &mut state, 1.0);

        let outcome = finish_combat_motion(
            &mut state, Some(&content), &mut combat, &motion, 1.0,
            &mut Vec::new(), &mut HashMap::new(),
        );

        assert_eq!(outcome.dead, vec![2]);
        let impact = outcome.destructions[0].destruction.impact.unwrap();
        let distance = impact.position.0.hypot(impact.position.1);
        assert!((distance - expected_impact).abs() < 1.0,
            "impact point lands just outside max(sensor range, visibility range), got {distance}");
        assert!(distance > 1_000.0);
        let sensors = discovery::ImpactSensors::new(
            &state, &content, &motion.starts, &motion.clamped_moves);
        assert!(!sensors.witnesses(impact, 1_000.0).contains("alice"),
            "impact-time coverage alone does not reach the impact");
        assert!(!sensors.witnesses(impact, (distance - 0.75) as f32).contains("alice"),
            "a witness radius inside the impact distance excludes the attacker");
        assert!(sensors.witnesses(impact, (distance + 0.75) as f32).contains("alice"),
            "a witness radius outside the impact distance includes the attacker");
        drop(sensors);
        let victim_removal = outcome.removals.iter().find(|removal| removal.entity_id == 2).unwrap();
        assert!(victim_removal.witness_player_ids.contains(&"alice".to_string()),
            "prior visibility is added to impact-time witnesses");
        assert!(victim_removal.witness_player_ids.contains(&"carol".to_string()),
            "impact-time witnesses combine sensor range with the victim's visibility range via max()");
        assert!(outcome.dead.contains(&2) && !outcome.dead.contains(&3),
            "the distant observer is not a casualty");
        assert!(outcome.destructions[0].attacker_witnessed_destruction);
        let event = combat_destruction_event(
            1, 0,
            &outcome.destructions[0].destruction,
            outcome.destructions[0].attacker_witnessed_destruction,
        ).unwrap();
        assert!(event.recipients.contains(&"alice".to_string()),
            "the covered attacker still receives the destruction event");
    }

    #[test]
    fn checkpoint_restore_preserves_the_live_projectile_and_its_id_sequence() {
        let content = content();
        let mut combat = CombatSystem::default();
        let mut state = state(vec![entity(1, "kinetic_fighter", "alice", 0.0, 0.0, 80.0)]);
        let projectile_type = *content.projectile_entity_type_ids().iter().next().unwrap();
        let mut spawns = vec![live_shot(projectile_type, 0, 1, "alice", 12.0, 0.0, 0.0)];
        assign_projectile_ids(&mut state, &mut spawns);
        let live_id = spawns[0].id;
        assert_eq!(live_id, 1 << 63);
        state.entities.append(&mut spawns);
        state.tick = 7;

        let snapshot = Snapshot {
            economy_version: 1,
            tick: state.tick as i64,
            entities: state.entities.clone(),
            generation_state_json: serde_json::to_string(&state.generation).unwrap(),
            ..Default::default()
        };
        let decoded = Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        let (mut restored, _) = crate::io::redis::restore_snapshot(decoded).unwrap();

        assert_eq!(restored.generation.projectile_sequence, Some(1));
        assert!(restored.entities.iter().any(|entity| entity.id == live_id));

        // The live shot still advances after restore through the tick helper.
        let started_at = restored.entities.iter().find(|entity| entity.id == live_id).unwrap().pos.unwrap().x;
        let mut spawns = Vec::new();
        let outcome = advance_tick(
            &mut restored, &content, &mut combat, 1.0 / 20.0,
            &mut spawns, &mut HashMap::new(),
        );
        assert!(outcome.removals.is_empty());
        assert!(restored.entities.iter().find(|entity| entity.id == live_id)
            .unwrap().pos.unwrap().x > started_at);

        // A new shot after restore must not reuse the saved live shot ID.
        let mut spawns = vec![live_shot(projectile_type, 0, 1, "alice", 12.0, 0.0, 0.0)];
        assign_projectile_ids(&mut restored, &mut spawns);
        assert_eq!(spawns[0].id, (1 << 63) | 1);
        assert_ne!(spawns[0].id, live_id);
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use prost::Message;
    use redis::Value as RedisValue;
    use std::path::Path;
    use uuid::Uuid;

    fn test_redis_url() -> String {
        std::env::var("TEST_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1/".to_string())
    }

    /// Paths to spawn config and content pack (must exist when test runs from crate root).
    fn test_spawn_and_content_paths() -> (String, String) {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let spawn = manifest.join("config/spawn.yaml");
        let content = manifest.join("../../packages/content/entities.yaml");
        (
            spawn.to_string_lossy().into_owned(),
            content.to_string_lossy().into_owned(),
        )
    }

    #[tokio::test]
    #[ignore = "requires Redis server (set TEST_REDIS_URL)"]
    #[allow(deprecated)]
    async fn lifecycle_sequence_for_move_intent() -> Result<()> {
        let redis_url = test_redis_url();
        let game_id = format!("itest-{}", Uuid::now_v7());
        let events_stream = format!("rts:match:{}:events", game_id);
        let intents_stream = format!("rts:match:{}:intents", game_id);
        let pending_joins_key = format!("rts:match:{}:pending_joins", game_id);

        let client = redis::Client::open(redis_url.clone())?;
        let mut conn = client.get_multiplexed_async_connection().await?;
        redis::cmd("DEL")
            .arg(&events_stream)
            .arg(&intents_stream)
            .query_async::<()>(&mut conn)
            .await?;
        drop(conn);

        let (spawn_path, content_path) = test_spawn_and_content_paths();
        let mut cfg = GameConfig::default();
        cfg.game_id = game_id.clone();
        cfg.redis_url = redis_url.clone();
        cfg.spawn_config_path = spawn_path;
        cfg.content_pack_path = content_path;

        let mut engine = Engine::new(cfg).await?;

        let mut rconn = client.get_multiplexed_async_connection().await?;
        redis::cmd("RPUSH")
            .arg(&pending_joins_key)
            .arg("player-1")
            .query_async::<()>(&mut rconn)
            .await?;
        drop(rconn);
        engine.run_one_tick().await?;

        let entity = engine
            .state
            .entities
            .iter()
            .find(|entity| entity.owner_player_id == "player-1")
            .cloned()
            .expect("join should spawn a player-owned entity");

        let move_intent = pb::MoveToLocationIntent {
            entity_id: entity.id,
            target: entity.pos.clone(),
            client_cmd_id: String::new(),
            player_id: String::new(),
            via: Vec::new(),
        };

        let envelope = pb::IntentEnvelope {
            client_cmd_id: Uuid::now_v7().into_bytes().to_vec(),
            intent_id: Vec::new(),
            player_id: "player-1".to_string(),
            client_seq: 1,
            server_tick: 0,
            protocol_version: ENGINE_PROTOCOL_MAJOR,
            policy: pb::IntentPolicy::ReplaceActive as i32,
            payload: Some(intent_envelope::Payload::Move(move_intent)),
        };

        // M1: handle_envelope now activates the intent and emits
        // RECEIVED, ACCEPTED, and IN_PROGRESS internally.
        engine.handle_envelope(envelope).await?;

        // follow_targets should finish the intent (entity already at target)
        let finished =
            engine
                .intents
                .follow_targets(&mut engine.state, engine.cfg.default_entity_speed, 0.0);
        for (_, metadata) in finished {
            engine
                .emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Finished,
                    pb::LifecycleReason::None,
                    engine.state.tick,
                )
                .await?;
        }

        engine.state.tick += 1;

        let mut read_conn = redis::Client::open(redis_url.clone())?
            .get_multiplexed_async_connection()
            .await?;
        let reply: RedisValue = redis::cmd("XRANGE")
            .arg(&events_stream)
            .arg("-")
            .arg("+")
            .query_async(&mut read_conn)
            .await?;

        let mut states = Vec::new();
        if let RedisValue::Array(entries) = reply {
            for entry in entries {
                if let RedisValue::Array(parts) = entry {
                    if let Some(RedisValue::Array(fieldvals)) = parts.get(1) {
                        let mut i = 0;
                        while i + 1 < fieldvals.len() {
                            if let (RedisValue::BulkString(field), RedisValue::BulkString(value)) =
                                (&fieldvals[i], &fieldvals[i + 1])
                            {
                                if field == b"data" {
                                    if let Ok(record) =
                                        pb::EventsStreamRecord::decode(value.as_slice())
                                    {
                                        if let Some(pb::events_stream_record::Record::Lifecycle(
                                            event,
                                        )) = record.record
                                        {
                                            if let Some(state) =
                                                pb::LifecycleState::from_i32(event.state)
                                            {
                                                states.push(state);
                                            }
                                        }
                                    }
                                }
                            }
                            i += 2;
                        }
                    }
                }
            }
        }

        assert_eq!(
            states,
            vec![
                pb::LifecycleState::Received,
                pb::LifecycleState::Accepted,
                pb::LifecycleState::InProgress,
                pb::LifecycleState::Finished,
            ]
        );

        Ok(())
    }
    #[tokio::test]
    #[ignore = "requires Redis server (set TEST_REDIS_URL)"]
    async fn rejected_build_publishes_lifecycle_and_player_history() -> Result<()> {
        let redis_url = test_redis_url();
        let game_id = format!("itest-build-rejection-{}", Uuid::now_v7());
        let (spawn_path, content_path) = test_spawn_and_content_paths();
        let mut cfg = GameConfig::default();
        cfg.game_id = game_id.clone();
        cfg.redis_url = redis_url.clone();
        cfg.spawn_config_path = spawn_path;
        cfg.content_pack_path = content_path;
        let mut engine = Engine::new(cfg).await?;
        let initial_entity_count = engine.state.entities.len();
        let factory_id = 8001;
        engine.state.entities.push(pb::Entity {
            id: factory_id,
            owner_player_id: "player-1".into(),
            entity_type_id: "military_factory".into(),
            pos: Some(pb::Vec2 { x: 30.0, y: 40.0 }),
            health: 150.0,
            ..Default::default()
        });
        engine.state.technologies.insert("player-1".into(), HashSet::from(["space_age".into()]));

        let build_envelope = |seq, command: Uuid, intent: Uuid| pb::IntentEnvelope {
            client_cmd_id: command.into_bytes().to_vec(),
            intent_id: intent.into_bytes().to_vec(),
            player_id: "player-1".into(),
            client_seq: seq,
            server_tick: 0,
            protocol_version: ENGINE_PROTOCOL_MAJOR,
            policy: pb::IntentPolicy::ReplaceActive as i32,
            payload: Some(intent_envelope::Payload::Build(pb::BuildIntent {
                entity_id: factory_id, blueprint_id: "battleship".into(),
                location: Some(pb::Vec2 { x: 80.0, y: 90.0 }),
                client_cmd_id: String::new(), player_id: String::new(),
            })),
        };
        let tech_command = Uuid::now_v7();
        let tech_intent = Uuid::now_v7();
        assert!(engine.handle_envelope(build_envelope(1, tech_command, tech_intent)).await.is_err());
        engine.state.technologies.get_mut("player-1").unwrap().insert("neutrino_sensors".into());
        let resource_command = Uuid::now_v7();
        let resource_intent = Uuid::now_v7();
        assert!(engine.handle_envelope(build_envelope(2, resource_command, resource_intent)).await.is_err());
        assert!(engine.intents.active_intents().is_empty());
        assert_eq!(engine.state.entities.len(), initial_entity_count + 1);

        let client = redis::Client::open(redis_url)?;
        let mut conn = client.get_multiplexed_async_connection().await?;
        let stream_payloads = |reply: RedisValue| {
            let mut payloads = Vec::new();
            if let RedisValue::Array(entries) = reply {
                for entry in entries {
                    if let RedisValue::Array(parts) = entry {
                        if let Some(RedisValue::Array(fields)) = parts.get(1) {
                            for pair in fields.chunks_exact(2) {
                                if let [RedisValue::BulkString(field), RedisValue::BulkString(data)] = pair {
                                    if field == b"data" { payloads.push(data.clone()); }
                                }
                            }
                        }
                    }
                }
            }
            payloads
        };
        let lifecycle_reply: RedisValue = redis::cmd("XRANGE")
            .arg(format!("rts:match:{game_id}:events")).arg("-").arg("+")
            .query_async(&mut conn).await?;
        let lifecycle: Vec<_> = stream_payloads(lifecycle_reply).iter()
            .filter_map(|bytes| pb::EventsStreamRecord::decode(bytes.as_slice()).ok())
            .filter_map(|record| match record.record {
                Some(pb::events_stream_record::Record::Lifecycle(event))
                    if event.state == pb::LifecycleState::Rejected as i32 => Some(event),
                _ => None,
            }).collect();
        assert_eq!(lifecycle.len(), 2);
        let history_reply: RedisValue = redis::cmd("XRANGE")
            .arg(format!("rts:match:{game_id}:gameplay_events")).arg("-").arg("+")
            .query_async(&mut conn).await?;
        let history: Vec<serde_json::Value> = stream_payloads(history_reply).iter()
            .map(|bytes| serde_json::from_slice(bytes)).collect::<std::result::Result<_, _>>()?;
        assert_eq!(history.len(), 2);
        for (index, (command, intent, reason)) in [
            (tech_command, tech_intent, pb::LifecycleReason::MissingTechnology),
            (resource_command, resource_intent, pb::LifecycleReason::InsufficientResources),
        ].into_iter().enumerate() {
            let event = &lifecycle[index];
            let record = &history[index];
            let detail = event.build_rejection.as_ref().expect("build detail");
            assert_eq!(event.entity_id, factory_id);
            assert_eq!(event.client_cmd_id.as_slice(), &command.as_bytes()[..]);
            assert_eq!(event.intent_id.as_slice(), &intent.as_bytes()[..]);
            assert_eq!(event.player_id, "player-1");
            assert_eq!(event.reason, reason as i32);
            assert_eq!(detail.blueprint_id, "battleship");
            assert_eq!(detail.requested_location.as_ref().unwrap().x, 80.0);
            assert_eq!(record["event_type"], "intent_rejected");
            assert_eq!(record["recipients"], serde_json::json!(["player-1"]));
            assert!(record.get("victim").is_none());
            assert_eq!(record["server_tick"], event.server_tick);
            assert_eq!(record["position"]["x"], 30.0);
            assert_eq!(record["rejection"]["intent_id"], intent.to_string());
            assert_eq!(record["rejection"]["client_cmd_id"], command.to_string());
            assert_eq!(record["rejection"]["player_id"], event.player_id);
            assert_eq!(record["rejection"]["entity_id"], factory_id);
            assert_eq!(record["rejection"]["intent_type"], "build");
            assert_eq!(record["rejection"]["state"], event.state);
            assert_eq!(record["rejection"]["reason"], event.reason);
            assert_eq!(record["rejection"]["protocol_version"], ENGINE_PROTOCOL_MAJOR);
            assert_eq!(record["rejection"]["build_rejection"]["blueprint_id"], detail.blueprint_id);
            assert_eq!(record["rejection"]["build_rejection"]["requested_location"]["x"], 80.0);
            if index == 0 {
                assert_eq!(detail.missing_technology_ids, ["neutrino_sensors"]);
                assert_eq!(record["rejection"]["build_rejection"]["missing_technology_ids"],
                    serde_json::json!(["neutrino_sensors"]));
            } else {
                assert_eq!(detail.resource_shortfalls.len(), 2);
                assert!(detail.resource_shortfalls.iter().any(|s|
                    s.resource_type_id == "minerals" && s.required == 2005.0 && s.available == 0.0));
                assert_eq!(record["rejection"]["build_rejection"]["resource_shortfalls"][0]["available"], 0.0);
            }
        }
        Ok(())
    }
    #[tokio::test]
    #[ignore = "requires Redis server (set TEST_REDIS_URL)"]
    async fn rejected_collection_assignment_has_live_and_owner_history_details() -> Result<()> {
        let redis_url = test_redis_url();
        let game_id = format!("itest-collection-rejection-{}", Uuid::now_v7());
        let (spawn_path, content_path) = test_spawn_and_content_paths();
        let mut cfg = GameConfig::default();
        cfg.game_id = game_id.clone();
        cfg.redis_url = redis_url.clone();
        cfg.spawn_config_path = spawn_path;
        cfg.content_pack_path = content_path;
        let mut engine = Engine::new(cfg).await?;
        let worker_id = 900001;
        engine.state.entities.push(pb::Entity {
            id: worker_id, owner_player_id: "player-1".into(), entity_type_id: "worker".into(),
            health: 100.0, pos: Some(pb::Vec2 { x: 10.0, y: 20.0 }), ..Default::default()
        });
        let command = Uuid::now_v7();
        let intent = Uuid::now_v7();
        let envelope = pb::IntentEnvelope {
            client_cmd_id: command.as_bytes().to_vec(),
            intent_id: intent.as_bytes().to_vec(),
            player_id: "player-1".into(),
            client_seq: 1,
            protocol_version: ENGINE_PROTOCOL_MAJOR,
            payload: Some(intent_envelope::Payload::Collect(pb::CollectIntent {
                entity_id: worker_id, resource_type_id: "not_a_resource".into(), ..Default::default()
            })),
            ..Default::default()
        };
        assert!(engine.handle_envelope(envelope).await.is_err());
        assert!(engine.intents.active_intents().is_empty());

        let client = redis::Client::open(redis_url)?;
        let mut conn = client.get_multiplexed_async_connection().await?;
        let lifecycle: RedisValue = redis::cmd("XRANGE")
            .arg(format!("rts:match:{game_id}:events")).arg("-").arg("+")
            .query_async(&mut conn).await?;
        let mut states = Vec::new();
        if let RedisValue::Array(entries) = lifecycle {
            for entry in entries {
                if let RedisValue::Array(parts) = entry {
                    if let Some(RedisValue::Array(fields)) = parts.get(1) {
                        for pair in fields.chunks_exact(2) {
                            if let [RedisValue::BulkString(field), RedisValue::BulkString(bytes)] = pair {
                                if field == b"data" {
                                    if let Some(pb::events_stream_record::Record::Lifecycle(event)) =
                                        pb::EventsStreamRecord::decode(bytes.as_slice())?.record {
                                        states.push(event);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(states.iter().map(|event| event.state).collect::<Vec<_>>(),
            [pb::LifecycleState::Received as i32, pb::LifecycleState::Rejected as i32]);
        let rejected = &states[1];
        assert_eq!(rejected.entity_id, worker_id);
        assert_eq!(rejected.client_cmd_id.as_slice(), command.as_bytes());
        assert_eq!(rejected.reason, pb::LifecycleReason::InvalidTarget as i32);
        let detail = rejected.collection_rejection.as_ref().unwrap();
        assert_eq!(detail.code, "resource_incompatible");
        assert_eq!(detail.resource_type_id, "not_a_resource");
        assert_eq!(detail.source_entity_id, 0);
        assert_eq!(detail.depot_entity_id, 0);

        let history: RedisValue = redis::cmd("XRANGE")
            .arg(format!("rts:match:{game_id}:gameplay_events")).arg("-").arg("+")
            .query_async(&mut conn).await?;
        let mut records = Vec::new();
        if let RedisValue::Array(entries) = history {
            for entry in entries {
                if let RedisValue::Array(parts) = entry {
                    if let Some(RedisValue::Array(fields)) = parts.get(1) {
                        for pair in fields.chunks_exact(2) {
                            if let [RedisValue::BulkString(field), RedisValue::BulkString(bytes)] = pair {
                                if field == b"data" { records.push(serde_json::from_slice::<serde_json::Value>(bytes)?); }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record["event_type"], "intent_rejected");
        assert_eq!(record["recipients"], serde_json::json!(["player-1"]));
        assert_eq!(record["rejection"]["client_cmd_id"], command.to_string());
        assert_eq!(record["rejection"]["intent_id"], intent.to_string());
        assert_eq!(record["rejection"]["collection_rejection"]["code"], detail.code);
        assert_eq!(record["rejection"]["collection_rejection"]["resource_type_id"], detail.resource_type_id);
        assert!(record["rejection"]["collection_rejection"].get("source_entity_id").is_none());
        assert!(record["rejection"]["collection_rejection"].get("depot_entity_id").is_none());
        Ok(())
    }


}

fn remove_zero_health_entities(entities: &mut Vec<pb::Entity>) -> Vec<u64> {
    let dead_entity_ids: Vec<u64> = entities
        .iter()
        .filter(|entity| entity.health <= 0.0)
        .map(|entity| entity.id)
        .collect();
    if dead_entity_ids.is_empty() {
        return dead_entity_ids;
    }
    let dead_ids: HashSet<u64> = dead_entity_ids.iter().copied().collect();
    entities.retain(|entity| !dead_ids.contains(&entity.id));
    dead_entity_ids
}

fn self_destruct_entity(entities: &mut Vec<pb::Entity>, player_id: &str, entity_id: u64) -> std::result::Result<(), pb::LifecycleReason> {
    let index = entities.iter().position(|entity| entity.id == entity_id)
        .ok_or(pb::LifecycleReason::InvalidTarget)?;
    let entity = &entities[index];
    if player_id.is_empty() || entity.owner_player_id != player_id {
        return Err(pb::LifecycleReason::NotOwned);
    }
    if entity.health <= 0.0 {
        return Err(pb::LifecycleReason::InvalidTarget);
    }
    entities.remove(index);
    Ok(())
}

/// A kinetic destruction plus the witness set that authorizes its delivery.
struct KineticDestruction {
    destruction: crate::combat::CombatDestruction,
    attacker_witnessed_destruction: bool,
}

#[derive(Default)]
struct KineticSweep {
    removals: Vec<pb::KineticRemoval>,
    destructions: Vec<KineticDestruction>,
    dead: Vec<u64>,
}

/// Positions captured before integration, keyed by entity ID. A keyed map keeps
/// a mid-tick spawn or removal from shifting a hull's start onto another entity.
fn combat_motion_starts(
    entities: &[pb::Entity],
    clamped_moves: &HashMap<u64, crate::combat::ClampedMove>,
) -> HashMap<u64, pb::Vec2> {
    entities.iter().filter_map(|entity| {
        let start = match clamped_moves.get(&entity.id) {
            Some(motion) => motion.start,
            None => entity.pos?,
        };
        Some((entity.id, start))
    }).collect()
}

/// Projectile IDs live in the reserved upper half of the ID space. The sequence
/// is checkpointed so a restored live shot is never reused.
fn assign_projectile_ids(state: &mut GameState, spawns: &mut [pb::Entity]) {
    if spawns.is_empty() {
        return;
    }
    let sequence = state.generation.projectile_sequence.get_or_insert(0);
    for shot in spawns {
        shot.id = (1 << 63) | *sequence;
        *sequence += 1;
    }
}

/// Sweep live shots, publish witness-scoped removals, and remove casualties.
/// Used verbatim by the tick path; `starts` must be captured before integration.
fn sweep_kinetic_projectiles(
    state: &mut GameState,
    content: &ContentPack,
    combat: &mut CombatSystem,
    starts: &HashMap<u64, pb::Vec2>,
    clamped_moves: &HashMap<u64, crate::combat::ClampedMove>,
    dt: f32,
) -> KineticSweep {
    let outcome = crate::combat::advance_projectiles(
        &mut state.entities, starts, clamped_moves, content, dt,
    );
    if outcome.terminations.is_empty() {
        return KineticSweep::default();
    }

    let sensors = discovery::ImpactSensors::new(state, content, starts, clamped_moves);
    let mut removals: Vec<_> = outcome.terminations.into_iter().map(|(entity_id, impact)| {
        pb::KineticRemoval {
            entity_id,
            witness_player_ids: sensors.witnesses(impact, 0.0).into_iter().collect(),
        }
    }).collect();
    let mut witnessed: Vec<_> = outcome.destructions.into_iter().map(|destruction| {
        let impact = destruction.impact.expect("kinetic destruction carries an impact");
        let target_range = content.get(&destruction.victim.entity_type_id)
            .and_then(|definition| definition.visibility_range).unwrap_or(0.0);
        let mut witnesses = sensors.witnesses(impact, target_range);
        witnesses.extend(discovery::prior_visibility_witnesses(state, destruction.victim.id));
        (destruction, witnesses)
    }).collect();
    drop(sensors);

    let dead: Vec<_> = witnessed.iter().map(|(destruction, _)| destruction.victim.id).collect();
    combat.forget_destroyed(&dead);
    let dead_set: HashSet<_> = dead.iter().copied().collect();
    state.entities.retain(|entity| !dead_set.contains(&entity.id)
        && !(entity.projectile.is_some() && entity.health <= 0.0));

    let mut destructions = Vec::with_capacity(witnessed.len());
    for (destruction, mut witnesses) in witnessed.drain(..) {
        let attacker_witnessed_destruction = witnesses.contains(&destruction.attacker_owner_player_id);
        if is_player_owner(&destruction.victim.owner_player_id) {
            witnesses.insert(destruction.victim.owner_player_id.clone());
        }
        discovery::forget_witnessed(state, destruction.victim.id, &witnesses);
        removals.push(pb::KineticRemoval {
            entity_id: destruction.victim.id,
            witness_player_ids: witnesses.into_iter().collect(),
        });
        destructions.push(KineticDestruction { destruction, attacker_witnessed_destruction });
    }
    KineticSweep { removals, destructions, dead }
}

/// One kinetic tick: sweep, clear collector telemetry for casualties, assign
/// projectile IDs, then append the new shots. Shared verbatim by the tick path
/// and tests so spawn/removal sequencing cannot diverge.
fn advance_kinetic_motion(
    state: &mut GameState,
    content: &ContentPack,
    combat: &mut CombatSystem,
    starts: &HashMap<u64, pb::Vec2>,
    clamped_moves: &HashMap<u64, crate::combat::ClampedMove>,
    dt: f32,
    spawns: &mut Vec<pb::Entity>,
    collector_ui_state: &mut HashMap<u64, CollectorUiState>,
) -> KineticSweep {
    let sweep = sweep_kinetic_projectiles(state, content, combat, starts, clamped_moves, dt);
    for entity_id in &sweep.dead {
        collector_ui_state.remove(entity_id);
    }
    assign_projectile_ids(state, spawns);
    state.entities.append(spawns);
    sweep
}

/// Positions and clamped motions captured before integration. `swept` records
/// whether any live projectile makes the sweep observable this tick.
struct CombatMotion {
    swept: bool,
    starts: HashMap<u64, pb::Vec2>,
    clamped_moves: HashMap<u64, crate::combat::ClampedMove>,
}

/// Capture kinetic sweep inputs before integration mutates positions. Shared
/// by the tick path and tests so a mid-tick spawn/removal cannot shift starts.
fn begin_combat_motion(
    state: &GameState,
    content: Option<&ContentPack>,
    dt: f32,
    clamped_moves: &HashMap<u64, crate::combat::ClampedMove>,
) -> CombatMotion {
    let swept = dt > 0.0 && content.is_some()
        && state.entities.iter().any(|entity| entity.projectile.is_some());
    if !swept {
        return CombatMotion { swept, starts: HashMap::new(), clamped_moves: HashMap::new() };
    }
    CombatMotion {
        swept,
        starts: combat_motion_starts(&state.entities, clamped_moves),
        clamped_moves: clamped_moves.clone(),
    }
}

/// Sweep, remove casualties, assign IDs, and append spawns after integration.
/// Shared verbatim by the tick path and tests.
fn finish_combat_motion(
    state: &mut GameState,
    content: Option<&ContentPack>,
    combat: &mut CombatSystem,
    motion: &CombatMotion,
    dt: f32,
    spawns: &mut Vec<pb::Entity>,
    collector_ui_state: &mut HashMap<u64, CollectorUiState>,
) -> KineticSweep {
    if let Some(content) = content.filter(|_| motion.swept) {
        advance_kinetic_motion(
            state, content, combat, &motion.starts, &motion.clamped_moves, dt,
            spawns, collector_ui_state,
        )
    } else {
        assign_projectile_ids(state, spawns);
        state.entities.append(spawns);
        KineticSweep::default()
    }
}

/// Attach the sweep's witness-scoped removal list to the published delta.
fn apply_kinetic_removals(delta: &mut pb::Delta, removals: Vec<pb::KineticRemoval>) {
    delta.kinetic_removals = removals;
}

/// Attach a completed kinetic sweep to the published delta. Shared verbatim by
/// the tick path and its tests so a dropped or reordered removal list fails.
fn apply_kinetic_sweep(delta: &mut pb::Delta, sweep: KineticSweep) {
    apply_kinetic_removals(delta, sweep.removals);
}

/// A removal-only delta is still an authoritative state change. Keep all
/// other no-op delta suppression intact.
fn should_publish_delta(delta: &pb::Delta) -> bool {
    !delta.updates.is_empty()
        || !delta.removed_entity_ids.is_empty()
        || !delta.collector_state_updates.is_empty()
        || !delta.combat_effect_state_updates.is_empty()
        || !delta.move_order_updates.is_empty()
        || !delta.move_order_removals.is_empty()
        || !delta.convoy_order_updates.is_empty()
        || !delta.convoy_order_removals.is_empty()
        || !delta.sentry_order_updates.is_empty()
        || !delta.sentry_order_removals.is_empty()
        || !delta.escort_order_updates.is_empty()
        || !delta.escort_order_removals.is_empty()
        || !delta.player_knowledge_updates.is_empty()
        || !delta.kinetic_removals.is_empty()
}

/// The attacker is a destruction-event recipient only when it witnessed the
/// destruction: either impact-time sensor coverage or tick-start visibility of
/// the victim. Unwitnessed kills still notify the victim.
fn destruction_event_attacker<'a>(attacker_owner: &'a str, attacker_witnessed_destruction: bool) -> &'a str {
    if attacker_witnessed_destruction { attacker_owner } else { "" }
}

fn gameplay_event_recipients(victim_owner: &str, attacker_owner: &str) -> Vec<String> {
    let mut recipients = Vec::new();
    for owner in [victim_owner, attacker_owner] {
        if is_player_owner(owner) && !recipients.iter().any(|id| id == owner) {
            recipients.push(owner.to_string());
        }
    }
    recipients
}

/// Recipients of one destruction event. Impact-time coverage is the precision
/// layer; tick-start victim visibility is added by the sweep, and either
/// admits the attacker.
fn destruction_recipients(
    destruction: &crate::combat::CombatDestruction,
    attacker_witnessed_destruction: bool,
) -> Vec<String> {
    let attacker_owner = destruction_event_attacker(
        &destruction.attacker_owner_player_id, attacker_witnessed_destruction);
    gameplay_event_recipients(&destruction.victim.owner_player_id, attacker_owner)
}

/// Build the gameplay event for one destruction. Shared by laser, kinetic, and
/// radiation publication so attacker gating cannot diverge.
fn combat_destruction_event(
    server_tick: u64,
    occurred_at_ms: i64,
    destruction: &crate::combat::CombatDestruction,
    attacker_witnessed_destruction: bool,
) -> Option<GameplayEvent> {
    let recipients = destruction_recipients(destruction, attacker_witnessed_destruction);
    if recipients.is_empty() {
        return None;
    }
    Some(GameplayEvent {
        server_tick,
        occurred_at_ms,
        recipients,
        kind: GameplayEventKind::EntityDestroyed {
            victim: gameplay_entity_ref(&destruction.victim),
            attacker: Some(GameplayEntityRef {
                entity_id: destruction.attacker_id,
                entity_type_id: destruction.attacker_entity_type_id.clone(),
                owner_player_id: destruction.attacker_owner_player_id.clone(),
            }),
            cause: match destruction.cause {
                AttackType::Laser => "laser".to_string(),
                AttackType::Kinetic => "kinetic".to_string(),
                AttackType::Dismantle => "dismantle".to_string(),
            },
            damage_amount: None,
            missing_resource_types: None,
            source_entity_id: None,
            position: entity_position(&destruction.victim),
        },
    })
}

/// An `any` requirement reports one sufficient path rather than claiming that
/// every alternative is mandatory.
fn missing_build_technologies(requirement: &TechnologyRequirement, owned: &HashSet<String>) -> Vec<String> {
    match requirement {
        TechnologyRequirement::Technology(id) => {
            if owned.contains(id) { Vec::new() } else { vec![id.clone()] }
        }
        TechnologyRequirement::All { all } => {
            let mut missing: Vec<String> = all.iter()
                .flat_map(|part| missing_build_technologies(part, owned))
                .collect();
            missing.sort();
            missing.dedup();
            missing
        }
        TechnologyRequirement::Any { any } => {
            any.iter()
                .map(|part| missing_build_technologies(part, owned))
                .min_by_key(Vec::len)
                .unwrap_or_default()
        }
    }
}

#[derive(Debug)]
struct BuildPreflightFailure {
    reason: pb::LifecycleReason,
    message: String,
    missing_technology_ids: Vec<String>,
    resource_shortfalls: Vec<pb::BuildResourceShortfall>,
}

impl BuildPreflightFailure {
    fn invalid(message: impl Into<String>) -> Self {
        Self { reason: pb::LifecycleReason::InvalidTarget, message: message.into(),
            missing_technology_ids: Vec::new(), resource_shortfalls: Vec::new() }
    }
}

fn check_build_preflight(
    state: &GameState, content: Option<&ContentPack>, intents: &IntentManager,
    build: &pb::BuildIntent, player_id: &str, policy: pb::IntentPolicy,
) -> std::result::Result<(), BuildPreflightFailure> {
    let builder_type = state.entities.iter()
        .find(|entity| entity.id == build.entity_id)
        .map(|entity| entity.entity_type_id.as_str())
        .unwrap_or_default();
    let content = content
        .ok_or_else(|| BuildPreflightFailure::invalid("build unavailable without content pack"))?;
    let builder = content.get(builder_type)
        .ok_or_else(|| BuildPreflightFailure::invalid("unknown builder type"))?;
    let option = builder.builds.iter()
        .find(|option| option.entity_type_id == build.blueprint_id)
        .ok_or_else(|| BuildPreflightFailure::invalid("builder cannot produce requested entity"))?;
    let product = content.get(&build.blueprint_id)
        .ok_or_else(|| BuildPreflightFailure::invalid("unknown build product"))?;
    if let Some(requirement) = &product.requires_technologies {
        let empty = HashSet::new();
        let owned = state.technologies.get(player_id).unwrap_or(&empty);
        if !requirement.is_satisfied_by(owned) {
            return Err(BuildPreflightFailure {
                reason: pb::LifecycleReason::MissingTechnology,
                message: "missing required technology for build".into(),
                missing_technology_ids: missing_build_technologies(requirement, owned),
                resource_shortfalls: Vec::new(),
            });
        }
    }
    if product.build_cost.is_empty() {
        return Err(BuildPreflightFailure::invalid("build product has no build_cost"));
    }
    let funding = logistics::ActionFunding::for_activation(
        &state.entities, content, intents, build.entity_id, player_id, policy,
    );
    let mut shortfalls = Vec::new();
    for (resource, cost) in &product.build_cost {
        let rate = option.spend_rates.get(resource).copied().unwrap_or(1.0);
        if *cost <= 0.0 || !rate.is_finite() || rate <= 0.0 {
            return Err(BuildPreflightFailure::invalid(format!("invalid build cost or spend rate for {resource}")));
        }
        let available = funding.available(resource);
        if available + f64::EPSILON < *cost as f64 {
            shortfalls.push(pb::BuildResourceShortfall {
                resource_type_id: resource.clone(),
                required: *cost as f64,
                available,
            });
        }
    }
    if !shortfalls.is_empty() {
        shortfalls.sort_by(|a, b| a.resource_type_id.cmp(&b.resource_type_id));
        return Err(BuildPreflightFailure {
            reason: pb::LifecycleReason::InsufficientResources,
            message: "insufficient resources for build".into(),
            missing_technology_ids: Vec::new(),
            resource_shortfalls: shortfalls,
        });
    }
    Ok(())
}

fn migrate_legacy_neutral_owners(entities: &mut [pb::Entity]) {
    for entity in entities
        .iter_mut()
        .filter(|entity| entity.owner_player_id == "neutral")
    {
        entity.owner_player_id = if entity.entity_type_id == "raider" {
            crate::spawn_config::RAIDERS_OWNER
        } else {
            UNIVERSE_OWNER
        }
        .to_string();
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    #[test]
    fn restore_migrates_legacy_system_owners() {
        let mut entities = vec![
            pb::Entity {
                entity_type_id: "raider".into(),
                owner_player_id: "neutral".into(),
                ..Default::default()
            },
            pb::Entity {
                entity_type_id: "star_yellow".into(),
                owner_player_id: "neutral".into(),
                ..Default::default()
            },
        ];
        migrate_legacy_neutral_owners(&mut entities);
        assert_eq!(
            entities[0].owner_player_id,
            crate::spawn_config::RAIDERS_OWNER
        );
        assert_eq!(entities[1].owner_player_id, UNIVERSE_OWNER);
    }
}

fn gameplay_entity_ref(entity: &pb::Entity) -> GameplayEntityRef {
    GameplayEntityRef {
        entity_id: entity.id,
        entity_type_id: entity.entity_type_id.clone(),
        owner_player_id: entity.owner_player_id.clone(),
    }
}

/// What a checkpointed colonization channel must still satisfy to resume.
///
/// Returns the target planet and the progress saved with the snapshot. Content
/// decides the option/target type; the live world decides ownership and health.
fn restore_colonize(
    entry: &crate::io::redis::EntityActiveIntent,
    state: &GameState,
    content: &ContentPack,
) -> Option<(u64, f32)> {
    let planet_id = entry.colonize_planet_entity_id?;
    let actor = state.entities.iter().find(|entity| entity.id == entry.entity_id);
    let planet = state.entities.iter().find(|entity| entity.id == planet_id);
    colonize::preflight(actor, planet, &entry.player_id, content).ok()?;
    let progress = entry.snapshot_progress.or(entry.progress).unwrap_or(0.0);
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return None;
    }
    Some((planet_id, progress))
}

/// Typed reason for dropping a checkpointed channel that cannot resume.
/// Content removal or a retargeted option is CONTENT_CHANGED; anything else is
/// a lost endpoint and therefore INTERRUPTED.
fn colonize_drop_reason(
    entry: &crate::io::redis::EntityActiveIntent,
    state: &GameState,
    content: &ContentPack,
) -> pb::ColonizeRejectionReason {
    let actor = state.entities.iter()
        .find(|entity| entity.id == entry.entity_id && entity.owner_player_id == entry.player_id && entity.health > 0.0);
    let Some(actor) = actor else { return pb::ColonizeRejectionReason::Interrupted; };
    let target = entry.colonize_planet_entity_id
        .and_then(|planet_id| state.entities.iter().find(|entity| entity.id == planet_id && entity.health > 0.0));
    let Some(target) = target else { return pb::ColonizeRejectionReason::Interrupted; };
    let option = content.get(&actor.entity_type_id).and_then(|definition| definition.colonizes.as_ref());
    match option {
        Some(option) if option.entity_type_id == target.entity_type_id => pb::ColonizeRejectionReason::Interrupted,
        _ => pb::ColonizeRejectionReason::ContentChanged,
    }
}

fn entity_position(entity: &pb::Entity) -> IntentPoint {
    let position = entity.pos.as_ref();
    IntentPoint {
        x: position.map(|pos| pos.x).unwrap_or(0.0),
        y: position.map(|pos| pos.y).unwrap_or(0.0),
    }
}

fn unix_time_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl Engine {
    async fn publish_script_debug(&mut self) {
        if self.state.tick % u64::from(self.cfg.tps.max(1)) != 0 {
            return;
        }
        let result = async {
            let owner = crate::spawn_config::RAIDERS_OWNER;
            if self.redis.script_debug_enabled(owner).await? {
                let mut snapshot = self.raider_script.debug_snapshot(self.state.tick)?;
                snapshot["game_id"] = serde_json::json!(self.cfg.game_id);
                let owned: Vec<_> = self
                    .state
                    .entities
                    .iter()
                    .filter(|entity| entity.owner_player_id == owner)
                    .take(1025)
                    .collect();
                if owned.len() > 1024 {
                    snapshot["truncated"] = serde_json::json!(true);
                }
                snapshot["entities"] = serde_json::json!(owned
                    .iter()
                    .take(1024)
                    .map(|entity| {
                        serde_json::json!({"id": entity.id.to_string(),
                        "entity_type_id": entity.entity_type_id, "health": entity.health,
                        "position": entity.pos.as_ref().map(|p| [p.x, p.y]),
                        "velocity": entity.vel.as_ref().map(|v| [v.x, v.y])})
                    })
                    .collect::<Vec<_>>());
                self.redis.publish_script_debug(owner, &snapshot).await?;
            }
            anyhow::Ok(())
        }
        .await;
        if let Err(error) = result {
            warn!(?error, "script debug snapshot failed");
        }
    }

    pub async fn new(cfg: GameConfig) -> anyhow::Result<Self> {
        let mut redis = RedisClient::connect(&cfg.redis_url, cfg.game_id.clone()).await?;
        let telemetry = Telemetry::from_env()?;
        if let Some(ref t) = telemetry {
            info!(dataset = t.dataset(), "axiom telemetry enabled");
        }

        // Restore the exact accepted manifest before consulting mutable disk content.
        let content_path = std::path::Path::new(&cfg.content_pack_path);
        let restored_revision = if cfg.restore_gamestate {
            let revision = redis.snapshot_content_revision().await?;
            if revision.as_deref() == Some("") {
                warn!("legacy snapshot has no content revision; adopting current disk manifest once");
            }
            revision.filter(|revision| !revision.is_empty())
        } else { None };
        let startup_revision = if let Some(revision) = restored_revision {
            anyhow::ensure!(redis.accepted_content_revision(&revision).await?,
                "snapshot content revision {revision} has no retained accepted payload");
            Some(crate::content_revision::Revision::load(
                &crate::content_revision::revision_root(content_path), &revision)?)
        } else if !cfg.content_pack_path.is_empty() {
            Some(crate::content_revision::Revision::bootstrap(content_path)?)
        } else { None };
        let content = startup_revision.as_ref().map(|revision| revision.pack.clone());

        let default_stop_radius = cfg.default_stop_radius;
        let default_speed = cfg.default_entity_speed;
        let entity_types = content
            .as_ref()
            .map(|c| c.entity_types.clone())
            .unwrap_or_default();

        if cfg.restore_gamestate {
            // ── Restore mode: load latest snapshot + replay intents since boundary ──
            info!(game_id = %cfg.game_id, "RESTORE_GAMESTATE_ON_RESTART=true; attempting restore");

            if let Some((mut state, boundary, snapshot_collector_states, mut snapshot_convoys, mut snapshot_moves, mut snapshot_sentries, mut snapshot_escorts, snapshot_collections, snapshot_combat_returns)) =
                redis.read_latest_snapshot().await?
            {
                info!(
                    tick = state.tick,
                    boundary = %boundary,
                    entities = state.entities.len(),
                    "restored world from snapshot"
                );

                // Restore per-player sequence numbers and maintained collection orders.
                let tracking = redis.read_all_tracking().await?;
                let mut player_last_seq = HashMap::new();
                for (pid, seq) in &tracking.player_seqs {
                    info!(player_id = %pid, last_seq = seq, "restored player_last_seq");
                    player_last_seq.insert(pid.clone(), *seq);
                }
                let restored_collects: Vec<_> = tracking
                    .active_intents
                    .iter()
                    .filter_map(|entry| {
                        if entry.intent_kind != "collect" {
                            return None;
                        }
                        let snapshot_assignment = snapshot_collector_states
                            .iter()
                            .find(|state| state.entity_id == entry.entity_id)
                            .map(|state| {
                                (
                                    state.assigned_resource_type.clone(),
                                    state.assigned_nearest_compatible,
                                )
                            });
                        let assignment = entry
                            .collect_resource_type_id
                            .clone()
                            .zip(entry.collect_nearest_compatible)
                            .or(snapshot_assignment);
                        let Some((resource_type_id, nearest_compatible)) = assignment else {
                            return None;
                        };
                        let entity = state
                            .entities
                            .iter()
                            .find(|entity| entity.id == entry.entity_id)?;
                        if entity.owner_player_id != entry.player_id {
                            return None;
                        }
                        let content = content.as_ref()?;
                        let collector = content.get(&entity.entity_type_id)?.collector.as_ref()?;
                        let valid_assignment = if nearest_compatible {
                            resource_type_id.is_empty()
                        } else {
                            !resource_type_id.is_empty()
                                && content.get_resource_type(&resource_type_id).is_some()
                                && collector.collects.iter().any(|id| id == &resource_type_id)
                        };
                        valid_assignment.then(|| {
                            (
                                entry.clone(),
                                resource_type_id,
                                nearest_compatible,
                                entity.entity_type_id.clone(),
                            )
                        })
                    })
                    .collect();
                let restored_builds: Vec<_> = tracking
                    .active_intents
                    .iter()
                    .filter_map(|entry| {
                        if !matches!(entry.intent_kind.as_str(), "build" | "upgrade" | "research") {
                            return None;
                        }
                        let blueprint_id = entry.blueprint_id.clone()?;
                        let mut progress = entry.snapshot_progress.unwrap_or(0.0);
                        if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
                            return None;
                        }
                        let entity = state
                            .entities
                            .iter()
                            .find(|entity| entity.id == entry.entity_id)?;
                        if let Some(supply) = entity.supply.as_ref() {
                            if Uuid::parse_str(&entry.intent_id).ok().is_some_and(|id| supply.paid_intent_id == id.as_bytes()) {
                                progress = supply.construction_progress;
                            }
                        }
                        if entity.owner_player_id != entry.player_id {
                            return None;
                        }
                        let content = content.as_ref()?;
                        let builder = content.get(&entity.entity_type_id)?;
                        let valid = match entry.intent_kind.as_str() {
                            "build" => builder.builds.iter().any(|o| o.entity_type_id == blueprint_id) && content.get(&blueprint_id).is_some(),
                            "upgrade" => builder.upgrades.iter().any(|o| o.entity_type_id == blueprint_id) && content.get(&blueprint_id).is_some(),
                            "research" => builder.researches.contains(&blueprint_id) && content.technologies.contains_key(&blueprint_id),
                            _ => false,
                        };
                        if !valid || entry.build_location.as_ref().is_some_and(|p| !p.x.is_finite() || !p.y.is_finite()) { return None; }
                        Some((
                            entry.clone(),
                            blueprint_id,
                            progress,
                            entity.entity_type_id.clone(),
                        ))
                    })
                    .collect();
                // An in-flight colonization restores like a build/upgrade, but only
                // against current content and the live world. Anything invalid is
                // dropped with a typed rejection rather than resumed.
                let restored_colonizes: Vec<_> = tracking
                    .active_intents
                    .iter()
                    .filter_map(|entry| {
                        if entry.intent_kind != "colonize" {
                            return None;
                        }
                        let content = content.as_ref()?;
                        let (planet_id, progress) = restore_colonize(entry, &state, content)?;
                        let entity_type_id = state
                            .entities
                            .iter()
                            .find(|entity| entity.id == entry.entity_id)?
                            .entity_type_id
                            .clone();
                        Some((entry.clone(), planet_id, progress, entity_type_id))
                    })
                    .collect();
                let restored_resupplies: Vec<_> = tracking.active_intents.iter().filter_map(|entry| {
                    if entry.intent_kind != "resupply" { return None; }
                    let saved = entry.resupply.as_ref()?;
                    let order = pb::ResupplyIntent { entity_id: entry.entity_id, depot_id: saved.depot_id,
                        target_amounts: saved.target_amounts.clone() };
                    let actor = state.entities.iter().find(|e| e.id == entry.entity_id && e.owner_player_id == entry.player_id)?;
                    resupply::valid(&state.entities, content.as_ref()?, &order)
                        .then(|| (entry.clone(), order, actor.entity_type_id.clone()))
                }).collect();
                let restored_transfers: Vec<_> = tracking.active_intents.iter().filter_map(|entry| {
                    if entry.intent_kind != "transport" { return None; }
                    let route = entry.transfer_route.as_ref()?;
                    let actor = state.entities.iter().find(|entity| entity.id == entry.entity_id && entity.owner_player_id == entry.player_id)?;
                    Some((entry.clone(), route.clone(), actor.entity_type_id.clone()))
                }).collect();
                // Latest tracking may contain detachments after this checkpoint.
                for order in &mut snapshot_convoys {
                    order.slots.retain(|slot| tracking.active_intents.iter().any(|entry|
                        entry.entity_id == slot.entity_id && entry.intent_kind == "convoy"
                            && entry.intent_id == format_uuid(&order.intent_id)
                            && entry.client_cmd_id == format_uuid(&order.client_cmd_id)
                            && entry.player_id == order.player_id));
                }
                // Validate before computing restored_ids so malformed routes and
                // invalid members lose stale tracking rather than ghost-reconnect.
                snapshot_convoys = if let Some(content) = content.as_ref() {
                    snapshot_convoys.into_iter().filter_map(|order| convoy::recover_convoy(order, &state.entities, &content.entity_types)).collect()
                } else { Vec::new() };
                snapshot_moves.retain(|order| tracking.active_intents.iter().any(|entry|
                    entry.entity_id == order.entity_id && entry.intent_kind == "move"
                        && entry.intent_id == format_uuid(&order.intent_id)));
                for order in &mut snapshot_sentries {
                    order.slots.retain(|slot| tracking.active_intents.iter().any(|entry|
                        entry.entity_id == slot.entity_id && entry.intent_kind == "sentry"
                            && entry.intent_id == format_uuid(&order.intent_id)));
                }
                snapshot_sentries.retain(|order| !order.slots.is_empty());
                for order in &mut snapshot_escorts {
                    order.slots.retain(|slot| tracking.active_intents.iter().any(|entry|
                        entry.entity_id == slot.entity_id && entry.intent_kind == "escort"
                            && entry.intent_id == format_uuid(&order.intent_id)));
                }
                snapshot_escorts.retain(|order| !order.slots.is_empty());
                let restored_ids: HashSet<_> = restored_collects
                    .iter()
                    .map(|(entry, ..)| entry.entity_id)
                    .chain(restored_builds.iter().map(|(entry, ..)| entry.entity_id))
                    .chain(restored_transfers.iter().map(|(entry, ..)| entry.entity_id))
                    .chain(restored_resupplies.iter().map(|(entry, ..)| entry.entity_id))
                    .chain(restored_colonizes.iter().map(|(entry, ..)| entry.entity_id))
                    .chain(snapshot_escorts.iter().flat_map(|order| order.slots.iter().map(|slot| slot.entity_id)))
                    .chain(snapshot_sentries.iter().flat_map(|order| order.slots.iter().map(|slot| slot.entity_id)))
                    .chain(snapshot_moves.iter().map(|order| order.entity_id))
                    .chain(snapshot_convoys.iter().flat_map(|order| order.slots.iter().map(|slot| slot.entity_id)))
                    .collect();
                let mut dropped_colonizes = Vec::new();
                for entry in &tracking.active_intents {
                    if !restored_ids.contains(&entry.entity_id) {
                        if entry.intent_kind == "colonize" {
                            dropped_colonizes.push(entry.clone());
                        }
                        redis.clear_active_intent(entry.entity_id).await?;
                    }
                }

                // Start reading intents from the boundary so any intents that arrived
                // after the snapshot are replayed during the first ticks.
                let last_intent_id = boundary.clone();

                migrate_legacy_neutral_owners(&mut state.entities);
                // Restore joined players from player-owned entities only.
                let joined_players: HashSet<String> = state
                    .entities
                    .iter()
                    .filter_map(|e| {
                        let o = e.owner_player_id.as_str();
                        is_player_owner(o).then(|| o.to_string())
                    })
                    .chain(state.generation.starts.keys().cloned())
                    .collect();
                let spawn_config_restore = load_spawn_config_or_exit(&cfg);
                if let Some(content) = content.as_ref() {
                    spawn_config_restore.validate_content(content)?;
                }

                let mut engine = Self {
                    prev_state: state.clone_for_delta(),
                    state,
                    last_delta_id: if boundary == "0-0" {
                        None
                    } else {
                        Some(boundary)
                    },
                    content,
                    spawn_config: spawn_config_restore,
                    cfg,
                    redis,
                    intents: IntentManager::new(
                        entity_types.clone(),
                        default_stop_radius,
                        default_speed,
                    ),
                    last_intent_id,
                    player_last_seq,
                    lifecycle_emitted: HashSet::new(),
                    last_build_progress_publish_at: Instant::now(),
                    build_progress_stamps: HashMap::new(),
                    previous_build_progress_owners: HashSet::new(),
                    telemetry,
                    joined_players,
                    transport_node_by_entity: HashMap::new(),
                    transport_wait_since_tick_by_entity: HashMap::new(),
                    resource_spend_total: HashMap::new(),
                    resource_gain_total: HashMap::new(),
                    collector_ui_state_by_entity: HashMap::new(),
                    collection_retry_tick_by_entity: HashMap::new(),
                    solar_destination_retry_tick_by_entity: HashMap::new(),
                    prev_collector_ui_state_by_entity: HashMap::new(),
                    combat_effect_ui_state_by_entity: HashMap::new(),
                    prev_combat_effect_ui_state_by_entity: HashMap::new(),
                    combat: CombatSystem::default(),
                    raider_script: RaiderScript::new()?,
                    scenario_runtime: Default::default(),
                    loaded_scenario: None,
                };
                engine.combat.restore_return_positions(snapshot_combat_returns);
                for view in &snapshot_collector_states {
                    if engine.state.entities.iter().any(|entity| entity.id == view.entity_id) {
                        engine.collector_ui_state_by_entity.insert(view.entity_id, CollectorUiState {
                            activity: view.activity.clone(), resource_type: view.resource_type.clone(),
                            effective_rate_per_second: view.effective_rate_per_second,
                            assigned_resource_type: view.assigned_resource_type.clone(),
                            assigned_nearest_compatible: view.assigned_nearest_compatible,
                            receiving_entity_id: view.receiving_entity_id, updated_tick: engine.state.tick,
                            route_block_code: view.route_block_code.clone().unwrap_or_default(),
                        });
                    }
                }
                for (entry, order, entity_type_id) in restored_resupplies {
                    let (Ok(intent_id), Ok(client_cmd_id)) = (Uuid::parse_str(&entry.intent_id), Uuid::parse_str(&entry.client_cmd_id)) else {
                        engine.redis.clear_active_intent(entry.entity_id).await?; continue;
                    };
                    let metadata = IntentMetadata { entity_id: 0, intent_id: intent_id.into_bytes().to_vec(),
                        client_cmd_id: client_cmd_id.into_bytes().to_vec(), player_id: entry.player_id,
                        protocol_version: ENGINE_PROTOCOL_MAJOR, server_tick: entry.started_tick, policy: pb::IntentPolicy::ReplaceActive };
                    engine.intents.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Resupply(order.clone())) }, metadata.clone(), &entity_type_id);
                    engine.redis.persist_active_intent(entry.entity_id, &metadata, "resupply", None, None, None, None).await?;
                    engine.redis.persist_resupply(entry.entity_id, &order).await?;
                }
                for (entry, route, entity_type_id) in restored_transfers {
                    let (Ok(intent_id), Ok(client_cmd_id)) = (Uuid::parse_str(&entry.intent_id), Uuid::parse_str(&entry.client_cmd_id)) else {
                        engine.redis.clear_active_intent(entry.entity_id).await?; continue;
                    };
                    let delivery = pb::DeliverIntent { entity_id: entry.entity_id, target_id: route.target_id,
                        donor_id: route.donor_id, resource_type_ids: route.resource_type_ids };
                    let loaded = engine.state.entities.iter().find(|entity| entity.id == entry.entity_id).is_some_and(|entity|
                        delivery.resource_type_ids.iter().any(|resource| engine.content.as_ref().and_then(|pack| pack.get(&entity.entity_type_id)).is_some_and(|def| transferable_resource(entity, def, resource) > 0.0)));
                    let metadata = IntentMetadata { entity_id: 0, intent_id: intent_id.into_bytes().to_vec(), client_cmd_id: client_cmd_id.into_bytes().to_vec(),
                        player_id: entry.player_id, protocol_version: ENGINE_PROTOCOL_MAJOR, server_tick: entry.started_tick, policy: pb::IntentPolicy::ReplaceActive };
                    engine.intents.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Deliver(delivery.clone())) }, metadata.clone(), &entity_type_id);
                    if loaded {
                        if let Some(active) = engine.intents.active_intents_mut().get_mut(&entry.entity_id) {
                            if let Some(pb::action_state::Exec::Deliver(state)) = active.action.exec.as_mut() { state.returning_to_donor = false; }
                        }
                    }
                    engine.redis.persist_active_intent(entry.entity_id, &metadata, "transport", None, None, None, None).await?;
                    engine.redis.persist_transfer_route(entry.entity_id, &delivery).await?;
                }
                for (entry, resource_type_id, nearest_compatible, entity_type_id) in restored_collects {
                    let (Ok(intent_id), Ok(client_cmd_id)) = (
                        Uuid::parse_str(&entry.intent_id),
                        Uuid::parse_str(&entry.client_cmd_id),
                    ) else {
                        engine.redis.clear_active_intent(entry.entity_id).await?;
                        continue;
                    };
                    let intent = pb::Intent {
                        kind: Some(pb::intent::Kind::Collect(pb::CollectIntent {
                            entity_id: entry.entity_id,
                            client_cmd_id: String::new(),
                            player_id: String::new(),
                            resource_type_id: resource_type_id.clone(),
                            nearest_compatible,
                            travel_plan: entry.collect_travel_plan.as_ref().map(|plan| plan.to_proto()),
                        })),
                    };
                    let metadata = IntentMetadata {
                        entity_id: 0,
                        intent_id: intent_id.into_bytes().to_vec(),
                        client_cmd_id: client_cmd_id.into_bytes().to_vec(),
                        player_id: entry.player_id.clone(),
                        protocol_version: ENGINE_PROTOCOL_MAJOR,
                        server_tick: entry.started_tick,
                        policy: pb::IntentPolicy::ReplaceActive,
                    };
                    engine
                        .intents
                        .try_activate(intent, metadata.clone(), &entity_type_id);
                    if let Some(saved) = collection_routes::restore_order(&entry, &snapshot_collections) {
                        if let Some(active) = engine.intents.current_action.get_mut(&entry.entity_id) {
                            active.action.exec = Some(pb::action_state::Exec::Collect(saved));
                        }
                    }
                    engine
                        .redis
                        .persist_active_intent(
                            entry.entity_id,
                            &metadata,
                            "collect",
                            None,
                            Some((resource_type_id, nearest_compatible, entry.collect_travel_plan.as_ref().map(|plan| plan.to_proto()))),
                            None,
                            None,
                        )
                        .await?;
                }
                for (entry, blueprint_id, progress, entity_type_id) in restored_builds {
                    let (Ok(intent_id), Ok(client_cmd_id)) = (
                        Uuid::parse_str(&entry.intent_id),
                        Uuid::parse_str(&entry.client_cmd_id),
                    ) else {
                        engine.redis.clear_active_intent(entry.entity_id).await?;
                        continue;
                    };
                    let kind = match entry.intent_kind.as_str() {
                        "upgrade" => pb::intent::Kind::Upgrade(pb::UpgradeIntent { entity_id: entry.entity_id, target_entity_type_id: blueprint_id.clone() }),
                        "research" => pb::intent::Kind::Research(pb::ResearchIntent { entity_id: entry.entity_id, technology_id: blueprint_id.clone() }),
                        _ => pb::intent::Kind::Build(pb::BuildIntent {
                            entity_id: entry.entity_id, blueprint_id: blueprint_id.clone(),
                            location: entry.build_location.as_ref().map(|p| pb::Vec2 {x:p.x,y:p.y}),
                            client_cmd_id: String::new(), player_id: String::new(),
                        }),
                    };
                    let intent = pb::Intent { kind: Some(kind) };
                    let metadata = IntentMetadata {
                        entity_id: 0,
                        intent_id: intent_id.into_bytes().to_vec(),
                        client_cmd_id: client_cmd_id.into_bytes().to_vec(),
                        player_id: entry.player_id,
                        protocol_version: ENGINE_PROTOCOL_MAJOR,
                        server_tick: entry.started_tick,
                        policy: pb::IntentPolicy::ReplaceActive,
                    };
                    engine
                        .intents
                        .try_activate(intent, metadata.clone(), &entity_type_id);
                    if entry.intent_kind == "upgrade" {
                        if let Some(entity) = engine.state.entities.iter_mut().find(|e| e.id == entry.entity_id) {
                            state::set_channel(entity, Some("upgrade"));
                        }
                    }
                    if let Some(active) = engine.intents.active_intents_mut().get_mut(&entry.entity_id) {
                        match active.action.exec.as_mut() {
                            Some(pb::action_state::Exec::Build(state)) => state.progress = progress,
                            Some(pb::action_state::Exec::Upgrade(state)) => state.progress = progress,
                            Some(pb::action_state::Exec::Research(state)) => state.progress = progress,
                            _ => {}
                        }
                    }
                    engine
                        .redis
                        .persist_active_intent(
                            entry.entity_id,
                            &metadata,
                            &entry.intent_kind,
                            None,
                            None,
                            Some((blueprint_id.clone(), entry.build_location.clone(), progress)),
                            None,
                        )
                        .await?;
                }
                for (entry, planet_id, progress, entity_type_id) in restored_colonizes {
                    let (Ok(intent_id), Ok(client_cmd_id)) = (
                        Uuid::parse_str(&entry.intent_id),
                        Uuid::parse_str(&entry.client_cmd_id),
                    ) else {
                        engine.redis.clear_active_intent(entry.entity_id).await?;
                        continue;
                    };
                    let intent = pb::Intent {
                        kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
                            entity_id: entry.entity_id,
                            planet_entity_id: planet_id,
                        })),
                    };
                    let metadata = IntentMetadata {
                        entity_id: entry.entity_id,
                        intent_id: intent_id.into_bytes().to_vec(),
                        client_cmd_id: client_cmd_id.into_bytes().to_vec(),
                        player_id: entry.player_id,
                        protocol_version: ENGINE_PROTOCOL_MAJOR,
                        server_tick: entry.started_tick,
                        policy: pb::IntentPolicy::ReplaceActive,
                    };
                    engine
                        .intents
                        .try_activate(intent, metadata.clone(), &entity_type_id);
                    if let Some(entity) = engine.state.entities.iter_mut().find(|e| e.id == entry.entity_id) {
                        state::set_channel(entity, Some("colonize"));
                    }
                    if let Some(active) = engine.intents.active_intents_mut().get_mut(&entry.entity_id) {
                        if let Some(pb::action_state::Exec::Colonize(state)) = active.action.exec.as_mut() {
                            state.progress = progress;
                        }
                    }
                    engine
                        .redis
                        .persist_active_intent(
                            entry.entity_id,
                            &metadata,
                            "colonize",
                            None,
                            None,
                            None,
                            Some(planet_id),
                        )
                        .await?;
                }
                for entry in dropped_colonizes {
                    if let Some(entity) = engine.state.entities.iter_mut().find(|e| e.id == entry.entity_id) {
                        state::set_channel(entity, None);
                    }
                    // A channel that no longer matches content or the world is
                    // dropped with a typed reason instead of vanishing.
                    let (Ok(intent_id), Ok(client_cmd_id)) = (
                        Uuid::parse_str(&entry.intent_id),
                        Uuid::parse_str(&entry.client_cmd_id),
                    ) else {
                        continue;
                    };
                    let metadata = IntentMetadata {
                        entity_id: entry.entity_id,
                        intent_id: intent_id.into_bytes().to_vec(),
                        client_cmd_id: client_cmd_id.into_bytes().to_vec(),
                        player_id: entry.player_id.clone(),
                        protocol_version: ENGINE_PROTOCOL_MAJOR,
                        server_tick: entry.started_tick,
                        policy: pb::IntentPolicy::ReplaceActive,
                    };
                    let reason = engine
                        .content
                        .as_ref()
                        .map_or(pb::ColonizeRejectionReason::ContentChanged, |content| {
                            colonize_drop_reason(&entry, &engine.state, content)
                        });
                    if let Err(error) = engine
                        .emit_colonize_rejection(
                            &metadata,
                            entry.colonize_planet_entity_id,
                            reason,
                            pb::LifecycleState::Canceled,
                            pb::LifecycleReason::Interrupted,
                            engine.state.tick,
                        )
                        .await
                    {
                        warn!(?error, entity_id = entry.entity_id, "failed to publish colonization restore rejection");
                    }
                }
                engine.restore_move_orders(snapshot_moves).await?;
                engine.restore_convoys(snapshot_convoys).await?;
                engine.restore_sentries(snapshot_sentries).await?;
                engine.restore_escorts(snapshot_escorts).await?;
                colonize::restore_activity(&mut engine.state.entities, &engine.intents);
                for id in engine.intents.active_intents().keys() {
                    engine.combat.cancel_return(*id);
                }
                for id in engine.intents.sentry_member_ids().into_iter().chain(engine.intents.escort_member_ids()) {
                    engine.combat.cancel_return(id);
                }
                engine.hydrate_entity_health_if_missing();
                if let Some(revision) = startup_revision {
                    engine.bootstrap_content_revision(revision).await?;
                } else {
                    let snap_boundary = engine.last_delta_id.as_deref().unwrap_or("0-0");
                    engine.redis.publish_snapshot(
                        &engine.state, &engine.resource_spend_total, &engine.resource_gain_total, snap_boundary,
                        engine.collector_states_for_stream(), engine.combat_effect_states_for_stream(),
                        engine.intents.convoys.clone(), engine.intents.move_orders_for_snapshot(),
                        engine.intents.sentries.clone(), engine.intents.escorts.clone(),
                        engine.intents.collection_orders_for_snapshot(),
                        engine.combat.return_positions_for_snapshot(),
                    ).await?;
                }
                let build_progress = engine.construction_progress_for_snapshot();
                engine
                    .redis
                    .checkpoint_construction_progress(&build_progress)
                    .await?;
                engine.initialize_runtime(true).await?;
                return Ok(engine);
            }

            warn!("no snapshot found in Redis; falling back to fresh world");
            // Fall through to clean-start path
        }

        // ── Clean-start mode (default): flush Redis and generate fresh world ──
        info!(game_id = %cfg.game_id, "clean start; flushing game streams");
        redis.flush_game_streams().await?;

        let spawn_config = load_spawn_config_or_exit(&cfg);
        info!(
            path = %cfg.spawn_config_path,
            loadouts = spawn_config.loadouts.len(),
            "loaded spawn config"
        );

        if let Some(content) = content.as_ref() {
            spawn_config.validate_content(content)?;
        }
        let mut state = init_world(&spawn_config);
        if let Some(content) = content.as_ref() {
            spawn_celestial_field(
                &mut state.entities,
                content,
                &spawn_config,
                &mut rand::thread_rng(),
            );
        }
        info!(
            "Initialized world: entities={}, tps={}, friction={}",
            state.entities.len(),
            cfg.tps,
            cfg.friction
        );

        let mut engine = Self {
            prev_state: state.clone_for_delta(),
            state,
            last_delta_id: None,
            content,
            spawn_config,
            cfg,
            redis,
            intents: IntentManager::new(entity_types, default_stop_radius, default_speed),
            // Stream is empty after flush, so "0-0" is correct
            last_intent_id: "0-0".to_string(),
            player_last_seq: HashMap::new(),
            lifecycle_emitted: HashSet::new(),
            last_build_progress_publish_at: Instant::now(),
            build_progress_stamps: HashMap::new(),
            previous_build_progress_owners: HashSet::new(),
            telemetry,
            joined_players: HashSet::new(),
            transport_node_by_entity: HashMap::new(),
            transport_wait_since_tick_by_entity: HashMap::new(),
            resource_spend_total: HashMap::new(),
            resource_gain_total: HashMap::new(),
            collector_ui_state_by_entity: HashMap::new(),
            collection_retry_tick_by_entity: HashMap::new(),
            solar_destination_retry_tick_by_entity: HashMap::new(),
            prev_collector_ui_state_by_entity: HashMap::new(),
            combat_effect_ui_state_by_entity: HashMap::new(),
            prev_combat_effect_ui_state_by_entity: HashMap::new(),
            combat: CombatSystem::default(),
            raider_script: RaiderScript::new()?,
            scenario_runtime: Default::default(),
            loaded_scenario: None,
        };
        if let Some(revision) = startup_revision {
            engine.bootstrap_content_revision(revision).await?;
        } else {
            engine.redis.publish_snapshot(&engine.state, &engine.resource_spend_total, &engine.resource_gain_total,
                "0-0", Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new()).await?;
        }
        engine.initialize_runtime(false).await?;
        Ok(engine)
    }

    /// M6: Spawn for one player on join (idempotent), near a random planet.
    fn ensure_spawned(&mut self, player_id: &str) -> Result<()> {
        if self.scenario_runtime.scenario_id.is_some() {
            return Ok(());
        }
        if self.joined_players.contains(player_id)
            || self.state.generation.starts.contains_key(player_id)
        {
            self.state.generation.pending.remove(player_id);
            return Ok(());
        }
        let content = self
            .content
            .as_ref()
            .ok_or_else(|| anyhow!("no content pack loaded"))?;
        if !self.state.generation.pending.contains_key(player_id) {
            let loadout_index = rand::thread_rng().gen_range(0..self.spawn_config.loadouts.len());
            self.state.generation.pending.insert(
                player_id.to_string(),
                generation::PendingStart {
                    loadout_index,
                    ..Default::default()
                },
            );
        }
        let revision = generation::start_revision(&self.state, &self.spawn_config);
        let pending = &self.state.generation.pending[player_id];
        if pending.last_revision == Some(revision) {
            return Ok(());
        }
        let index = pending.loadout_index;
        self.state
            .generation
            .pending
            .get_mut(player_id)
            .unwrap()
            .last_revision = Some(revision);
        match generation::spawn_player(
            &mut self.state,
            content,
            &self.spawn_config,
            player_id,
            index,
            &mut rand::thread_rng(),
        ) {
            Ok(()) => {
                self.joined_players.insert(player_id.to_string());
                info!(player_id, "committed player start");
                Ok(())
            }
            Err(error) => {
                self.state
                    .generation
                    .pending
                    .get_mut(player_id)
                    .unwrap()
                    .error = Some(error.to_string());
                Err(error)
            }
        }
    }

    async fn process_pending_starts(&mut self) {
        while let Ok(Some(player_id)) = self.redis.pop_next_pending_join().await {
            if self.scenario_runtime.scenario_id.is_none()
                && !self.joined_players.contains(&player_id)
                && !self.state.generation.pending.contains_key(&player_id)
            {
                let loadout_index =
                    rand::thread_rng().gen_range(0..self.spawn_config.loadouts.len());
                self.state.generation.pending.insert(
                    player_id,
                    generation::PendingStart {
                        loadout_index,
                        ..Default::default()
                    },
                );
            }
        }
        let players: Vec<_> = self.state.generation.pending.keys().cloned().collect();
        for player_id in players {
            if let Err(error) = self.ensure_spawned(&player_id) {
                warn!(player_id, %error, "player join remains pending");
            }
        }
    }

    fn spawn_raiders_at_random_map_locations(&mut self, requested: usize) -> usize {
        const MAX_TERMINAL_RAIDER_SPAWN: usize = 1_000;
        let Some(content) = self.content.as_ref() else {
            warn!("skipping terminal raider spawn: no content pack loaded");
            return 0;
        };
        let Some(definition) = content.get("raider") else {
            warn!("skipping terminal raider spawn: raider type is missing from content");
            return 0;
        };

        // This is an explicit diagnostic command, so it intentionally bypasses
        // the regular AI's `max_raiders` limit. The API and this guard keep an
        // accidental request bounded.
        let count = requested.min(MAX_TERMINAL_RAIDER_SPAWN);

        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for entity in &self.state.entities {
            let Some(position) = entity.pos.as_ref() else {
                continue;
            };
            if !position.x.is_finite() || !position.y.is_finite() {
                continue;
            }
            min_x = min_x.min(position.x);
            max_x = max_x.max(position.x);
            min_y = min_y.min(position.y);
            max_y = max_y.max(position.y);
        }
        if !min_x.is_finite() {
            min_x = -50_000.0;
            max_x = 50_000.0;
            min_y = -50_000.0;
            max_y = 50_000.0;
        }
        let padding = (max_x - min_x).max(max_y - min_y).max(10_000.0) * 0.05;
        let (min_x, max_x) = (min_x - padding, max_x + padding);
        let (min_y, max_y) = (min_y - padding, max_y + padding);

        let next_id = state::next_unit_id(&self.state.entities);
        let health = definition.health.max(0.0);
        let mut rng = rand::thread_rng();
        for offset in 0..count {
            self.state.entities.push(pb::Entity {
                id: next_id.saturating_add(offset as u64),
                entity_type_id: "raider".to_string(),
                pos: Some(pb::Vec2 {
                    x: rng.gen_range(min_x..=max_x),
                    y: rng.gen_range(min_y..=max_y),
                }),
                vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                force: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                owner_player_id: crate::spawn_config::RAIDERS_OWNER.to_string(),
                health,
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: initial_resource_inventory(definition),
            });
        }
        info!(
            requested,
            spawned = count,
            min_x,
            max_x,
            min_y,
            max_y,
            "spawned terminal raiders at random map locations"
        );
        count
    }

    async fn process_pending_raider_spawns(&mut self) {
        while let Ok(Some(count)) = self.redis.pop_next_pending_raider_spawn().await {
            if self.scenario_runtime.scenario_id.is_none() { self.spawn_raiders_at_random_map_locations(count); }
        }
    }

    /// M4: Resolve entity_type_id for the target entity of an intent.
    fn resolve_entity_type_id(&self, intent: &pb::Intent) -> String {
        let entity_id = match intent.kind.as_ref() {
            Some(pb::intent::Kind::Move(m)) => m.entity_id,
            Some(pb::intent::Kind::Attack(a)) => a.entity_id,
            Some(pb::intent::Kind::Build(b)) => b.entity_id,
            Some(pb::intent::Kind::Collect(c)) => c.entity_id,
            Some(pb::intent::Kind::Repair(r)) => r.entity_id,
            Some(pb::intent::Kind::Upgrade(u)) => u.entity_id,
            Some(pb::intent::Kind::Research(r)) => r.entity_id,
            Some(pb::intent::Kind::Deliver(d)) => d.entity_id,
            Some(pb::intent::Kind::Resupply(r)) => r.entity_id,
            Some(pb::intent::Kind::Colonize(c)) => c.entity_id,
            None => return String::new(),
        };
        self.state
            .entities
            .iter()
            .find(|e| e.id == entity_id)
            .map(|e| e.entity_type_id.clone())
            .unwrap_or_default()
    }

    fn record_resource_spend(&mut self, player_id: &str, resource_type: &str, amount: f32) {
        if amount.is_finite() && amount > 0.0 {
            *self
                .resource_spend_total
                .entry((player_id.to_string(), resource_type.to_string()))
                .or_insert(0.0) += amount as f64;
        }
    }

    fn action_donor_ids(&self, actor_id: u64, player_id: &str) -> Vec<u64> {
        resource_donor_ids(&self.state.entities, self.content.as_ref(), actor_id, player_id)
    }

    fn spend_action_resources(&mut self, actor_id: u64, player_id: &str, costs: &HashMap<String, f32>) -> bool {
        if self.state.entities.iter().find(|e| e.id == actor_id).and_then(|e| e.supply.as_ref()).is_some_and(|s| !s.operational) { return false; }
        let donor_ids = self.action_donor_ids(actor_id, player_id);
        let missing = self.content.as_ref().map(|content|
            logistics::missing_resources(&self.state.entities, content, donor_ids.first().copied(), costs))
            .unwrap_or_else(|| costs.keys().cloned().collect());
        if !pay_resources_from_donors(&mut self.state.entities, self.content.as_ref(), &donor_ids, costs) {
            if let Some(entity) = self.state.entities.iter_mut().find(|e| e.id == actor_id) {
                let status = entity.supply.get_or_insert_with(Default::default);
                status.missing_resources = missing;
                status.waiting_for = match self.intents.active_intents().get(&actor_id).and_then(|a| a.action.exec.as_ref()) {
                    Some(pb::action_state::Exec::Research(_)) => "research",
                    Some(pb::action_state::Exec::Repair(_)) => "repair",
                    _ => "construction",
                }.into();
            }
            return false;
        }
        for (resource, amount) in costs {
            self.record_resource_spend(player_id, resource, *amount);
        }
        true
    }

    /// Debit one depot atomically. Shortage pauses powered capabilities, never damages hulls.
    async fn maintain_depot_operations(&mut self, dt: f32) -> HashMap<u64, Vec<String>> {
        let Some(content) = self.content.clone() else {
            return HashMap::new();
        };
        let upgrading = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(id, a)| {
                matches!(a.action.exec, Some(pb::action_state::Exec::Upgrade(_) | pb::action_state::Exec::Colonize(_))).then_some(*id)
            })
            .collect();
        for (owner, r, n) in logistics::operate(&mut self.state.entities, &content, dt, &upgrading)
        {
            self.record_resource_spend(&owner, &r, n);
        }
        HashMap::new()
    }

    /// Upgrade and Colonize channels are entirely inactive: no passive
    /// economy, collection, refinery, radiation, or autonomous combat effects.
    fn is_channeling(&self, entity_id: u64) -> bool {
        self.intents
            .active_intents()
            .get(&entity_id)
            .is_some_and(|active| {
                matches!(
                    active.action.exec.as_ref(),
                    Some(pb::action_state::Exec::Upgrade(_) | pb::action_state::Exec::Colonize(_))
                )
            })
    }

    async fn cancel_colonize(&mut self, actor_id: u64, planet_id: u64, reason: pb::ColonizeRejectionReason) {
        self.build_progress_stamps.remove(&actor_id);
        if let Some(metadata) = colonize::finish_channel(&mut self.state.entities, &mut self.intents, actor_id) {
            let _ = self.redis.clear_active_intent(actor_id).await;
            if let Err(error) = self.emit_colonize_rejection(&metadata, Some(planet_id), reason,
                pb::LifecycleState::Canceled, pb::LifecycleReason::Interrupted, self.state.tick).await {
                warn!(?error, actor_id, "failed to publish colonize cancellation");
            }
        }
    }

    async fn advance_colonizes(&mut self, dt: f32, by_id: &HashMap<u64, usize>) {
        let Some(content) = self.content.as_ref() else { return; };
        let effects = colonize::step(&self.state.entities, content, &mut self.intents, by_id, dt);
        for effect in effects {
            if let colonize::Step::Cancel(id, planet, reason) = effect {
                self.cancel_colonize(id, planet, reason).await;
            }
        }
        // Progress is persisted in advance_builds' existing batch, not another
        // per-tick Redis request. Snapshot progress remains the restore authority.
    }

    async fn complete_colonizes(&mut self) -> Vec<u64> {
        let Some(content) = self.content.as_ref() else { return Vec::new(); };
        let effects = colonize::complete_ready(&mut self.state.entities, content, &mut self.intents);
        let mut consumed = Vec::new();
        for effect in effects {
            let id = effect.actor_id;
            self.build_progress_stamps.remove(&id);
            let _ = self.redis.clear_active_intent(id).await;
            if let Some(reason) = effect.rejection {
                if let Err(error) = self.emit_colonize_rejection(&effect.metadata, Some(effect.planet_id), reason,
                    pb::LifecycleState::Canceled, pb::LifecycleReason::Interrupted, self.state.tick).await {
                    warn!(?error, id, "failed to publish colonize cancellation");
                }
                continue;
            }
            consumed.push(id);
            self.clear_fractional_for_entity(id);
            self.transport_node_by_entity.retain(|actor, source| *actor != id && *source != effect.planet_id && *source != id);
            self.transport_wait_since_tick_by_entity.remove(&id);
            self.collection_retry_tick_by_entity.remove(&id);
            self.solar_destination_retry_tick_by_entity.remove(&id);
            self.combat_effect_ui_state_by_entity.remove(&id);
            if let Some(event) = colonize::lifecycle_event(&mut self.lifecycle_emitted, &effect.metadata,
                Some(effect.planet_id), None, pb::LifecycleState::Finished, pb::LifecycleReason::None, self.state.tick) {
                if let Err(error) = self.publish_lifecycle_event(event).await {
                    warn!(?error, id, "failed to publish colonize completion");
                }
            }
        }
        consumed
    }

    /// Advance active production and upgrade channels, charging their
    /// content-defined resource rates. Builds spawn a product; upgrades
    /// transform their source entity in place.
    async fn advance_builds(&mut self, dt: f32) {
        let Some(content) = self.content.clone() else {
            return;
        };
        let mut updates = Vec::new();
        let mut progress_updates = Vec::new();
        for (entity_id, active) in self.intents.active_intents() {
            let (target_entity_type_id, old_progress, is_upgrade) =
                match active.action.exec.as_ref() {
                    Some(pb::action_state::Exec::Colonize(channel)) => {
                        progress_updates.push(colonize::progress_update(*entity_id, channel.progress));
                        continue;
                    }
                    Some(pb::action_state::Exec::Build(build)) => {
                        (build.blueprint_id.as_str(), build.progress, false)
                    }
                    Some(pb::action_state::Exec::Upgrade(upgrade)) => (
                        upgrade.target_entity_type_id.as_str(),
                        upgrade.progress,
                        true,
                    ),
                    _ => continue,
                };
            if target_entity_type_id.is_empty() {
                continue;
            }
            let Some(builder) = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == *entity_id)
            else {
                continue;
            };
            let Some(builder_def) = content.get(&builder.entity_type_id) else {
                continue;
            };
            let option = if is_upgrade {
                builder_def
                    .upgrades
                    .iter()
                    .find(|option| option.entity_type_id == target_entity_type_id)
                    .map(|option| option.spend_rates.clone())
            } else {
                builder_def
                    .builds
                    .iter()
                    .find(|option| option.entity_type_id == target_entity_type_id)
                    .map(|option| option.spend_rates.clone())
            };
            let Some(rates) = option else {
                continue;
            };
            let Some(product_def) = content.get(target_entity_type_id) else {
                continue;
            };
            let duration = if is_upgrade {
                builder_def.upgrades.iter().find(|o| o.entity_type_id == target_entity_type_id).and_then(|o| o.duration_seconds)
            } else {
                builder_def.builds.iter().find(|o| o.entity_type_id == target_entity_type_id).and_then(|o| o.duration_seconds)
            }.unwrap_or_else(|| product_def.build_cost.iter().map(|(r,c)| c / rates.get(r).copied().unwrap_or(1.0)).fold(0.0f32, f32::max));
            if duration > 0.0 {
                updates.push((
                    *entity_id,
                    active.metadata.player_id.clone(),
                    target_entity_type_id.to_string(),
                    old_progress,
                    duration,
                    rates,
                    product_def.build_cost.clone(),
                    is_upgrade,
                ));
            }
        }

        updates.sort_by_key(|job| job.0);
        let mut completed = Vec::new();
        for (
            entity_id,
            player_id,
            target_entity_type_id,
            old_progress,
            duration,
            _rates,
            costs,
            is_upgrade,
        ) in updates
        {
            if !is_upgrade && self.state.entities.iter().find(|e| e.id == entity_id).and_then(|e| e.supply.as_ref()).is_some_and(|s| !s.operational) { continue; }
            let new_progress = (old_progress + dt / duration).min(1.0);
            // Payment and progress are checkpointed in the same entity snapshot as stock.
            // Cancellation/destruction after payment does not refund construction materials.
            let intent_id = self.intents.active_intents().get(&entity_id).unwrap().metadata.intent_id.clone();
            let source = self.action_donor_ids(entity_id, &player_id).first().copied();
            let Some(paid_now) = logistics::charge_construction(&mut self.state.entities, self.content.as_ref().unwrap(), source, entity_id, &costs, &intent_id, new_progress) else { continue; };
            if paid_now { for (resource, amount) in &costs { self.record_resource_spend(&player_id, resource, *amount); } }
            if let Some(active) = self.intents.active_intents_mut().get_mut(&entity_id) {
                match active.action.exec.as_mut() {
                    Some(pb::action_state::Exec::Build(build)) if !is_upgrade => {
                        build.progress = new_progress;
                    }
                    Some(pb::action_state::Exec::Upgrade(upgrade)) if is_upgrade => {
                        upgrade.progress = new_progress;
                    }
                    _ => continue,
                }
            }
            progress_updates.push(ConstructionProgressUpdate {
                entity_id,
                intent_kind: if is_upgrade { "upgrade" } else { "build" },
                target_entity_type_id: target_entity_type_id.clone(),
                progress: new_progress,
            });
            self.build_progress_stamps.insert(entity_id,
                (target_entity_type_id.clone(), new_progress, current_unix_ms()));
            if new_progress >= 1.0 {
                completed.push((entity_id, player_id, target_entity_type_id, is_upgrade));
            }
        }

        progress_updates.sort_unstable_by_key(|update| update.entity_id);
        if let Err(error) = self
            .redis
            .update_construction_progress_batch(&progress_updates)
            .await
        {
            warn!(?error, "failed to update build progress tracking");
        }

        for (builder_id, player_id, target_entity_type_id, is_upgrade) in completed {
            if is_upgrade {
                let Some(target_def) = content.get(&target_entity_type_id) else {
                    continue;
                };
                let Some(entity) = self
                    .state
                    .entities
                    .iter_mut()
                    .find(|entity| entity.id == builder_id)
                else {
                    continue;
                };
                let source_health = content
                    .get(&entity.entity_type_id)
                    .map(|definition| definition.health.max(0.0))
                    .unwrap_or(0.0);
                let health_fraction = if source_health > 0.0 {
                    (entity.health / source_health).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                entity.entity_type_id = target_entity_type_id;
                entity.health = target_def.health.max(0.0) * health_fraction;
                state::set_channel(entity, None);
                entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
                entity.force = Some(pb::Vec2 { x: 0.0, y: 0.0 });
                if let Some(metadata) = self.intents.finish(builder_id) {
                    let _ = self.redis.clear_active_intent(builder_id).await;
                    let _ = self
                        .emit_lifecycle_event(
                            &metadata,
                            pb::LifecycleState::Finished,
                            pb::LifecycleReason::None,
                            self.state.tick,
                        )
                        .await;
                }
                continue;
            }
            let Some(builder) = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == builder_id)
                .cloned()
            else {
                continue;
            };
            let Some(pos) = builder.pos else { continue };
            let next_id = state::next_unit_id(&self.state.entities);
            let angle = (next_id as f32 * 2.399_963_1) % std::f32::consts::TAU;
            let (Some(builder_def), Some(product_def)) = (
                content.get(&builder.entity_type_id),
                content.get(&target_entity_type_id),
            ) else {
                continue;
            };
            let spawn_distance = builder_def.hull_radius + product_def.hull_radius;
            let health = product_def.health.max(0.0);
            self.state.entities.push(pb::Entity {
                id: next_id,
                entity_type_id: target_entity_type_id,
                pos: Some(pb::Vec2 {
                    x: pos.x + angle.cos() * spawn_distance,
                    y: pos.y + angle.sin() * spawn_distance,
                }),
                vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                force: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                owner_player_id: player_id,
                health,
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: initial_resource_inventory(product_def),
            });
            if let Some(metadata) = self.intents.finish(builder_id) {
                let _ = self.redis.clear_active_intent(builder_id).await;
                let _ = self
                    .emit_lifecycle_event(
                        &metadata,
                        pb::LifecycleState::Finished,
                        pb::LifecycleReason::None,
                        self.state.tick,
                    )
                    .await;
            }
        }
    }

    /// Advance research channels. Research shares the construction spending
    /// model but completion changes player state rather than spawning a unit.
    async fn advance_research(&mut self, dt: f32) {
        let Some(content) = self.content.clone() else {
            return;
        };
        let mut completed = Vec::new();
        let mut jobs: Vec<_> = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(entity_id, active)| {
                let Some(pb::action_state::Exec::Research(research)) = active.action.exec.as_ref()
                else {
                    return None;
                };
                Some((
                    *entity_id,
                    active.metadata.player_id.clone(),
                    research.technology_id.clone(),
                    research.progress,
                ))
            })
            .collect();
        jobs.sort_by_key(|job| job.0);
        for (entity_id, player_id, technology_id, old_progress) in jobs {
            let Some(technology) = content.technologies.get(&technology_id) else {
                continue;
            };
            let duration = technology
                .research_cost
                .iter()
                .filter_map(|(resource, cost)| {
                    (*cost > 0.0).then(|| {
                        *cost
                            / technology
                                .research_rates
                                .get(resource)
                                .copied()
                                .unwrap_or(1.0)
                    })
                })
                .fold(0.0f32, f32::max);
            if duration <= 0.0 {
                continue;
            }
            let new_progress = (old_progress + dt / duration).min(1.0);
            let old_elapsed = old_progress * duration;
            let new_elapsed = new_progress * duration;
            let mut tick_costs = HashMap::new();
            for (resource, cost) in &technology.research_cost {
                let rate = technology
                    .research_rates
                    .get(resource)
                    .copied()
                    .unwrap_or(1.0);
                let amount =
                    ((new_elapsed * rate).min(*cost) - (old_elapsed * rate).min(*cost)).max(0.0);
                if amount > 0.0 {
                    tick_costs.insert(resource.clone(), amount);
                }
            }
            if !self.spend_action_resources(entity_id, &player_id, &tick_costs) {
                continue;
            }
            if let Some(entity) = self.state.entities.iter_mut().find(|e| e.id == entity_id) {
                let status = entity.supply.get_or_insert_with(Default::default);
                status.paid_intent_id = self.intents.active_intents().get(&entity_id).unwrap().metadata.intent_id.clone();
                status.construction_progress = new_progress;
            }
            if let Some(active) = self.intents.active_intents_mut().get_mut(&entity_id) {
                if let Some(pb::action_state::Exec::Research(research)) =
                    active.action.exec.as_mut()
                {
                    research.progress = new_progress;
                }
            }
            self.build_progress_stamps.insert(entity_id,
                (technology_id.clone(), new_progress, current_unix_ms()));
            if let Err(error) = self
                .redis
                .update_construction_progress(entity_id, "research", &technology_id, new_progress)
                .await
            {
                warn!(
                    ?error,
                    entity_id, "failed to update research progress tracking"
                );
            }
            if new_progress >= 1.0 {
                completed.push((entity_id, player_id, technology_id));
            }
        }
        for (entity_id, player_id, technology_id) in completed {
            self.state
                .technologies
                .entry(player_id)
                .or_default()
                .insert(technology_id);
            if let Some(metadata) = self.intents.finish(entity_id) {
                if let Err(error) = self.redis.clear_active_intent(entity_id).await {
                    warn!(
                        ?error,
                        entity_id, "failed to clear completed research tracking"
                    );
                }
                if let Err(error) = self
                    .emit_lifecycle_event(
                        &metadata,
                        pb::LifecycleState::Finished,
                        pb::LifecycleReason::None,
                        self.state.tick,
                    )
                    .await
                {
                    warn!(
                        ?error,
                        entity_id, "failed to emit completed research lifecycle event"
                    );
                }
            }
        }
    }

    fn clear_fractional_for_entity(&mut self, entity_id: u64) {
        self.collector_ui_state_by_entity.remove(&entity_id);
    }

    fn set_collector_ui_state(
        &mut self,
        entity_id: u64,
        activity: &str,
        resource_type: &str,
        effective_rate_per_second: f32,
    ) {
        let (assigned_resource_type, assigned_nearest_compatible) = self
            .intents
            .active_collect_assignment(entity_id)
            .unwrap_or_default();
        self.collector_ui_state_by_entity.insert(
            entity_id,
            CollectorUiState {
                activity: activity.to_string(),
                resource_type: resource_type.to_string(),
                effective_rate_per_second: effective_rate_per_second.max(0.0),
                assigned_resource_type,
                assigned_nearest_compatible,
                receiving_entity_id: None,
                route_block_code: String::new(),
                updated_tick: self.state.tick,
            },
        );
    }

    fn hydrate_entity_health_if_missing(&mut self) {
        let Some(content) = self.content.as_ref() else {
            return;
        };
        if self.state.entities.is_empty() {
            return;
        }
        if !self
            .state
            .entities
            .iter()
            .all(|entity| entity.health <= 0.0)
        {
            return;
        }
        for entity in &mut self.state.entities {
            if let Some(def) = content.get(&entity.entity_type_id) {
                entity.health = def.health.max(0.0);
            }
        }
        self.prev_state = self.state.clone_for_delta();
    }

    fn build_resource_node_snapshots(&self) -> Vec<ResourceNodeSnapshot> {
        let Some(content) = self.content.as_ref() else {
            return Vec::new();
        };
        let mut nodes = Vec::new();
        for e in &self.state.entities {
            if self.is_channeling(e.id) || e.resource_deposit.as_ref().is_some_and(|deposit| deposit.remaining <= 0.0) {
                continue;
            }
            let Some(pos) = e.pos.as_ref() else {
                continue;
            };
            let Some(entity_type) = content.get(&e.entity_type_id) else {
                continue;
            };
            let Some(node) = entity_type.resource_node.as_ref() else {
                continue;
            };
            nodes.push(ResourceNodeSnapshot {
                id: e.id,
                x: pos.x,
                y: pos.y,
                resource_type: node.resource_type.clone(),
                mode: node.collection_mode.clone(),
                max_simultaneous_collectors: node.max_simultaneous_collectors,
                min_effective_distance: node.min_effective_distance.max(0.0),
                max_effective_distance: node
                    .max_effective_distance
                    .max(node.min_effective_distance.max(0.0)),
            });
        }
        nodes.sort_by_key(|n| n.id);
        nodes
    }

    fn build_depot_snapshots(&self) -> Vec<DepotSnapshot> {
        let Some(content) = self.content.as_ref() else {
            return Vec::new();
        };
        let mut refineries = Vec::new();
        for e in &self.state.entities {
            if self.is_channeling(e.id) {
                continue;
            }
            let owner = e.owner_player_id.as_str();
            if !is_player_owner(owner) {
                continue;
            }
            let Some(pos) = e.pos.as_ref() else {
                continue;
            };
            let Some(entity_type) = content.get(&e.entity_type_id) else {
                continue;
            };
            if !entity_type.depot || e.health <= 0.0 { continue; }
            refineries.push(DepotSnapshot {
                id: e.id,
                entity_type_id: e.entity_type_id.clone(),
                owner_player_id: e.owner_player_id.clone(),
                x: pos.x,
                y: pos.y,
                accepts: entity_type.max_capacity.iter().filter(|(_,n)| **n > 0.0).map(|(r,_)| r.clone()).collect(),
                max_capacity: entity_type.max_capacity.clone(),
            });
        }
        refineries.sort_by_key(|r| r.id);
        refineries
    }

    fn build_collector_snapshots(&self) -> Vec<CollectorSnapshot> {
        let Some(content) = self.content.as_ref() else {
            return Vec::new();
        };
        let mut collectors = Vec::new();
        for e in &self.state.entities {
            if self.is_channeling(e.id) {
                continue;
            }
            let owner = e.owner_player_id.as_str();
            if !is_player_owner(owner) {
                continue;
            }
            let Some(pos) = e.pos.as_ref() else {
                continue;
            };
            let Some(entity_type) = content.get(&e.entity_type_id) else {
                continue;
            };
            if entity_type.collector.is_none() {
                continue;
            }
            collectors.push(CollectorSnapshot {
                id: e.id,
                entity_type_id: e.entity_type_id.clone(),
                owner_player_id: e.owner_player_id.clone(),
                x: pos.x,
                y: pos.y,
            });
        }
        collectors.sort_by_key(|c| c.id);
        collectors
    }

    fn distance_sq(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
        let dx = ax - bx;
        let dy = ay - by;
        dx * dx + dy * dy
    }

    fn resolve_radiation_shielding<'a>(
        entity_type: &'a EntityTypeDef,
        radiation_type: &str,
    ) -> Option<&'a RadiationShieldingDef> {
        entity_type.radiation_shielding.get(radiation_type)
    }

    fn radiation_damage_per_second(
        source: &RadiationSourceSnapshot,
        target_type: &EntityTypeDef,
        actual_distance: f32,
    ) -> f32 {
        if source.damage_per_second <= 0.0 {
            return 0.0;
        }
        let shielding = Self::resolve_radiation_shielding(target_type, &source.radiation_type);
        let distance_offset = shielding.map(|s| s.distance_offset.max(0.0)).unwrap_or(0.0);
        let damage_multiplier = shielding
            .map(|s| s.damage_multiplier.max(0.0))
            .unwrap_or(1.0);
        if damage_multiplier <= 0.0 {
            return 0.0;
        }
        let effective_distance = actual_distance + distance_offset;
        if effective_distance < source.min_effective_distance
            || effective_distance > source.max_effective_distance
        {
            return 0.0;
        }
        let base_damage = if effective_distance <= source.full_damage_distance
            || (source.max_effective_distance - source.full_damage_distance).abs() <= f32::EPSILON
        {
            source.damage_per_second
        } else {
            let falloff = (source.max_effective_distance - effective_distance)
                / (source.max_effective_distance - source.full_damage_distance);
            source.damage_per_second * falloff.clamp(0.0, 1.0)
        };
        base_damage * damage_multiplier
    }

    fn compute_radiation_damage(state: &GameState, content: &ContentPack) -> HashMap<u64, f32> {
        Self::compute_radiation_damage_excluding_sources(state, content, &HashSet::new())
    }

    fn compute_radiation_damage_excluding_sources(
        state: &GameState,
        content: &ContentPack,
        disabled_source_ids: &HashSet<u64>,
    ) -> HashMap<u64, f32> {
        Self::compute_radiation_damage_and_sources(state, content, disabled_source_ids)
            .into_iter()
            .map(|(entity_id, (damage, _))| (entity_id, damage))
            .collect()
    }

    fn compute_radiation_damage_and_sources(
        state: &GameState,
        content: &ContentPack,
        disabled_source_ids: &HashSet<u64>,
    ) -> HashMap<u64, (f32, u64)> {
        let mut damage_by_entity = HashMap::new();
        let mut sources = Vec::new();
        for entity in &state.entities {
            if disabled_source_ids.contains(&entity.id) {
                continue;
            }
            let Some(pos) = entity.pos.as_ref() else {
                continue;
            };
            let Some(entity_type) = content.get(&entity.entity_type_id) else {
                continue;
            };
            for source in &entity_type.radiation_sources {
                let min_effective_distance = source.min_effective_distance.max(0.0);
                let max_effective_distance =
                    source.max_effective_distance.max(min_effective_distance);
                sources.push(RadiationSourceSnapshot {
                    entity_id: entity.id,
                    x: pos.x,
                    y: pos.y,
                    radiation_type: source.radiation_type.clone(),
                    min_effective_distance,
                    max_effective_distance,
                    full_damage_distance: source
                        .full_damage_distance
                        .clamp(min_effective_distance, max_effective_distance),
                    damage_per_second: source.damage_per_second.max(0.0),
                });
            }
        }
        sources.sort_by(|a, b| {
            a.entity_id
                .cmp(&b.entity_id)
                .then_with(|| a.radiation_type.cmp(&b.radiation_type))
        });

        let mut sources_by_cell = SpatialIndex::new();
        for (source_index, source) in sources.iter().enumerate() {
            sources_by_cell.insert_area(
                source_index,
                source.x,
                source.y,
                source.max_effective_distance,
            );
        }

        for entity in &state.entities {
            if entity.health <= 0.0 || entity.projectile.is_some() {
                continue;
            }
            let Some(pos) = entity.pos.as_ref() else {
                continue;
            };
            let Some(entity_type) = content.get(&entity.entity_type_id) else {
                continue;
            };
            let contributions: Vec<(u64, f32)> = sources_by_cell
                .at(pos.x, pos.y)
                .map(|index| &sources[index])
                .filter(|source| source.entity_id != entity.id)
                .filter_map(|source| {
                    let distance_sq = Self::distance_sq(pos.x, pos.y, source.x, source.y);
                    if distance_sq > source.max_effective_distance.powi(2) {
                        return None;
                    }
                    let actual_distance = distance_sq.sqrt();
                    let damage = Self::radiation_damage_per_second(source, entity_type, actual_distance);
                    (damage > 0.0).then_some((source.entity_id, damage))
                })
                .collect();
            if let Some((source_id, _)) = contributions.iter().max_by(|a, b| {
                a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0))
            }) {
                let total = contributions.iter().map(|(_, damage)| damage).sum();
                damage_by_entity.insert(entity.id, (total, *source_id));
            }
        }

        damage_by_entity
    }

    fn apply_radiation_damage(&mut self, dt: f32) -> HashMap<u64, u64> {
        let mut damaged_entities = HashMap::new();
        let Some(content) = self.content.as_ref() else {
            return damaged_entities;
        };
        if dt <= 0.0 {
            return damaged_entities;
        }
        let upgrading_ids: HashSet<u64> = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(entity_id, active)| {
                matches!(
                    active.action.exec.as_ref(),
                    Some(pb::action_state::Exec::Upgrade(_) | pb::action_state::Exec::Colonize(_))
                )
                .then_some(*entity_id)
            })
            .collect();
        let damage_by_entity =
            Self::compute_radiation_damage_and_sources(&self.state, content, &upgrading_ids);
        for entity in &mut self.state.entities {
            let Some((damage_per_second, source_id)) = damage_by_entity.get(&entity.id).copied() else {
                continue;
            };
            let health = (entity.health - damage_per_second * dt).max(0.0);
            if health < entity.health {
                damaged_entities.insert(entity.id, source_id);
                entity.health = health;
            }
        }
        damaged_entities
    }

    /// Removes every entity whose authoritative health has reached zero.
    /// Radiation resolves after autonomous combat, so it needs this separate
    /// cleanup path to produce the same removal delta as combat deaths.
    fn remove_zero_health_entities(&mut self) -> Vec<u64> {
        let dead_entity_ids = remove_zero_health_entities(&mut self.state.entities);
        for entity_id in &dead_entity_ids {
            self.clear_fractional_for_entity(*entity_id);
        }
        dead_entity_ids
    }

    fn apply_raider_ai(&mut self) -> NpcCommands {
        let Some(content) = self.content.as_ref() else {
            return NpcCommands::default();
        };
        match self.raider_script.tick_with_spatial_index(
            &mut self.state.entities,
            content,
            self.state.tick,
            self.cfg.tps,
            if self.scenario_runtime.scenario_id.is_some() { 0 } else { self.spawn_config.max_raiders },
            self.cfg
                .raider_ai_spatial_index_mode
                .enabled_at(self.state.tick, self.cfg.tps),
        ) {
            Ok(commands) => commands,
            Err(error) => {
                warn!(?error, tick = self.state.tick, "raider Lua script failed");
                NpcCommands::default()
            }
        }
    }

    /// Advance autonomous combat and remove entities killed by it.
    /// Returns killed IDs so the tick loop can cancel any active player intent
    /// and update reconnect tracking before publishing the resulting delta.
    fn apply_autonomous_combat(
        &mut self,
        dt: f32,
        commands: &NpcCommands,
    ) -> crate::combat::CombatTick {
        let Some(content) = self.content.as_ref() else {
            return crate::combat::CombatTick {
                dead_entity_ids: Vec::new(),
                laser_shots: Vec::new(),
                projectile_spawns: Vec::new(),
                dismantling: Vec::new(),
                destructions: Vec::new(),
                engagements: HashMap::new(),
            };
        };
        let mut sentry_members = self.intents.sentry_member_ids();
        sentry_members.extend(self.intents.escort_member_ids());
        let escort_leashes = self.intents.escort_combat_leashes(&self.state);
        let commanded_entity_ids: HashSet<u64> = self.intents.active_intents().keys()
            .filter(|id| !sentry_members.contains(id)).copied().collect();
        // Move also represents convoy members. Sentry and escort keep their
        // existing engagement/pursuit behavior instead of opportunistic fire.
        let moving_entity_ids: HashSet<u64> = self.intents.active_intents().iter()
            .filter(|(id, active)| !sentry_members.contains(id)
                && matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Move(_))))
            .map(|(id, _)| *id).collect();
        let outcome = self.combat.tick_with_ordered_movement(
            &mut self.state.entities,
            content,
            self.state.tick,
            dt,
            &commanded_entity_ids,
            &commands.target_by_entity,
            &commands.scripted_entity_ids,
            &escort_leashes,
            &moving_entity_ids,
            &sentry_members,
        );
        self.update_combat_effect_states(&outcome.dismantling);
        self.remove_combat_casualties(&outcome.dead_entity_ids);
        outcome
    }

    fn remove_combat_casualties(&mut self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        let dead: HashSet<_> = ids.iter().copied().collect();
        self.state.entities.retain(|entity| !dead.contains(&entity.id));
        for &id in ids {
            self.clear_fractional_for_entity(id);
        }
    }

    /// Integrate hulls and existing projectiles over the same motion interval.
    /// Newly fired shots start advancing on the next tick.
    async fn advance_combat_motion(&mut self, dt: f32, mut spawns: Vec<pb::Entity>) -> Result<KineticSweep> {
        let motion = begin_combat_motion(
            &self.state,
            self.content.as_ref(),
            dt,
            self.intents.clamped_move_motions(),
        );
        integrate(&self.cfg, &mut self.state, dt);
        self.advance_convoys(dt).await?;
        self.intents.tick_sentries(&mut self.state, dt);
        self.cancel_invalid_escorts().await?;
        self.intents.tick_escorts(&mut self.state, dt);

        Ok(finish_combat_motion(
            &mut self.state,
            self.content.as_ref(),
            &mut self.combat,
            &motion,
            dt,
            &mut spawns,
            &mut self.collector_ui_state_by_entity,
        ))
    }

    /// Publish a completed kinetic sweep's destruction events, then cancel the
    /// intents of its casualties. The tick path calls this immediately after
    /// `advance_combat_motion` so event ordering is unchanged.
    async fn finish_kinetic_sweep(&mut self, sweep: &KineticSweep) {
        self.emit_kinetic_destructions(sweep).await;
        if !sweep.dead.is_empty() {
            self.cancel_destroyed_intents(&sweep.dead).await;
        }
    }

    fn update_combat_effect_states(&mut self, dismantling: &[crate::combat::Dismantling]) {
        let active: HashMap<u64, &crate::combat::Dismantling> = dismantling
            .iter()
            .map(|state| (state.attacker_id, state))
            .collect();
        let previous_ids: Vec<u64> = self
            .combat_effect_ui_state_by_entity
            .keys()
            .copied()
            .collect();
        for entity_id in previous_ids {
            if active.contains_key(&entity_id) {
                continue;
            }
            let previous = self.combat_effect_ui_state_by_entity.get(&entity_id);
            if !previous.is_some_and(|state| state.activity == "dismantling") {
                continue;
            }
            self.combat_effect_ui_state_by_entity.insert(
                entity_id,
                CombatEffectUiState {
                    activity: "idle".to_string(),
                    target_id: 0,
                    attack_id: String::new(),
                    updated_tick: self.state.tick,
                },
            );
        }
        for state in dismantling {
            let unchanged = self
                .combat_effect_ui_state_by_entity
                .get(&state.attacker_id)
                .is_some_and(|previous| {
                    previous.activity == "dismantling"
                        && previous.target_id == state.target_id
                        && previous.attack_id == state.attack_id
                });
            if !unchanged {
                self.combat_effect_ui_state_by_entity.insert(
                    state.attacker_id,
                    CombatEffectUiState {
                        activity: "dismantling".to_string(),
                        target_id: state.target_id,
                        attack_id: state.attack_id.clone(),
                        updated_tick: self.state.tick,
                    },
                );
            }
        }
    }

    async fn advance_resource_transport(&mut self, id: u64, delivery: &pb::DeliverState, dt: f32) {
        let actor = self.state.entities.iter().find(|entity| entity.id == id).cloned();
        let donor = self.state.entities.iter().find(|entity| entity.id == delivery.donor_id).cloned();
        let recipient = self.state.entities.iter().find(|entity| entity.id == delivery.target_id).cloned();
        let valid = actor.zip(donor).zip(recipient).and_then(|((actor, donor), recipient)| {
            let content = self.content.as_ref()?;
            let actor_def = content.get(&actor.entity_type_id)?;
            let donor_def = content.get(&donor.entity_type_id)?;
            let recipient_def = content.get(&recipient.entity_type_id)?;
            (actor.health > 0.0 && donor.health > 0.0 && recipient.health > 0.0
                && self.intents.active_intents().get(&id).is_some_and(|active| active.metadata.player_id == actor.owner_player_id)
                && actor.id != donor.id && actor.id != recipient.id && donor.id != recipient.id
                && actor.owner_player_id == donor.owner_player_id && actor.owner_player_id == recipient.owner_player_id
                && actor.pos.is_some() && donor.pos.is_some() && recipient.pos.is_some()
                && actor_def.speed > 0.0 && actor_def.collector.as_ref().is_some_and(|collector| collector.transport_rate_per_second > 0.0)
                && !state::channel_inactive(&donor) && !state::channel_inactive(&recipient)
                && donor_def.depot && recipient_def.depot && delivery.resource_type_ids.len() == 1
                && delivery.resource_type_ids.iter().all(|resource|
                    actor_def.max_capacity.get(resource).copied().unwrap_or(0.0) > 0.0
                    && donor_def.max_capacity.get(resource).copied().unwrap_or(0.0) > 0.0
                    && recipient_def.max_capacity.get(resource).copied().unwrap_or(0.0) > 0.0))
                .then_some((actor, donor, recipient, actor_def.clone(), donor_def.clone(), recipient_def.clone()))
        });
        let Some((mut actor, mut donor, mut recipient, actor_def, donor_def, recipient_def)) = valid else {
            if let Some(actor) = self.state.entities.iter_mut().find(|entity| entity.id == id) {
                actor.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
            }
            if let Some(metadata) = self.intents.finish(id) {
                self.redis.clear_active_intent(id).await.ok();
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Canceled,
                    pb::LifecycleReason::TransferEndpointLost, self.state.tick).await.ok();
            }
            return;
        };
        if self.state.tick < delivery.retry_tick {
            if let Some(entity) = self.state.entities.iter_mut().find(|entity| entity.id == id) { entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 }); }
            return;
        }
        let (endpoint, endpoint_def) = if delivery.returning_to_donor { (&donor, &donor_def) } else { (&recipient, &recipient_def) };
        let pos = actor.pos.as_ref().unwrap();
        let to = endpoint.pos.as_ref().unwrap();
        let distance = Self::distance_sq(pos.x, pos.y, to.x, to.y).sqrt();
        let range = actor_def.hull_radius + endpoint_def.hull_radius + actor_def.stop_radius.max(1.0);
        if !Self::reached_contact(pos, to, range) {
            if let Some(entity) = self.state.entities.iter_mut().find(|entity| entity.id == id) {
                Self::drive_velocity_toward(entity, actor_def.speed.min((distance-range)/dt), to.x, to.y, range);
            }
            self.set_collector_ui_state(id, if delivery.returning_to_donor { "moving_to_donor" } else { "moving_to_recipient" }, if delivery.resource_type_ids.len() == 1 { &delivery.resource_type_ids[0] } else { "" }, 0.0);
            return;
        }
        let mut returning = delivery.returning_to_donor;
        let held = |actor: &pb::Entity| -> f64 {
            delivery.resource_type_ids.iter().map(|resource| transferable_resource(actor, &actor_def, resource)).sum()
        };
        let activity;
        if returning {
            load_transfer_resources(&mut actor, &mut donor, &recipient, &actor_def, &donor_def, &recipient_def,
                &delivery.resource_type_ids);
            if held(&actor) > f64::EPSILON { returning = false; activity = "moving_to_recipient"; }
            else if delivery.resource_type_ids.iter().all(|resource| transferable_resource(&donor, &donor_def, resource) <= f64::EPSILON) {
                activity = "waiting_for_resources";
            } else { activity = "waiting_for_capacity"; }
        } else {
            deliver_resources(&mut actor, &actor_def, &mut recipient, &recipient_def, &delivery.resource_type_ids);
            if held(&actor) <= f64::EPSILON { returning = true; activity = "moving_to_donor"; }
            else { activity = "waiting_for_capacity"; }
        }
        for entity in &mut self.state.entities {
            if entity.id == id { entity.resources = actor.resources.clone(); entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 }); }
            if entity.id == donor.id { entity.resources = donor.resources.clone(); }
            if entity.id == recipient.id { entity.resources = recipient.resources.clone(); }
        }
        if let Some(active) = self.intents.active_intents_mut().get_mut(&id) {
            if let Some(pb::action_state::Exec::Deliver(state)) = active.action.exec.as_mut() {
                state.returning_to_donor = returning;
                state.retry_tick = if activity.starts_with("waiting") { self.state.tick + self.cfg.tps as u64 } else { 0 };
            }
        }
        let resource = if delivery.resource_type_ids.len() == 1 { delivery.resource_type_ids[0].as_str() } else { "" };
        self.set_collector_ui_state(id, activity, resource, 0.0);
    }

    async fn advance_resupplies(&mut self, dt: f32) {
        let mut orders: Vec<_> = self.intents.active_intents().iter().filter_map(|(id, active)| {
            match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Resupply(order)) => Some((*id, order.clone())),
                _ => None,
            }
        }).collect();
        orders.sort_by_key(|(id, _)| *id);
        for (id, order) in orders {
            let Some(content) = self.content.as_ref() else { return; };
            let progress = resupply::advance(&mut self.state.entities, content, &order, dt);
            let (activity, resource) = match &progress {
                resupply::Progress::Moving => ("moving_to_resupply", ""),
                resupply::Progress::Waiting(missing) => ("waiting_for_resupply", missing.first().map(String::as_str).unwrap_or("")),
                _ => (COLLECTOR_ACTIVITY_IDLE, ""),
            };
            self.set_collector_ui_state(id, activity, resource, 0.0);
            if matches!(progress, resupply::Progress::Finished | resupply::Progress::Lost) {
                if let Some(entity) = self.state.entities.iter_mut().find(|e| e.id == id) {
                    entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
                }
                if let Some(metadata) = self.intents.finish(id) {
                    if let Err(error) = self.redis.clear_active_intent(id).await {
                        warn!(?error, entity_id = id, "failed to clear resupply tracking");
                    }
                    let (state, reason) = if progress == resupply::Progress::Lost {
                        (pb::LifecycleState::Canceled, pb::LifecycleReason::TransferEndpointLost)
                    } else { (pb::LifecycleState::Finished, pb::LifecycleReason::None) };
                    if let Err(error) = self.emit_lifecycle_event(&metadata, state, reason, self.state.tick).await {
                        warn!(?error, entity_id = id, "failed to publish resupply lifecycle");
                    }
                }
            }
        }
    }

    /// Follow a friendly recipient and complete a single delivery trip.
    async fn advance_deliveries(&mut self, dt: f32) {
        let mut deliveries: Vec<_> = self.intents.active_intents().iter()
            .filter_map(|(id, active)| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Deliver(delivery)) => Some((*id, delivery.clone())),
                _ => None,
            }).collect();
        deliveries.sort_by_key(|(id, _)| *id);
        for (id, delivery) in deliveries {
            if delivery.donor_id != 0 { self.advance_resource_transport(id, &delivery, dt).await; continue; }
            let actor = self.state.entities.iter().find(|e| e.id == id).cloned();
            let target = self.state.entities.iter().find(|e| e.id == delivery.target_id).cloned();
            let valid = actor.zip(target).and_then(|(actor, target)| {
                let content = self.content.as_ref()?;
                let actor_def = content.get(&actor.entity_type_id)?;
                let target_def = content.get(&target.entity_type_id)?;
                (actor.id != target.id && actor.health > 0.0 && target.health > 0.0
                    && actor.owner_player_id == target.owner_player_id && target_def.depot && !state::channel_inactive(&target))
                    .then_some((actor, target, actor_def.clone(), target_def.clone()))
            });
            let mut canceled = true;
            if let Some((mut actor, mut target, actor_def, target_def)) = valid {
                if let (Some(pos), Some(to)) = (actor.pos.as_ref(), target.pos.as_ref()) {
                    let distance = Self::distance_sq(pos.x, pos.y, to.x, to.y).sqrt();
                    let range = actor_def.hull_radius + target_def.hull_radius + actor_def.stop_radius.max(1.0);
                    if !Self::reached_contact(pos, to, range) {
                        if let Some(entity) = self.state.entities.iter_mut().find(|e| e.id == id) {
                            let speed = actor_def.speed.min((distance - range) / dt);
                            Self::drive_velocity_toward(entity, speed, to.x, to.y, range);
                        }
                        continue;
                    }
                    deliver_resources(&mut actor, &actor_def, &mut target, &target_def,
                        &delivery.resource_type_ids);
                    for entity in &mut self.state.entities {
                        if entity.id == id { entity.resources = actor.resources.clone(); }
                        if entity.id == target.id { entity.resources = target.resources.clone(); }
                    }
                    if actor_def.collector.is_some() {
                        self.set_collector_ui_state(id, COLLECTOR_ACTIVITY_IDLE, delivery.resource_type_ids.first().map(String::as_str).unwrap_or(""), 0.0);
                    }
                    canceled = false;
                }
            }
            if let Some(entity) = self.state.entities.iter_mut().find(|e| e.id == id) {
                entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
            }
            if let Some(metadata) = self.intents.finish(id) {
                if let Err(error) = self.redis.clear_active_intent(id).await {
                    warn!(?error, entity_id = id, "failed to clear delivery tracking");
                }
                let state = if canceled { pb::LifecycleState::Canceled } else { pb::LifecycleState::Finished };
                let reason = if canceled { pb::LifecycleReason::InvalidTarget } else { pb::LifecycleReason::None };
                if let Err(error) = self.emit_lifecycle_event(&metadata, state, reason, self.state.tick).await {
                    warn!(?error, entity_id = id, "failed to publish delivery lifecycle");
                }
            }
        }
    }

    /// Move repairers into range, charge their owner, and restore target health.
    async fn apply_repairs(&mut self, dt: f32) {
        let Some(content) = self.content.clone() else {
            return;
        };
        let mut repairs: Vec<(u64, u64)> = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(entity_id, active)| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Repair(repair)) => {
                    Some((*entity_id, repair.target_id))
                }
                _ => None,
            })
            .collect();
        let mut finished = Vec::new();
        let mut active_effects = HashSet::new();

        repairs.sort_unstable();
        for (entity_id, target_id) in repairs {
            let actor = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == entity_id)
                .cloned();
            let target = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == target_id)
                .cloned();
            let Some((actor, target, ability, max_health)) = actor.and_then(|actor| {
                let ability = content.get(&actor.entity_type_id)?.repair.clone()?;
                let target = target?;
                let max_health = content.get(&target.entity_type_id)?.health;
                (target.owner_player_id == actor.owner_player_id && target.health > 0.0)
                    .then_some((actor, target, ability, max_health))
            }) else {
                finished.push(entity_id);
                continue;
            };
            if target.health >= max_health {
                finished.push(entity_id);
                continue;
            }
            let (Some(actor_pos), Some(target_pos)) = (actor.pos.as_ref(), target.pos.as_ref())
            else {
                finished.push(entity_id);
                continue;
            };
            if Self::distance_sq(actor_pos.x, actor_pos.y, target_pos.x, target_pos.y)
                > ability.range * ability.range
            {
                if let Some(entity) = self
                    .state
                    .entities
                    .iter_mut()
                    .find(|entity| entity.id == entity_id)
                {
                    Self::drive_velocity_toward(
                        entity,
                        content
                            .get(&actor.entity_type_id)
                            .map(|d| d.speed)
                            .unwrap_or(0.0),
                        target_pos.x,
                        target_pos.y,
                        ability.range,
                    );
                }
                continue;
            }
            if let Some(entity) = self
                .state
                .entities
                .iter_mut()
                .find(|entity| entity.id == entity_id)
            {
                if let Some(velocity) = entity.vel.as_mut() {
                    velocity.x = 0.0;
                    velocity.y = 0.0;
                }
            }
            let (restored_health, costs) = repair_tick(&ability, dt, max_health - target.health);
            if restored_health <= 0.0 {
                finished.push(entity_id);
                continue;
            }
            if !self.spend_action_resources(entity_id, &actor.owner_player_id, &costs) {
                continue;
            }
            if let Some(entity) = self
                .state
                .entities
                .iter_mut()
                .find(|entity| entity.id == target_id)
            {
                entity.health = (entity.health + restored_health).min(max_health);
            }
            active_effects.insert(entity_id);
            let unchanged = self
                .combat_effect_ui_state_by_entity
                .get(&entity_id)
                .is_some_and(|state| state.activity == "repairing" && state.target_id == target_id);
            if !unchanged {
                self.combat_effect_ui_state_by_entity.insert(
                    entity_id,
                    CombatEffectUiState {
                        activity: "repairing".to_string(),
                        target_id,
                        attack_id: "repair".to_string(),
                        updated_tick: self.state.tick,
                    },
                );
            }
            if target.health + restored_health >= max_health {
                finished.push(entity_id);
            }
        }

        for entity_id in self
            .combat_effect_ui_state_by_entity
            .iter()
            .filter_map(|(entity_id, state)| {
                (state.activity == "repairing" && !active_effects.contains(entity_id))
                    .then_some(*entity_id)
            })
            .collect::<Vec<_>>()
        {
            self.combat_effect_ui_state_by_entity.insert(
                entity_id,
                CombatEffectUiState {
                    activity: "idle".to_string(),
                    target_id: 0,
                    attack_id: String::new(),
                    updated_tick: self.state.tick,
                },
            );
        }

        for entity_id in finished {
            let Some(metadata) = self.intents.finish(entity_id) else {
                continue;
            };
            if let Err(error) = self.redis.clear_active_intent(entity_id).await {
                warn!(
                    ?error,
                    entity_id, "failed to clear completed repair tracking"
                );
            }
            if let Err(error) = self
                .emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Finished,
                    pb::LifecycleReason::None,
                    self.state.tick,
                )
                .await
            {
                warn!(
                    ?error,
                    entity_id, "failed to emit repair FINISHED lifecycle event"
                );
            }
        }
    }

    async fn emit_laser_shots(&mut self, shots: &[crate::combat::LaserShot]) {
        for shot in shots {
            let event = pb::LaserShotEvent {
                attacker_id: shot.attacker_id,
                target_id: shot.target_id,
                origin: Some(shot.origin.clone()),
                target: Some(shot.target.clone()),
                server_tick: self.state.tick,
            };
            if let Err(error) = self.redis.publish_laser_shot(&event).await {
                warn!(
                    ?error,
                    attacker_id = shot.attacker_id,
                    target_id = shot.target_id,
                    "failed to publish laser shot"
                );
            }
        }
    }

    async fn emit_combat_destructions(
        &mut self,
        destructions: &[crate::combat::CombatDestruction],
    ) {
        for destruction in destructions {
            if let Some(content) = self.content.as_ref() {
                discovery::forget_destroyed(&mut self.state, content, &destruction.victim);
            }
            self.emit_combat_destruction(destruction, true).await;
        }
    }

    async fn emit_kinetic_destructions(&mut self, sweep: &KineticSweep) {
        for outcome in &sweep.destructions {
            self.emit_combat_destruction(&outcome.destruction, outcome.attacker_witnessed_destruction).await;
        }
    }

    async fn emit_combat_destruction(
        &mut self,
        destruction: &crate::combat::CombatDestruction,
        attacker_witnessed_destruction: bool,
    ) {
        let Some(event) = combat_destruction_event(
            self.state.tick,
            unix_time_ms(),
            destruction,
            attacker_witnessed_destruction,
        ) else {
            return;
        };
        if let Err(error) = self.redis.publish_gameplay_event(&event).await {
            warn!(
                ?error,
                victim_id = destruction.victim.id,
                "failed to publish gameplay destruction event"
            );
        }
    }

    async fn emit_radiation_destructions(
        &mut self,
        victims: &[pb::Entity],
        source_entity_ids: &HashMap<u64, u64>,
    ) {
        for victim in victims {
            let recipients = gameplay_event_recipients(&victim.owner_player_id, "");
            if recipients.is_empty() {
                continue;
            }
            let event = GameplayEvent {
                server_tick: self.state.tick,
                occurred_at_ms: unix_time_ms(),
                recipients,
                kind: GameplayEventKind::EntityDestroyed {
                    victim: gameplay_entity_ref(victim),
                    attacker: None,
                    cause: "radiation".to_string(),
                    damage_amount: None,
                    missing_resource_types: None,
                    source_entity_id: source_entity_ids.get(&victim.id).copied(),
                    position: entity_position(victim),
                },
            };
            if let Err(error) = self.redis.publish_gameplay_event(&event).await {
                warn!(
                    ?error,
                    victim_id = victim.id,
                    "failed to publish gameplay radiation-destruction event"
                );
            }
        }
    }

    async fn cancel_destroyed_intents(&mut self, entity_ids: &[u64]) {
        if !entity_ids.is_empty() {
            let mut canceled: Vec<_> = self.intents.active_intents().iter().filter_map(|(id, active)| {
                let Some(pb::action_state::Exec::Colonize(channel)) = active.action.exec.as_ref() else { return None; };
                let reason = if entity_ids.contains(id) { pb::ColonizeRejectionReason::ActorDead }
                    else if entity_ids.contains(&channel.planet_entity_id) { pb::ColonizeRejectionReason::TargetDead }
                    else { return None; };
                Some((*id, channel.planet_entity_id, reason))
            }).collect();
            canceled.sort_unstable_by_key(|entry| entry.0);
            for (id, planet, reason) in canceled { self.cancel_colonize(id, planet, reason).await; }
        }
        for entity_id in entity_ids {
            let Some(metadata) = self.intents.finish(*entity_id) else {
                continue;
            };
            if let Err(error) = self.redis.clear_active_intent(*entity_id).await {
                warn!(
                    ?error,
                    entity_id, "failed to clear destroyed entity intent tracking"
                );
            }
            if let Err(error) = self
                .emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Canceled,
                    pb::LifecycleReason::Interrupted,
                    self.state.tick,
                )
                .await
            {
                warn!(
                    ?error,
                    entity_id, "failed to emit destroyed entity cancellation"
                );
            }
        }
        self.intents.prune_convoys();
        self.intents.prune_sentries();
        self.intents.prune_escorts();
    }

    fn pick_best_node<'a>(
        collector: &CollectorSnapshot,
        nodes: &'a [ResourceNodeSnapshot],
        mode: CollectionMode,
        collects: &[String],
    ) -> Option<&'a ResourceNodeSnapshot> {
        nodes
            .iter()
            .filter(|n| n.mode == mode && collects.iter().any(|r| r == &n.resource_type))
            .min_by(|a, b| {
                let da = Self::distance_sq(collector.x, collector.y, a.x, a.y);
                let db = Self::distance_sq(collector.x, collector.y, b.x, b.y);
                da.partial_cmp(&db)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            })
    }

    fn pick_transport_node<'a>(
        collector: &CollectorSnapshot,
        nodes: &'a [ResourceNodeSnapshot],
        bound_id: Option<u64>,
        node_by_id: &HashMap<u64, usize>,
        preferred_resource_type: Option<&str>,
        assigned_resource_type: &str,
        nearest_compatible: bool,
        collects: &[String],
        capacities: &HashMap<String, f32>,
    ) -> Option<&'a ResourceNodeSnapshot> {
        let eligible = |node: &&ResourceNodeSnapshot| {
            node.mode == CollectionMode::Transport
                && collects.contains(&node.resource_type)
                && if !nearest_compatible {
                    node.resource_type == assigned_resource_type
                } else {
                    capacities.get(&node.resource_type).is_some_and(|capacity| *capacity > 0.0)
                        && preferred_resource_type.is_none_or(|resource| node.resource_type == resource)
                }
        };
        let bound_node = bound_id.and_then(|id| {
            node_by_id.get(&id)
                .and_then(|index| nodes.get(*index))
                .filter(|node| eligible(node))
        });
        if let Some(node) = bound_node {
            return Some(node);
        }
        nodes.iter().filter(eligible).min_by(|a, b| {
            let da = Self::distance_sq(collector.x, collector.y, a.x, a.y);
            let db = Self::distance_sq(collector.x, collector.y, b.x, b.y);
            da.partial_cmp(&db)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        })
    }

    fn pick_collection_depot<'a>(
        collector: &CollectorSnapshot, refineries: &'a [DepotSnapshot], entities: &[pb::Entity],
        by_id: &HashMap<u64, usize>, resource_type: &str,
        content: &ContentPack,
    ) -> Option<&'a DepotSnapshot> {
        let assigned = collection_entity(entities, collector.id, by_id)
            .and_then(|e| e.supply.as_ref()).map_or(0, |s| s.delivery_depot_id);
        refineries.iter().filter(|r| assigned == 0 || r.id == assigned).filter(|r| r.owner_player_id == collector.owner_player_id && r.accepts.iter().any(|v| v == resource_type))
            .filter(|r| content.get(&r.entity_type_id).is_some_and(|d| d.depot))
            .filter(|r| collection_entity(entities, r.id, by_id).is_some_and(|e| e.health > 0.0 &&
                r.max_capacity.get(resource_type).copied().unwrap_or(0.0) as f64 > resource_amount(e, resource_type)))
            .min_by(|a,b| Self::distance_sq(collector.x,collector.y,a.x,a.y)
                .total_cmp(&Self::distance_sq(collector.x,collector.y,b.x,b.y)).then_with(|| a.id.cmp(&b.id)))
    }

    fn minimum_distance_violation(
        collector: &CollectorSnapshot,
        entities: &[pb::Entity],
        minimum_distance: &MinimumDistanceDef,
        operating_collectors: &HashSet<u64>,
    ) -> Option<pb::MinimumDistanceViolation> {
        let minimum_distance_sq = minimum_distance.value * minimum_distance.value;
        entities
            .iter()
            .filter(|entity| {
                entity.id != collector.id
                    && operating_collectors.contains(&entity.id)
                    && entity.owner_player_id == collector.owner_player_id
                    && minimum_distance
                        .entity_types
                        .iter()
                        .any(|entity_type| entity_type == &entity.entity_type_id)
            })
            .filter_map(|entity| {
                entity.pos.as_ref().map(|position| {
                    (
                        entity.id,
                        Self::distance_sq(collector.x, collector.y, position.x, position.y),
                    )
                })
            })
            .filter(|(_, distance_sq)| *distance_sq < minimum_distance_sq)
            .min_by(|(a_id, a_distance_sq), (b_id, b_distance_sq)| {
                a_distance_sq
                    .partial_cmp(b_distance_sq)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a_id.cmp(b_id))
            })
            .map(|(blocking_entity_id, distance_sq)| pb::MinimumDistanceViolation {
                blocking_entity_id,
                required_distance: minimum_distance.value,
                actual_distance: distance_sq.sqrt(),
            })
    }

    /// Large f32 world coordinates cannot represent the last fraction of a capped approach step.
    fn reached_contact(pos: &pb::Vec2, target: &pb::Vec2, range: f32) -> bool {
        let scale = pos.x.abs().max(pos.y.abs()).max(target.x.abs()).max(target.y.abs()).max(1.0);
        let tolerance = 2.0 * f32::EPSILON * scale;
        Self::distance_sq(pos.x, pos.y, target.x, target.y) <= (range + tolerance).powi(2)
    }

    fn drive_velocity_toward(
        entity: &mut pb::Entity,
        speed: f32,
        target_x: f32,
        target_y: f32,
        stop_distance: f32,
    ) {
        let Some(pos) = entity.pos.as_ref() else {
            return;
        };
        let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
        let dx = target_x - pos.x;
        let dy = target_y - pos.y;
        let dist_sq = dx * dx + dy * dy;
        let stop_sq = stop_distance * stop_distance;
        if dist_sq <= stop_sq {
            vel.x = 0.0;
            vel.y = 0.0;
            return;
        }
        let dist = dist_sq.sqrt();
        if dist <= f32::EPSILON {
            vel.x = 0.0;
            vel.y = 0.0;
            return;
        }
        vel.x = (dx / dist) * speed;
        vel.y = (dy / dist) * speed;
    }

    fn drive_velocity_to_band(
        entity: &mut pb::Entity,
        speed: f32,
        anchor_x: f32,
        anchor_y: f32,
        min_distance: f32,
        max_distance: f32,
    ) {
        let Some(pos) = entity.pos.as_ref() else {
            return;
        };
        let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
        let dx = anchor_x - pos.x;
        let dy = anchor_y - pos.y;
        let dist_sq = dx * dx + dy * dy;
        let dist = dist_sq.sqrt();
        if dist >= min_distance && dist <= max_distance {
            vel.x = 0.0;
            vel.y = 0.0;
            return;
        }
        if dist <= f32::EPSILON {
            vel.x = speed;
            vel.y = 0.0;
            return;
        }
        if dist > max_distance {
            vel.x = (dx / dist) * speed;
            vel.y = (dy / dist) * speed;
        } else {
            vel.x = -(dx / dist) * speed;
            vel.y = -(dy / dist) * speed;
        }
    }

    /// Proximity collectors travel only to their source band, never to the receiving depot.
    /// Wireless backpressure affects production, not the movement destination.
    fn advance_wireless_collection(
        entities: &mut [pb::Entity],
        content: &ContentPack,
        collector: &CollectorSnapshot,
        node: &ResourceNodeSnapshot,
        def: &EntityTypeDef,
        dt: f32,
        active: Option<u64>,
        depots: &logistics::CollectionDepots,
        by_id: &HashMap<u64, usize>,
        retry: Option<(&mut u64, u64, u64)>,
    ) -> (&'static str, f32, Option<u64>) {
        let distance = Self::distance_sq(collector.x, collector.y, node.x, node.y).sqrt();
        if let Some(entity) = collection_entity_mut(entities, collector.id, by_id) {
            Self::drive_velocity_to_band(entity, def.speed.max(0.0), node.x, node.y,
                node.min_effective_distance, node.max_effective_distance);
        }
        if distance < node.min_effective_distance || distance > node.max_effective_distance {
            return (COLLECTOR_ACTIVITY_MOVING_TO_SOURCE, 0.0, active);
        }
        let efficiency = crate::content::proximity_collection_efficiency(
            distance, node.min_effective_distance, node.max_effective_distance);
        if efficiency == 0.0 {
            return (COLLECTOR_ACTIVITY_IDLE, 0.0, active);
        }
        let rate = def.collector.as_ref().map_or(0.0, |c| c.proximity_rate_per_second.max(0.0))
            * efficiency;
        let (amount, recipient) = logistics::collect_to_depot_with_retry(entities, content,
            collector.id, node.id, &node.resource_type, (rate * dt) as f64, active, depots, by_id, retry);
        let activity = if recipient.is_none() {
            "waiting_for_depot"
        } else if amount == 0.0 {
            "waiting_for_depot_capacity"
        } else {
            COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING
        };
        (activity, if dt > 0.0 { (amount / dt as f64) as f32 } else { 0.0 }, recipient)
    }

    async fn apply_resource_collection(&mut self, dt: f32) {
        if self.content.is_none() {
            return;
        }
        // Collection only changes entity fields, so vector indexes remain valid
        // until this call returns.
        // The completed-tick observation pass refreshes discovery once for all
        // players. Intent acceptance separately refreshes newly requested routes.
        let entity_by_id = collection_entity_index(&self.state.entities);
        let collection_depots = logistics::CollectionDepots::new(&self.state.entities, self.content.as_ref().unwrap());
        state::initialize_fixed_resource_deposits(
            &mut self.state.entities, self.content.as_ref().unwrap(), &self.spawn_config);
        state::regenerate_resource_deposits(&mut self.state.entities, self.content.as_ref().unwrap(), dt as f64);
        state::regenerate_inventory(&mut self.state.entities, self.content.as_ref().unwrap(), dt as f64);
        let collect_active_entities: HashSet<u64> = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(id, active)| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Collect(_)) => Some(*id),
                _ => None,
            })
            .collect();
        // Freeze the player-issued assignment for this tick. An empty type
        // together with nearest_compatible is the explicit legacy auto mode.
        let collection_assignments: HashMap<u64, (String, bool)> = self
            .intents
            .active_intents()
            .iter()
            .filter_map(|(id, active)| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Collect(state)) => Some((
                    *id,
                    (state.resource_type_id.clone(), state.nearest_compatible),
                )),
                _ => None,
            })
            .collect();
        let upgrading: HashSet<_> = self.intents.active_intents().iter()
            .filter(|(_, active)| matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Upgrade(_) | pb::action_state::Exec::Colonize(_))))
            .map(|(id, _)| *id).collect();
        let mut collectors = self.build_collector_snapshots();
        // Existing producers keep their spot. Waiting transport collectors go
        // next in arrival order, then new arrivals in entity-ID order.
        collectors.sort_by_key(|collector| {
            let activity = self
                .collector_ui_state_by_entity
                .get(&collector.id)
                .map(|state| state.activity.as_str());
            let waiting_since = self.transport_wait_since_tick_by_entity.get(&collector.id).copied();
            collection_order_key(activity, waiting_since, collector.id)
        });
        let mut operating_collectors = HashSet::new();
        let mut gathering_by_node = HashMap::new();
        let nodes = self.build_resource_node_snapshots();
        // A newly joined player (or a legacy checkpoint) has no completed-tick
        // history yet. Bootstrap it once before collection indexes by owner.
        if collectors.iter().any(|collector| !self.state.discovered_entities.contains_key(&collector.owner_player_id)) {
            discovery::update(&mut self.state, self.content.as_ref().unwrap());
        }
        // Share each player's discovered source list across all of their workers.
        let nodes_by_owner: HashMap<_, _> = self.state.discovered_entities.iter()
            .map(|(owner, known)| (owner.clone(), discovered_resource_nodes(&nodes, known))).collect();
        let refineries = self.build_depot_snapshots();
        let collector_ids: HashSet<u64> = collectors.iter().map(|c| c.id).collect();
        self.solar_destination_retry_tick_by_entity.retain(|id, _| collector_ids.contains(id));
        self.transport_node_by_entity.retain(|id, _| collector_ids.contains(id));
        self.transport_wait_since_tick_by_entity.retain(|id, _| collector_ids.contains(id));
        let stale_ui_ids: Vec<u64> = self
            .collector_ui_state_by_entity
            .keys()
            .copied()
            .filter(|id| !collector_ids.contains(id))
            .collect();
        for id in stale_ui_ids {
            self.collector_ui_state_by_entity.remove(&id);
            self.collection_retry_tick_by_entity.remove(&id);
        }

        for collector in collectors {
            let Some(def) = self
                .content
                .as_ref()
                .and_then(|content| content.get(&collector.entity_type_id))
                .cloned()
            else {
                continue;
            };
            let Some(collector_def) = def.collector.as_ref() else {
                continue;
            };
            let (nodes, node_by_id) = &nodes_by_owner[&collector.owner_player_id];
            let speed = def.speed.max(0.0);
            let planned = self.intents.current_action.get(&collector.id).is_some_and(|active|
                matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Collect(state)) if state.travel_plan.is_some()));
            let previous_resource = self.collector_ui_state_by_entity.get(&collector.id)
                .map(|view| view.resource_type.as_str()).unwrap_or("");
            let load_snapshot = if planned { None } else {
                collection_entity(&self.state.entities, collector.id, &entity_by_id)
                    .and_then(|entity| {
                        if let Some((resource, false)) = collection_assignments.get(&collector.id) {
                            // An explicit order owns only its requested resource, even
                            // when a previous order was delivering something else.
                            collection_load(entity, &def, [resource.as_str()])
                        } else {
                            collection_load(entity, &def, [previous_resource].into_iter()
                                .chain(collector_def.collects.iter().map(String::as_str))
                                .filter(|resource| def.max_capacity.get(*resource).is_some_and(|capacity| *capacity > 0.0)))
                        }
                    })
            };

            // M8 (collect-intent model): autonomous collection only runs while
            // a maintained Collect intent is active for this entity.
            if !collect_active_entities.contains(&collector.id) {
                self.collection_retry_tick_by_entity.remove(&collector.id);
                self.transport_wait_since_tick_by_entity.remove(&collector.id);
                // Maintained transport owns its telemetry, including between retries.
                if self.intents.active_intents().get(&collector.id).is_some_and(|active|
                    matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Deliver(state)) if state.donor_id != 0)) {
                    continue;
                }
                if let Some(carry) = load_snapshot.as_ref() {
                    self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_IDLE, &carry.resource_type, 0.0);
                } else {
                    self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_IDLE, "", 0.0);
                }
                continue;
            }

            let Some((assigned_resource_type, nearest_compatible)) =
                collection_assignments.get(&collector.id)
            else {
                continue;
            };
            if planned {
                let content = self.content.as_ref().unwrap();
                let active = self.intents.current_action.get_mut(&collector.id).unwrap();
                let Some(pb::action_state::Exec::Collect(state)) = active.action.exec.as_mut() else { unreachable!() };
                let (activity, rate, block_code) = collection_routes::advance(&mut self.state.entities, &entity_by_id, content,
                    &self.state.discovered_entities[&collector.owner_player_id], &upgrading, state, &mut gathering_by_node,
                    if previous_resource.is_empty() { assigned_resource_type } else { previous_resource }, dt);
                let resource = if !state.resource_type_id.is_empty() {
                    state.resource_type_id.clone()
                } else if state.initial_leg_complete && !previous_resource.is_empty() {
                    previous_resource.to_string()
                } else {
                    state.travel_plan.as_ref()
                        .and_then(|plan| collection_entity(&self.state.entities, plan.source_entity_id, &entity_by_id))
                        .and_then(|entity| content.get(&entity.entity_type_id))
                        .and_then(|def| def.resource_node.as_ref()).map(|node| node.resource_type.clone())
                        .unwrap_or_else(|| assigned_resource_type.clone())
                };
                if activity == COLLECTOR_ACTIVITY_WAITING_FOR_TURN {
                    self.transport_wait_since_tick_by_entity.entry(collector.id).or_insert(self.state.tick);
                } else {
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                }
                let previous_block_code = self.collector_ui_state_by_entity.get_mut(&collector.id)
                    .map(|ui| std::mem::take(&mut ui.route_block_code)).unwrap_or_default();
                self.set_collector_ui_state(collector.id, activity, &resource, rate);
                if let Some(ui) = self.collector_ui_state_by_entity.get_mut(&collector.id) {
                    ui.route_block_code = if previous_block_code == block_code {
                        previous_block_code
                    } else {
                        block_code.to_string()
                    };
                }
                continue;
            }

            // Finish delivery trips before gathering again, including partial unloads.
            if let Some(ref carry) = load_snapshot {
                let inventory_is_full = collection_entity(&self.state.entities, collector.id, &entity_by_id)
                    .is_some_and(|entity| resource_amount(entity, &carry.resource_type)
                        >= def.max_capacity.get(&carry.resource_type).copied().unwrap_or(0.0) as f64 - f64::EPSILON);
                let source_depleted = previous_resource == carry.resource_type
                    && self.transport_node_by_entity.get(&collector.id)
                        .is_some_and(|id| !nodes.iter().any(|node| node.id == *id));
                let no_source = !nodes.iter().any(|node| node.mode == CollectionMode::Transport && node.resource_type == carry.resource_type);
                let delivery_in_progress = self.collector_ui_state_by_entity.get(&collector.id).is_some_and(|state|
                    state.resource_type == carry.resource_type
                        && matches!(state.activity.as_str(), COLLECTOR_ACTIVITY_MOVING_TO_DROPOFF | COLLECTOR_ACTIVITY_DELIVERING | "waiting_for_dropoff"));
                if carry.amount > 0.0 && (inventory_is_full || source_depleted || no_source || delivery_in_progress) {
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                    if let Some(refinery) = Self::pick_collection_depot(
                        &collector,
                        &refineries,
                        &self.state.entities,
                        &entity_by_id,
                        &carry.resource_type,
                        self.content.as_ref().unwrap(),
                    ) {
                        let dist =
                            Self::distance_sq(collector.x, collector.y, refinery.x, refinery.y)
                                .sqrt();
                        if dist <= DEPOSIT_DISTANCE {
                            let mut actor = collection_entity(&self.state.entities, collector.id, &entity_by_id).unwrap().clone();
                            if let Some(recipient) = collection_entity_mut(&mut self.state.entities, refinery.id, &entity_by_id) {
                                if let Some(recipient_def) = self.content.as_ref().and_then(|content| content.get(&recipient.entity_type_id)) {
                                    deposit_collection_inventory(&mut actor, &def, recipient, recipient_def, &carry.resource_type);
                                }
                            }
                            if let Some(entity) = collection_entity_mut(&mut self.state.entities, collector.id, &entity_by_id) {
                                entity.resources = actor.resources;
                            }
                            self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_DELIVERING, &carry.resource_type, 0.0);
                            if let Some(entity) = collection_entity_mut(
                                &mut self.state.entities, collector.id, &entity_by_id,
                            )
                            {
                                let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                                vel.x = 0.0;
                                vel.y = 0.0;
                            }
                            continue;
                        }
                        if let Some(entity) = collection_entity_mut(
                            &mut self.state.entities, collector.id, &entity_by_id,
                        )
                        {
                            Self::drive_velocity_toward(
                                entity,
                                speed,
                                refinery.x,
                                refinery.y,
                                DEPOSIT_DISTANCE,
                            );
                        }
                        self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_MOVING_TO_DROPOFF, &carry.resource_type, 0.0);
                        continue;
                    }
                    // No valid refinery: hold position.
                    self.set_collector_ui_state(collector.id, "waiting_for_dropoff", &carry.resource_type, 0.0);
                    if let Some(entity) = collection_entity_mut(
                        &mut self.state.entities, collector.id, &entity_by_id,
                    )
                    {
                        let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                        vel.x = 0.0;
                        vel.y = 0.0;
                    }
                    continue;
                }
            }

            let mut handled_transport = false;
            let preferred_resource_type = load_snapshot
                .as_ref()
                .filter(|c| c.amount > 0.0)
                .map(|c| c.resource_type.as_str());
            let node = Self::pick_transport_node(
                &collector,
                &nodes,
                self.transport_node_by_entity.get(&collector.id).copied(),
                &node_by_id,
                preferred_resource_type,
                assigned_resource_type,
                *nearest_compatible,
                &collector_def.collects,
                &def.max_capacity,
            );
            if let Some(node) = node {
                if def.max_capacity.get(&node.resource_type).copied().unwrap_or(0.0) <= 0.0 {
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                    self.set_collector_ui_state(collector.id, "waiting_for_capacity", &node.resource_type, 0.0);
                    if let Some(entity) = collection_entity_mut(&mut self.state.entities, collector.id, &entity_by_id) {
                        entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
                    }
                    continue;
                }
                if self.transport_node_by_entity.get(&collector.id) != Some(&node.id) {
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                }
                self.transport_node_by_entity.insert(collector.id, node.id);
                let dist = Self::distance_sq(collector.x, collector.y, node.x, node.y).sqrt();
                if dist >= node.min_effective_distance && dist <= node.max_effective_distance {
                    if !claim_transport_slot(node, &mut gathering_by_node) {
                        self.transport_wait_since_tick_by_entity
                            .entry(collector.id)
                            .or_insert(self.state.tick);
                        self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_WAITING_FOR_TURN, &node.resource_type, 0.0);
                        if let Some(entity) = collection_entity_mut(&mut self.state.entities, collector.id, &entity_by_id) {
                            let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                            vel.x = 0.0;
                            vel.y = 0.0;
                        }
                        continue;
                    }
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                    let gathered = gather_transport_inventory(&mut self.state.entities, collector.id, node.id,
                        &def, &node.resource_type, collector_def.transport_rate_per_second.max(0.0) as f64 * dt as f64,
                        &entity_by_id);
                    self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_GATHERING, &node.resource_type,
                        if dt > 0.0 { (gathered / dt as f64) as f32 } else { 0.0 });
                    if let Some(entity) = collection_entity_mut(
                        &mut self.state.entities, collector.id, &entity_by_id,
                    )
                    {
                        let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                        vel.x = 0.0;
                        vel.y = 0.0;
                    }
                } else if let Some(entity) = collection_entity_mut(
                    &mut self.state.entities, collector.id, &entity_by_id,
                )
                {
                    self.transport_wait_since_tick_by_entity.remove(&collector.id);
                    Self::drive_velocity_to_band(
                        entity,
                        speed,
                        node.x,
                        node.y,
                        node.min_effective_distance,
                        node.max_effective_distance,
                    );
                    self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_MOVING_TO_SOURCE, &node.resource_type, 0.0);
                }
                handled_transport = true;
            } else {
                self.transport_node_by_entity.remove(&collector.id);
                self.transport_wait_since_tick_by_entity.remove(&collector.id);
            }

            // Proximity mode only when not engaged in transport mode for this tick.
            if handled_transport {
                continue;
            }
            let proximity_node = if *nearest_compatible {
                Self::pick_best_node(
                    &collector,
                    &nodes,
                    CollectionMode::Proximity,
                    &collector_def.collects,
                )
            } else {
                nodes
                    .iter()
                    .filter(|n| n.mode == CollectionMode::Proximity)
                    .filter(|n| n.resource_type == *assigned_resource_type)
                    .min_by(|a, b| {
                        let da = Self::distance_sq(collector.x, collector.y, a.x, a.y);
                        let db = Self::distance_sq(collector.x, collector.y, b.x, b.y);
                        da.partial_cmp(&db)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.id.cmp(&b.id))
                    })
            };
            if let Some(node) = proximity_node {
                let dist = Self::distance_sq(collector.x, collector.y, node.x, node.y).sqrt();
                if dist >= node.min_effective_distance && dist <= node.max_effective_distance {
                    let waiting_for_retry = self
                        .collection_retry_tick_by_entity
                        .get(&collector.id)
                        .is_some_and(|next_tick| self.state.tick < *next_tick);
                    let blocker = if waiting_for_retry {
                        None
                    } else {
                        collector_def.minimum_distance.as_ref().and_then(|rule| {
                            Self::minimum_distance_violation(
                                &collector,
                                &self.state.entities,
                                rule,
                                &operating_collectors,
                            )
                        })
                    };
                    if waiting_for_retry || blocker.is_some() {
                        if let (Some(rule), Some(_)) =
                            (collector_def.minimum_distance.as_ref(), blocker)
                        {
                            let retry_ticks = retry_delay_ticks(rule.retry_after_ms, self.cfg.tps);
                            self.collection_retry_tick_by_entity.insert(
                                collector.id,
                                self.state.tick.saturating_add(retry_ticks),
                            );
                        }
                        self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_WAITING_FOR_TURN, &node.resource_type, 0.0);
                        if let Some(entity) = collection_entity_mut(
                            &mut self.state.entities, collector.id, &entity_by_id,
                        )
                        {
                            let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                            vel.x = 0.0;
                            vel.y = 0.0;
                        }
                        continue;
                    }
                    self.collection_retry_tick_by_entity.remove(&collector.id);
                    operating_collectors.insert(collector.id);
                } else {
                    self.collection_retry_tick_by_entity.remove(&collector.id);
                }
                let active = self.collector_ui_state_by_entity.get(&collector.id)
                    .and_then(|state| state.receiving_entity_id);
                let retry = matches!(collector.entity_type_id.as_str(), "collector_solar" | "collector_solar_v2")
                    .then(|| (self.solar_destination_retry_tick_by_entity.entry(collector.id).or_default(),
                        self.state.tick, retry_delay_ticks(self.cfg.solar_destination_retry_ms, self.cfg.tps)));
                let (activity, rate, recipient) = Self::advance_wireless_collection(
                    &mut self.state.entities, self.content.as_ref().unwrap(), &collector, node, &def, dt,
                    active, &collection_depots, &entity_by_id, retry);
                self.set_collector_ui_state(collector.id, activity, &node.resource_type, rate);
                if let Some(state) = self.collector_ui_state_by_entity.get_mut(&collector.id) {
                    state.receiving_entity_id = recipient;
                }
            } else {
                self.set_collector_ui_state(collector.id, COLLECTOR_ACTIVITY_IDLE, load_snapshot
                        .as_ref()
                        .map(|c| c.resource_type.as_str())
                        .unwrap_or(""), 0.0);
                if let Some(entity) = collection_entity_mut(
                    &mut self.state.entities, collector.id, &entity_by_id,
                )
                {
                    let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                    vel.x = 0.0;
                    vel.y = 0.0;
                }
            }
        }
        let transformed: HashSet<_> = state::transform_depleted_resource_nodes(
            &mut self.state.entities, self.content.as_ref().unwrap(), Some(&self.spawn_config),
        ).into_iter().collect();
        // Preserve partially loaded workers' delivery cycle when a food source
        // changes type but keeps its entity ID.
        self.transport_node_by_entity.retain(|collector_id, node_id| {
            if !transformed.contains(node_id) { return true; }
            self.transport_wait_since_tick_by_entity.remove(collector_id);
            if let Some(ui) = self.collector_ui_state_by_entity.get_mut(collector_id) {
                if collection_entity(&self.state.entities, *collector_id, &entity_by_id)
                    .is_some_and(|entity| resource_amount(entity, &ui.resource_type) > 0.0)
                {
                    ui.activity = COLLECTOR_ACTIVITY_MOVING_TO_DROPOFF.to_string();
                }
                ui.effective_rate_per_second = 0.0;
            }
            false
        });
        self.advance_colonizes(dt, &entity_by_id).await;
    }

    fn collector_states_for_stream(&self) -> Vec<pb::CollectorState> {
        let mut states: Vec<pb::CollectorState> = self
            .collector_ui_state_by_entity
            .iter()
            .map(|(entity_id, state)| pb::CollectorState {
                entity_id: *entity_id,
                activity: state.activity.clone(),
                resource_type: state.resource_type.clone(),
                carry_amount: 0.0,
                carry_capacity: 0.0,
                effective_rate_per_second: state.effective_rate_per_second,
                assigned_resource_type: state.assigned_resource_type.clone(),
                assigned_nearest_compatible: state.assigned_nearest_compatible,
                receiving_entity_id: state.receiving_entity_id,
                route_block_code: (!state.route_block_code.is_empty()).then(|| state.route_block_code.clone()),
            })
            .collect();
        states.sort_by_key(|state| state.entity_id);
        states
    }

    fn construction_progress_for_snapshot(&self) -> HashMap<u64, f32> {
        self.intents
            .active_intents()
            .iter()
            .filter_map(|(entity_id, active)| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Build(build)) => Some((*entity_id, build.progress)),
                Some(pb::action_state::Exec::Colonize(colonize)) => Some((*entity_id, colonize.progress)),
                _ => None,
            })
            .collect()
    }

    async fn publish_build_progress_if_due(&mut self) -> Option<Duration> {
        if self.last_build_progress_publish_at.elapsed() < Duration::from_millis(500) {
            return None;
        }
        let now_ms = current_unix_ms();
        let mut stamps = self.build_progress_stamps.clone();
        let mut owners = HashSet::new();
        let mut active_ids = HashSet::new();
        let mut states = Vec::new();
        for (entity_id, active) in self.intents.active_intents() {
            let construction = match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Build(state)) => Some((&state.blueprint_id, state.progress)),
                Some(pb::action_state::Exec::Upgrade(state)) => Some((&state.target_entity_type_id, state.progress)),
                Some(pb::action_state::Exec::Research(state)) => Some((&state.technology_id, state.progress)),
                Some(pb::action_state::Exec::Colonize(state)) => {
                    active_ids.insert(*entity_id);
                    owners.insert(active.metadata.player_id.clone());
                    let blueprint = "planet_blue_inhabitated";
                    let updated_at = stamps.get(entity_id).filter(|(b, p, _)| b == blueprint && *p == state.progress)
                        .map_or(now_ms, |(_, _, t)| *t);
                    stamps.insert(*entity_id, (blueprint.into(), state.progress, updated_at));
                    states.push(serde_json::json!({
                        "entity_id": entity_id, "owner_player_id": active.metadata.player_id,
                        "blueprint_id": blueprint, "progress": state.progress,
                        "progress_updated_at_unix_ms": updated_at,
                    }));
                    continue;
                }
                _ => None,
            };
            let Some((blueprint, progress)) = construction else { continue; };
            active_ids.insert(*entity_id);
            owners.insert(active.metadata.player_id.clone());
            let updated_at = match stamps.get(entity_id) {
                Some((previous_blueprint, previous_progress, previous_time))
                    if previous_blueprint == blueprint && *previous_progress == progress => *previous_time,
                _ => now_ms,
            };
            stamps.insert(*entity_id, (blueprint.clone(), progress, updated_at));
            states.push(serde_json::json!({
                "entity_id": entity_id,
                "owner_player_id": active.metadata.player_id,
                "blueprint_id": blueprint,
                "progress": progress,
                "progress_updated_at_unix_ms": updated_at,
            }));
        }
        stamps.retain(|id, _| active_ids.contains(id));
        if owners.is_empty() && self.previous_build_progress_owners.is_empty() {
            self.last_build_progress_publish_at = Instant::now();
            return None;
        }
        states.sort_by_key(|state| state["entity_id"].as_u64().unwrap_or(0));
        let mut recipients: Vec<_> = owners.union(&self.previous_build_progress_owners).cloned().collect();
        recipients.sort();
        let payload = serde_json::json!({
            "type": "build-progress",
            "run_id": self.redis.run_id,
            "server_tick": self.state.tick,
            "server_time_ms": now_ms,
            "recipients": recipients,
            "states": states,
        });
        let redis_started = Instant::now();
        let result = self.redis.publish_build_progress_batch(&payload).await;
        let redis_duration = redis_started.elapsed();
        match result {
            Ok(_) => {
                self.last_build_progress_publish_at = Instant::now();
                self.build_progress_stamps = stamps;
                self.previous_build_progress_owners = owners;
            }
            Err(error) => warn!(?error, "build progress batch publish failed"),
        }
        Some(redis_duration)
    }

    fn combat_effect_states_for_stream(&self) -> Vec<pb::CombatEffectState> {
        let mut states: Vec<pb::CombatEffectState> = self
            .combat_effect_ui_state_by_entity
            .iter()
            .map(|(entity_id, state)| pb::CombatEffectState {
                entity_id: *entity_id,
                activity: state.activity.clone(),
                target_id: state.target_id,
                attack_id: state.attack_id.clone(),
                updated_tick: state.updated_tick,
            })
            .collect();
        states.sort_by_key(|state| state.entity_id);
        states
    }

    /// Run one tick (for tests). Does not wait for ticker.
    pub async fn run_one_tick(&mut self) -> Result<()> {
        if !self.process_scenario_controls().await? { return Ok(()); }
        let dt = 1.0 / self.cfg.tps as f32;
        let snapshot_interval = (self.cfg.tps as u64) * self.cfg.snapshot_every_secs;

        // M6: Process pending joins (spawn on join)
        self.process_pending_starts().await;
        self.process_pending_raider_spawns().await;

        let batch_start = Instant::now();
        let mut cmds_this_tick: u32 = 0;
        let read_count = self.cfg.max_cmds_per_tick as usize;
        if let Ok(Some(entries)) = self
            .redis
            .read_new_intents(&self.last_intent_id, read_count)
            .await
        {
            for (entry_id, bytes) in entries {
                if cmds_this_tick >= self.cfg.max_cmds_per_tick {
                    warn!(
                        tick = self.state.tick,
                        limit = self.cfg.max_cmds_per_tick,
                        "max_cmds_per_tick reached, deferring remaining"
                    );
                    break;
                }
                if self.cfg.max_batch_ms > 0
                    && batch_start.elapsed().as_millis() as u64 >= self.cfg.max_batch_ms
                {
                    warn!(
                        tick = self.state.tick,
                        elapsed_ms = batch_start.elapsed().as_millis() as u64,
                        limit_ms = self.cfg.max_batch_ms,
                        "max_batch_ms reached, deferring remaining"
                    );
                    break;
                }
                if let Err(err) = self.process_raw_intent(bytes.as_slice()).await {
                    warn!(error = ?err, "failed to handle intent payload from Redis");
                }
                cmds_this_tick += 1;
                self.last_intent_id = entry_id;
            }
        }

        self.intents.prune_convoys();
        self.intents.prune_sentries();
        self.intents.prune_escorts();
        self.cancel_invalid_escorts().await?;
        let finished =
            self.intents
                .follow_targets(&mut self.state, self.cfg.default_entity_speed, dt);
        if let Err(error) = self.persist_changed_move_routes().await {
            warn!(?error, "failed to persist Move route progress");
        }
        for (entity_id, metadata) in finished {
            if let Err(err) = self.redis.clear_active_intent(entity_id).await {
                warn!(error = ?err, entity_id, "failed to clear active intent tracking");
            }
            if let Err(err) = self
                .emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Finished,
                    pb::LifecycleReason::None,
                    self.state.tick,
                )
                .await
            {
                warn!(error = ?err, intent_id = %format_uuid(&metadata.intent_id), "failed to emit FINISHED lifecycle event");
            }
        }
        let npc_commands = self.apply_raider_ai();
        let combat = self.apply_autonomous_combat(dt, &npc_commands);
        self.intents.prepare_sentries(&combat.engagements, dt);
        self.intents.prepare_escorts(&combat.engagements);
        self.emit_laser_shots(&combat.laser_shots).await;
        self.emit_combat_destructions(&combat.destructions).await;
        self.cancel_destroyed_intents(&combat.dead_entity_ids).await;
        self.apply_repairs(dt).await;
        self.apply_resource_collection(dt).await;
        self.advance_deliveries(dt).await;
        self.advance_resupplies(dt).await;
        let starvation_damage = self.maintain_depot_operations(dt).await;
        self.advance_builds(dt).await;
        self.advance_research(dt).await;
        let kinetic_sweep = self.advance_combat_motion(dt, combat.projectile_spawns).await?;
        self.finish_kinetic_sweep(&kinetic_sweep).await;
        let radiation_source_by_victim = self.apply_radiation_damage(dt);
        let radiation_damaged_entities: HashSet<u64> = radiation_source_by_victim.keys().copied().collect();
        let radiation_victims: Vec<pb::Entity> = self
            .state
            .entities
            .iter()
            .filter(|entity| entity.health <= 0.0 && radiation_damaged_entities.contains(&entity.id))
            .cloned()
            .collect();
        let radiation_dead_entity_ids = self.remove_zero_health_entities();
        if let Some(content) = self.content.as_ref() {
            for victim in &radiation_victims {
                discovery::forget_destroyed(&mut self.state, content, victim);
            }
        }
        self.emit_radiation_destructions(&radiation_victims, &radiation_source_by_victim).await;
        self.cancel_destroyed_intents(&radiation_dead_entity_ids)
            .await;
        let consumed = self.complete_colonizes().await;
        self.cancel_invalid_escorts().await?;
        self.persist_escort_changes().await?;
        if let Err(error) = self.persist_convoy_changes().await {
            tracing::warn!(?error, "failed to persist Convoy changes; retry next tick");
        }
        if let Err(error) = self.persist_sentry_changes().await {
            warn!(?error, "failed to persist Sentry state");
        }
        self.publish_script_debug().await;
        self.state.tick += 1;
        if let Some(content) = self.content.as_ref() {
            discovery::observe(&mut self.state, content);
        }

        let mut delta = compute_delta(
            &self.prev_state,
            &self.state,
            &self.prev_collector_ui_state_by_entity,
            &self.collector_ui_state_by_entity,
            &self.prev_combat_effect_ui_state_by_entity,
            &self.combat_effect_ui_state_by_entity,
            self.cfg.eps_pos,
            self.cfg.eps_vel,
            &starvation_damage,
            &radiation_damaged_entities,
        );
        colonize::append_consumption(&mut delta, &consumed);
        apply_kinetic_sweep(&mut delta, kinetic_sweep);
        self.intents.append_move_order_changes(&mut delta);
        self.intents.append_sentry_changes(&mut delta);
        self.intents.append_convoy_changes(&mut delta);
        self.intents.append_escort_changes(&mut delta);
        self.state.discovered_entities.append_changes(&mut delta);
        if should_publish_delta(&delta) {
            if let Ok(id) = self.redis.publish_delta(&delta).await {
                self.last_delta_id = Some(id);
                self.intents.acknowledge_move_order_changes(&delta);
                self.intents.acknowledge_sentry_changes(&delta);
                self.intents.acknowledge_convoy_changes(&delta);
                self.intents.acknowledge_escort_changes(&delta);
                self.state.discovered_entities.acknowledge_changes();
            }
        }
        let _ = self.publish_build_progress_if_due().await;
        if self.state.tick % snapshot_interval == 0 {
            let boundary = self.last_delta_id.as_deref().unwrap_or("0-0");
            let collector_states = self.collector_states_for_stream();
            let combat_effect_states = self.combat_effect_states_for_stream();
            let build_progress = self.construction_progress_for_snapshot();
            if self
                .redis
                .publish_snapshot(
                    &self.state,
                    &self.resource_spend_total,
                    &self.resource_gain_total,
                    boundary,
                    collector_states,
                    combat_effect_states,
                    self.intents.convoys.clone(),
                    self.intents.move_orders_for_snapshot(),
                    self.intents.sentries.clone(),
                    self.intents.escorts.clone(),
                    self.intents.collection_orders_for_snapshot(),
                    self.combat.return_positions_for_snapshot(),
                )
                .await
                .is_ok()
            {
                if let Err(error) = self
                    .redis
                    .checkpoint_construction_progress(&build_progress)
                    .await
                {
                    warn!(?error, "failed to checkpoint construction progress");
                }
            }
        }
        if self.state.tick % (self.cfg.tps as u64) == 0 {
            log_sample(&self.state);
        }
        self.prev_state = self.state.clone_for_delta();
        self.finish_scenario_tick().await?;
        self.prev_collector_ui_state_by_entity = self.collector_ui_state_by_entity.clone();
        self.prev_combat_effect_ui_state_by_entity = self.combat_effect_ui_state_by_entity.clone();
        Ok(())
    }

    pub async fn run(&mut self) -> anyhow::Result<()> {
        let dt = 1.0 / self.cfg.tps as f32;
        let tick_budget = Duration::from_secs_f64(1.0 / self.cfg.tps as f64);
        let tick_timing_window_ticks = self.cfg.tps as usize * TICK_TIMING_WINDOW_SECS;
        let mut ticker = interval(Duration::from_micros(
            (1_000_000.0 / self.cfg.tps as f64) as u64,
        ));
        let snapshot_interval = (self.cfg.tps as u64) * self.cfg.snapshot_every_secs;
        let mut tick_durations = self
            .telemetry
            .as_ref()
            .map(|_| HashMap::<bool, Vec<Duration>>::new());
        let mut phase_durations = self
            .telemetry
            .as_ref()
            .map(|_| HashMap::<bool, HashMap<&'static str, Vec<Duration>>>::new());
        let mut raider_ai_work_counts = self
            .telemetry
            .as_ref()
            .map(|_| HashMap::<bool, Vec<(usize, usize)>>::new());
        let mut host_sampler = self.telemetry.as_ref().map(|_| HostSampler::new());

        loop {
            ticker.tick().await;
            // Reload is a tick-boundary control operation, including while paused.
            self.process_content_reload().await?;
            if !self.process_scenario_controls().await? { continue; }
            let raider_ai_spatial_index_enabled = self
                .cfg
                .raider_ai_spatial_index_mode
                .enabled_at(self.state.tick, self.cfg.tps);
            let tick_started = tick_durations.as_ref().map(|_| Instant::now());
            let mut phase_started = tick_started;

            // M6: Process pending joins (spawn on join)
            self.process_pending_starts().await;
            self.process_pending_raider_spawns().await;
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "joins",
                &mut phase_started,
            );

            // Phase B: Ingest intents from Redis stream (tick-bounded)
            let batch_start = Instant::now();
            let mut cmds_this_tick: u32 = 0;
            let read_count = self.cfg.max_cmds_per_tick as usize;

            if let Ok(Some(entries)) = self
                .redis
                .read_new_intents(&self.last_intent_id, read_count)
                .await
            {
                for (entry_id, bytes) in entries {
                    // Tick-bounded ingress: respect max_cmds_per_tick
                    if cmds_this_tick >= self.cfg.max_cmds_per_tick {
                        warn!(
                            tick = self.state.tick,
                            limit = self.cfg.max_cmds_per_tick,
                            "max_cmds_per_tick reached, deferring remaining"
                        );
                        break;
                    }
                    // Tick-bounded ingress: respect max_batch_ms
                    if self.cfg.max_batch_ms > 0
                        && batch_start.elapsed().as_millis() as u64 >= self.cfg.max_batch_ms
                    {
                        warn!(
                            tick = self.state.tick,
                            elapsed_ms = batch_start.elapsed().as_millis() as u64,
                            limit_ms = self.cfg.max_batch_ms,
                            "max_batch_ms reached, deferring remaining"
                        );
                        break;
                    }

                    if let Err(err) = self.process_raw_intent(bytes.as_slice()).await {
                        warn!(error = ?err, "failed to handle intent payload from Redis");
                    }
                    cmds_this_tick += 1;
                    // Advance cursor per-entry so unprocessed entries are re-read next tick
                    self.last_intent_id = entry_id;
                }
            }
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "intent_ingest",
                &mut phase_started,
            );

            // M1: No process_pending step. Intents are activated immediately
            // inside handle_envelope via IntentManager::try_activate.

            // Advance currently executing actions (e.g., Move) toward targets
            self.intents.prune_convoys();
            self.intents.prune_sentries();
            self.intents.prune_escorts();
            self.cancel_invalid_escorts().await?;
            let finished =
                self.intents
                    .follow_targets(&mut self.state, self.cfg.default_entity_speed, dt);
            if let Err(error) = self.persist_changed_move_routes().await {
                warn!(?error, "failed to persist Move route progress");
            }
            for (entity_id, metadata) in finished {
                // M2: clear tracking before emitting lifecycle event
                if let Err(err) = self.redis.clear_active_intent(entity_id).await {
                    warn!(error = ?err, entity_id, "failed to clear active intent tracking");
                }
                if let Err(err) = self
                    .emit_lifecycle_event(
                        &metadata,
                        pb::LifecycleState::Finished,
                        pb::LifecycleReason::None,
                        self.state.tick,
                    )
                    .await
                {
                    warn!(error = ?err, intent_id = %format_uuid(&metadata.intent_id), "failed to emit FINISHED lifecycle event");
                }
            }
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "movement",
                &mut phase_started,
            );
            let npc_commands = self.apply_raider_ai();
            if let Some(work_counts) = raider_ai_work_counts.as_mut() {
                work_counts
                    .entry(raider_ai_spatial_index_enabled)
                    .or_default()
                    .push((
                        npc_commands.processed_raiders,
                        npc_commands.deferred_raiders,
                    ));
            }
            for (phase, duration) in &npc_commands.phase_durations {
                record_tick_phase_duration(
                    phase_durations.as_mut(),
                    raider_ai_spatial_index_enabled,
                    phase,
                    *duration,
                );
            }
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "raider_ai",
                &mut phase_started,
            );
            let combat = self.apply_autonomous_combat(dt, &npc_commands);
            self.intents.prepare_sentries(&combat.engagements, dt);
            self.intents.prepare_escorts(&combat.engagements);
            self.emit_laser_shots(&combat.laser_shots).await;
            self.emit_combat_destructions(&combat.destructions).await;
            self.cancel_destroyed_intents(&combat.dead_entity_ids).await;
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "combat",
                &mut phase_started,
            );
            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            self.apply_repairs(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_repairs", subphase_started);

            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            self.apply_resource_collection(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_collection", subphase_started);

            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            self.advance_deliveries(dt).await;
            self.advance_resupplies(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_deliveries", subphase_started);

            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            let starvation_damage = self.maintain_depot_operations(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_depot_operation", subphase_started);

            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            self.advance_builds(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_builds", subphase_started);

            let subphase_started = phase_started.as_ref().map(|_| Instant::now());
            self.advance_research(dt).await;
            record_tick_subphase(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                "economy_research", subphase_started);

            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "economy",
                &mut phase_started,
            );
            let kinetic_sweep = self.advance_combat_motion(dt, combat.projectile_spawns).await?;
            self.finish_kinetic_sweep(&kinetic_sweep).await;
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "physics",
                &mut phase_started,
            );
            let radiation_source_by_victim = self.apply_radiation_damage(dt);
            let radiation_damaged_entities: HashSet<u64> = radiation_source_by_victim.keys().copied().collect();
            let radiation_victims: Vec<pb::Entity> = self
                .state
                .entities
                .iter()
                .filter(|entity| entity.health <= 0.0 && radiation_damaged_entities.contains(&entity.id))
                .cloned()
                .collect();
            let radiation_dead_entity_ids = self.remove_zero_health_entities();
            if let Some(content) = self.content.as_ref() {
                for victim in &radiation_victims {
                    discovery::forget_destroyed(&mut self.state, content, victim);
                }
            }
            self.emit_radiation_destructions(&radiation_victims, &radiation_source_by_victim).await;
            self.cancel_destroyed_intents(&radiation_dead_entity_ids)
                .await;
            let consumed = self.complete_colonizes().await;
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "radiation",
                &mut phase_started,
            );
            self.cancel_invalid_escorts().await?;
            self.persist_escort_changes().await?;
            if let Err(error) = self.persist_convoy_changes().await {
                tracing::warn!(?error, "failed to persist Convoy changes; retry next tick");
            }
            if let Err(error) = self.persist_sentry_changes().await {
                warn!(?error, "failed to persist Sentry state");
            }
        self.publish_script_debug().await;
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "debug_publish",
                &mut phase_started,
            );
            self.state.tick += 1;
            if let Some(content) = self.content.as_ref() {
                discovery::observe(&mut self.state, content);
            }

            // Delta
            let mut delta = compute_delta(
                &self.prev_state,
                &self.state,
                &self.prev_collector_ui_state_by_entity,
                &self.collector_ui_state_by_entity,
                &self.prev_combat_effect_ui_state_by_entity,
                &self.combat_effect_ui_state_by_entity,
                self.cfg.eps_pos,
                self.cfg.eps_vel,
                &starvation_damage,
                &radiation_damaged_entities,
            );
            colonize::append_consumption(&mut delta, &consumed);
            apply_kinetic_sweep(&mut delta, kinetic_sweep);
            self.intents.append_move_order_changes(&mut delta);
            self.intents.append_sentry_changes(&mut delta);
            self.intents.append_convoy_changes(&mut delta);
            self.intents.append_escort_changes(&mut delta);
            self.state.discovered_entities.append_changes(&mut delta);
            if should_publish_delta(&delta) {
                match self.redis.publish_delta(&delta).await {
                    Ok(id) => {
                        self.last_delta_id = Some(id);
                        self.intents.acknowledge_move_order_changes(&delta);
                        self.intents.acknowledge_sentry_changes(&delta);
                        self.intents.acknowledge_convoy_changes(&delta);
                        self.intents.acknowledge_escort_changes(&delta);
                        self.state.discovered_entities.acknowledge_changes();
                    },
                    Err(e) => error!(?e, "delta publish failed"),
                }
            }
            if let Some(duration) = self.publish_build_progress_if_due().await {
                record_tick_phase_duration(phase_durations.as_mut(), raider_ai_spatial_index_enabled,
                    "build_progress_redis_publish", duration);
            }
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "delta_publish",
                &mut phase_started,
            );
            // Periodic snapshot
            if self.state.tick % snapshot_interval == 0 {
                let boundary = self.last_delta_id.as_deref().unwrap_or("0-0");
                let collector_states = self.collector_states_for_stream();
                let combat_effect_states = self.combat_effect_states_for_stream();
                let build_progress = self.construction_progress_for_snapshot();
                if let Err(e) = self
                    .redis
                    .publish_snapshot(
                        &self.state,
                        &self.resource_spend_total,
                        &self.resource_gain_total,
                        boundary,
                        collector_states,
                        combat_effect_states,
                        self.intents.convoys.clone(),
                        self.intents.move_orders_for_snapshot(),
                        self.intents.sentries.clone(),
                        self.intents.escorts.clone(),
                        self.intents.collection_orders_for_snapshot(),
                        self.combat.return_positions_for_snapshot(),
                    )
                    .await
                {
                    error!(?e, "snapshot publish failed");
                } else if let Err(e) = self
                    .redis
                    .checkpoint_construction_progress(&build_progress)
                    .await
                {
                    error!(?e, "construction progress checkpoint failed");
                }
            }
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "snapshot_publish",
                &mut phase_started,
            );

            // Log once per second
            if self.state.tick % (self.cfg.tps as u64) == 0 {
                log_sample(&self.state);
            }

            self.prev_state = self.state.clone_for_delta();
            self.finish_scenario_tick().await?;
            self.prev_collector_ui_state_by_entity = self.collector_ui_state_by_entity.clone();
            self.prev_combat_effect_ui_state_by_entity =
                self.combat_effect_ui_state_by_entity.clone();
            record_tick_phase(
                phase_durations.as_mut(),
                raider_ai_spatial_index_enabled,
                "state_copy",
                &mut phase_started,
            );

            if let (Some(tick_started), Some(tick_durations)) =
                (tick_started, tick_durations.as_mut())
            {
                let reaches_experiment_boundary = self.cfg.raider_ai_spatial_index_mode
                    == crate::config::RaiderAiSpatialIndexMode::Alternating
                    && self
                        .cfg
                        .raider_ai_spatial_index_mode
                        .enabled_at(self.state.tick, self.cfg.tps)
                        != raider_ai_spatial_index_enabled;
                let samples = tick_durations
                    .entry(raider_ai_spatial_index_enabled)
                    .or_insert_with(|| Vec::with_capacity(tick_timing_window_ticks));
                samples.push(tick_started.elapsed());
                if samples.len() == tick_timing_window_ticks || reaches_experiment_boundary {
                    let summary = summarize_tick_durations(samples, tick_budget)
                        .expect("tick timing window is non-empty");
                    samples.clear();
                    let mut phase_summaries: Vec<_> = phase_durations
                        .as_mut()
                        .expect("telemetry enabled")
                        .entry(raider_ai_spatial_index_enabled)
                        .or_default()
                        .drain()
                        .filter_map(|(phase, samples)| {
                            summarize_tick_durations(&samples, tick_budget)
                                .map(|summary| (phase, summary))
                        })
                        .collect();
                    phase_summaries.sort_by_key(|(phase, _)| *phase);
                    let work_counts = raider_ai_work_counts
                        .as_mut()
                        .expect("telemetry enabled")
                        .entry(raider_ai_spatial_index_enabled)
                        .or_default();
                    let mut processed: Vec<_> = work_counts
                        .iter()
                        .map(|(processed, _)| *processed)
                        .collect();
                    let mut deferred: Vec<_> =
                        work_counts.iter().map(|(_, deferred)| *deferred).collect();
                    let (raider_ai_processed_p50, raider_ai_processed_p95) =
                        count_percentiles(&mut processed);
                    let (raider_ai_deferred_p50, raider_ai_deferred_p95) =
                        count_percentiles(&mut deferred);
                    work_counts.clear();
                    let telemetry = self.telemetry.as_ref().expect("telemetry enabled").clone();
                    let game_id = self.cfg.game_id.clone();
                    let server_tick = self.state.tick;
                    let entity_count = self.state.entities.len();
                    let raider_entity_count = self.state.entities.iter()
                        .filter(|entity| entity.owner_player_id == RAIDERS_OWNER).count();
                    let player_entity_count = self.state.entities.iter()
                        .filter(|entity| is_player_owner(&entity.owner_player_id)).count();
                    let connected_player_count = match self.redis.connected_player_count().await {
                        Ok(count) => Some(count),
                        Err(error) => {
                            warn!(?error, "failed to read connected player count");
                            None
                        }
                    };
                    let host_metrics = host_sampler.as_mut().expect("telemetry enabled").sample();
                    tokio::spawn(async move {
                        if let Err(error) = telemetry
                            .publish_tick_timings(
                                &game_id,
                                server_tick,
                                entity_count,
                                raider_entity_count,
                                player_entity_count,
                                connected_player_count,
                                host_metrics,
                                raider_ai_spatial_index_enabled,
                                raider_ai_processed_p50,
                                raider_ai_processed_p95,
                                raider_ai_deferred_p50,
                                raider_ai_deferred_p95,
                                tick_budget,
                                summary,
                                phase_summaries,
                            )
                            .await
                        {
                            warn!(?error, "failed to publish tick timing telemetry");
                        }
                    });
                }
            }
        }
    }

    async fn process_raw_intent(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() { return Ok(()); } // Stale world commands still advance the stream cursor.
        match pb::IntentEnvelope::decode(bytes) {
            Ok(envelope) => self.handle_envelope(envelope).await,
            Err(_) => {
                // Legacy fallback to bare Intent
                let intent = pb::Intent::decode(bytes)?;
                self.handle_legacy_intent(intent).await
            }
        }
    }

    async fn handle_envelope(&mut self, envelope: pb::IntentEnvelope) -> Result<()> {
        let accept_tick = self.state.tick;
        let player_id = envelope.player_id.clone();
        let client_seq = envelope.client_seq;
        let protocol_version = envelope.protocol_version;
        let intent_id = if envelope.intent_id.is_empty() {
            Uuid::now_v7().into_bytes().to_vec()
        } else {
            envelope.intent_id.clone()
        };
        let client_cmd_id = envelope.client_cmd_id.clone();

        let policy =
            pb::IntentPolicy::try_from(envelope.policy).unwrap_or(pb::IntentPolicy::ReplaceActive);

        let metadata = IntentMetadata {
            entity_id: 0,
            intent_id: intent_id.clone(),
            client_cmd_id: client_cmd_id.clone(),
            player_id: player_id.clone(),
            protocol_version,
            server_tick: accept_tick,
            policy,
        };

        self.emit_lifecycle_event(
            &metadata,
            pb::LifecycleState::Received,
            pb::LifecycleReason::None,
            accept_tick,
        )
        .await?;

        if let Err(validation_err) = ensure_uuid_v7(&client_cmd_id, "client_cmd_id") {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::InvalidTarget,
                accept_tick,
            )
            .await?;
            warn!(
                player_id = %player_id,
                error = ?validation_err,
                "invalid client_cmd_id (expected UUIDv7)"
            );
            return Err(validation_err);
        }

        if !envelope.intent_id.is_empty() {
            if let Err(validation_err) = ensure_uuid_v7(&intent_id, "intent_id") {
                self.emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget,
                    accept_tick,
                )
                .await?;
                warn!(
                    player_id = %player_id,
                    error = ?validation_err,
                    "invalid intent_id (expected UUIDv7)"
                );
                return Err(validation_err);
            }
        }

        if protocol_version != ENGINE_PROTOCOL_MAJOR {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::ProtocolMismatch,
                accept_tick,
            )
            .await?;
            warn!(player_id = %player_id, expected = ENGINE_PROTOCOL_MAJOR, got = protocol_version, "protocol mismatch");
            return Err(anyhow!("protocol mismatch"));
        }

        // Unlike legacy defaulting for other commands, Convoy never interprets
        // an unknown policy as a destructive replacement.
        if matches!(&envelope.payload, Some(intent_envelope::Payload::Convoy(_)))
            && pb::IntentPolicy::try_from(envelope.policy).is_err() {
            self.emit_route_edit_event(&metadata, pb::LifecycleState::Rejected, pb::LifecycleReason::InvalidTarget).await?;
            bail!("invalid Convoy policy");
        }

        // Per-player client_seq validation (skip for legacy intents with seq=0)
        if client_seq > 0 {
            if let Some(last_seq) = self.player_last_seq.get(&player_id).copied() {
                if client_seq <= last_seq {
                    self.emit_lifecycle_event(
                        &metadata,
                        pb::LifecycleState::Rejected,
                        pb::LifecycleReason::OutOfOrder,
                        accept_tick,
                    )
                    .await?;
                    warn!(player_id = %player_id, client_seq, last_seq, "dropping out-of-order intent");
                    return Err(anyhow!("out of order"));
                }
            }
        }

        if let Some(existing_intent_id) = self
            .redis
            .existing_intent_for_cmd(&player_id, &client_cmd_id)
            .await?
        {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::Duplicate,
                accept_tick,
            )
            .await?;
            warn!(player_id = %player_id, existing_intent_id = %format_uuid(&existing_intent_id), "duplicate client_cmd_id received");
            return Err(anyhow!("duplicate command"));
        }

        // Update seq tracking (only for non-zero seq values)
        if client_seq > 0 {
            self.player_last_seq.insert(player_id.clone(), client_seq);
            // M2: persist to Redis so reconnect handshake can report last_processed_client_seq
            self.redis
                .persist_player_seq(&player_id, client_seq)
                .await?;
        }
        self.redis
            .store_client_cmd(&player_id, &client_cmd_id, &intent_id, DEDUPE_TTL_SECS)
            .await?;

        let mut payload_intent = match envelope.payload {
            Some(intent_envelope::Payload::SelfDestruct(order)) => {
                let metadata = IntentMetadata { entity_id: order.entity_id, ..metadata };
                if let Some(content) = self.content.as_ref() {
                    discovery::forget_self_destruct(&mut self.state, content, &player_id, order.entity_id);
                }
                if let Err(reason) = self_destruct_entity(&mut self.state.entities, &player_id, order.entity_id) {
                    self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected, reason, accept_tick).await?;
                    return Err(anyhow!("invalid self-destruct target"));
                }
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Accepted, pb::LifecycleReason::None, accept_tick).await?;
                self.clear_fractional_for_entity(order.entity_id);
                self.cancel_destroyed_intents(&[order.entity_id]).await;
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Finished, pb::LifecycleReason::None, accept_tick).await?;
                return Ok(());
            }
            Some(intent_envelope::Payload::JettisonCargo(order)) => {
                let metadata = IntentMetadata { entity_id: order.entity_id, ..metadata };
                let result = self.content.as_ref().ok_or(pb::LifecycleReason::InvalidTarget)
                    .and_then(|content| logistics::jettison_cargo(&mut self.state.entities, content,
                        &player_id, order.entity_id));
                if let Err(reason) = result {
                    self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected, reason, accept_tick).await?;
                    return Err(anyhow!("invalid jettison cargo target"));
                }
                // CollectionLoad is derived from inventory on each update; no cargo balance is cached.
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Accepted, pb::LifecycleReason::None, accept_tick).await?;
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Finished, pb::LifecycleReason::None, accept_tick).await?;
                return Ok(());
            }
            Some(intent_envelope::Payload::AssignDepot(order)) => {
                let metadata = IntentMetadata { entity_id: order.entity_id, ..metadata };
                let result = self.content.as_ref().ok_or(pb::LifecycleReason::InvalidTarget)
                    .and_then(|content| logistics::assign_delivery_depot(&mut self.state.entities, content,
                        &player_id, order.entity_id, order.target_id));
                if let Err(reason) = result {
                    self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected, reason, accept_tick).await?;
                    return Err(anyhow!("invalid collection depot assignment"));
                }
                // A fresh explicit preference takes effect on the next collection pass.
                self.solar_destination_retry_tick_by_entity.remove(&order.entity_id);
                if let Some(state) = self.collector_ui_state_by_entity.get_mut(&order.entity_id) {
                    state.receiving_entity_id = None;
                }
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Accepted, pb::LifecycleReason::None, accept_tick).await?;
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Finished, pb::LifecycleReason::None, accept_tick).await?;
                return Ok(());
            }
            Some(intent_envelope::Payload::Escort(order)) => {
                return self.activate_escort(order, metadata).await;
            }
            Some(intent_envelope::Payload::Sentry(order)) => {
                return self.activate_sentry(order, metadata).await;
            }
            Some(intent_envelope::Payload::Convoy(order)) => {
                return self.activate_convoy(order, metadata).await;
            }
            Some(intent_envelope::Payload::Move(m)) => {
                info!(entity_id = m.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, "accept intent=Move");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Move(m)),
                }
            }
            Some(intent_envelope::Payload::Attack(a)) => {
                info!(entity_id = a.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, target_id = a.target_id, "accept intent=Attack");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Attack(a)),
                }
            }
            Some(intent_envelope::Payload::Build(b)) => {
                if let Some(loc) = b.location.as_ref() {
                    info!(entity_id = b.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, blueprint_id = b.blueprint_id, loc_x = loc.x, loc_y = loc.y, "accept intent=Build");
                } else {
                    info!(entity_id = b.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, blueprint_id = b.blueprint_id, "accept intent=Build (missing location)");
                }
                pb::Intent {
                    kind: Some(pb::intent::Kind::Build(b)),
                }
            }
            Some(intent_envelope::Payload::Upgrade(u)) => {
                info!(entity_id = u.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, target_entity_type_id = u.target_entity_type_id, "accept intent=Upgrade");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Upgrade(u)),
                }
            }
            Some(intent_envelope::Payload::Research(r)) => {
                info!(entity_id = r.entity_id, technology_id = r.technology_id, player = %player_id, "accept intent=Research");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Research(r)),
                }
            }
            Some(intent_envelope::Payload::Collect(c)) => {
                info!(entity_id = c.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, "accept intent=Collect");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Collect(c)),
                }
            }
            Some(intent_envelope::Payload::Resupply(r)) => {
                pb::Intent { kind: Some(pb::intent::Kind::Resupply(r)) }
            }
            Some(intent_envelope::Payload::Deliver(d)) => {
                if d.donor_id == 0 {
                    info!(entity_id = d.entity_id, target_id = d.target_id, player = %player_id, "accept intent=Deliver");
                } else {
                    info!(entity_id = d.entity_id, donor_id = d.donor_id, target_id = d.target_id, resources = ?d.resource_type_ids,
                        player = %player_id, "accept intent=Transport");
                }
                pb::Intent { kind: Some(pb::intent::Kind::Deliver(d)) }
            }
            Some(intent_envelope::Payload::Repair(r)) => {
                info!(entity_id = r.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, target_id = r.target_id, "accept intent=Repair");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Repair(r)),
                }
            }
            Some(intent_envelope::Payload::Colonize(c)) => {
                // Eligibility and the channel are authoritative engine transitions.
                info!(entity_id = c.entity_id, intent_id = %format_uuid(&intent_id), player = %player_id, planet_entity_id = c.planet_entity_id, "accept intent=Colonize");
                pb::Intent {
                    kind: Some(pb::intent::Kind::Colonize(c)),
                }
            }
            None => {
                warn!(player_id = %player_id, "envelope missing payload");
                self.emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget,
                    accept_tick,
                )
                .await?;
                return Err(anyhow!("envelope missing payload"));
            }
        };

        // M6: Ownership check — reject if entity not owned by issuing player.
        let entity_id = match payload_intent.kind.as_ref() {
            Some(pb::intent::Kind::Move(m)) => m.entity_id,
            Some(pb::intent::Kind::Attack(a)) => a.entity_id,
            Some(pb::intent::Kind::Build(b)) => b.entity_id,
            Some(pb::intent::Kind::Collect(c)) => c.entity_id,
            Some(pb::intent::Kind::Repair(r)) => r.entity_id,
            Some(pb::intent::Kind::Upgrade(u)) => u.entity_id,
            Some(pb::intent::Kind::Research(r)) => r.entity_id,
            Some(pb::intent::Kind::Deliver(d)) => d.entity_id,
            Some(pb::intent::Kind::Resupply(r)) => r.entity_id,
            Some(pb::intent::Kind::Colonize(c)) => c.entity_id,
            None => {
                self.emit_lifecycle_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget,
                    accept_tick,
                )
                .await?;
                return Err(anyhow!("intent missing kind"));
            }
        };
        let metadata = IntentMetadata { entity_id, ..metadata };
        if let Some(pb::intent::Kind::Colonize(order)) = payload_intent.kind.as_ref() {
            let result = self.content.as_ref().ok_or(pb::ColonizeRejectionReason::ActorUnsupported)
                .and_then(|content| colonize::preflight(
                    self.state.entities.iter().find(|e| e.id == order.entity_id),
                    self.state.entities.iter().find(|e| e.id == order.planet_entity_id),
                    &player_id, content).map(|_| ()));
            if let Err(reason) = result {
                self.emit_colonize_rejection(&metadata, Some(order.planet_entity_id), reason,
                    pb::LifecycleState::Rejected,
                    if reason == pb::ColonizeRejectionReason::ActorNotOwned { pb::LifecycleReason::NotOwned }
                    else { pb::LifecycleReason::InvalidTarget }, accept_tick).await?;
                return Err(anyhow!("colonization rejected: {}", reason.as_str_name()));
            }
        }
        let entity_owner = self
            .state
            .entities
            .iter()
            .find(|e| e.id == entity_id)
            .map(|e| e.owner_player_id.clone());
        match entity_owner {
            None => {
                if let Some(pb::intent::Kind::Build(build)) = payload_intent.kind.as_ref() {
                    self.emit_build_rejection(&metadata, build,
                        &BuildPreflightFailure::invalid("entity not found"), accept_tick).await?;
                } else if let Some(pb::intent::Kind::Collect(collect)) = payload_intent.kind.as_ref() {
                    self.emit_collection_rejection(&metadata, collect, "collector_unavailable", 0, 0,
                        pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                } else {
                    self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                        pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                }
                warn!(entity_id = entity_id, player_id = %player_id, "rejected: entity not found");
                return Err(anyhow!("entity not found"));
            }
            Some(owner) if owner != player_id => {
                if let Some(pb::intent::Kind::Build(build)) = payload_intent.kind.as_ref() {
                    self.emit_build_rejection(&metadata, build, &BuildPreflightFailure {
                        reason: pb::LifecycleReason::NotOwned,
                        message: "entity not owned".into(),
                        missing_technology_ids: Vec::new(),
                        resource_shortfalls: Vec::new(),
                    }, accept_tick).await?;
                } else if let Some(pb::intent::Kind::Collect(collect)) = payload_intent.kind.as_ref() {
                    self.emit_collection_rejection(&metadata, collect, "collector_not_owned", 0, 0,
                        pb::LifecycleReason::NotOwned, accept_tick).await?;
                } else {
                    self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                        pb::LifecycleReason::NotOwned, accept_tick).await?;
                }
                warn!(
                    entity_id = entity_id,
                    player_id = %player_id,
                    owner = %owner,
                    "rejected: entity not owned by player"
                );
                return Err(anyhow!("entity not owned"));
            }
            Some(_) => {}
        }

        // Collection assignments are authoritative content IDs. Validate them
        // here, not in the web route, because intents may arrive from replay,
        // CLI, or another client. A missing source/refinery is deliberately
        // not an error: the collector retains its order and waits.
        if let Some(pb::intent::Kind::Collect(collect)) = payload_intent.kind.as_ref() {
            let Some(content) = self.content.as_ref() else {
                self.emit_collection_rejection(&metadata, collect, "collection_unavailable", 0, 0,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("collection unavailable without content pack"));
            };
            let entity = self.state.entities.iter().find(|entity| entity.id == entity_id)
                .expect("collection actor ownership checked above");
            let Some(collector) = content.get(&entity.entity_type_id)
                .and_then(|definition| definition.collector.as_ref()) else {
                self.emit_collection_rejection(&metadata, collect, "collector_incompatible", 0, 0,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("entity cannot collect resources"));
            };
            if collect.nearest_compatible {
                if !collect.resource_type_id.is_empty() {
                    self.emit_collection_rejection(&metadata, collect, "resource_incompatible", 0, 0,
                        pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                    return Err(anyhow!("nearest collection must not name a resource type"));
                }
            } else if collect.resource_type_id.is_empty()
                || content.get_resource_type(&collect.resource_type_id).is_none()
                || !collector.collects.iter().any(|id| id == &collect.resource_type_id)
            {
                self.emit_collection_rejection(&metadata, collect, "resource_incompatible", 0, 0,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("collector cannot collect requested resource type"));
            }

            if let Some(plan) = collect.travel_plan.as_ref() {
                discovery::update(&mut self.state, content);
                let upgrading: HashSet<_> = self.intents.active_intents().iter()
                    .filter(|(_, active)| matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Upgrade(_) | pb::action_state::Exec::Colonize(_))))
                    .map(|(id, _)| *id).collect();
                let empty = std::collections::BTreeSet::new();
                let known = self.state.discovered_entities.get(&player_id).unwrap_or(&empty);
                if let Err(failure) = collection_routes::diagnose(&self.state.entities,
                    &collection_entity_index(&self.state.entities), content, known, &upgrading,
                    collect.entity_id, &collect.resource_type_id, collect.nearest_compatible, plan) {
                    self.emit_collection_rejection(&metadata, collect, failure.code,
                        failure.source_entity_id, failure.depot_entity_id,
                        pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                    return Err(anyhow!("invalid collection travel plan: {}", failure.code));
                }
            }
        }

        // Production is entirely content-driven and always revalidated by the
        // server; the client-side disabled button is only a convenience.
        if let Some(pb::intent::Kind::Build(build)) = payload_intent.kind.as_ref() {
            if let Err(failure) = check_build_preflight(
                &self.state, self.content.as_ref(), &self.intents, build, &player_id, policy,
            ) {
                self.emit_build_rejection(&metadata, build, &failure, accept_tick).await?;
                return Err(anyhow!(failure.message));
            }
        }

        if let Some(pb::intent::Kind::Upgrade(upgrade)) = payload_intent.kind.as_ref() {
            let Some(entity) = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == entity_id)
            else {
                return Err(anyhow!("upgrade source entity not found"));
            };
            let Some(content) = self.content.as_ref() else {
                return Err(anyhow!("upgrade unavailable without content pack"));
            };
            let Some(source) = content.get(&entity.entity_type_id) else {
                return Err(anyhow!("unknown upgrade source type"));
            };
            let Some(option) = source
                .upgrades
                .iter()
                .find(|option| option.entity_type_id == upgrade.target_entity_type_id)
            else {
                return Err(anyhow!("entity cannot upgrade to requested type"));
            };
            let Some(target) = content.get(&upgrade.target_entity_type_id) else {
                return Err(anyhow!("unknown upgrade target"));
            };
            if let Some(requirement) = &target.requires_technologies {
                let owned = self
                    .state
                    .technologies
                    .get(&player_id)
                    .cloned()
                    .unwrap_or_default();
                if !requirement.is_satisfied_by(&owned) {
                    return Err(anyhow!("missing required technology for upgrade"));
                }
            }
            if source.health <= 0.0 || (entity.health - source.health).abs() > f32::EPSILON {
                return Err(anyhow!("entity must be at full health to upgrade"));
            }
            if target.build_cost.is_empty() {
                return Err(anyhow!("upgrade target has no build_cost"));
            }
            let funding = logistics::ActionFunding::for_activation(
                &self.state.entities, content, &self.intents, entity_id, &player_id, policy,
            );
            for (resource, cost) in &target.build_cost {
                let rate = option.spend_rates.get(resource).copied().unwrap_or(1.0);
                if *cost <= 0.0 || !rate.is_finite() || rate <= 0.0 {
                    return Err(anyhow!("invalid upgrade cost or spend rate for {resource}"));
                }
                let available = funding.available(resource);
                if available + f64::EPSILON < *cost as f64 {
                    return Err(anyhow!("insufficient {resource} for upgrade"));
                }
            }
        }

        if let Some(pb::intent::Kind::Research(research)) = payload_intent.kind.as_ref() {
            let content = self
                .content
                .as_ref()
                .ok_or_else(|| anyhow!("research unavailable without content pack"))?;
            let researcher_type = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == entity_id)
                .map(|entity| entity.entity_type_id.as_str())
                .unwrap_or_default();
            let researcher = content
                .get(researcher_type)
                .ok_or_else(|| anyhow!("unknown researcher type"))?;
            if !researcher
                .researches
                .iter()
                .any(|id| id == &research.technology_id)
            {
                return Err(anyhow!("entity cannot research requested technology"));
            }
            let technology = content
                .technologies
                .get(&research.technology_id)
                .ok_or_else(|| anyhow!("unknown technology"))?;
            let owned = self
                .state
                .technologies
                .get(&player_id)
                .cloned()
                .unwrap_or_default();
            if owned.contains(&research.technology_id) {
                return Err(anyhow!("technology already researched"));
            }
            if technology.granted_on_spawn {
                return Err(anyhow!("spawn-granted technology cannot be researched"));
            }
            if let Some(requirement) = &technology.requires {
                if !requirement.is_satisfied_by(&owned) {
                    return Err(anyhow!("missing technology prerequisite"));
                }
            }
            if technology.research_cost.is_empty() {
                return Err(anyhow!("research technology has no research_cost"));
            }
            let funding = logistics::ActionFunding::for_activation(
                &self.state.entities, content, &self.intents, entity_id, &player_id, policy,
            );
            for (resource, cost) in &technology.research_cost {
                let rate = technology
                    .research_rates
                    .get(resource)
                    .copied()
                    .unwrap_or(1.0);
                if *cost <= 0.0 || !rate.is_finite() || rate <= 0.0 {
                    return Err(anyhow!("invalid research cost or rate for {resource}"));
                }
                let available = funding.available(resource);
                if available + f64::EPSILON < *cost as f64 {
                    return Err(anyhow!("insufficient {resource} for research"));
                }
            }
        }

        if let Some(pb::intent::Kind::Resupply(order)) = payload_intent.kind.as_ref() {
            if !self.content.as_ref().is_some_and(|content| resupply::valid(&self.state.entities, content, order)) {
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("invalid resupply worker, depot, or resource targets"));
            }
        }
        if let Some(pb::intent::Kind::Deliver(delivery)) = payload_intent.kind.as_mut() {
            delivery.resource_type_ids.sort(); delivery.resource_type_ids.dedup();
        }
        if let Some(pb::intent::Kind::Deliver(delivery)) = payload_intent.kind.as_ref() {
            let valid = self.state.entities.iter().find(|e| e.id == entity_id)
                .zip(self.state.entities.iter().find(|e| e.id == delivery.target_id))
                .and_then(|(actor, target)| {
                    let content = self.content.as_ref()?;
                    let actor_def = content.get(&actor.entity_type_id)?;
                    let target_def = content.get(&target.entity_type_id)?;
                    Some(actor.id != target.id && actor.health > 0.0 && target.health > 0.0
                        && actor.owner_player_id == target.owner_player_id && actor_def.speed > 0.0
                        && actor.pos.is_some() && target.pos.is_some()
                        && !delivery.resource_type_ids.is_empty() && target_def.depot
                        && (if delivery.donor_id == 0 {
                            delivery.resource_type_ids.iter().any(|r| resource_capacity(content, &target.entity_type_id, r) > resource_amount(target, r))
                        } else {
                            actor_def.collector.as_ref().is_some_and(|collector| collector.transport_rate_per_second > 0.0)
                                && delivery.resource_type_ids.len() == 1
                                && self.state.entities.iter().find(|entity| entity.id == delivery.donor_id).is_some_and(|donor|
                                    donor.id != actor.id && donor.id != target.id && donor.health > 0.0
                                    && content.get(&donor.entity_type_id).is_some_and(|d| d.depot)
                                    && donor.owner_player_id == actor.owner_player_id && donor.pos.is_some()
                                    && delivery.resource_type_ids.iter().all(|resource| resource_capacity(content, &donor.entity_type_id, resource) > 0.0))
                        })
                        && delivery.resource_type_ids.iter().all(|resource| {
                            content.get_resource_type(resource).is_some()
                                && (if delivery.donor_id == 0 { transferable_resource(actor, actor_def, resource) > 0.0 }
                                    else { resource_capacity(content, &actor.entity_type_id, resource) > 0.0 && resource_capacity(content, &target.entity_type_id, resource) > 0.0 })
                        }))
                }).unwrap_or(false);
            if !valid {
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("invalid delivery actor, recipient, or resources"));
            }
        }

        if let Some(pb::intent::Kind::Repair(repair)) = payload_intent.kind.as_ref() {
            let actor = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == entity_id);
            let target = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == repair.target_id);
            let (Some(actor), Some(target), Some(content)) = (actor, target, self.content.as_ref())
            else {
                return Err(anyhow!("repair actor, target, or content unavailable"));
            };
            let Some(ability) = content
                .get(&actor.entity_type_id)
                .and_then(|def| def.repair.as_ref())
            else {
                return Err(anyhow!("entity cannot repair"));
            };
            let max_health = content
                .get(&target.entity_type_id)
                .map(|def| def.health)
                .unwrap_or(0.0);
            if repair.target_id == entity_id
                || target.owner_player_id != player_id
                || target.health <= 0.0
                || target.health >= max_health
            {
                return Err(anyhow!("invalid repair target"));
            }
            if !ability.range.is_finite()
                || ability.range <= 0.0
                || !ability.efficiency.is_finite()
                || ability.efficiency <= 0.0
                || ability.cost_per_min.is_empty()
                || ability
                    .cost_per_min
                    .values()
                    .any(|cost| !cost.is_finite() || *cost <= 0.0)
            {
                return Err(anyhow!("invalid repair ability"));
            }
        }

        // M4: Look up entity_type_id for per-type stat resolution.
        let entity_type_id = self.resolve_entity_type_id(&payload_intent);
        let (intent_kind, move_target, collect_assignment, construction) = match payload_intent.kind.as_ref() {
            Some(pb::intent::Kind::Move(m)) => (
                "move",
                m.via.first().or(m.target.as_ref()).map(|t| IntentPoint { x: t.x, y: t.y }),
                None,
                None,
            ),
            Some(pb::intent::Kind::Attack(_)) => ("attack", None, None, None),
            Some(pb::intent::Kind::Build(build)) => (
                "build",
                None,
                None,
                Some((
                    build.blueprint_id.clone(),
                    build.location.as_ref().map(|point| IntentPoint { x: point.x, y: point.y }),
                    0.0,
                )),
            ),
            Some(pb::intent::Kind::Collect(collect)) => (
                "collect",
                None,
                Some((collect.resource_type_id.clone(), collect.nearest_compatible, collect.travel_plan.clone())),
                None,
            ),
            Some(pb::intent::Kind::Repair(_)) => ("repair", None, None, None),
            Some(pb::intent::Kind::Upgrade(u)) => ("upgrade", None, None, Some((u.target_entity_type_id.clone(), None, 0.0))),
            Some(pb::intent::Kind::Research(r)) => ("research", None, None, Some((r.technology_id.clone(), None, 0.0))),
            Some(pb::intent::Kind::Deliver(delivery)) => (if delivery.donor_id == 0 { "deliver" } else { "transport" }, None, None, None),
            Some(pb::intent::Kind::Resupply(_)) => ("resupply", None, None, None),
            Some(pb::intent::Kind::Colonize(_)) => ("colonize", None, None, None),
            None => ("unknown", None, None, None),
        };
        // Persisted so an in-flight channel restores with its target intact.
        let colonize_target = match payload_intent.kind.as_ref() {
            Some(pb::intent::Kind::Colonize(colonize)) => Some(colonize.planet_entity_id),
            _ => None,
        };

        let resupply = match payload_intent.kind.as_ref() {
            Some(pb::intent::Kind::Resupply(r)) => Some(r.clone()),
            _ => None,
        };
        let transfer = match payload_intent.kind.as_ref() {
            Some(pb::intent::Kind::Deliver(delivery)) if delivery.donor_id != 0 => Some(delivery.clone()),
            _ => None,
        };
        if let Some(pb::intent::Kind::Move(mov)) = payload_intent.kind.as_ref() {
            let valid_target = navigation::validate_move_destinations(&mov.via, mov.target);
            if valid_target.is_err() {
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget, accept_tick).await?;
                return Err(anyhow!("invalid Move destination"));
            }
            if matches!(policy, pb::IntentPolicy::Append | pb::IntentPolicy::ClearThenAppend) {
                if let Some(result) = self.intents.edit_move_route(entity_id, mov.target.unwrap(), &mov.via, policy) {
                    if let Err(error) = result {
                        let reason = if error == navigation::RouteEditError::Busy {
                            pb::LifecycleReason::EntityBusy
                        } else { pb::LifecycleReason::InvalidTarget };
                        self.emit_route_edit_event(&metadata, pb::LifecycleState::Rejected, reason).await?;
                        return Err(anyhow!("Move route edit rejected: {error:?}"));
                    }
                    self.intents.move_route_last_cmd.insert(entity_id, client_cmd_id.clone());
                    self.persist_changed_move_routes().await?;
                    self.emit_route_edit_event(&metadata, pb::LifecycleState::Accepted,
                        pb::LifecycleReason::None).await?;
                    self.emit_route_edit_event(&metadata, pb::LifecycleState::Finished,
                        pb::LifecycleReason::None).await?;
                    return Ok(());
                }
            }
        }
        // Commit the action and channel eligibility before any publication I/O.
        let outcome = self.intents.activate_in_world(
            &mut self.state.entities, payload_intent, metadata.clone(), &entity_type_id, false,
        );

        for (entity_id, canceled_metadata, detail) in &outcome.canceled {
            self.redis.clear_active_intent(*entity_id).await?;
            self.emit_activation_interruption(canceled_metadata, detail.as_ref()).await?;
        }

        if outcome.rejected_busy {
            // M1: APPEND / CLEAR_THEN_APPEND when entity is busy -> REJECTED(ENTITY_BUSY)
            if intent_kind == "build" {
                if let Some((blueprint_id, location, _)) = &construction {
                    let build = pb::BuildIntent {
                        entity_id, blueprint_id: blueprint_id.clone(),
                        location: location.as_ref().map(|p| pb::Vec2 { x: p.x, y: p.y }),
                        client_cmd_id: String::new(), player_id: String::new(),
                    };
                    self.emit_build_rejection(&metadata, &build, &BuildPreflightFailure {
                        reason: pb::LifecycleReason::EntityBusy,
                        message: "entity busy".into(),
                        missing_technology_ids: Vec::new(),
                        resource_shortfalls: Vec::new(),
                    }, accept_tick).await?;
                }
            } else if let Some((resource_type_id, _, _)) = collect_assignment.as_ref() {
                let collect = pb::CollectIntent {
                    entity_id, resource_type_id: resource_type_id.clone(), ..Default::default()
                };
                self.emit_collection_rejection(&metadata, &collect, "collector_busy", 0, 0,
                    pb::LifecycleReason::EntityBusy, accept_tick).await?;
            } else {
                self.emit_lifecycle_event(&metadata, pb::LifecycleState::Rejected,
                    pb::LifecycleReason::EntityBusy, accept_tick).await?;
            }
            warn!(
                player_id = %player_id,
                intent_id = %format_uuid(&metadata.intent_id),
                policy = ?metadata.policy,
                "rejected: entity busy (client should hold in local queue)"
            );
            return Err(anyhow!("entity busy"));
        }

        if let Some((entity_id, _)) = outcome.started {
            self.intents.detach_convoy_member(entity_id);
            self.intents.detach_sentry_member(entity_id);
            self.intents.detach_escort_member(entity_id);
            cancel_idle_return_on_order(
                &mut self.combat, &mut self.state.entities, entity_id, intent_kind == "move",
            );
            self.collection_retry_tick_by_entity.remove(&entity_id);
            self.transport_wait_since_tick_by_entity.remove(&entity_id);
            // M2: persist active intent to Redis for reconnect tracking
            self.redis
                .persist_active_intent(
                    entity_id,
                    &metadata,
                    intent_kind,
                    move_target,
                    collect_assignment,
                    construction,
                    colonize_target,
                )
                .await?;

            self.persist_changed_move_routes().await?;
            if let Some(transfer) = &transfer { self.redis.persist_transfer_route(entity_id, transfer).await?; }
            if let Some(resupply) = &resupply { self.redis.persist_resupply(entity_id, resupply).await?; }
            // Emit ACCEPTED then immediately IN_PROGRESS (M1: no intermediate queue)
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Accepted,
                pb::LifecycleReason::None,
                accept_tick,
            )
            .await?;

            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::InProgress,
                pb::LifecycleReason::None,
                accept_tick,
            )
            .await?;
        }

        Ok(())
    }

    async fn handle_legacy_intent(&mut self, intent: pb::Intent) -> Result<()> {
        let payload = match intent.kind.clone() {
            Some(pb::intent::Kind::Move(m)) => intent_envelope::Payload::Move(m),
            Some(pb::intent::Kind::Attack(a)) => intent_envelope::Payload::Attack(a),
            Some(pb::intent::Kind::Build(b)) => intent_envelope::Payload::Build(b),
            Some(pb::intent::Kind::Collect(c)) => intent_envelope::Payload::Collect(c),
            Some(pb::intent::Kind::Repair(r)) => intent_envelope::Payload::Repair(r),
            Some(pb::intent::Kind::Upgrade(u)) => intent_envelope::Payload::Upgrade(u),
            Some(pb::intent::Kind::Research(r)) => intent_envelope::Payload::Research(r),
            Some(pb::intent::Kind::Deliver(d)) => intent_envelope::Payload::Deliver(d),
            Some(pb::intent::Kind::Resupply(r)) => intent_envelope::Payload::Resupply(r),
            Some(pb::intent::Kind::Colonize(c)) => intent_envelope::Payload::Colonize(c),
            None => return Err(anyhow!("legacy intent missing kind")),
        };

        let legacy_client_cmd = match intent.kind.as_ref() {
            Some(pb::intent::Kind::Move(m)) => m.client_cmd_id.as_str(),
            Some(pb::intent::Kind::Attack(a)) => a.client_cmd_id.as_str(),
            Some(pb::intent::Kind::Build(b)) => b.client_cmd_id.as_str(),
            Some(pb::intent::Kind::Collect(c)) => c.client_cmd_id.as_str(),
            Some(pb::intent::Kind::Repair(r)) => r.client_cmd_id.as_str(),
            Some(pb::intent::Kind::Upgrade(_)) => "",
            Some(pb::intent::Kind::Research(_)) => "",
            Some(pb::intent::Kind::Deliver(_))
            | Some(pb::intent::Kind::Resupply(_))
            | Some(pb::intent::Kind::Colonize(_)) => "",
            None => "",
        };

        let client_cmd_bytes = match Uuid::parse_str(legacy_client_cmd) {
            Ok(uuid) if uuid.get_version() == Some(Version::SortRand) => uuid.into_bytes().to_vec(),
            Ok(uuid) => {
                warn!(
                    client_cmd_id = %uuid,
                    "legacy client_cmd_id not UUIDv7; generating replacement"
                );
                Uuid::now_v7().into_bytes().to_vec()
            }
            Err(_) => Uuid::now_v7().into_bytes().to_vec(),
        };

        let player_id = match intent.kind.as_ref() {
            Some(pb::intent::Kind::Move(m)) => m.player_id.clone(),
            Some(pb::intent::Kind::Attack(a)) => a.player_id.clone(),
            Some(pb::intent::Kind::Build(b)) => b.player_id.clone(),
            Some(pb::intent::Kind::Collect(c)) => c.player_id.clone(),
            Some(pb::intent::Kind::Repair(r)) => r.player_id.clone(),
            Some(pb::intent::Kind::Upgrade(_)) => String::new(),
            Some(pb::intent::Kind::Research(_)) => String::new(),
            Some(pb::intent::Kind::Deliver(_))
            | Some(pb::intent::Kind::Resupply(_))
            | Some(pb::intent::Kind::Colonize(_)) => String::new(),
            None => String::new(),
        };

        let envelope = pb::IntentEnvelope {
            client_cmd_id: client_cmd_bytes,
            intent_id: Vec::new(),
            player_id: if player_id.is_empty() {
                "legacy".into()
            } else {
                player_id
            },
            client_seq: 0,
            server_tick: 0,
            protocol_version: ENGINE_PROTOCOL_MAJOR,
            policy: pb::IntentPolicy::ReplaceActive as i32,
            payload: Some(payload),
        };

        self.handle_envelope(envelope).await
    }

    async fn emit_activation_interruption(
        &mut self,
        metadata: &IntentMetadata,
        detail: Option<&pb::ColonizeRejectionDetail>,
    ) -> Result<()> {
        let Some(event) = colonize::interruption_event(
            &mut self.lifecycle_emitted, metadata, detail, self.state.tick,
        ) else { return Ok(()); };
        self.publish_lifecycle_event(event).await
    }

    /// Publish a typed colonization rejection/cancellation. The detail travels on
    /// the lifecycle event so the client can explain the blocker without guessing.
    async fn emit_colonize_rejection(
        &mut self,
        metadata: &IntentMetadata,
        planet_entity_id: Option<u64>,
        colonize_reason: pb::ColonizeRejectionReason,
        state: pb::LifecycleState,
        reason: pb::LifecycleReason,
        tick: u64,
    ) -> Result<()> {
        let Some(event) = colonize::lifecycle_event(&mut self.lifecycle_emitted, metadata,
            planet_entity_id, Some(colonize_reason), state, reason, tick) else { return Ok(()); };
        self.publish_lifecycle_event(event).await
    }

    async fn emit_build_rejection(
        &mut self, metadata: &IntentMetadata, build: &pb::BuildIntent,
        failure: &BuildPreflightFailure, tick: u64,
    ) -> Result<()> {
        let event_key = [metadata.intent_id.as_slice(), &metadata.entity_id.to_le_bytes()].concat();
        if !self.lifecycle_emitted.insert((event_key, pb::LifecycleState::Rejected)) {
            return Ok(());
        }
        let detail = pb::BuildRejectionDetail {
            blueprint_id: build.blueprint_id.clone(),
            missing_technology_ids: failure.missing_technology_ids.clone(),
            resource_shortfalls: failure.resource_shortfalls.clone(),
            requested_location: build.location.clone(),
        };
        self.emit_lifecycle_event_raw(
            &metadata.intent_id, &metadata.client_cmd_id, &metadata.player_id,
            pb::LifecycleState::Rejected, failure.reason, tick, metadata.protocol_version,
            metadata.entity_id, false, None, Some(detail), None, None,
        ).await?;
        let event = GameplayEvent {
            server_tick: tick,
            occurred_at_ms: unix_time_ms(),
            recipients: vec![metadata.player_id.clone()],
            kind: GameplayEventKind::IntentRejected {
                rejection: GameplayIntentRejection {
                    intent_id: format_uuid(&metadata.intent_id),
                    client_cmd_id: format_uuid(&metadata.client_cmd_id),
                    player_id: metadata.player_id.clone(),
                    entity_id: metadata.entity_id,
                    intent_type: "build".to_string(),
                    state: pb::LifecycleState::Rejected as i32,
                    reason: failure.reason as i32,
                    protocol_version: metadata.protocol_version,
                    route_edit: false,
                    build_rejection: Some(GameplayBuildRejectionDetail {
                        blueprint_id: build.blueprint_id.clone(),
                        missing_technology_ids: failure.missing_technology_ids.clone(),
                        resource_shortfalls: failure.resource_shortfalls.iter().map(|shortfall|
                            GameplayBuildResourceShortfall {
                                resource_type_id: shortfall.resource_type_id.clone(),
                                required: shortfall.required,
                                available: shortfall.available,
                            }
                        ).collect(),
                        requested_location: build.location.as_ref().map(|point|
                            IntentPoint { x: point.x, y: point.y }),
                    }),
                    collection_rejection: None,
                },
                position: self.state.entities.iter()
                    .find(|entity| entity.id == metadata.entity_id && entity.owner_player_id == metadata.player_id)
                    .and_then(|entity| entity.pos.as_ref().map(|_| entity_position(entity))),
            },
        };
        self.redis.publish_gameplay_event(&event).await
            .context("publish build rejection gameplay event")?;
        Ok(())
    }

    async fn emit_collection_rejection(
        &mut self, metadata: &IntentMetadata, collect: &pb::CollectIntent,
        code: &str, source_entity_id: u64, depot_entity_id: u64,
        reason: pb::LifecycleReason, tick: u64,
    ) -> Result<()> {
        let event_key = [metadata.intent_id.as_slice(), &metadata.entity_id.to_le_bytes()].concat();
        if !self.lifecycle_emitted.insert((event_key, pb::LifecycleState::Rejected)) {
            return Ok(());
        }
        let resource_type_id = if collect.resource_type_id.is_empty() && source_entity_id != 0 {
            self.state.entities.iter().find(|entity| entity.id == source_entity_id)
                .and_then(|entity| self.content.as_ref()?.get(&entity.entity_type_id)?.resource_node.as_ref())
                .map(|node| node.resource_type.clone()).unwrap_or_default()
        } else {
            collect.resource_type_id.clone()
        };
        self.emit_lifecycle_event_raw(
            &metadata.intent_id, &metadata.client_cmd_id, &metadata.player_id,
            pb::LifecycleState::Rejected, reason, tick, metadata.protocol_version,
            metadata.entity_id, false, None, None, Some(pb::CollectionRejectionDetail {
                code: code.to_string(),
                resource_type_id: resource_type_id.clone(),
                source_entity_id,
                depot_entity_id,
            }),
            None,
        ).await?;
        self.redis.publish_gameplay_event(&GameplayEvent {
            server_tick: tick,
            occurred_at_ms: unix_time_ms(),
            recipients: vec![metadata.player_id.clone()],
            kind: GameplayEventKind::IntentRejected {
                rejection: GameplayIntentRejection {
                    intent_id: format_uuid(&metadata.intent_id),
                    client_cmd_id: format_uuid(&metadata.client_cmd_id),
                    player_id: metadata.player_id.clone(),
                    entity_id: metadata.entity_id,
                    intent_type: "collect".to_string(),
                    state: pb::LifecycleState::Rejected as i32,
                    reason: reason as i32,
                    protocol_version: metadata.protocol_version,
                    route_edit: false,
                    build_rejection: None,
                    collection_rejection: Some(GameplayCollectionRejectionDetail {
                        code: code.to_string(),
                        resource_type_id,
                        source_entity_id: (source_entity_id != 0).then_some(source_entity_id),
                        depot_entity_id: (depot_entity_id != 0).then_some(depot_entity_id),
                    }),
                },
                position: self.state.entities.iter()
                    .find(|entity| entity.id == metadata.entity_id && entity.owner_player_id == metadata.player_id)
                    .and_then(|entity| entity.pos.as_ref().map(|_| entity_position(entity))),
            },
        }).await.context("publish collection rejection gameplay event")?;
        Ok(())
    }

    async fn emit_route_edit_event(&mut self, metadata: &IntentMetadata,
        state: pb::LifecycleState, reason: pb::LifecycleReason) -> Result<()> {
        self.emit_lifecycle_event_raw(&metadata.intent_id, &metadata.client_cmd_id,
            &metadata.player_id, state, reason, self.state.tick, metadata.protocol_version,
            metadata.entity_id, true, None, None, None, None).await
    }

    async fn emit_lifecycle_event(
        &mut self,
        metadata: &IntentMetadata,
        state: pb::LifecycleState,
        reason: pb::LifecycleReason,
        tick: u64,
    ) -> Result<()> {
        self.emit_lifecycle_event_with_details(metadata, state, reason, tick, None)
            .await
    }

    async fn emit_lifecycle_event_with_details(
        &mut self,
        metadata: &IntentMetadata,
        state: pb::LifecycleState,
        reason: pb::LifecycleReason,
        tick: u64,
        minimum_distance_violation: Option<pb::MinimumDistanceViolation>,
    ) -> Result<()> {
        let event_key = [metadata.intent_id.as_slice(), &metadata.entity_id.to_le_bytes()].concat();
        if !self
            .lifecycle_emitted
            .insert((event_key, state))
        {
            return Ok(());
        }
        self.emit_lifecycle_event_raw(
            &metadata.intent_id,
            &metadata.client_cmd_id,
            &metadata.player_id,
            state,
            reason,
            tick,
            metadata.protocol_version,
            metadata.entity_id,
            false,
            minimum_distance_violation,
            None,
            None,
            None,
        )
        .await
    }

    async fn emit_lifecycle_event_raw(
        &mut self,
        intent_id: &[u8],
        client_cmd_id: &[u8],
        player_id: &str,
        state: pb::LifecycleState,
        reason: pb::LifecycleReason,
        tick: u64,
        protocol_version: u32,
        entity_id: u64,
        route_edit: bool,
        minimum_distance_violation: Option<pb::MinimumDistanceViolation>,
        build_rejection: Option<pb::BuildRejectionDetail>,
        collection_rejection: Option<pb::CollectionRejectionDetail>,
        colonize_rejection: Option<pb::ColonizeRejectionDetail>,
    ) -> Result<()> {
        let event = pb::LifecycleEvent {
            entity_id,
            route_edit,
            intent_id: intent_id.to_vec(),
            client_cmd_id: client_cmd_id.to_vec(),
            player_id: player_id.to_string(),
            server_tick: tick,
            state: state as i32,
            reason: reason as i32,
            protocol_version,
            minimum_distance_violation,
            build_rejection,
            collection_rejection,
            colonize_rejection,
        };
        self.publish_lifecycle_event(event).await
    }

    async fn publish_lifecycle_event(&mut self, event: pb::LifecycleEvent) -> Result<()> {
        self.redis
            .publish_lifecycle_event(&event)
            .await
            .context("publish lifecycle event")?;

        if let Some(telemetry) = self.telemetry.as_ref() {
            let intent_id_str = format_uuid(&event.intent_id);
            let client_cmd_id_str = format_uuid(&event.client_cmd_id);
            let state_str = pb::LifecycleState::try_from(event.state).unwrap_or_default().as_str_name();
            let reason_str = pb::LifecycleReason::try_from(event.reason).unwrap_or_default().as_str_name();
            telemetry.enqueue_lifecycle_event(
                &self.cfg.game_id,
                &event.player_id,
                &intent_id_str,
                &client_cmd_id_str,
                state_str,
                reason_str,
                event.server_tick,
                event.protocol_version,
            );
        }

        Ok(())
    }
}

#[cfg(test)]
mod colonize_restore_tests {
    use super::*;
    use crate::io::redis::EntityActiveIntent;

    fn content() -> ContentPack {
        ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap()
    }

    fn habitat_colonize_range(pack: &ContentPack) -> f32 {
        pack.entity_types["habitat"].colonizes.as_ref().unwrap().range
    }

    fn world(pack: &ContentPack, planet_type: &str) -> GameState {
        GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 12,
            technologies: [("alice".into(), ["space_age".into()].into())].into(),
            entities: vec![
                pb::Entity { id: 4, entity_type_id: "habitat".into(), owner_player_id: "alice".into(),
                    health: 400.0, pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default() },
                pb::Entity { id: 9, entity_type_id: planet_type.into(), owner_player_id: UNIVERSE_OWNER.into(),
                    health: 100.0, pos: Some(pb::Vec2 { x: habitat_colonize_range(pack) / 2.0, y: 0.0 }),
                    resource_deposit: Some(pb::ResourceDeposit { amount: 50.0, remaining: 20.0 }),
                    ..Default::default() },
            ],
        }
    }

    fn tracking() -> EntityActiveIntent {
        EntityActiveIntent {
            entity_id: 4, intent_id: "x".into(), client_cmd_id: "y".into(), player_id: "alice".into(),
            started_tick: 3, intent_kind: "colonize".into(), progress: Some(0.4),
            snapshot_progress: Some(0.35), colonize_planet_entity_id: Some(9), ..Default::default()
        }
    }

    #[test]
    fn checkpointed_channel_restores_with_target_and_snapshot_progress() {
        let pack = content();
        let state = world(&pack, "planet_blue");
        assert_eq!(restore_colonize(&tracking(), &state, &pack), Some((9, 0.35)));
    }

    #[test]
    fn invalid_checkpointed_channel_is_dropped_not_resumed() {
        let pack = content();
        let mut state = world(&pack, "planet_blue");
        // The planet changed type out from under the channel.
        state.entities[1].entity_type_id = "planet_ice".into();
        assert!(restore_colonize(&tracking(), &state, &pack).is_none());
        assert_eq!(colonize_drop_reason(&tracking(), &state, &pack), pb::ColonizeRejectionReason::ContentChanged);

        // The actor lost ownership.
        let state = world(&pack, "planet_blue");
        let mut lost = tracking();
        lost.player_id = "bob".into();
        assert!(restore_colonize(&lost, &state, &pack).is_none());
        assert_eq!(colonize_drop_reason(&lost, &state, &pack), pb::ColonizeRejectionReason::Interrupted);

        // The actor died.
        let mut dead = world(&pack, "planet_blue");
        dead.entities[0].health = 0.0;
        assert!(restore_colonize(&tracking(), &dead, &pack).is_none());
        assert_eq!(colonize_drop_reason(&tracking(), &dead, &pack), pb::ColonizeRejectionReason::Interrupted);

        // The planet died.
        let mut dead_planet = world(&pack, "planet_blue");
        dead_planet.entities[1].health = 0.0;
        assert!(restore_colonize(&tracking(), &dead_planet, &pack).is_none());

        // Legacy saves spell the universe owner "neutral"; the channel still resumes.
        let mut legacy = world(&pack, "planet_blue");
        legacy.entities[1].owner_player_id = "neutral".into();
        assert_eq!(restore_colonize(&tracking(), &legacy, &pack), Some((9, 0.35)));

        // A target that is already inhabited cannot resume either.
        assert!(restore_colonize(&tracking(), &world(&pack, "planet_blue_inhabitated"), &pack).is_none());

        let mut separated = world(&pack, "planet_blue");
        separated.entities[1].pos.as_mut().unwrap().x = habitat_colonize_range(&pack) + 1.0;
        assert!(restore_colonize(&tracking(), &separated, &pack).is_none());
        for (amount, remaining) in [(0.0, 20.0), (50.0, 0.0)] {
            let mut empty = world(&pack, "planet_blue");
            empty.entities[1].resource_deposit = Some(pb::ResourceDeposit { amount, remaining });
            assert!(restore_colonize(&tracking(), &empty, &pack).is_none());
        }

        // A target that is no longer neutral cannot resume either.
        let mut claimed = world(&pack, "planet_blue");
        claimed.entities[1].owner_player_id = "bob".into();
        assert!(restore_colonize(&tracking(), &claimed, &pack).is_none());

        // Corrupt progress resets nothing silently: the channel is dropped.
        let mut corrupt = tracking();
        corrupt.snapshot_progress = Some(f32::NAN);
        corrupt.progress = None;
        assert!(restore_colonize(&corrupt, &world(&pack, "planet_blue"), &pack).is_none());
    }

    #[test]
    fn active_channel_checkpoint_round_trip_finishes_without_double_transfer() {
        let pack = content();
        let mut world = world(&pack, "planet_blue");
        set_resource_amount(&mut world.entities[0], "energy", 75.0);
        let snapshot = pb::Snapshot { tick: world.tick as i64, entities: world.entities.clone(), ..Default::default() };
        let snapshot = pb::Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        let mut restored = GameState { tick: snapshot.tick as u64, entities: snapshot.entities,
            discovered_entities: Default::default(), generation: Default::default(), technologies: Default::default() };
        let entry: EntityActiveIntent = serde_json::from_str(&serde_json::to_string(&tracking()).unwrap()).unwrap();
        let (planet, progress) = restore_colonize(&entry, &restored, &pack).unwrap();
        let mut intents = IntentManager::new(pack.entity_types.clone(), 0.5, 80.0);
        intents.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
            entity_id: 4, planet_entity_id: planet })) }, IntentMetadata {
            entity_id: 4, intent_id: vec![1;16], client_cmd_id: vec![2;16], player_id: "alice".into(),
            protocol_version: ENGINE_PROTOCOL_MAJOR, server_tick: entry.started_tick, policy: pb::IntentPolicy::ReplaceActive,
        }, "habitat");
        state::set_channel(&mut restored.entities[0], Some("colonize"));
        if let Some(pb::action_state::Exec::Colonize(channel)) = intents.active_intents_mut().get_mut(&4).unwrap().action.exec.as_mut() {
            channel.progress = progress;
        }
        let index = collection_entity_index(&restored.entities);
        for _ in 0..1560 { colonize::step(&restored.entities, &pack, &mut intents, &index, 0.05); }
        let finished = colonize::complete_ready(&mut restored.entities, &pack, &mut intents);
        assert_eq!(finished.len(), 1);
        assert!(finished[0].rejection.is_none());
        assert_eq!(restored.entities.len(), 1);
        assert_eq!(restored.entities[0].id, 9);
        assert_eq!(resource_amount(&restored.entities[0], "energy"), 75.0);
        assert_eq!(resource_amount(&restored.entities[0], "food"), 20.0);
        assert!(colonize::complete_ready(&mut restored.entities, &pack, &mut intents).is_empty());
        let final_snapshot = pb::Snapshot { entities: restored.entities.clone(), ..Default::default() };
        let final_snapshot = pb::Snapshot::decode(final_snapshot.encode_to_vec().as_slice()).unwrap();
        assert_eq!(final_snapshot.entities, restored.entities);
    }

    #[test]
    fn channel_option_removed_by_content_is_reported_as_content_changed() {
        let pack = content();
        let state = world(&pack, "planet_blue");
        let mut candidate = pack.clone();
        candidate.entity_types.get_mut("habitat").unwrap().colonizes = None;
        assert_eq!(colonize_drop_reason(&tracking(), &state, &candidate), pb::ColonizeRejectionReason::ContentChanged);
    }
}

#[cfg(test)]
mod jettison_tests {
    use super::*;

    #[test]
    fn jettison_publishes_empty_inventory_and_preserves_collection_assignment() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let def = content.get("worker").unwrap();
        let mut worker = pb::Entity {
            id: 1, entity_type_id: "worker".into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default()
        };
        set_resource_amount(&mut worker, "food", 50.0);
        let source = pb::Entity {
            id: 2, entity_type_id: "planet_blue".into(), health: 100.0,
            resource_deposit: Some(pb::ResourceDeposit { amount: 100.0, remaining: 100.0 }),
            ..Default::default()
        };
        let previous = GameState {
            entities: vec![worker, source], tick: 0, discovered_entities: Default::default(),
            generation: Default::default(), technologies: HashMap::new()
        };
        let mut current = previous.clone();
        let mut intents = IntentManager::new(content.entity_types.clone(), 1.0, 10.0);
        let metadata = IntentMetadata {
            entity_id: 1, intent_id: vec![1; 16], client_cmd_id: vec![2; 16], player_id: "me".into(),
            protocol_version: ENGINE_PROTOCOL_MAJOR, server_tick: 0, policy: pb::IntentPolicy::ReplaceActive
        };
        let order = pb::Intent { kind: Some(pb::intent::Kind::Collect(pb::CollectIntent {
            entity_id: 1, resource_type_id: "food".into(), ..Default::default()
        })) };
        assert!(intents.try_activate(order, metadata.clone(), "worker").started.is_some());
        let assignment = intents.active_collect_assignment(1);
        assert!(collection_load(&current.entities[0], def, ["food"]).is_some());
        logistics::jettison_cargo(&mut current.entities, &content, "me", 1).unwrap();
        assert!(collection_load(&current.entities[0], def, ["food"]).is_none());
        assert_eq!(intents.active_collect_assignment(1), assignment);
        assert_eq!(intents.active_intents()[&1].metadata.intent_id, metadata.intent_id);
        let delta = compute_delta(&previous, &current,
            &HashMap::new(), &HashMap::new(), &HashMap::new(), &HashMap::new(),
            0.0, 0.0, &HashMap::new(), &HashSet::new());
        let decoded = pb::Delta::decode(delta.encode_to_vec().as_slice()).unwrap();
        let update = decoded.updates.iter().find(|update| update.id == 1).unwrap();
        assert!(update.resources.as_ref().unwrap().resources.is_empty());
        assert!(decoded.removed_entity_ids.is_empty());
        assert!(should_publish_delta(&delta));
        let by_id = collection_entity_index(&current.entities);
        assert_eq!(gather_transport_inventory(&mut current.entities, 1, 2, def, "food", 5.0, &by_id), 5.0);
        assert_eq!(resource_amount(&current.entities[0], "food"), 5.0);
        assert_eq!(current.entities[1].resource_deposit.as_ref().unwrap().remaining, 95.0);
        assert_eq!(intents.active_collect_assignment(1), assignment);
    }
}

#[cfg(test)]
mod delivery_tests {
    use super::*;

    #[test]
    fn capacity_is_respected_when_cargo_already_exceeds_destination_room() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let actor_def = content.get("worker").unwrap();
        let donor_def = content.get("worker").unwrap();
        let mut recipient_def = content.get("habitat").unwrap().clone();
        let mut actor = pb::Entity::default();
        let mut donor = pb::Entity::default();
        let mut recipient = pb::Entity::default();
        set_resource_amount(&mut actor, "food", 5.0);
        set_resource_amount(&mut donor, "food", 50.0);
        set_resource_amount(&mut donor, "minerals", 50.0);
        let resources = vec!["food".to_string(), "minerals".to_string()];
        load_transfer_resources(&mut actor, &mut donor, &recipient, actor_def, donor_def, &recipient_def, &resources);
        assert_eq!(resource_amount(&donor, "food"), 5.0);
        assert_eq!(resource_amount(&actor, "food"), 50.0);
        assert_eq!(resource_amount(&actor, "minerals"), 50.0);
        recipient_def.max_capacity.insert("food".into(), 2.0);
        deliver_resources(&mut actor, actor_def, &mut recipient, &recipient_def, &resources);
        assert_eq!(resource_amount(&actor, "food"), 48.0);
        assert_eq!(resource_amount(&recipient, "food"), 2.0);
        assert_eq!(resource_amount(&actor, "minerals"), 0.0);
        assert_eq!(resource_amount(&recipient, "minerals"), 50.0);

        // Already-held cargo exceeds destination room, so loading must leave source stock intact.
        set_resource_amount(&mut actor, "food", 5.0);
        set_resource_amount(&mut donor, "food", 50.0);
        set_resource_amount(&mut recipient, "food", 0.0);
        load_transfer_resources(&mut actor, &mut donor, &recipient, actor_def, donor_def, &recipient_def, &["food".into()]);
        assert_eq!(resource_amount(&actor, "food"), 5.0);
        assert_eq!(resource_amount(&donor, "food"), 50.0);
        assert_eq!(depot_free_capacity(&actor, actor_def, "food"), 0.0);
        set_resource_amount(&mut actor, "food", 3.0);
        assert_eq!(depot_free_capacity(&actor, actor_def, "food"), 0.0);
    }

    #[test]
    fn delivery_preserves_excess_cargo_and_unselected_inventory() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let mut actor_def = content.get("worker").unwrap().clone();
        actor_def.resource_reserves.clear();
        let mut recipient_def = content.get("habitat").unwrap().clone();
        recipient_def.max_capacity = HashMap::from([("minerals".into(), 20.0), ("food".into(), 10.0)]);
        let mut actor = pb::Entity::default();
        let mut recipient = pb::Entity::default();
        set_resource_amount(&mut actor, "minerals", 12.0);
        set_resource_amount(&mut actor, "food", 8.0);
        set_resource_amount(&mut actor, "energy", 3.0);
        set_resource_amount(&mut recipient, "minerals", 18.0);
        set_resource_amount(&mut recipient, "food", 2.0);
        deliver_resources(&mut actor, &actor_def, &mut recipient, &recipient_def,
            &["minerals".into(), "food".into()]);
        assert_eq!(resource_amount(&recipient, "minerals"), 20.0);
        assert_eq!(resource_amount(&actor, "minerals"), 10.0);
        assert_eq!(resource_amount(&recipient, "food"), 10.0);
        assert_eq!(resource_amount(&actor, "food"), 0.0);
        assert_eq!(resource_amount(&actor, "energy"), 3.0);
        set_resource_amount(&mut recipient, "minerals", 0.0);
        deliver_resources(&mut actor, &actor_def, &mut recipient, &recipient_def,
            &["minerals".into(), "energy".into()]);
        assert_eq!(resource_amount(&recipient, "minerals"), 10.0);
        assert_eq!(resource_amount(&actor, "minerals"), 0.0);
        assert_eq!(resource_amount(&actor, "energy"), 3.0);
        assert_eq!(resource_amount(&recipient, "energy"), 0.0);
    }
}

#[cfg(test)]
#[allow(unexpected_cfgs)]
mod destination_chaining_bench;
