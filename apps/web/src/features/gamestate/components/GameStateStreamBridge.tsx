"use client";

import { ColonizeLifecyclePresentation } from "../colonizeLifecycle";
import { gameConnection } from "../connection";
import React, { useEffect, useRef, useState } from "react";
import { useLogger } from "@/lib/axiom/client";
import { game, RADIATION_DAMAGE_VISUAL_LINGER_MS, type Entity } from "../world";
import { intentQueue, type ConvoyOrderPayload, type ConvoyOrderRemovalPayload, type EscortOrderPayload, type EscortOrderRemovalPayload, type MoveOrderPayload, type MoveOrderRemovalPayload, type SentryOrderPayload, type SentryOrderRemovalPayload } from "@/features/intent-queue/intentQueueManager";
import { contentManager } from "@/features/content/contentManager";
import { KINETIC_PROJECTILE_ENTITY_TYPE } from "@bitwars/content";
import { syncContentChangedEvent } from "@/features/content/contentEvents";
import { useHUD } from "@/features/hud/components/HUDContext";
import { useSession } from "@/features/users/components/identity/SessionContext";
import { dispatchLaserShot, dispatchBuildRejected, dispatchCollectionRejected, dispatchTransferEndpointLost, dispatchCenterCameraOnEntity, dispatchBuildCompleted, dispatchCollectionWaiting, dispatchEntityDetected, dispatchEntityExploded, dispatchEntityRadiationDamage, dispatchEntityResourceStarvation, dispatchEntityUnderAttack, dispatchGameStateUpdated, dispatchMinimumDistanceViolation, shouldNotifyCollectionWaiting } from "@/features/gamestate/events";
import { COLLECTION_DROPOFF_BLOCKED_EVENT } from "@/features/gamestate/events";
import { getOwnedSensorSources, isWithinSensorRange, isInactiveChannel } from "@/features/pixijs/renderer/visibilityFog";
import { buildProgressStore } from "@/features/build-state/buildProgressStore";
import { minimapMemory, type EntityObservation } from "@/features/gamestate/minimapMemory";
import { reconcileRememberedEntity } from "../entityMemory";
import { collectionRouting } from "@/features/collection-routing/collectionRouting";
import { moveRouting } from "@/features/collection-routing/moveRouting";

// Types that match the SSE payload emitted by /api/v2/gamestate/stream
type Pos = { x: number; y: number };
type CollectorStatePayload = {
  activity: string;
  route_block_code?: string;
  resource_type: string;
  effective_rate_per_second: number;
  assigned_resource_type?: string;
  assigned_nearest_compatible?: boolean;
  receiving_entity_id?: number | string | null;
  updated_tick?: number;
};
type StreamCollectorStatePayload = CollectorStatePayload & { entity_id: number | string };
type CombatEffectStatePayload = {
  entity_id: number | string;
  activity: string;
  target_id: number | string;
  attack_id: string;
  updated_tick?: number | string;
};

function collectorStateFromStream({ entity_id: _entityId, ...state }: StreamCollectorStatePayload): CollectorStatePayload {
  return state;
}

type SnapshotPayload = {
  escort_orders?: EscortOrderPayload[];
  convoys?: ConvoyOrderPayload[];
  sentry_orders?: SentryOrderPayload[];
  move_orders?: MoveOrderPayload[];
  type: "snapshot";
  tick: number | string;
  entities: Array<{
    id: number | string;
    entity_type_id?: string;
    owner_player_id?: string;
    health?: number;
    pos?: Pos;
    vel?: Pos;
    force?: Pos;
    supply?: Entity["supply"] | null;
    resources?: Array<{ resource_type: string; amount: number }>;
    resource_deposit?: { amount: number; remaining: number } | null;
  }>;
  remembered_entities?: EntityObservation[];
  collector_states?: StreamCollectorStatePayload[];
  combat_effect_states?: CombatEffectStatePayload[];
};

type DeltaPayload = {
  escort_order_updates?: EscortOrderPayload[];
  escort_order_removals?: EscortOrderRemovalPayload[];
  convoy_order_updates?: ConvoyOrderPayload[];
  convoy_order_removals?: ConvoyOrderRemovalPayload[];
  sentry_order_updates?: SentryOrderPayload[];
  sentry_order_removals?: SentryOrderRemovalPayload[];
  move_order_updates?: MoveOrderPayload[];
  move_order_removals?: MoveOrderRemovalPayload[];
  type: "delta";
  tick: number | string;
  removed_entity_ids?: Array<number | string>;
  non_destructive_removed_entity_ids?: Array<number | string>;
  hidden_entity_ids?: Array<number | string>;
  remembered_entity_updates?: EntityObservation[];
  forgotten_entity_ids?: Array<number | string>;
  updates: Array<{
    id: number | string;
    entity_type_id?: string;
    owner_player_id?: string;
    health?: number;
    damage_type?: string;
    supply?: Entity["supply"] | null;
    resources?: Array<{ resource_type: string; amount: number }>;
    resource_deposit?: { amount: number; remaining: number } | null;
    pos?: Pos;
    vel?: Pos;
    force?: Pos;
  }>;
  collector_state_updates?: StreamCollectorStatePayload[];
  combat_effect_state_updates?: CombatEffectStatePayload[];
};

