use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use prost::Message;
use redis::{AsyncCommands, Value as RedisValue};
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::engine::intent::{format_uuid, IntentMetadata};
use crate::engine::state::GameState;
use crate::pb::events_stream_record;
use crate::pb::{
    self, CollectorState, CombatEffectState, Delta, EventsStreamRecord, LaserShotEvent,
    LifecycleEvent, PlayerResourceLedger, PlayerTechnologyState, ResourceEntry, Snapshot,
};

fn route_summary(route: &pb::NavigationRoute) -> serde_json::Value {
    serde_json::json!({"waypoints": route.waypoints.iter().map(|p| serde_json::json!({"x": p.x, "y": p.y})).collect::<Vec<_>>(),
        "next_waypoint_index": route.next_waypoint_index, "direction": route.direction, "traversal": route.traversal})
}
fn slot_summary(slots: &[pb::ConvoySlot]) -> Vec<serde_json::Value> {
    slots.iter().map(|slot| serde_json::json!({"entity_id": slot.entity_id,
        "offset": slot.offset.map(|p| serde_json::json!({"x": p.x, "y": p.y}))})).collect()
}
fn convoy_summary(order: &pb::ConvoyOrderState) -> serde_json::Value {
    serde_json::json!({"intent_id": format_uuid(&order.intent_id), "client_cmd_id": format_uuid(&order.client_cmd_id),
        "last_client_cmd_id": format_uuid(&order.last_client_cmd_id), "player_id": order.player_id,
        "started_tick": order.started_tick, "anchor": order.anchor.map(|p| serde_json::json!({"x": p.x, "y": p.y})),
        "phase": if order.traveling { "traveling" } else { "assembling" }, "traveling": order.traveling,
        "destination": order.destination.map(|p| serde_json::json!({"x": p.x, "y": p.y})),
        "slots": slot_summary(&order.slots), "route": order.route.as_ref().map(route_summary)})
}

fn append_formation_members(pipe: &mut redis::Pipeline, key: &str, members: &[(u64, IntentMetadata, pb::Vec2)], kind: &str) -> anyhow::Result<()> {
    for (id, metadata, target) in members {
        let entry = EntityActiveIntent { entity_id: *id, intent_id: format_uuid(&metadata.intent_id),
            client_cmd_id: format_uuid(&metadata.client_cmd_id), player_id: metadata.player_id.clone(), started_tick: metadata.server_tick,
            intent_kind: kind.into(), move_target: Some(IntentPoint { x: target.x, y: target.y }), ..Default::default() };
        pipe.cmd("HSET").arg(key).arg(id).arg(serde_json::to_string(&entry)?).ignore();
    }
    Ok(())
}

pub(crate) fn convoy_changes_pipeline(root_key: &str, active_key: &str, updates: &[pb::ConvoyOrderState], removed: &[Vec<u8>], members: &[(u64, IntentMetadata, pb::Vec2)]) -> anyhow::Result<redis::Pipeline> {
        let mut pipe = redis::pipe(); pipe.atomic();
        for root in removed { pipe.cmd("HDEL").arg(root_key).arg(format_uuid(root)).ignore(); }
        for order in updates {
            pipe.cmd("HSET").arg(root_key).arg(format_uuid(&order.client_cmd_id)).arg(convoy_summary(order).to_string()).ignore();
        }
        append_formation_members(&mut pipe, active_key, members, "convoy")?;
        pipe.cmd("PERSIST").arg(active_key).ignore();
    Ok(pipe)
}