type ActiveIntentOverlay = {
  intent_kind: "move" | "attack" | "build" | "collect" | string;
  intent_id?: string;
  started_tick?: number;
  move_target?: Pos;
};

const LIFECYCLE_STATE_ACCEPTED = 2;
const LIFECYCLE_STATE_IN_PROGRESS = 3;
const LIFECYCLE_STATE_FINISHED = 5;
const LIFECYCLE_STATE_CANCELED = 6;
const LIFECYCLE_STATE_REJECTED = 7;
const LIFECYCLE_REASON_MINIMUM_DISTANCE_VIOLATION = 9;
const DEBUG_LOG_GAMESTATE_ENTITIES =
  process.env.NEXT_PUBLIC_DEBUG_LOG_GAMESTATE_ENTITIES === "1";

/**
 * The stream does not identify a damage source. Classify a health decrease as
 * radiation only when the target is within a configured source's outer range.
 */
function isWithinRadiationRange(target: Entity): boolean {
  const targetPos = target.pos;
  if (!targetPos) return false;
  for (const source of game.world.with("pos", "id").without("remembered")) {
    if (String(source.id) === String(target.id) || isInactiveChannel(source.active_intent_kind)) continue;
    const sources = contentManager.getEntityType(source.entity_type_id?.trim() ?? "")?.radiation_sources ?? [];
    const dx = source.pos.x - targetPos.x;
    const dy = source.pos.y - targetPos.y;
    const distanceSq = dx * dx + dy * dy;
    if (sources.some(({ max_effective_distance = 0 }) => max_effective_distance > 0 && distanceSq <= max_effective_distance ** 2)) return true;
  }
  return false;
}

// Bridges the SSE stream to the miniplex world by handling snapshot and delta events.
// - On snapshot: clears previously-streamed entities and repopulates them
// - On delta: upserts entities by id and patches provided components
export default function GameStateStreamBridge() {
  const [worldGeneration, setWorldGeneration] = useState(0);
  const log = useLogger();
  const hud = useHUD();
  const { effectivePlayerId, actingAsId } = useSession();
  // Track entities we added so we can update/remove them precisely
  const byIdRef = useRef<Map<string, Entity>>(new Map());
  const knownEntityIdsRef = useRef<Set<string>>(new Set());
  const underAttackEntityIdsRef = useRef<Set<string>>(new Set());
  const streamIdRef = useRef<string>(`${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`);
  const firstDeltaLoggedRef = useRef<number>(0);
  const mountedAtRef = useRef<number>(Date.now());
  /** Current effective player ID, with reconnect handshake fallback. */
  const currentPlayerIdRef = useRef<string | null>(null);
  /** M8b: authoritative active intent overlays keyed by entity id. */
  const activeIntentByEntityRef = useRef<Map<string, ActiveIntentOverlay>>(new Map());
  log.info("GameStateStreamBridge:init", { streamId: streamIdRef.current });

  useEffect(() => {
    gameConnection.reset();
    currentPlayerIdRef.current = effectivePlayerId;
  }, [effectivePlayerId]);

  useEffect(() => {
    let disposed = false;
    let openGeneration = 0;
    const byId = byIdRef.current;
    const world = game.world;
    const colonization = new ColonizeLifecyclePresentation();

    // No server boot delay needed now that we gate rendering until snapshot is applied
    const streamParams = new URLSearchParams({ sid: streamIdRef.current });
    if (actingAsId) streamParams.set("as", actingAsId);
    const streamUrl = `/api/v2/gamestate/stream?${streamParams}`;
    gameConnection.begin();
    const stopCollectionRouting = collectionRouting.start(currentPlayerIdRef.current);
    const stopMoveRouting = moveRouting.start(currentPlayerIdRef.current);
    const watchdog = setInterval(() => gameConnection.check(), 250);
    const stopContentReporting = contentManager.startReporting();
    const es = new EventSource(streamUrl);
    log.info("GameStateStreamBridge:es:create", { streamId: streamIdRef.current, url: streamUrl });

    const normalizeId = (id: number | string) => String(id);

    const syncMemory = (id: string | number, hidden = false) => {
      const observation = minimapMemory.get(id);
      reconcileRememberedEntity(world, byId, id, observation,
        contentManager.getEntityType(observation?.entity_type_id ?? "")?.fog_memory, hidden);
    };

    const applyIntentOverlayToEntity = (ent: Entity, overlay: ActiveIntentOverlay | undefined) => {
      if (!overlay) {
        delete (ent as any).active_intent_kind;
        delete (ent as any).active_intent_id;
        delete (ent as any).active_intent_started_tick;
        delete (ent as any).active_intent_move_target;
        return;
      }
      (ent as any).active_intent_kind = overlay.intent_kind;
      (ent as any).active_intent_id = overlay.intent_id;
      (ent as any).active_intent_started_tick = overlay.started_tick;
      if (overlay.move_target) {
        (ent as any).active_intent_move_target = {
          x: overlay.move_target.x,
          y: overlay.move_target.y,
        };
      } else {
        delete (ent as any).active_intent_move_target;
      }
    };

    const refreshIntentOverlays = () => {
      for (const [id, ent] of byId.entries()) {
        applyIntentOverlayToEntity(ent, ent.remembered ? undefined : activeIntentByEntityRef.current.get(id));
      }
    };

    const syncRouteOverlays = (ids: Array<string | number>) => {
      for (const id of ids) {
        const key = String(id);
        const active = intentQueue.getEntityState(Number(id)).active;
        if (active?.kind === "escort" || active?.kind === "move" || active?.kind === "sentry" || active?.kind === "convoy") {
          activeIntentByEntityRef.current.set(key, { intent_kind: active.kind, intent_id: active.intentId,
            started_tick: Number(active.serverTick ?? 0), move_target: active.target });
        } else if (!active && ["escort", "move", "sentry", "convoy"].includes(activeIntentByEntityRef.current.get(key)?.intent_kind ?? "")) {
          activeIntentByEntityRef.current.delete(key);
        }
      }
    };

    const logEntitiesAndOwnership = (label: string) => {
      const myPlayerId = currentPlayerIdRef.current;
      const entities = Array.from(byId.entries()).map(([id, e]) => ({
        id,
        owner_player_id: (e as { owner_player_id?: string }).owner_player_id,
      }));
      console.log(`[GameState] ${label}`, { myPlayerId, entityCount: entities.length, entities });
    };

    const projectileType = KINETIC_PROJECTILE_ENTITY_TYPE;

    const applySnapshot = (payload: SnapshotPayload & { run_id?: string; paused?: boolean }) => {
      minimapMemory.setContext(currentPlayerIdRef.current, payload.run_id ?? game.runId);
      minimapMemory.replace(payload.remembered_entities ?? []);
      const worldChanged = !!payload.run_id && payload.run_id !== game.runId;
      if (worldChanged) {
        colonization.reset();
        if (game.runId) contentManager.beginWorld();
        buildProgressStore.resetStream();
        intentQueue.resetForWorld(payload.run_id);
        hud.actions.clearSelection();
        hud.actions.setSelectedAction(null);
        underAttackEntityIdsRef.current.clear();
        game.runId = payload.run_id!;
        knownEntityIdsRef.current.clear();
        activeIntentByEntityRef.current.clear();
        hud.actions.setHovered(null);
        hud.actions.setTooltip(null);
      }
      game.paused = !!payload.paused;
      intentQueue.applyMoveOrders(payload.move_orders ?? [], [], true);
      intentQueue.applySentryOrders(payload.sentry_orders ?? [], [], true);
      intentQueue.applyConvoyOrders(payload.convoys ?? [], [], true);
      intentQueue.applyEscortOrders(payload.escort_orders ?? [], [], true);
      syncRouteOverlays([...(payload.convoys ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id)), ...(payload.escort_orders ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id)), ...(payload.sentry_orders ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id)), ...activeIntentByEntityRef.current.keys(), ...(payload.move_orders ?? []).map((order) => order.entity_id)]);
      // Remove old streamed entities (and destroy any attached sprites)
      for (const [id, ent] of byId) {
        try {
          // @ts-ignore - sprite is optional
          ent.sprite?.destroy?.();
        } catch {}
        world.remove(ent);
        byId.delete(id);
      }
      const collectorStateByEntity = new Map(
        (payload.collector_states ?? []).map((state) => [normalizeId(state.entity_id), state]),
      );
      const combatEffectStateByEntity = new Map(
        (payload.combat_effect_states ?? []).map((state) => [normalizeId(state.entity_id), state]),
      );

      // Add new ones
      for (const s of payload.entities) {
        if (s.entity_type_id !== projectileType) knownEntityIdsRef.current.add(normalizeId(s.id));
        const collectorState = collectorStateByEntity.get(normalizeId(s.id));
        const combatEffectState = combatEffectStateByEntity.get(normalizeId(s.id));
        const ent: Entity = {
          id: s.id,
          ...(s.entity_type_id ? { entity_type_id: s.entity_type_id } : {}),
          ...(s.owner_player_id !== undefined ? { owner_player_id: s.owner_player_id } : {}),
          ...(s.health !== undefined ? { health: s.health } : {}),
          ...(s.resource_deposit !== undefined ? { resource_deposit: s.resource_deposit } : {}),
          ...(s.supply ? { supply: s.supply } : {}),
          ...(s.resources !== undefined ? { resources: s.resources } : {}),
          ...(s.pos ? { pos: { x: s.pos.x, y: s.pos.y }, authoritative_pos: s.pos } : {}),
          ...(s.vel ? { vel: { x: s.vel.x, y: s.vel.y } } : {}),
          ...(collectorState ? { collector_state: collectorStateFromStream(collectorState) } : {}),
          ...(combatEffectState ? { combat_effect_state: combatEffectState } : {}),
          // force exists but is currently unused by systems
        };
        world.add(ent);
        byId.set(normalizeId(s.id), ent);
      }
      for (const entity of minimapMemory.entries()) syncMemory(entity.id);
      refreshIntentOverlays();
      log.info("GameStateStreamBridge:snapshot:applied", { streamId: streamIdRef.current, count: payload.entities.length });
      if (typeof window !== "undefined") {
        window.dispatchEvent(new CustomEvent("bitwars:snapshot-applied"));
        colonization.flush(byId, currentPlayerIdRef.current);
        dispatchGameStateUpdated(Array.from(byId.keys()));
      }
      // Signal that the world is ready for ticking/rendering
      if (!game.ready) {
        game.ready = true;
        log.info("GameStateStreamBridge:world:ready", { streamId: streamIdRef.current });
      }
      if (worldChanged) {
        const owned = payload.entities.find(entity => entity.owner_player_id === effectivePlayerId);
        if (owned) dispatchCenterCameraOnEntity(normalizeId(owned.id));
      }
      if (DEBUG_LOG_GAMESTATE_ENTITIES) logEntitiesAndOwnership("after snapshot");
    };

    const applyDelta = (payload: DeltaPayload) => {
      for (const observation of payload.remembered_entity_updates ?? []) minimapMemory.upsert(observation);
      for (const id of payload.forgotten_entity_ids ?? []) {
        minimapMemory.forget(id);
        syncMemory(id);
      }
      for (const id of payload.removed_entity_ids ?? []) minimapMemory.forget(id);
      if (payload.escort_order_updates?.length || payload.escort_order_removals?.length) {
        intentQueue.applyEscortOrders(payload.escort_order_updates ?? [], payload.escort_order_removals ?? []);
        syncRouteOverlays([...activeIntentByEntityRef.current.keys(),
          ...(payload.escort_order_updates ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id))]);
        dispatchGameStateUpdated();
      }
      if (payload.sentry_order_updates?.length || payload.sentry_order_removals?.length) {
        intentQueue.applySentryOrders(payload.sentry_order_updates ?? [], payload.sentry_order_removals ?? []);
        syncRouteOverlays([...activeIntentByEntityRef.current.keys(),
          ...(payload.sentry_order_updates ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id))]);
        dispatchGameStateUpdated();
      }
      if (payload.convoy_order_updates?.length || payload.convoy_order_removals?.length) {
        intentQueue.applyConvoyOrders(payload.convoy_order_updates ?? [], payload.convoy_order_removals ?? []);
        syncRouteOverlays([...activeIntentByEntityRef.current.keys(),
          ...(payload.convoy_order_updates ?? []).flatMap((order) => order.slots.map((slot) => slot.entity_id))]);
        dispatchGameStateUpdated();
      }
      if (payload.move_order_updates?.length || payload.move_order_removals?.length) {
        intentQueue.applyMoveOrders(payload.move_order_updates ?? [], payload.move_order_removals ?? []);
        syncRouteOverlays([...(payload.move_order_updates ?? []).map((order) => order.entity_id),
          ...(payload.move_order_removals ?? []).map((order) => order.entity_id)]);
      }
      let existingEntities = 0;
      let newEntities = 0;
      const newlyKnown: Entity[] = [];
      // Fog-of-war loss only removes local presentation; it is not a death.
      for (const id of payload.hidden_entity_ids ?? []) {
        syncMemory(id, true);
        activeIntentByEntityRef.current.delete(normalizeId(id));
        if (!byId.has(normalizeId(id))) {
          hud.actions.setHovered(null);
          hud.actions.setTooltip(null);
        }
      }
      // Consumption is server-marked for all viewers, independently of private
      // intent history or lifecycle delivery order. Unmarked deaths still explode.
      const nonDestructiveRemovals = payload.non_destructive_removed_entity_ids?.length
        ? new Set(payload.non_destructive_removed_entity_ids.map(normalizeId)) : undefined;
      for (const id of payload.removed_entity_ids ?? []) {
        const key = normalizeId(id);
        const existing = byId.get(key);
        if (!existing) continue;
        if (existing.entity_type_id !== projectileType && !nonDestructiveRemovals?.has(key)) dispatchEntityExploded(existing);
        try {
          // @ts-ignore - sprite is optional
          existing.sprite?.destroy?.();
        } catch {}
        world.remove(existing);
        byId.delete(key);
        activeIntentByEntityRef.current.delete(key);
      }
      for (const u of payload.updates) {
        const key = normalizeId(u.id);
        const existing = byId.get(key);
        const isProjectile = (u.entity_type_id ?? existing?.entity_type_id) === projectileType;
        const firstSeen = !isProjectile && !knownEntityIdsRef.current.has(key);
        if (existing) {
          const reacquired = existing.remembered !== undefined;
          if (reacquired) world.removeComponent(existing, "remembered");
          if (u.entity_type_id !== undefined) existing.entity_type_id = u.entity_type_id;
          if (u.pos) {
            existing.authoritative_pos = u.pos;
            if (!existing.pos) existing.pos = { x: u.pos.x, y: u.pos.y };
            else { existing.pos.x = u.pos.x; existing.pos.y = u.pos.y; }
          }
          if (u.vel) {
            if (!existing.vel) existing.vel = { x: u.vel.x, y: u.vel.y };
            else { existing.vel.x = u.vel.x; existing.vel.y = u.vel.y; }
          }
          if (u.owner_player_id !== undefined) existing.owner_player_id = u.owner_player_id;
          if (u.supply === null) world.removeComponent(existing, "supply");
          else if (u.supply !== undefined) existing.supply = u.supply;
          if (u.resources !== undefined) existing.resources = u.resources;
          if (u.resource_deposit !== undefined) existing.resource_deposit = u.resource_deposit;
          if (u.health !== undefined) {
            const playerId = currentPlayerIdRef.current;
            if (existing.health !== undefined && u.health < existing.health
              && existing.owner_player_id === playerId && playerId) {
              if (u.damage_type === "resource_starvation") {
                dispatchEntityResourceStarvation({ ...existing, health: u.health });
              } else if (u.damage_type === "radiation") {
                dispatchEntityRadiationDamage({ ...existing, health: u.health });
              } else if (!underAttackEntityIdsRef.current.has(key)) {
                underAttackEntityIdsRef.current.add(key);
                dispatchEntityUnderAttack(existing);
              }
            }
            // Health decreases arrive every engine tick. Refresh liveness, but
            // only start a new particle timeline after the prior plume expires.
            if (existing.health !== undefined && u.health < existing.health && isWithinRadiationRange(existing)) {
              const nowMs = performance.now();
              if (existing.radiation_damage_last_at === undefined || nowMs - existing.radiation_damage_last_at >= RADIATION_DAMAGE_VISUAL_LINGER_MS) {
                existing.radiation_shed_started_at = nowMs;
              }
              existing.radiation_damage_last_at = nowMs;
            }
            existing.health = u.health;
          }
          applyIntentOverlayToEntity(existing, activeIntentByEntityRef.current.get(key));
          if (firstSeen) newlyKnown.push(existing);
          existingEntities++;
          // force currently ignored; add when systems need it
        } else {
          // Upsert: create a new entity if it doesn't exist yet
          const ent: Entity = {
            id: u.id,
            ...(u.entity_type_id ? { entity_type_id: u.entity_type_id } : {}),
            ...(u.owner_player_id !== undefined ? { owner_player_id: u.owner_player_id } : {}),
            ...(u.health !== undefined ? { health: u.health } : {}),
            ...(u.resource_deposit !== undefined ? { resource_deposit: u.resource_deposit } : {}),
            ...(u.supply ? { supply: u.supply } : {}),
            ...(u.resources !== undefined ? { resources: u.resources } : {}),
            ...(u.pos ? { pos: { x: u.pos.x, y: u.pos.y }, authoritative_pos: u.pos } : {}),
            ...(u.vel ? { vel: { x: u.vel.x, y: u.vel.y } } : {}),
          };
          newEntities++;
          world.add(ent);
          byId.set(key, ent);
          applyIntentOverlayToEntity(ent, activeIntentByEntityRef.current.get(key));
          if (firstSeen) newlyKnown.push(ent);
        }
        if (!isProjectile) knownEntityIdsRef.current.add(key);
      }
      for (const observation of payload.remembered_entity_updates ?? []) syncMemory(observation.id);
      for (const state of payload.collector_state_updates ?? []) {
        const existing = byId.get(normalizeId(state.entity_id));
        if (existing && !existing.remembered) {
          if (state.activity === "waiting_for_dropoff"
            && existing.collector_state?.activity !== "waiting_for_dropoff"
            && existing.owner_player_id === currentPlayerIdRef.current) {
            window.dispatchEvent(new CustomEvent(COLLECTION_DROPOFF_BLOCKED_EVENT, {
              detail: { collectorEntityId: normalizeId(state.entity_id) },
            }));
          }
          if (shouldNotifyCollectionWaiting(
            existing.collector_state?.activity,
            state.activity,
            existing.entity_type_id,
            existing.owner_player_id,
            currentPlayerIdRef.current,
          )) {
            dispatchCollectionWaiting({ collectorEntityId: normalizeId(state.entity_id) });
          }
          existing.collector_state = collectorStateFromStream(state);
        }
      }
      for (const state of payload.combat_effect_state_updates ?? []) {
        const existing = byId.get(normalizeId(state.entity_id));
        if (existing && !existing.remembered) existing.combat_effect_state = state;
      }
      const playerId = currentPlayerIdRef.current;
      if (playerId && newlyKnown.length > 0) {
        const sensorSources = getOwnedSensorSources(
          game.world.with("pos", "entity_type_id").without("remembered"),
          playerId,
          (typeId) => contentManager.getEntityType(typeId)?.sensor?.range,
        );
        for (const entity of newlyKnown) {
          if (entity.owner_player_id !== playerId && entity.pos && isWithinSensorRange(entity.pos, sensorSources)) {
            dispatchEntityDetected(entity);
          }
        }
      }
      refreshIntentOverlays();
      log.debug("GameStateStreamBridge:delta:applied", { streamId: streamIdRef.current, existingEntities, newEntities });
      if (DEBUG_LOG_GAMESTATE_ENTITIES && payload.updates.length > 0) {
        logEntitiesAndOwnership("after delta");
      }
      if (typeof window !== "undefined") {
        colonization.flush(byId, currentPlayerIdRef.current);
        dispatchGameStateUpdated([
          ...(payload.move_order_updates ?? []).map((order) => normalizeId(order.entity_id)),
          ...(payload.move_order_removals ?? []).map((order) => normalizeId(order.entity_id)),
          ...(payload.removed_entity_ids ?? []).map(normalizeId),
          ...(payload.hidden_entity_ids ?? []).map(normalizeId),
          ...(payload.forgotten_entity_ids ?? []).map(normalizeId),
          ...(payload.remembered_entity_updates ?? []).map((observation) => normalizeId(observation.id)),
          ...payload.updates.map((update) => normalizeId(update.id)),
          ...(payload.collector_state_updates ?? []).map((state) => normalizeId(state.entity_id)),
          ...(payload.combat_effect_state_updates ?? []).map((state) => normalizeId(state.entity_id)),
        ]);
      }
    };

    const onSnapshot = (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as SnapshotPayload;
        if (payload && payload.type === "snapshot") {
          log.info("GameStateStreamBridge:snapshot", { streamId: streamIdRef.current, tick: payload.tick, count: payload.entities.length });
          applySnapshot(payload);
          gameConnection.receivedSnapshot();
        }
      } catch (err) {
        console.error("[GameStateStreamBridge] snapshot parse error", err);
        log.error("GameStateStreamBridge:snapshot:parse-error", { streamId: streamIdRef.current, error: (err as any)?.message || String(err) });
      }
    };
    const onDelta = (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as DeltaPayload;
        if (payload && payload.type === "delta") {
          applyDelta(payload);
        }
      } catch (err) {
        console.error("[GameStateStreamBridge] delta parse error", err);
        log.error("GameStateStreamBridge:delta:parse-error", { streamId: streamIdRef.current, error: (err as any)?.message || String(err) });
      }
    };
    const onLaserShot = (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data) as {
          type?: string;
          origin?: Pos;
          target?: Pos;
          attacker_id?: string;
          target_id?: string;
        };
        dispatchLaserShot(payload);
      } catch (err) {
        console.error("[GameStateStreamBridge] laser-shot parse error", err);
      }
    };
    const onBuildProgress = (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data);
        if (payload?.type === "build-progress" && (!game.runId || payload.run_id === game.runId)) {
          buildProgressStore.applyStreamBatch(payload, new TextEncoder().encode(e.data).length);
        }
      } catch (err) {
        log.warn("GameStateStreamBridge:build-progress:parse-error", { error: String(err) });
      }
    };

    // M1: Listen for lifecycle events to drive intent queue draining.
    const onLifecycle = (e: MessageEvent) => {
      try {
        const payload = JSON.parse(e.data);
        if (payload && payload.type === "lifecycle") {
          const clientCmdId = payload.clientCmdId ?? "";
          const state =
            typeof payload.state === "number" ? payload.state : Number(payload.state);
          const serverTick =
            typeof payload.serverTick === "number"
              ? payload.serverTick
              : Number(payload.serverTick ?? 0);
          const intentId = payload.intentId ?? "";
          const entityIdFromCmd = Number(payload.entityId) || intentQueue.getEntityIdForClientCmd(clientCmdId);
          const reason = typeof payload.reason === "number" ? payload.reason : Number(payload.reason);
          if (entityIdFromCmd != null && state === LIFECYCLE_STATE_CANCELED && reason === 10) {
            dispatchTransferEndpointLost(String(entityIdFromCmd));
          }
          const minimumDistanceViolation = payload.minimumDistanceViolation;
          if (
            entityIdFromCmd != null
            && (state === LIFECYCLE_STATE_CANCELED || state === LIFECYCLE_STATE_REJECTED)
            && reason === LIFECYCLE_REASON_MINIMUM_DISTANCE_VIOLATION
            && minimumDistanceViolation
          ) {
            dispatchMinimumDistanceViolation({
              collectorEntityId: String(entityIdFromCmd),
              blockingEntityId: String(minimumDistanceViolation.blockingEntityId),
              requiredDistance: Number(minimumDistanceViolation.requiredDistance),
              actualDistance: Number(minimumDistanceViolation.actualDistance),
            });
          }
          const buildRejection = payload.buildRejection;
          if (state === LIFECYCLE_STATE_REJECTED && reason !== LIFECYCLE_REASON_MINIMUM_DISTANCE_VIOLATION && buildRejection && entityIdFromCmd != null) {
            dispatchBuildRejected({
              actorEntityId: String(entityIdFromCmd),
              reason,
              blueprintId: buildRejection.blueprintId,
              missingTechnologyIds: buildRejection.missingTechnologyIds ?? [],
              resourceShortfalls: buildRejection.resourceShortfalls ?? [],
            });
          }
          const collectionRejection = payload.collectionRejection;
          if (state === LIFECYCLE_STATE_REJECTED && collectionRejection && entityIdFromCmd != null) {
            dispatchCollectionRejected({
              actorEntityId: String(entityIdFromCmd),
              code: String(collectionRejection.code),
              resourceTypeId: collectionRejection.resourceTypeId || undefined,
              sourceEntityId: collectionRejection.sourceEntityId !== "0" ? collectionRejection.sourceEntityId : undefined,
              depotEntityId: collectionRejection.depotEntityId !== "0" ? collectionRejection.depotEntityId : undefined,
            });
          }
          colonization.receive({ ...payload, state, reason }, intentQueue, currentPlayerIdRef.current, byId);
          const isCompletedConstruction =
            state === LIFECYCLE_STATE_FINISHED &&
            ["build", "upgrade"].includes(intentQueue.getKindForClientCmd(clientCmdId) ?? "");

          intentQueue.onLifecycleEvent({
            entityId: Number(payload.entityId) || undefined,
            routeEdit: payload.routeEdit === true,
            clientCmdId,
            intentId,
            playerId: payload.playerId ?? "",
            serverTick: payload.serverTick ?? "0",
            state,
            reason,
          });

          if (payload.routeEdit === true) return;
          const localActive = entityIdFromCmd == null ? null : intentQueue.getEntityState(entityIdFromCmd).active;
          if (isCompletedConstruction && entityIdFromCmd != null) {
            const entity = byId.get(String(entityIdFromCmd));
            if (entity) dispatchBuildCompleted(entity);
          }
          if (localActive && localActive.clientCmdId !== clientCmdId) return;
          const entityKey =
            entityIdFromCmd != null ? String(entityIdFromCmd) : null;

          if (entityKey) {
            if (
              state === LIFECYCLE_STATE_ACCEPTED ||
              state === LIFECYCLE_STATE_IN_PROGRESS
            ) {
              const existing = activeIntentByEntityRef.current.get(entityKey);
              const kindFromCmd = intentQueue.getKindForClientCmd(clientCmdId);
              const kind = kindFromCmd ?? existing?.intent_kind ?? "move";
              const moveTarget =
                (kind === "move" || kind === "convoy" || kind === "sentry")
                  ? (() => {
                      if (entityIdFromCmd != null) {
                        const st = intentQueue.getEntityState(entityIdFromCmd);
                        const active = st.active;
                        if (active && active.clientCmdId === clientCmdId) return active.target;
                      }
                      return (
                        byId.get(entityKey)?.active_intent_move_target ??
                        existing?.move_target
                      );
                    })()
                  : undefined;
              activeIntentByEntityRef.current.set(entityKey, {
                intent_kind: kind,
                intent_id: intentId || existing?.intent_id,
                started_tick:
                  Number.isFinite(serverTick) && serverTick > 0
                    ? serverTick
                    : existing?.started_tick,
                move_target: moveTarget,
              });
            } else if (
              state === LIFECYCLE_STATE_FINISHED ||
              state === LIFECYCLE_STATE_CANCELED ||
              state === LIFECYCLE_STATE_REJECTED
            ) {
              activeIntentByEntityRef.current.delete(entityKey);
            }
            refreshIntentOverlays();
            dispatchGameStateUpdated([entityKey]);
          }
        }
      } catch (err) {
        console.error("[GameStateStreamBridge] lifecycle parse error", err);
      }
    };

    // Track whether we've connected before (to distinguish initial vs reconnect)
    let hasConnectedBefore = false;

    let lastHealthAt = -Infinity;
    let reconciliationRetry: ReturnType<typeof setTimeout> | undefined;
    const retryBootstrap = () => {
      clearTimeout(reconciliationRetry);
      reconciliationRetry = setTimeout(() => {
        if (es.readyState !== EventSource.OPEN) return;
        es.close();
        setWorldGeneration(generation => generation + 1);
      }, 1000);
    };
    const onOpen = () => {
      const generation = ++openGeneration;
      const contentGeneration = contentManager.getSyncGeneration();
      lastHealthAt = -Infinity;
      gameConnection.begin();
      gameConnection.opened();
      buildProgressStore.streamConnected();
      const msSinceMount = Date.now() - mountedAtRef.current;
      log.info("GameStateStreamBridge:es:open", { streamId: streamIdRef.current, msSinceMount, isReconnect: hasConnectedBefore });
      if (typeof window !== "undefined") {
        window.dispatchEvent(new CustomEvent("bitwars:stream-open"));
      }

      // M2: On every open (initial + reconnect), reconcile the intent queue
      // with the server's tracking state so we don't duplicate or skip intents.
      intentQueue.reconcileWithServer().then(async (handshake) => {
        if (disposed || generation !== openGeneration) return;
        if (handshake && es.readyState !== EventSource.CLOSED) {
          if (!effectivePlayerId && handshake.player_id) currentPlayerIdRef.current = handshake.player_id;
          collectionRouting.adopt(handshake.active_intents, currentPlayerIdRef.current ?? undefined, handshake.run_id);
          log.info("GameStateStreamBridge:reconnect:ok", {
            streamId: streamIdRef.current,
            serverTick: handshake.server_tick,
            protocolVersion: handshake.protocol_version,
            contentVersion: handshake.content_version ?? "",
            lastSeq: handshake.last_processed_client_seq,
            activeIntents: handshake.active_intents.length,
            isReconnect: hasConnectedBefore,
          });

          // M8b: hydrate active intent overlays from server-tracked reconnect data.
          const nextIntentMap = new Map<string, ActiveIntentOverlay>();
          for (const ai of handshake.active_intents ?? []) {
            const entityKey = String(ai.entity_id);
            nextIntentMap.set(entityKey, {
              intent_kind: (ai.intent_kind ?? "").toLowerCase() || "move",
              intent_id: ai.intent_id,
              started_tick: Number(ai.started_tick ?? 0),
              move_target:
                ai.move_target &&
                Number.isFinite(Number(ai.move_target.x)) &&
                Number.isFinite(Number(ai.move_target.y))
                  ? { x: Number(ai.move_target.x), y: Number(ai.move_target.y) }
                  : undefined,
            });
          }
          activeIntentByEntityRef.current = nextIntentMap;
          refreshIntentOverlays();
          dispatchGameStateUpdated(Array.from(byId.keys()));

          // A delayed handshake must not overwrite a newer named content event.
          const serverContentVersion = handshake.content_version ?? "";
          if (serverContentVersion && contentGeneration === contentManager.getSyncGeneration()) {
            const ok = await contentManager.validateAndSync(serverContentVersion);
            if (ok) {
              log.info("GameStateStreamBridge:content:synced", {
                streamId: streamIdRef.current,
                contentVersion: contentManager.getContentVersion(),
              });
            } else {
              log.warn("GameStateStreamBridge:content:sync-failed", { streamId: streamIdRef.current });
            }
          }
          if (!disposed && generation === openGeneration && es.readyState === EventSource.OPEN) gameConnection.reconciledIntents();
        } else {
          retryBootstrap();
          log.warn("GameStateStreamBridge:reconnect:failed", { streamId: streamIdRef.current, isReconnect: hasConnectedBefore });
        }
      }).catch((err) => {
        if (disposed || generation !== openGeneration) return;
        retryBootstrap();
        log.warn("GameStateStreamBridge:reconnect:error", { streamId: streamIdRef.current, error: (err as any)?.message || String(err) });
      });

      hasConnectedBefore = true;
    };
    const onError = (evt: Event) => {
      ++openGeneration;
      gameConnection.disconnect();
      buildProgressStore.streamDisconnected();
      // EventSource suppresses details; log readyState to detect disconnects.
      // @ts-ignore
      const rs: number | undefined = es?.readyState;
      log.warn("GameStateStreamBridge:es:error", { streamId: streamIdRef.current, readyState: rs });
    };

    const onWorldReset = (event: MessageEvent) => {
      const payload = JSON.parse(event.data);
      if (payload.run_id === game.runId) return;
      es.close();
      minimapMemory.clear();
      contentManager.beginWorld();
      buildProgressStore.resetStream();
      intentQueue.resetForWorld(payload.run_id);
      hud.actions.clearSelection();
      hud.actions.setSelectedAction(null);
      game.ready = false;
      setWorldGeneration(generation => generation + 1);
    };
    const onRuntime = (event: MessageEvent) => {
      const payload = JSON.parse(event.data);
      if (payload.run_id && payload.run_id !== game.runId) { onWorldReset(event); return; }
      game.paused = !!payload.paused;
    };
    const onHealth = (event: MessageEvent) => {
      try {
        const payload = JSON.parse(event.data);
        const healthy = payload.healthy === true && payload.run_id === game.runId;
        // A silent stall may recover without EventSource reopening. Bootstrap
        // again rather than treating the pre-stall snapshot as current.
        if (healthy && Number.isFinite(lastHealthAt) && performance.now() - lastHealthAt >= 2500) {
          es.close();
          setWorldGeneration(generation => generation + 1);
          return;
        }
        lastHealthAt = healthy ? performance.now() : -Infinity;
        gameConnection.health(healthy);
      } catch { gameConnection.health(false); }
    };
    const onContentChanged = (event: MessageEvent) => {
      void syncContentChangedEvent(event.data);
    };
    es.addEventListener("content_changed", onContentChanged as EventListener);
    es.addEventListener("health", onHealth as EventListener);
    es.addEventListener("world-reset", onWorldReset as EventListener);
    es.addEventListener("runtime", onRuntime as EventListener);
    es.addEventListener("snapshot", onSnapshot as EventListener);
    es.addEventListener("delta", onDelta as EventListener);
    es.addEventListener("laser-shot", onLaserShot as EventListener);
    es.addEventListener("build-progress", onBuildProgress as EventListener);
    es.addEventListener("lifecycle", onLifecycle as EventListener);
    es.addEventListener("open", onOpen as EventListener);
    es.addEventListener("error", onError as EventListener);

    return () => {
      disposed = true;
      ++openGeneration;
      stopCollectionRouting();
      stopMoveRouting();
      stopContentReporting();
      clearInterval(watchdog);
      clearTimeout(reconciliationRetry);
      gameConnection.disconnect();
      es.removeEventListener("health", onHealth as EventListener);
      es.removeEventListener("content_changed", onContentChanged as EventListener);
      log.info("GameStateStreamBridge:cleanup", { streamId: streamIdRef.current });
      es.removeEventListener("snapshot", onSnapshot as EventListener);
      es.removeEventListener("delta", onDelta as EventListener);
      es.removeEventListener("laser-shot", onLaserShot as EventListener);
      es.removeEventListener("build-progress", onBuildProgress as EventListener);
      es.removeEventListener("lifecycle", onLifecycle as EventListener);
      es.removeEventListener("open", onOpen as EventListener);
      es.removeEventListener("error", onError as EventListener);
      es.removeEventListener("world-reset", onWorldReset as EventListener);
      es.removeEventListener("runtime", onRuntime as EventListener);
      es.close();

      // Clean up streamed entities we created (and destroy sprites)
      for (const [, ent] of byId) {
        try {
          // @ts-ignore - sprite is optional
          ent.sprite?.destroy?.();
        } catch {}
        world.remove(ent);
      }
      byId.clear();
      minimapMemory.clear();
      knownEntityIdsRef.current.clear();
      activeIntentByEntityRef.current.clear();
      // Reset readiness so a subsequent mount waits for the next snapshot
      if (game.ready) {
        game.ready = false;
        log.info("GameStateStreamBridge:world:not-ready", { streamId: streamIdRef.current });
      }
    };
  }, [actingAsId, effectivePlayerId, worldGeneration]);

  // This component does not render anything; it just wires data into the ECS.
  return null;
}