fn sentry_summary(order: &pb::SentryOrderState) -> serde_json::Value {
    let point = |point: &pb::Vec2| serde_json::json!({"x": point.x, "y": point.y});
    serde_json::json!({
        "intent_id": format_uuid(&order.intent_id), "client_cmd_id": format_uuid(&order.client_cmd_id),
        "last_client_cmd_id": format_uuid(&order.last_client_cmd_id), "player_id": order.player_id,
        "started_tick": order.started_tick, "anchor": order.anchor.as_ref().map(point),
        "phase": pb::SentryPhase::try_from(order.phase).map(|phase| phase.as_str_name().to_lowercase()).unwrap_or_default(),
        "slots": slot_summary(&order.slots),
        "route": order.route.as_ref().map(route_summary),
    })
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

// ── M2: Per-entity tracking types ───────────────────────────────────────────
//
// These structs are serialised as JSON (not protobuf) for reconnect data and
// the active-intent progress lookup. Protobuf remains the format for streamed
// deltas, snapshots, and lifecycle events.

/// Snapshot of a single entity's active intent, persisted to Redis so the
/// reconnect handshake can report what the server is currently executing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityActiveIntent {
    pub entity_id: u64,
    pub intent_id: String,
    pub client_cmd_id: String,
    pub player_id: String,
    pub started_tick: u64,
    /// intent kind for UI/debug surfaces (`move|attack|build|collect`)
    #[serde(default)]
    pub intent_kind: String,
    /// Optional move target summary for reconnect/UI.
    #[serde(default)]
    pub move_target: Option<IntentPoint>,
    #[serde(default)]
    pub move_route: Option<MoveRouteSummary>,
    /// Construction target for build/upgrade UI, updated authoritatively.
    #[serde(default)]
    pub blueprint_id: Option<String>,
    #[serde(default)]
    pub progress: Option<f32>,
    /// Wall-clock time when the authoritative progress value was recorded.
    #[serde(default)]
    pub progress_updated_at_unix_ms: Option<u64>,
    /// Progress represented by the most recently saved world/resource snapshot.
    #[serde(default)]
    pub snapshot_progress: Option<f32>,
    /// Parameters needed to reconstruct a maintained collection order.
    #[serde(default)]
    pub collect_resource_type_id: Option<String>,
    #[serde(default)]
    pub collect_nearest_compatible: Option<bool>,
    #[serde(default)]
    pub collect_travel_plan: Option<CollectionTravelPlan>,
    /// Placement point for an in-progress build.
    #[serde(default)]
    pub build_location: Option<IntentPoint>,
    #[serde(default)]
    pub transfer_route: Option<TransferRoute>,
    #[serde(default)]
    pub resupply: Option<ResupplyOrder>,
    /// Target planet of an in-progress colonization channel.
    #[serde(default)]
    pub colonize_planet_entity_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionTravelPlan {
    pub source_entity_id: u64,
    pub depot_entity_id: u64,
    pub waypoint_ids: Vec<u64>,
    pub initial_waypoint_ids: Vec<u64>,
    pub initial_to_depot: bool,
}

impl CollectionTravelPlan {
    pub fn to_proto(&self) -> pb::CollectionTravelPlan {
        pb::CollectionTravelPlan {
            source_entity_id: self.source_entity_id, depot_entity_id: self.depot_entity_id,
            waypoint_ids: self.waypoint_ids.clone(), initial_waypoint_ids: self.initial_waypoint_ids.clone(),
            initial_to_depot: self.initial_to_depot,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResupplyOrder {
    pub depot_id: u64,
    pub target_amounts: HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoveRouteSummary {
    pub waypoints: Vec<IntentPoint>,
    pub next_waypoint_index: u32,
    #[serde(default)]
    pub last_client_cmd_id: String,
}

pub struct ConstructionProgressUpdate {
    pub entity_id: u64,
    pub intent_kind: &'static str,
    pub target_entity_type_id: String,
    pub progress: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferRoute {
    pub donor_id: u64,
    pub target_id: u64,
    pub resource_type_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentPoint {
    pub x: f32,
    pub y: f32,
}

/// Runtime collector telemetry for UI surfaces (entity details/hover).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectorUiState {
    pub activity: String,
    #[serde(default)]
    pub resource_type: String,
    #[serde(default)]
    pub effective_rate_per_second: f32,
    #[serde(default)]
    pub assigned_resource_type: String,
    #[serde(default)]
    pub assigned_nearest_compatible: bool,
    #[serde(default)]
    pub receiving_entity_id: Option<u64>,
    #[serde(default)]
    pub route_block_code: String,
    #[serde(default)]
    pub updated_tick: u64,
}

/// Runtime combat telemetry used to render continuous contact attacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombatEffectUiState {
    pub activity: String,
    pub target_id: u64,
    pub attack_id: String,
    pub updated_tick: u64,
}

/// Durable, player-scoped gameplay notification. Unlike the high-volume state
/// stream, these records are retained for offline/reconnect history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayEvent {
    pub server_tick: u64,
    pub occurred_at_ms: i64,
    /// Internal delivery policy; the web API removes this before responding.
    pub recipients: Vec<String>,
    #[serde(flatten)]
    pub kind: GameplayEventKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event_type")]
pub enum GameplayEventKind {
    #[serde(rename = "entity_destroyed")]
    EntityDestroyed {
        victim: GameplayEntityRef,
        #[serde(skip_serializing_if = "Option::is_none")]
        attacker: Option<GameplayEntityRef>,
        cause: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        damage_amount: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        missing_resource_types: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        source_entity_id: Option<u64>,
        position: IntentPoint,
    },
    #[serde(rename = "intent_rejected")]
    IntentRejected {
        rejection: GameplayIntentRejection,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<IntentPoint>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayIntentRejection {
    pub intent_id: String,
    pub client_cmd_id: String,
    pub player_id: String,
    pub entity_id: u64,
    pub intent_type: String,
    pub state: i32,
    pub reason: i32,
    pub protocol_version: u32,
    pub route_edit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_rejection: Option<GameplayBuildRejectionDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_rejection: Option<GameplayCollectionRejectionDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayCollectionRejectionDetail {
    pub code: String,
    pub resource_type_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_entity_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depot_entity_id: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayBuildRejectionDetail {
    pub blueprint_id: String,
    pub missing_technology_ids: Vec<String>,
    pub resource_shortfalls: Vec<GameplayBuildResourceShortfall>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_location: Option<IntentPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayBuildResourceShortfall {
    pub resource_type_id: String,
    pub required: f64,
    pub available: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameplayEntityRef {
    pub entity_id: u64,
    pub entity_type_id: String,
    pub owner_player_id: String,
}

/// Everything the reconnect handshake needs for one player.
#[derive(Debug, Clone)]
pub struct PlayerTrackingState {
    pub last_processed_client_seq: u64,
    pub active_intents: Vec<EntityActiveIntent>,
}

/// Full tracking state for all players (used on engine restore).
#[derive(Debug, Clone, Default)]
pub struct AllTrackingState {
    /// player_id → last_processed_client_seq
    pub player_seqs: Vec<(String, u64)>,
    /// All active intents across all entities
    pub active_intents: Vec<EntityActiveIntent>,
}

pub struct RedisClient {
    pub game_id: String,
    pub run_id: String,
    pub scenario_mode: bool,
    /// Accepted revision stamped on every authoritative checkpoint.
    pub content_revision: String,
    conn: redis::aio::MultiplexedConnection,
}

impl RedisClient {
    pub async fn script_debug_enabled(&mut self, owner: &str) -> anyhow::Result<bool> {
        let value: Option<String> = self
            .conn
            .get(format!(
                "rts:match:{}:script_debug_enabled:{}",
                self.game_id, owner
            ))
            .await?;
        Ok(value.as_deref() == Some("1"))
    }

    pub async fn publish_script_debug(
        &mut self,
        owner: &str,
        snapshot: &serde_json::Value,
    ) -> anyhow::Result<()> {
        let data = serde_json::to_string(snapshot)?;
        anyhow::ensure!(
            data.len() <= 2 * 1024 * 1024,
            "debug snapshot exceeds byte limit"
        );
        let _: () = self
            .conn
            .set_ex(
                format!("rts:match:{}:script_debug:{}", self.game_id, owner),
                data,
                900,
            )
            .await?;
        Ok(())
    }

    fn intents_stream(&self) -> String {
        format!("rts:match:{}:intents", self.game_id)
    }

    fn events_stream(&self) -> String {
        format!("rts:match:{}:events", self.game_id)
    }

    fn build_progress_snapshot_key(&self) -> String {
        format!("rts:match:{}:build_progress_snapshot", self.game_id)
    }

    fn snapshots_stream(&self) -> String {
        format!("rts:match:{}:snapshots", self.game_id)
    }

    fn gameplay_events_stream(&self) -> String {
        format!("rts:match:{}:gameplay_events", self.game_id)
    }

    fn dedupe_key(&self, player_id: &str, client_cmd_id: &[u8]) -> String {
        format!(
            "rts:match:{}:dedupe:{}:{}",
            self.game_id,
            player_id,
            hex::encode(client_cmd_id)
        )
    }

    fn snapshot_key(&self) -> String {
        format!("snapshot:{}", self.game_id)
    }

    fn snapshot_meta_key(&self) -> String {
        format!("snapshot_meta:{}", self.game_id)
    }

    /// M2: Hash holding per-player last-processed client_seq.
    fn player_seq_key(&self) -> String {
        format!("rts:match:{}:player_seq", self.game_id)
    }

    /// M2: Hash holding per-entity active-intent JSON blobs.
    fn active_intents_key(&self) -> String {
        format!("rts:match:{}:active_intents", self.game_id)
    }

    /// Compact accepted-revision index polled by live SSE connections.
    fn content_version_key(&self) -> String {
        format!("rts:match:{}:content_version", self.game_id)
    }

    /// M6: List of player_ids to spawn (backend RPUSHes, engine LPOPs).
    fn pending_joins_key(&self) -> String {
        format!("rts:match:{}:pending_joins", self.game_id)
    }

    /// Count distinct players with an unexpired SSE connection lease.
    pub async fn connected_player_count(&mut self) -> anyhow::Result<usize> {
        let key = format!("rts:match:{}:connected_player_leases", self.game_id);
        let now = current_unix_ms();
        let _: usize = redis::cmd("ZREMRANGEBYSCORE")
            .arg(&key).arg("-inf").arg(now.saturating_sub(1))
            .query_async(&mut self.conn).await?;
        let members: Vec<String> = redis::cmd("ZRANGEBYSCORE")
            .arg(&key).arg(now).arg("+inf")
            .query_async(&mut self.conn).await?;
        let players: HashSet<&str> = members.iter()
            .filter_map(|member| member.split_once(':').map(|(player_id, _)| player_id))
            .collect();
        Ok(players.len())
    }

    /// Development-only requests to spawn NPC raiders. The web terminal writes
    /// a count and the authoritative engine consumes it on its next tick.
    fn pending_raider_spawns_key(&self) -> String {
        format!("rts:match:{}:pending_raider_spawns", self.game_id)
    }

    /// M6: Set of player_ids for which backend has already enqueued a join (avoid duplicate push).
    fn join_requested_key(&self) -> String {
        format!("rts:match:{}:join_requested", self.game_id)
    }

    /// Cleanup-only: collector state used to live in a separately polled hash.
    fn legacy_collector_state_key(&self) -> String {
        format!("rts:match:{}:collector_state", self.game_id)
    }

    pub async fn connect(url: &str, game_id: String) -> anyhow::Result<Self> {
        let client = redis::Client::open(url.to_string())?;
        // The engine's XREAD can block longer than redis-rs 1.x's default response timeout.
        let config = redis::AsyncConnectionConfig::new()
            .set_connection_timeout(None)
            .set_response_timeout(None);
        let conn = client.get_multiplexed_async_connection_with_config(&config).await?;
        info!("Connected to Redis at {}", url);
        Ok(Self { game_id, conn, run_id: String::new(), scenario_mode: false, content_revision: String::new() })
    }

    pub async fn publish_delta(&mut self, delta: &Delta) -> anyhow::Result<String> {
        let record = EventsStreamRecord {
            record: Some(events_stream_record::Record::Delta(delta.clone())),
        };
        self.publish_event_record(&record).await
    }

    pub async fn publish_lifecycle_event(
        &mut self,
        event: &LifecycleEvent,
    ) -> anyhow::Result<String> {
        let record = EventsStreamRecord {
            record: Some(events_stream_record::Record::Lifecycle(event.clone())),
        };
        self.publish_event_record(&record).await
    }

    pub async fn publish_laser_shot(&mut self, event: &LaserShotEvent) -> anyhow::Result<String> {
        let record = EventsStreamRecord {
            record: Some(events_stream_record::Record::LaserShot(event.clone())),
        };
        self.publish_event_record(&record).await
    }

    pub async fn publish_gameplay_event(
        &mut self,
        event: &GameplayEvent,
    ) -> anyhow::Result<String> {
        self.publish_gameplay_events(std::slice::from_ref(event))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("gameplay event batch returned no stream ID"))
    }

    pub async fn publish_gameplay_events(
        &mut self,
        events: &[GameplayEvent],
    ) -> anyhow::Result<Vec<String>> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        let stream = self.gameplay_events_stream();
        let mut pipeline = redis::pipe();
        for event in events {
            pipeline
                .cmd("XADD")
                .arg(&stream)
                .arg("MAXLEN")
                .arg("~")
                .arg(100_000)
                .arg("*")
                .arg("data")
                .arg(serde_json::to_vec(event)?);
        }
        Ok(pipeline.query_async(&mut self.conn).await?)
    }

    pub async fn publish_event_record(
        &mut self,
        record: &EventsStreamRecord,
    ) -> anyhow::Result<String> {
        let bytes = record.encode_to_vec();
        let stream = self.events_stream();
        let id: String = redis::cmd("XADD")
            .arg(&stream)
            .arg("MAXLEN")
            .arg("~")
            .arg(10_000)
            .arg("*")
            .arg("data")
            .arg(bytes)
            .query_async(&mut self.conn)
            .await?;
        Ok(id)
    }

    /// Publish one global progress batch and its reconnect snapshot atomically.
    pub async fn publish_build_progress_batch(&mut self, payload: &serde_json::Value) -> anyhow::Result<String> {
        let bytes = serde_json::to_vec(payload)?;
        let (id,): (String,) = redis::pipe().atomic()
            .cmd("SET").arg(self.build_progress_snapshot_key()).arg(&bytes).ignore()
            .cmd("XADD").arg(self.events_stream()).arg("MAXLEN").arg("~").arg(10_000)
                .arg("*").arg("data").arg(bytes)
            .query_async(&mut self.conn).await?;
        Ok(id)
    }

    pub async fn publish_snapshot(
        &mut self,
        state: &GameState,
        resource_spend_total: &HashMap<(String, String), f64>,
        resource_gain_total: &HashMap<(String, String), f64>,
        boundary_stream_id: &str,
        collector_states: Vec<CollectorState>,
        combat_effect_states: Vec<CombatEffectState>,
        convoys: Vec<pb::ConvoyOrderState>,
        move_orders: Vec<pb::MoveOrderState>,
        sentry_orders: Vec<pb::SentryOrderState>,
        escort_orders: Vec<pb::EscortOrderState>,
        collection_orders: Vec<pb::CollectionOrderState>,
        idle_combat_returns: Vec<pb::IdleCombatReturnState>,
    ) -> anyhow::Result<()> {
        self.publish_snapshot_with_content(state, resource_spend_total, resource_gain_total, boundary_stream_id,
            collector_states, combat_effect_states, convoys, move_orders, sentry_orders, escort_orders, collection_orders, idle_combat_returns, None).await
    }

    /// Optional accepted content and checkpoint commit together; restart cannot roll
    /// an advertised revision back to an older periodic snapshot.
    pub async fn publish_snapshot_with_content(
        &mut self,
        state: &GameState,
        resource_spend_total: &HashMap<(String, String), f64>,
        resource_gain_total: &HashMap<(String, String), f64>,
        boundary_stream_id: &str,
        collector_states: Vec<CollectorState>,
        combat_effect_states: Vec<CombatEffectState>,
        convoys: Vec<pb::ConvoyOrderState>,
        move_orders: Vec<pb::MoveOrderState>,
        sentry_orders: Vec<pb::SentryOrderState>,
        escort_orders: Vec<pb::EscortOrderState>,
        collection_orders: Vec<pb::CollectionOrderState>,
        idle_combat_returns: Vec<pb::IdleCombatReturnState>,
        content: Option<(&serde_json::Value, &serde_json::Value)>,
    ) -> anyhow::Result<()> {
        let mut inventory_totals: HashMap<String, HashMap<String, i64>> = HashMap::new();
        for entity in &state.entities {
            if !crate::spawn_config::is_player_owner(&entity.owner_player_id) { continue; }
            for entry in entity.resources.as_ref().into_iter().flat_map(|inventory| &inventory.resources) {
                *inventory_totals.entry(entity.owner_player_id.clone()).or_default().entry(entry.resource_type.clone()).or_default() += entry.amount.floor() as i64;
            }
        }
        let player_ledgers = inventory_totals
            .iter()
            .map(|(player_id, resources)| {
                let mut entries: Vec<ResourceEntry> = resources
                    .iter()
                    .map(|(resource_type, amount)| ResourceEntry {
                        resource_type: resource_type.clone(),
                        amount: *amount,
                        spend_total: resource_spend_total
                            .get(&(player_id.clone(), resource_type.clone()))
                            .copied()
                            .unwrap_or(0.0),
                        gain_total: resource_gain_total
                            .get(&(player_id.clone(), resource_type.clone()))
                            .copied()
                            .unwrap_or(0.0),
                    })
                    .collect();
                entries.sort_by(|a, b| a.resource_type.cmp(&b.resource_type));
                PlayerResourceLedger {
                    player_id: player_id.clone(),
                    resources: entries,
                }
            })
            .collect::<Vec<_>>();
        let mut player_ledgers = player_ledgers;
        player_ledgers.sort_by(|a, b| a.player_id.cmp(&b.player_id));
        let mut player_technologies = state
            .technologies
            .iter()
            .map(|(player_id, technologies)| {
                let mut technology_ids: Vec<String> = technologies.iter().cloned().collect();
                technology_ids.sort();
                PlayerTechnologyState {
                    player_id: player_id.clone(),
                    technology_ids,
                }
            })
            .collect::<Vec<_>>();
        player_technologies.sort_by(|a, b| a.player_id.cmp(&b.player_id));

        let snap = Snapshot {
            player_knowledge: state.discovered_entities.knowledge_for_snapshot(),
            content_revision: content.and_then(|(payload, _)| payload["content_revision"].as_str())
                .unwrap_or(&self.content_revision).to_string(),
            discovered_entities_json: serde_json::to_string(&state.discovered_entities)?,
            generation_state_json: serde_json::to_string(&state.generation)?,
            economy_version: 1,
            convoys,
            move_orders,
            sentry_orders,
            escort_orders,
            collection_orders,
            idle_combat_returns,
            tick: state.tick as i64,
            entities: state.entities.clone(),
            player_ledgers,
            collector_states,
            combat_effect_states,
            player_technologies,
        };
        let bytes = snap.encode_to_vec();

        let snap_key = self.snapshot_key();
        let meta_key = self.snapshot_meta_key();

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let mut transaction = redis::pipe();
        transaction.atomic()
            .cmd("SET").arg(&snap_key).arg(&bytes).ignore()
            .cmd("HSET").arg(&meta_key)
            .arg("tick")
            .arg(state.tick as i64)
            .arg("boundary_stream_id")
            .arg(boundary_stream_id)
            .arg("run_id")
            .arg(&self.run_id)
            .arg("updated_at_ms")
            .arg(now_ms).ignore();
        if let Some((payload, operation)) = content {
            self.append_content_publication(&mut transaction, payload, operation)?;
        }
        let _: () = transaction.query_async(&mut self.conn).await?;
        if let Some((payload, _)) = content {
            self.content_revision = payload["content_revision"].as_str().unwrap().to_string();
        }

        debug!(
            "SET {} (tick={}), HSET {} boundary_stream_id={}",
            snap_key, state.tick, meta_key, boundary_stream_id
        );

        let stream = self.snapshots_stream();
        let stream_id: String = redis::cmd("XADD")
            .arg(&stream)
            .arg("MAXLEN")
            .arg("~")
            .arg(10_000)
            .arg("*")
            .arg("data")
            .arg(bytes)
            .query_async(&mut self.conn)
            .await?;

        debug!(
            stream = %stream,
            stream_id = %stream_id,
            tick = state.tick,
            "XADD snapshot"
        );
        Ok(())
    }

    pub async fn publish_intent_envelope(
        &mut self,
        envelope: &pb::IntentEnvelope,
    ) -> anyhow::Result<String> {
        let bytes = envelope.encode_to_vec();
        let stream = self.intents_stream();
        let id: String = redis::cmd("XADD")
            .arg(&stream)
            .arg("MAXLEN")
            .arg("~")
            .arg(10_000)
            .arg("*")
            .arg("data")
            .arg(bytes)
            .query_async(&mut self.conn)
            .await?;
        Ok(id)
    }

    pub async fn existing_intent_for_cmd(
        &mut self,
        player_id: &str,
        client_cmd_id: &[u8],
    ) -> anyhow::Result<Option<Vec<u8>>> {
        let key = self.dedupe_key(player_id, client_cmd_id);
        let existing: Option<String> = self.conn.get(&key).await?;
        if let Some(existing_val) = existing {
            if let Ok(bytes) = hex::decode(existing_val) {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    pub async fn store_client_cmd(
        &mut self,
        player_id: &str,
        client_cmd_id: &[u8],
        intent_id: &[u8],
        ttl_secs: usize,
    ) -> anyhow::Result<()> {
        let key = self.dedupe_key(player_id, client_cmd_id);
        let value = hex::encode(intent_id);
        let _: () = self.conn.set(&key, value).await?;
        let ttl: i64 = ttl_secs.try_into().unwrap_or(i64::MAX);
        let _: () = self.conn.expire(&key, ttl).await?;
        Ok(())
    }


    pub async fn pop_scenario_command(&mut self) -> anyhow::Result<Option<String>> {
        Ok(self.conn.lpop(format!("rts:match:{}:scenario_commands", self.game_id), None).await?)
    }
    pub async fn publish_scenario_result(&mut self, request_id: &str, value: &str) -> anyhow::Result<()> {
        let _: () = self.conn.set_ex(format!("rts:match:{}:scenario_result:{}", self.game_id, request_id), value, 300).await?;
        Ok(())
    }
    pub async fn publish_runtime(&mut self, value: &str) -> anyhow::Result<()> {
        let _: () = self.conn.set(format!("rts:match:{}:runtime", self.game_id), value).await?;
        Ok(())
    }
    /// Expires even if the process exits without a graceful shutdown.
    pub async fn publish_engine_heartbeat(&mut self) -> anyhow::Result<()> {
        let _: () = self.conn.set_ex(
            format!("rts:match:{}:engine_alive", self.game_id), &self.run_id, 3,
        ).await?;
        Ok(())
    }
    pub async fn read_runtime(&mut self) -> anyhow::Result<Option<String>> {
        Ok(self.conn.get(format!("rts:match:{}:runtime", self.game_id)).await?)
    }
    pub async fn save_scenario_template(&mut self, value: &str) -> anyhow::Result<()> {
        let _: () = self.conn.set(format!("rts:match:{}:scenario_template", self.game_id), value).await?;
        Ok(())
    }
    pub async fn read_scenario_template(&mut self) -> anyhow::Result<Option<String>> {
        Ok(self.conn.get(format!("rts:match:{}:scenario_template", self.game_id)).await?)
    }
    pub async fn publish_world_reset(&mut self, run_id: &str) -> anyhow::Result<String> {
        let data = serde_json::json!({ "type": "world-reset", "run_id": run_id }).to_string();
        Ok(redis::cmd("XADD").arg(self.events_stream()).arg("*").arg("data").arg(data).query_async(&mut self.conn).await?)
    }
    pub async fn reset_scenario_tracking(&mut self) -> anyhow::Result<()> {
        // Keep the events stream: existing SSE readers need the world-reset marker.
        let keys = vec![self.intents_stream(), self.gameplay_events_stream(), self.snapshots_stream(),
            self.build_progress_snapshot_key(),
            self.player_seq_key(), self.convoy_orders_key(), self.sentry_orders_key(), self.escort_orders_key(), self.active_intents_key(), self.pending_joins_key(),
            self.pending_raider_spawns_key(), self.join_requested_key(), self.legacy_collector_state_key()];
        let _: () = redis::cmd("DEL").arg(keys).query_async(&mut self.conn).await?;
        let dedupe: Vec<String> = redis::cmd("KEYS").arg(format!("rts:match:{}:dedupe:*", self.game_id)).query_async(&mut self.conn).await?;
        if !dedupe.is_empty() { let _: () = redis::cmd("DEL").arg(dedupe).query_async(&mut self.conn).await?; }
        Ok(())
    }

    /// Read new intent entries from the intents stream without blocking the caller.
    /// Returns a Vec of (stream_entry_id, payload_bytes) pairs so the caller can
    /// advance the cursor entry-by-entry (needed for tick-bounded ingress in M1).
    pub async fn read_new_intents(
        &mut self,
        last_id: &str,
        count: usize,
    ) -> anyhow::Result<Option<Vec<(String, Vec<u8>)>>> {
        let stream = self.intents_stream();
        let mut cmd = redis::cmd("XREAD");
        if count > 0 {
            cmd.arg("COUNT").arg(count as i64);
        }
        cmd.arg("STREAMS").arg(&stream).arg(last_id);
        let reply: RedisValue = cmd.query_async(&mut self.conn).await?;

        // Expected reply shape from redis-rs for XREAD:
        // Array([
        //   Array([
        //     BulkString(stream_name),
        //     Array([
        //       Array([ BulkString(id), Array([ BulkString(field), BulkString(value), ... ]) ]),
        //       ...
        //     ])
        //   ])
        // ])
        match &reply {
            RedisValue::Nil => return Ok(None),
            RedisValue::Array(top) => {
                if top.is_empty() {
                    return Ok(None);
                }
                if let Some(RedisValue::Array(stream_entry)) = top.get(0) {
                    if let [RedisValue::BulkString(_name), RedisValue::Array(items)] = &stream_entry[..] {
                        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
                        for item in items.iter() {
                            if let RedisValue::Array(parts) = item {
                                if parts.len() >= 2 {
                                    let entry_id = if let RedisValue::BulkString(id_bytes) = &parts[0] {
                                        String::from_utf8(id_bytes.clone()).unwrap_or_default()
                                    } else {
                                        continue;
                                    };
                                    if let RedisValue::Array(fieldvals) = &parts[1] {
                                        let epoch = fieldvals.chunks_exact(2).find_map(|pair| match (&pair[0], &pair[1]) {
                                            (RedisValue::BulkString(key), RedisValue::BulkString(value)) if key == b"run_id" => Some(value.as_slice()),
                                            _ => None,
                                        });
                                        let valid = epoch.map_or(!self.scenario_mode, |epoch| epoch == self.run_id.as_bytes());
                                        let mut i = 0;
                                        while i + 1 < fieldvals.len() {
                                            let field = &fieldvals[i];
                                            let value = &fieldvals[i + 1];
                                            if let RedisValue::BulkString(field_name) = field {
                                                if field_name == b"data" {
                                                    if let RedisValue::BulkString(payload) = value {
                                                        out.push((
                                                            entry_id.clone(),
                                                            if valid { payload.clone() } else { Vec::new() },
                                                        ));
                                                    }
                                                }
                                            }
                                            i += 2;
                                        }
                                    }
                                }
                            }
                        }
                        if out.is_empty() {
                            return Ok(None);
                        }
                        return Ok(Some(out));
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }

    /// Delete all Redis keys/streams associated with this game.
    /// Used on startup when RESTORE_GAMESTATE_ON_RESTART is false (clean slate).
    pub async fn flush_game_streams(&mut self) -> anyhow::Result<()> {
        let keys = vec![
            self.intents_stream(),
            self.events_stream(),
            self.build_progress_snapshot_key(),
            self.gameplay_events_stream(),
            self.snapshots_stream(),
            self.snapshot_key(),
            self.snapshot_meta_key(),
            self.player_seq_key(),
            self.active_intents_key(),
            self.convoy_orders_key(), self.sentry_orders_key(), self.escort_orders_key(),
            self.pending_joins_key(),
            self.pending_raider_spawns_key(),
            self.join_requested_key(),
            self.legacy_collector_state_key(),
            format!("rts:match:{}:runtime", self.game_id),
            format!("rts:match:{}:scenario_template", self.game_id),
            format!("rts:match:{}:scenario_commands", self.game_id),
        ];
        info!(game_id = %self.game_id, keys = ?keys, "flushing game streams (clean start)");
        for key in &keys {
            let _: () = redis::cmd("DEL")
                .arg(key)
                .query_async(&mut self.conn)
                .await?;
        }

        // Also flush dedupe keys for this game (pattern: rts:match:<game_id>:dedupe:*)
        let pattern = format!("rts:match:{}:dedupe:*", self.game_id);
        let dedupe_keys: Vec<String> = redis::cmd("KEYS")
            .arg(&pattern)
            .query_async(&mut self.conn)
            .await
            .unwrap_or_default();
        if !dedupe_keys.is_empty() {
            info!(count = dedupe_keys.len(), "flushing dedupe keys");
            for key in &dedupe_keys {
                let _: () = redis::cmd("DEL")
                    .arg(key)
                    .query_async(&mut self.conn)
                    .await?;
            }
        }
        Ok(())
    }

    /// Read the latest snapshot and its boundary stream ID from Redis.
    /// Returns state, boundary stream ID, and collector state or None if absent.
    pub async fn read_latest_snapshot(
        &mut self,
    ) -> anyhow::Result<Option<(GameState, String, Vec<CollectorState>, Vec<pb::ConvoyOrderState>, Vec<pb::MoveOrderState>, Vec<pb::SentryOrderState>, Vec<pb::EscortOrderState>, Vec<pb::CollectionOrderState>, Vec<pb::IdleCombatReturnState>)>> {
        let snap_key = self.snapshot_key();
        let meta_key = self.snapshot_meta_key();

        let snap_bytes: Option<Vec<u8>> = self.conn.get(&snap_key).await?;
        let snap_bytes = match snap_bytes {
            Some(b) if !b.is_empty() => b,
            _ => {
                warn!(game_id = %self.game_id, "no snapshot found in Redis");
                return Ok(None);
            }
        };

        let snapshot = Snapshot::decode(snap_bytes.as_slice())
            .map_err(|e| anyhow::anyhow!("failed to decode snapshot: {}", e))?;

        self.content_revision = snapshot.content_revision.clone();
        // Read boundary_stream_id from metadata hash
        let boundary: String = redis::cmd("HGET")
            .arg(&meta_key)
            .arg("boundary_stream_id")
            .query_async(&mut self.conn)
            .await
            .unwrap_or_else(|_| "0-0".to_string());

        let convoys = snapshot.convoys.clone();
        let move_orders = snapshot.move_orders.clone();
        let sentry_orders = snapshot.sentry_orders.clone();
        let escort_orders = snapshot.escort_orders.clone();
        let collection_orders = snapshot.collection_orders.clone();
        let idle_combat_returns = snapshot.idle_combat_returns.clone();
        anyhow::ensure!(snapshot.economy_version == 1 || !snapshot.entities.iter().any(|e| crate::spawn_config::is_player_owner(&e.owner_player_id)),
            "this match predates depot logistics; archive it and run game:reset before restarting the upgraded engine");
        let (state, collector_states) = restore_snapshot(snapshot)?;

        info!(
            game_id = %self.game_id,
            tick = state.tick,
            entities = state.entities.len(),
            boundary = %boundary,
            "restored snapshot from Redis"
        );

        Ok(Some((state, boundary, collector_states, convoys, move_orders, sentry_orders, escort_orders, collection_orders, idle_combat_returns)))
    }

    /// Read new entries from the events stream, blocking up to `block_ms` if no data.
    /// Returns (new_last_id, decoded EventsStreamRecords). Skips entries that fail to decode.
    pub async fn read_events_blocking(
        &mut self,
        last_id: &str,
        block_ms: u64,
    ) -> anyhow::Result<Option<(String, Vec<EventsStreamRecord>)>> {
        let stream = self.events_stream();
        let reply: RedisValue = redis::cmd("XREAD")
            .arg("BLOCK")
            .arg(block_ms as i64)
            .arg("STREAMS")
            .arg(&stream)
            .arg(last_id)
            .query_async(&mut self.conn)
            .await?;

        match &reply {
            RedisValue::Nil => return Ok(None),
            RedisValue::Array(top) => {
                if top.is_empty() {
                    return Ok(None);
                }
                if let Some(RedisValue::Array(stream_entry)) = top.get(0) {
                    if let [RedisValue::BulkString(_name), RedisValue::Array(items)] = &stream_entry[..] {
                        let mut out: Vec<EventsStreamRecord> = Vec::new();
                        let mut new_last_id = String::from(last_id);
                        for item in items.iter() {
                            if let RedisValue::Array(parts) = item {
                                if parts.len() >= 2 {
                                    if let RedisValue::BulkString(id_bytes) = &parts[0] {
                                        if let Ok(id_str) = String::from_utf8(id_bytes.clone()) {
                                            new_last_id = id_str;
                                        }
                                    }
                                    if let RedisValue::Array(fieldvals) = &parts[1] {
                                        let epoch = fieldvals.chunks_exact(2).find_map(|pair| match (&pair[0], &pair[1]) {
                                            (RedisValue::BulkString(key), RedisValue::BulkString(value)) if key == b"run_id" => Some(value.as_slice()),
                                            _ => None,
                                        });
                                        let valid = epoch.map_or(!self.scenario_mode, |epoch| epoch == self.run_id.as_bytes());
                                        let mut i = 0;
                                        while i + 1 < fieldvals.len() {
                                            let field = &fieldvals[i];
                                            let value = &fieldvals[i + 1];
                                            if let RedisValue::BulkString(field_name) = field {
                                                if field_name == b"data" {
                                                    if let RedisValue::BulkString(payload) = value {
                                                        if let Ok(record) =
                                                            EventsStreamRecord::decode(
                                                                payload.as_slice(),
                                                            )
                                                        {
                                                            out.push(record);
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
                        if out.is_empty() {
                            return Ok(None);
                        }
                        return Ok(Some((new_last_id, out)));
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }

    // ── M2: Per-entity last-processed tracking ─────────────────────────────
    //
    // Written as JSON (see module-level comment on serialisation strategy).
    // Writes happen on the intent hot path (2 HSET per accept, 1 HDEL per
    // finish/cancel) so they are kept minimal—single-field HSET / HDEL.
    // Reads happen only on reconnect or engine restore.

    /// Persist the last successfully-processed `client_seq` for a player.
    pub async fn persist_player_seq(&mut self, player_id: &str, seq: u64) -> anyhow::Result<()> {
        let key = self.player_seq_key();
        let _: () = redis::cmd("HSET")
            .arg(&key)
            .arg(player_id)
            .arg(seq)
            .query_async(&mut self.conn)
            .await?;
        Ok(())
    }

    /// Persist the authoritative route and current destination for reconnect.
    pub async fn persist_move_route(&mut self, entity_id: u64, route: &pb::NavigationRoute, last_cmd_id: Option<&[u8]>) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let field = entity_id.to_string();
        let Some(json) = self.conn.hget::<_, _, Option<String>>(&key, &field).await? else {
            anyhow::bail!("missing active tracking for Move route {entity_id}");
        };
        let mut entry: EntityActiveIntent = serde_json::from_str(&json)?;
        anyhow::ensure!(entry.intent_kind == "move", "route tracking is not a Move order");
        entry.move_target = route.waypoints.get(route.next_waypoint_index as usize)
            .map(|point| IntentPoint { x: point.x, y: point.y });
        entry.move_route = Some(MoveRouteSummary {
            waypoints: route.waypoints.iter().map(|point| IntentPoint { x: point.x, y: point.y }).collect(),
            next_waypoint_index: route.next_waypoint_index,
            last_client_cmd_id: last_cmd_id.map(format_uuid).unwrap_or_default(),
        });
        let _: () = self.conn.hset(key, field, serde_json::to_string(&entry)?).await?;
        Ok(())
    }

    fn escort_orders_key(&self) -> String { format!("rts:match:{}:escorts", self.game_id) }

    pub async fn clear_escort_orders(&mut self) -> anyhow::Result<()> {
        let _: () = self.conn.del(self.escort_orders_key()).await?;
        Ok(())
    }

    pub async fn persist_escort_changes(&mut self, updates: &[pb::EscortOrderState], removed: &[Vec<u8>]) -> anyhow::Result<()> {
        let root_key = self.escort_orders_key();
        let active_key = self.active_intents_key();
        let mut pipe = redis::pipe(); pipe.atomic();
        for id in removed { pipe.cmd("HDEL").arg(&root_key).arg(format_uuid(id)).ignore(); }
        for order in updates {
            let summary = serde_json::json!({
                "intent_id": format_uuid(&order.intent_id), "client_cmd_id": format_uuid(&order.client_cmd_id),
                "player_id": order.player_id, "started_tick": order.started_tick, "target_entity_id": order.target_entity_id,
                "slots": order.slots.iter().map(|slot| serde_json::json!({
                    "entity_id": slot.entity_id, "slot_index": slot.slot_index, "status": slot.status,
                    "offset": slot.offset.map(|p| serde_json::json!({"x": p.x, "y": p.y}))
                })).collect::<Vec<_>>()
            });
            pipe.cmd("HSET").arg(&root_key).arg(format_uuid(&order.client_cmd_id)).arg(summary.to_string()).ignore();
            for slot in &order.slots {
                let entry = EntityActiveIntent { entity_id: slot.entity_id, intent_id: format_uuid(&order.intent_id),
                    client_cmd_id: format_uuid(&order.client_cmd_id), player_id: order.player_id.clone(), started_tick: order.started_tick,
                    intent_kind: "escort".into(), ..Default::default() };
                pipe.cmd("HSET").arg(&active_key).arg(slot.entity_id).arg(serde_json::to_string(&entry)?).ignore();
            }
        }
        pipe.cmd("PERSIST").arg(&active_key).ignore();
        let _: () = pipe.query_async(&mut self.conn).await?;
        Ok(())
    }

    fn convoy_orders_key(&self) -> String { format!("rts:match:{}:convoys", self.game_id) }
    pub async fn clear_convoy_orders(&mut self) -> anyhow::Result<()> {
        let _: () = self.conn.del(self.convoy_orders_key()).await?;
        Ok(())
    }
    pub async fn persist_convoy_changes(&mut self, updates: &[pb::ConvoyOrderState], removed: &[Vec<u8>], members: &[(u64, IntentMetadata, pb::Vec2)]) -> anyhow::Result<()> {
        let pipe = convoy_changes_pipeline(&self.convoy_orders_key(), &self.active_intents_key(), updates, removed, members)?;
        let _: () = pipe.query_async(&mut self.conn).await?;
        Ok(())
    }

    fn sentry_orders_key(&self) -> String { format!("rts:match:{}:sentries", self.game_id) }

    pub async fn clear_sentry_orders(&mut self) -> anyhow::Result<()> {
        let _: () = self.conn.del(self.sentry_orders_key()).await?;
        Ok(())
    }

    pub async fn persist_sentry_changes(&mut self, updates: &[pb::SentryOrderState], removed: &[Vec<u8>]) -> anyhow::Result<()> {
        let root_key = self.sentry_orders_key();
        let active_key = self.active_intents_key();
        let mut pipe = redis::pipe(); pipe.atomic();
        for id in removed { pipe.cmd("HDEL").arg(&root_key).arg(format_uuid(id)).ignore(); }
        for order in updates {
            pipe.cmd("HSET").arg(&root_key).arg(format_uuid(&order.client_cmd_id)).arg(sentry_summary(order).to_string()).ignore();
            if let Some(target) = order.route.as_ref().and_then(|route| route.destination()) {
                for slot in &order.slots {
                    let offset = slot.offset.unwrap_or_default();
                    let entry = EntityActiveIntent { entity_id: slot.entity_id, intent_id: format_uuid(&order.intent_id),
                        client_cmd_id: format_uuid(&order.client_cmd_id), player_id: order.player_id.clone(), started_tick: order.started_tick,
                        intent_kind: "sentry".into(), move_target: Some(IntentPoint { x: target.x + offset.x, y: target.y + offset.y }), ..Default::default() };
                    pipe.cmd("HSET").arg(&active_key).arg(slot.entity_id).arg(serde_json::to_string(&entry)?).ignore();
                }
            }
        }
        pipe.cmd("PERSIST").arg(&active_key).ignore();
        let _: () = pipe.query_async(&mut self.conn).await?;
        Ok(())
    }

    /// A convoy claims all member action slots as one reconnect-visible update.
    pub async fn persist_formation_members(&mut self, members: &[(u64, IntentMetadata, pb::Vec2)], kind: &str, sentry: Option<&pb::SentryOrderState>) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let mut pipe = redis::pipe();
        pipe.atomic();
        append_formation_members(&mut pipe, &key, members, kind)?;
        if let Some(order) = sentry {
            pipe.cmd("HSET").arg(self.sentry_orders_key()).arg(format_uuid(&order.client_cmd_id)).arg(sentry_summary(order).to_string()).ignore();
        }
        pipe.cmd("PERSIST").arg(&key).ignore();
        let _: () = pipe.query_async(&mut self.conn).await?;
        Ok(())
    }

    /// Record the active intent for an entity.  Written on intent activation;
    /// cleared by `clear_active_intent` on finish / cancel.
    pub async fn persist_active_intent(
        &mut self,
        entity_id: u64,
        metadata: &IntentMetadata,
        intent_kind: &str,
        move_target: Option<IntentPoint>,
        collect_assignment: Option<(String, bool, Option<pb::CollectionTravelPlan>)>,
        construction: Option<(String, Option<IntentPoint>, f32)>,
        colonize_planet_entity_id: Option<u64>,
    ) -> anyhow::Result<()> {
        let entry = EntityActiveIntent {
            entity_id,
            intent_id: format_uuid(&metadata.intent_id),
            client_cmd_id: format_uuid(&metadata.client_cmd_id),
            player_id: metadata.player_id.clone(),
            started_tick: metadata.server_tick,
            intent_kind: intent_kind.to_string(),
            move_target,
            move_route: None,
            blueprint_id: construction.as_ref().map(|(target, _, _)| target.clone()),
            progress: construction.as_ref().map(|(_, _, progress)| *progress),
            progress_updated_at_unix_ms: construction.as_ref().map(|_| current_unix_ms()),
            snapshot_progress: construction.as_ref().map(|(_, _, progress)| *progress),
            collect_resource_type_id: collect_assignment
                .as_ref()
                .map(|(resource, _, _)| resource.clone()),
            collect_nearest_compatible: collect_assignment.as_ref().map(|(_, nearest, _)| *nearest),
            collect_travel_plan: collect_assignment.and_then(|(_, _, plan)| plan.map(|plan| CollectionTravelPlan {
                source_entity_id: plan.source_entity_id, depot_entity_id: plan.depot_entity_id,
                waypoint_ids: plan.waypoint_ids, initial_waypoint_ids: plan.initial_waypoint_ids,
                initial_to_depot: plan.initial_to_depot,
            })),
            build_location: construction.and_then(|(_, location, _)| location),
            transfer_route: None,
            resupply: None,
            colonize_planet_entity_id,
        };
        let json = serde_json::to_string(&entry)?;
        let key = self.active_intents_key();
        let field = entity_id.to_string();
        // Active collection and construction can run indefinitely. Remove any
        // expiry left by older engines in the same write as the new order.
        let _: () = redis::pipe().atomic()
            .cmd("HSET").arg(&key).arg(&field).arg(&json).ignore()
            .cmd("PERSIST").arg(&key).ignore()
            .query_async(&mut self.conn).await?;
        Ok(())
    }


    pub async fn persist_resupply(&mut self, entity_id: u64, intent: &pb::ResupplyIntent) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let json: Option<String> = self.conn.hget(&key, entity_id.to_string()).await?;
        if let Some(json) = json {
            let mut entry: EntityActiveIntent = serde_json::from_str(&json)?;
            entry.resupply = Some(ResupplyOrder { depot_id: intent.depot_id, target_amounts: intent.target_amounts.clone() });
            let _: () = self.conn.hset(key, entity_id.to_string(), serde_json::to_string(&entry)?).await?;
        }
        Ok(())
    }

    pub async fn persist_transfer_route(&mut self, entity_id: u64, delivery: &pb::DeliverIntent) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let json: Option<String> = self.conn.hget(&key, entity_id.to_string()).await?;
        if let Some(json) = json {
            let mut entry: EntityActiveIntent = serde_json::from_str(&json)?;
            entry.transfer_route = Some(TransferRoute { donor_id: delivery.donor_id, target_id: delivery.target_id,
                resource_type_ids: delivery.resource_type_ids.clone() });
            let _: () = self.conn.hset(key, entity_id.to_string(), serde_json::to_string(&entry)?).await?;
        }
        Ok(())
    }

    /// Update the reconnect/UI summary for an in-progress construction channel.
    pub async fn update_construction_progress(
        &mut self,
        entity_id: u64,
        intent_kind: &str,
        target_entity_type_id: &str,
        progress: f32,
    ) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let field = entity_id.to_string();
        let Some(json) = self.conn.hget::<_, _, Option<String>>(&key, &field).await? else {
            return Ok(());
        };
        let mut entry: EntityActiveIntent = serde_json::from_str(&json)?;
        entry.intent_kind = intent_kind.to_string();
        entry.blueprint_id = Some(target_entity_type_id.to_string());
        entry.progress = Some(progress.clamp(0.0, 1.0));
        entry.progress_updated_at_unix_ms = Some(current_unix_ms());
        let json = serde_json::to_string(&entry)?;
        let _: () = self.conn.hset(&key, &field, json).await?;
        Ok(())
    }

    /// Read and persist all advancing builds in two Redis round trips per tick.
    pub async fn update_construction_progress_batch(
        &mut self,
        updates: &[ConstructionProgressUpdate],
    ) -> anyhow::Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let key = self.active_intents_key();
        let fields: Vec<String> = updates
            .iter()
            .map(|update| update.entity_id.to_string())
            .collect();
        let entries: Vec<Option<String>> = redis::cmd("HMGET")
            .arg(&key)
            .arg(&fields)
            .query_async(&mut self.conn)
            .await?;
        anyhow::ensure!(entries.len() == updates.len(), "incomplete build progress read");
        let mut write = redis::cmd("HSET");
        write.arg(&key);
        let mut write_count = 0;
        let updated_at = current_unix_ms();
        for (update, json) in updates.iter().zip(entries) {
            let Some(json) = json else { continue };
            let mut entry: EntityActiveIntent = match serde_json::from_str(&json) {
                Ok(entry) => entry,
                Err(error) => {
                    warn!(
                        ?error,
                        entity_id = update.entity_id,
                        "invalid build progress tracking entry"
                    );
                    continue;
                }
            };
            entry.intent_kind = update.intent_kind.to_string();
            entry.blueprint_id = Some(update.target_entity_type_id.clone());
            entry.progress = Some(update.progress.clamp(0.0, 1.0));
            entry.progress_updated_at_unix_ms = Some(updated_at);
            write.arg(update.entity_id).arg(serde_json::to_string(&entry)?);
            write_count += 1;
        }
        if write_count > 0 {
            let _: usize = write.query_async(&mut self.conn).await?;
        }
        Ok(())
    }

    /// Tie restored construction progress to the inventories saved in the same world snapshot.
    pub async fn checkpoint_construction_progress(
        &mut self,
        progress_by_entity: &HashMap<u64, f32>,
    ) -> anyhow::Result<()> {
        // ponytail: checkpoint after snapshot; a failed hash update may roll back build progress, but cannot restore unpaid progress. Use one Redis transaction if exact atomicity becomes necessary.
        let key = self.active_intents_key();
        for (entity_id, progress) in progress_by_entity {
            let field = entity_id.to_string();
            let Some(json) = self.conn.hget::<_, _, Option<String>>(&key, &field).await? else {
                continue;
            };
            let mut entry: EntityActiveIntent = serde_json::from_str(&json)?;
            entry.snapshot_progress = Some(progress.clamp(0.0, 1.0));
            let json = serde_json::to_string(&entry)?;
            let _: () = self.conn.hset(&key, &field, json).await?;
        }
        Ok(())
    }

    /// Remove the active-intent entry for an entity (on FINISHED / CANCELED).
    pub async fn clear_active_intent(&mut self, entity_id: u64) -> anyhow::Result<()> {
        let key = self.active_intents_key();
        let field = entity_id.to_string();
        let _: () = redis::cmd("HDEL")
            .arg(&key)
            .arg(&field)
            .query_async(&mut self.conn)
            .await?;
        Ok(())
    }

    /// Read tracking state for a specific player (reconnect handshake).
    pub async fn read_tracking_for_player(
        &mut self,
        player_id: &str,
    ) -> anyhow::Result<PlayerTrackingState> {
        let seq_key = self.player_seq_key();
        let seq_val: Option<u64> = redis::cmd("HGET")
            .arg(&seq_key)
            .arg(player_id)
            .query_async(&mut self.conn)
            .await
            .unwrap_or(None);

        let active_key = self.active_intents_key();
        let all_fields: Vec<(String, String)> = redis::cmd("HGETALL")
            .arg(&active_key)
            .query_async(&mut self.conn)
            .await
            .unwrap_or_default();

        let mut active_intents = Vec::new();
        for (_field, json) in all_fields {
            if let Ok(entry) = serde_json::from_str::<EntityActiveIntent>(&json) {
                if entry.player_id == player_id {
                    active_intents.push(entry);
                }
            }
        }

        Ok(PlayerTrackingState {
            last_processed_client_seq: seq_val.unwrap_or(0),
            active_intents,
        })
    }

    /// Read full tracking state for all players (engine restore on startup).
    pub async fn read_all_tracking(&mut self) -> anyhow::Result<AllTrackingState> {
        let seq_key = self.player_seq_key();
        let seq_fields: Vec<(String, u64)> = redis::cmd("HGETALL")
            .arg(&seq_key)
            .query_async(&mut self.conn)
            .await
            .unwrap_or_default();

        let active_key = self.active_intents_key();
        let active_fields: Vec<(String, String)> = redis::cmd("HGETALL")
            .arg(&active_key)
            .query_async(&mut self.conn)
            .await
            .unwrap_or_default();

        let mut active_intents = Vec::new();
        for (_field, json) in active_fields {
            match serde_json::from_str::<EntityActiveIntent>(&json) {
                Ok(entry) => active_intents.push(entry),
                Err(e) => warn!(error = %e, "skipping malformed active_intent entry"),
            }
        }

        Ok(AllTrackingState {
            player_seqs: seq_fields,
            active_intents,
        })
    }

    fn content_reload_key(&self, suffix: &str) -> String {
        format!("rts:match:{}:content_reload:{suffix}", self.game_id)
    }

    /// Peek rather than destructively dequeue: a crash retries the durable operation.
    pub async fn next_content_reload(&mut self) -> anyhow::Result<Option<serde_json::Value>> {
        let raw: Option<String> = self.conn.lindex(self.content_reload_key("queue"), 0).await?;
        raw.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
    }

    pub async fn acknowledge_content_reload(&mut self) -> anyhow::Result<()> {
        let _: Option<String> = self.conn.lpop(self.content_reload_key("queue"), None).await?;
        Ok(())
    }

    pub async fn content_reload_operation(&mut self, id: &str) -> anyhow::Result<Option<serde_json::Value>> {
        let raw: Option<String> = self.conn.hget(self.content_reload_key("operations"), id).await?;
        raw.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
    }

    pub async fn interrupted_content_reload_operations(&mut self) -> anyhow::Result<Vec<serde_json::Value>> {
        let operations: HashMap<String, String> = self.conn.hgetall(self.content_reload_key("operations")).await?;
        let queue: Vec<String> = self.conn.lrange(self.content_reload_key("queue"), 0, -1).await?;
        let queued: HashSet<String> = queue.iter().filter_map(|request| {
            serde_json::from_str::<serde_json::Value>(request).ok()
                .and_then(|value| value["reload_id"].as_str().map(str::to_owned))
        }).collect();
        let mut interrupted = Vec::new();
        for (id, raw) in operations {
            let operation: serde_json::Value = serde_json::from_str(&raw)?;
            if matches!(operation["status"].as_str(), Some("validating" | "ready" | "activating"))
                || (operation["status"] == "staged" && !queued.contains(&id)) {
                interrupted.push(operation);
            }
        }
        Ok(interrupted)
    }

    pub async fn active_content_payload(&mut self) -> anyhow::Result<Option<serde_json::Value>> {
        let raw: Option<String> = self.conn.get(self.content_reload_key("active")).await?;
        raw.map(|raw| serde_json::from_str(&raw).map_err(Into::into)).transpose()
    }

    pub async fn save_content_reload_operation(&mut self, operation: &serde_json::Value, new: bool) -> anyhow::Result<()> {
        let id = operation["reload_id"].as_str().ok_or_else(|| anyhow::anyhow!("reload operation has no ID"))?;
        let mut pipe = redis::pipe();
        pipe.atomic().cmd("HSET").arg(self.content_reload_key("operations")).arg(id)
            .arg(serde_json::to_string(operation)?).ignore();
        if new {
            pipe.cmd("LPUSH").arg(self.content_reload_key("history")).arg(id).ignore()
                .cmd("LTRIM").arg(self.content_reload_key("history")).arg(0).arg(99).ignore();
        }
        let _: () = pipe.query_async(&mut self.conn).await?;
        Ok(())
    }

    /// All consumers observe one coherent accepted payload, including legacy handshake keys.
    /// The lifecycle is committed with the payload, before notification can fail.
    fn append_content_publication(&self, transaction: &mut redis::Pipeline, payload: &serde_json::Value, operation: &serde_json::Value) -> anyhow::Result<()> {
        let revision = payload["content_revision"].as_str().ok_or_else(|| anyhow::anyhow!("missing content revision"))?;
        let id = operation["reload_id"].as_str().ok_or_else(|| anyhow::anyhow!("missing reload ID"))?;
        let bytes = serde_json::to_string(payload)?;
        transaction
            .cmd("SET").arg(self.content_reload_key("active")).arg(&bytes).ignore()
            .cmd("SET").arg(self.content_reload_key(&format!("revision:{revision}"))).arg(&bytes).ignore()
            .cmd("SET").arg(self.content_version_key()).arg(revision).ignore()
            .cmd("HSET").arg(self.content_reload_key("operations")).arg(id).arg(serde_json::to_string(operation)?).ignore();
        Ok(())
    }


    pub async fn notify_content_revision(&mut self, payload: &serde_json::Value) -> anyhow::Result<()> {
        let event = serde_json::json!({"type": "content_changed", "reload_id": payload["reload_id"],
            "content_revision": payload["content_revision"], "activated_tick": payload["activated_tick"]});
        let _: String = redis::cmd("XADD").arg(self.content_reload_key("events"))
            .arg("MAXLEN").arg("~").arg(1000).arg("*").arg("payload").arg(serde_json::to_string(&event)?)
            .query_async(&mut self.conn).await?;
        Ok(())
    }

    pub async fn accepted_content_revision(&mut self, revision: &str) -> anyhow::Result<bool> {
        self.conn.exists(self.content_reload_key(&format!("revision:{revision}"))).await.map_err(Into::into)
    }

    pub async fn snapshot_content_revision(&mut self) -> anyhow::Result<Option<String>> {
        let bytes: Option<Vec<u8>> = self.conn.get(self.snapshot_key()).await?;
        bytes.map(|bytes| Snapshot::decode(bytes.as_slice()).map(|snapshot| snapshot.content_revision).map_err(Into::into)).transpose()
    }


    // ── M6: Spawn on join ───────────────────────────────────────────────────

    /// Pop the next pending player_id from the join queue (LPOP). Returns None when list is empty.
    pub async fn pop_next_pending_join(&mut self) -> anyhow::Result<Option<String>> {
        let key = self.pending_joins_key();
        let val: Option<String> = self.conn.lpop(&key, None).await?;
        Ok(val)
    }

    /// Pop one terminal-requested raider spawn count. Invalid queue values are
    /// discarded rather than reaching the simulation loop.
    pub async fn pop_next_pending_raider_spawn(&mut self) -> anyhow::Result<Option<usize>> {
        let key = self.pending_raider_spawns_key();
        let value: Option<String> = self.conn.lpop(&key, None).await?;
        match value {
            Some(value) => match value.parse::<usize>().ok().filter(|count| *count > 0) {
                Some(count) => Ok(Some(count)),
                None => {
                    warn!(value, "discarding invalid pending raider spawn request");
                    Ok(None)
                }
            },
            None => Ok(None),
        }
    }
}


/// Legacy cargo is folded into inventory once; new snapshots write zero cargo.
pub(crate) fn restore_snapshot(mut snapshot: Snapshot) -> anyhow::Result<(GameState, Vec<CollectorState>)> {
    let mut entities: std::collections::HashMap<_, _> = snapshot.entities.iter_mut()
        .map(|entity| (entity.id, entity)).collect();
    for collector in &mut snapshot.collector_states {
        anyhow::ensure!(collector.carry_amount.is_finite() && collector.carry_amount >= 0.0,
            "invalid legacy cargo on entity {}", collector.entity_id);
        if collector.carry_amount > 0.0 {
            anyhow::ensure!(!collector.resource_type.is_empty(), "legacy cargo has no resource type");
            if let Some(entity) = entities.get_mut(&collector.entity_id) {
                let amount = crate::engine::state::resource_amount(entity, &collector.resource_type)
                    + collector.carry_amount as f64;
                anyhow::ensure!(amount.is_finite(), "legacy cargo overflows inventory");
                crate::engine::state::set_resource_amount(entity, &collector.resource_type, amount);
            }
        }
        collector.carry_amount = 0.0;
        collector.carry_capacity = 0.0;
    }
    let generation = if snapshot.generation_state_json.is_empty() {
        Default::default()
    } else {
        serde_json::from_str(&snapshot.generation_state_json)?
    };
    let mut discovered_entities: crate::engine::discovery::Discoveries = if snapshot.discovered_entities_json.is_empty() {
        Default::default()
    } else {
        serde_json::from_str(&snapshot.discovered_entities_json)?
    };
    discovered_entities.restore_knowledge(snapshot.player_knowledge, snapshot.tick as u64);
    Ok((GameState {
        discovered_entities,
        generation,
        tick: snapshot.tick as u64,
        entities: snapshot.entities,
        technologies: snapshot.player_technologies.into_iter()
            .map(|player| (player.player_id, player.technology_ids.into_iter().collect())).collect(),
    }, snapshot.collector_states))
}

#[cfg(test)]
mod redis_connection_tests {
    use super::RedisClient;

    #[tokio::test]
    #[ignore = "requires disposable Redis (set TEST_REDIS_URL)"]
    async fn blocking_stream_read_outlasts_default_redis_response_timeout() -> anyhow::Result<()> {
        let url = std::env::var("TEST_REDIS_URL").expect("set TEST_REDIS_URL to disposable Redis");
        let game_id = format!("redis-timeout-test-{}", uuid::Uuid::now_v7());
        let mut client = RedisClient::connect(&url, game_id).await?;

        assert!(client.read_events_blocking("0-0", 750).await?.is_none());
        Ok(())
    }
}

#[cfg(test)]
#[allow(deprecated)]
mod inventory_restore_tests {
    use super::*;
    use crate::engine::state::{resource_amount, set_resource_amount};

    #[test]
    fn legacy_cargo_is_merged_once_without_clamping_or_losing_technologies() {
        let mut entity = pb::Entity { id: 718, ..Default::default() };
        set_resource_amount(&mut entity, "food", 48.0);
        let snapshot = Snapshot {
            tick: 42,
            entities: vec![entity],
            collector_states: vec![CollectorState {
                entity_id: 718, resource_type: "food".into(), carry_amount: 50.0,
                carry_capacity: 50.0, activity: "moving_to_dropoff".into(), ..Default::default()
            }],
            player_technologies: vec![PlayerTechnologyState {
                player_id: "andrew".into(), technology_ids: vec!["neutrino_sensors".into()],
            }],
            ..Default::default()
        };
        let decoded = Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        let (state, collectors) = restore_snapshot(decoded).unwrap();
        assert_eq!(state.tick, 42);
        assert_eq!(resource_amount(&state.entities[0], "food"), 98.0);
        assert!(state.technologies["andrew"].contains("neutrino_sensors"));
        assert_eq!(collectors[0].activity, "moving_to_dropoff");
        assert_eq!(collectors[0].carry_amount, 0.0);
        assert_eq!(collectors[0].carry_capacity, 0.0);
        let next_snapshot = Snapshot { entities: state.entities, collector_states: collectors, ..Default::default() };
        let (restored, _) = restore_snapshot(Snapshot::decode(next_snapshot.encode_to_vec().as_slice()).unwrap()).unwrap();
        assert_eq!(resource_amount(&restored.entities[0], "food"), 98.0);
    }

    #[test]
    fn procedural_start_checkpoints_preserve_reservations_and_pending_failures() {
        use crate::engine::generation::{GenerationState, PendingStart, StartReservation};
        let mut generation = GenerationState { version: 1, ..Default::default() };
        generation.starts.insert("alice".into(), StartReservation { planet_id: 42, origin: [3000.0,400.0], planet_position: [3500.0,0.0] });
        generation.pending.insert("bob".into(), PendingStart { loadout_index: 0,last_revision: Some(123),error: Some("no safe start".into()) });
        let json = serde_json::to_string(&generation).unwrap();
        let snapshot = Snapshot { generation_state_json: json.clone(), ..Default::default() };
        let (state,_) = restore_snapshot(Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap()).unwrap();
        assert_eq!(serde_json::to_string(&state.generation).unwrap(),json);
        assert_eq!(state.generation.starts["alice"].planet_id,42);
        assert_eq!(state.generation.pending["bob"].last_revision,Some(123));
        assert_eq!(restore_snapshot(Snapshot::default()).unwrap().0.generation.version,0);
        assert!(restore_snapshot(Snapshot { generation_state_json: "invalid".into(), ..Default::default() }).is_err());
    }

    #[test]
    fn discovery_checkpoint_survives_restore_and_defaults_empty_for_legacy_saves() {
        let discoveries: std::collections::BTreeMap<String, std::collections::BTreeSet<u64>> = [("alice".into(), [42, u64::MAX].into())].into();
        let snapshot = Snapshot { discovered_entities_json: serde_json::to_string(&discoveries).unwrap(), ..Default::default() };
        let (state, _) = restore_snapshot(Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap()).unwrap();
        assert_eq!(*state.discovered_entities, discoveries);
        assert!(restore_snapshot(Snapshot::default()).unwrap().0.discovered_entities.is_empty());
        assert!(restore_snapshot(Snapshot { discovered_entities_json: "invalid".into(), ..Default::default() }).is_err());
    }

    #[test]
    fn observation_checkpoint_restore_keeps_last_seen_values_not_hidden_live_state() {
        let remembered = pb::EntityObservation {
            entity_id: u64::MAX, entity_type_id: "worker".into(),
            owner_player_id: "bob".into(), pos: Some(pb::Vec2 { x: 100.0, y: 20.0 }),
            last_seen_tick: 8,
        };
        let knowledge = vec![pb::PlayerKnowledge {
            player_id: "alice".into(), observations: vec![remembered],
        }];
        let snapshot = Snapshot {
            tick: 10,
            entities: vec![pb::Entity {
                id: u64::MAX, entity_type_id: "habitat".into(),
                owner_player_id: "carol".into(), pos: Some(pb::Vec2 { x: 99_999.0, y: -50.0 }),
                ..Default::default()
            }],
            player_knowledge: knowledge.clone(),
            ..Default::default()
        };
        let (state, _) = restore_snapshot(Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap()).unwrap();
        assert_eq!(state.discovered_entities.knowledge_for_snapshot(), knowledge);
        assert!(state.discovered_entities["alice"].contains(&u64::MAX));
        let mut delta = pb::Delta::default();
        state.discovered_entities.append_changes(&mut delta);
        assert!(delta.player_knowledge_updates.is_empty());
        let saved = Snapshot {
            tick: state.tick as i64, entities: state.entities.clone(),
            discovered_entities_json: serde_json::to_string(&state.discovered_entities).unwrap(),
            player_knowledge: state.discovered_entities.knowledge_for_snapshot(),
            ..Default::default()
        };
        let (again, _) = restore_snapshot(Snapshot::decode(saved.encode_to_vec().as_slice()).unwrap()).unwrap();
        assert_eq!(again.discovered_entities.knowledge_for_snapshot(), knowledge);
        assert!(restore_snapshot(Snapshot::default()).unwrap().0
            .discovered_entities.knowledge_for_snapshot().is_empty());
    }

    #[test]
    fn invalid_legacy_cargo_rejects_restore() {
        for amount in [-1.0, f32::NAN, f32::INFINITY] {
            let snapshot = Snapshot { collector_states: vec![CollectorState {
                entity_id: 1, resource_type: "food".into(), carry_amount: amount, ..Default::default()
            }], ..Default::default() };
            assert!(restore_snapshot(snapshot).is_err());
        }
        assert!(restore_snapshot(Snapshot { collector_states: vec![CollectorState {
            carry_amount: 1.0, ..Default::default()
        }], ..Default::default() }).is_err());
    }
}

#[cfg(test)]
mod convoy_transaction_tests {
    use super::*;
    #[test]
    fn convoy_root_and_members_are_atomic_and_pure_append_writes_no_member_rows() {
        let order = pb::ConvoyOrderState { client_cmd_id:vec![2;16],intent_id:vec![1;16],player_id:"me".into(),
            route:Some(pb::NavigationRoute::move_to(pb::Vec2{x:10.0,y:0.0})), ..Default::default() };
        let metadata = IntentMetadata {entity_id:1,intent_id:vec![1;16],client_cmd_id:vec![2;16],player_id:"me".into(),
            protocol_version:24,server_tick:3,policy:pb::IntentPolicy::ReplaceActive};
        let members = vec![(1,metadata,pb::Vec2{x:10.0,y:0.0})];
        let packed = convoy_changes_pipeline("roots", "members", &[order.clone()], &[], &members).unwrap().get_packed_pipeline();
        let wire = String::from_utf8(packed).unwrap();
        assert!(wire.contains("MULTI")); assert!(wire.contains("EXEC"));
        assert_eq!(wire.matches("HSET").count(),2);
        assert!(wire.contains("move_target")); assert!(wire.contains("next_waypoint_index"));
        let packed = convoy_changes_pipeline("roots", "members", &[order], &[], &[]).unwrap().get_packed_pipeline();
        let wire = String::from_utf8(packed).unwrap();
        assert_eq!(wire.matches("HSET").count(),1); assert!(!wire.contains("move_target"));
        let packed = convoy_changes_pipeline("roots", "members", &[], &[vec![2;16]], &[]).unwrap().get_packed_pipeline();
        let wire = String::from_utf8(packed).unwrap();
        assert!(wire.contains("HDEL")); assert!(!wire.contains("HSET"));
    }
}
