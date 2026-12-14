import { type Delta } from "@bitwars/shared/gen/delta_pb";
import { type Entity } from "@bitwars/shared/gen/entity_pb";
import type { ConvoyOrderState, NavigationRoute, EscortOrderState, SentryOrderState, MoveOrderState } from "@bitwars/shared/gen/navigation_pb";
import { type Snapshot } from "@bitwars/shared/gen/snapshot_pb";
import type { StreamEntity } from "./visibility";
import type { EntityObservation } from "@bitwars/shared/gen/player_knowledge_pb";

// Helpers to convert protobuf-es messages into compact, client-friendly JSON
export const biToNumOrStr = (v: bigint): number | string => {
  const num = Number(v);
  return Number.isSafeInteger(num) ? num : v.toString();
};

const mapUuid = (bytes: Uint8Array) => {
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return bytes.length === 16 ? `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}` : hex;
};

const mapRoute = (route: NavigationRoute | undefined) => route ? {
  waypoints: route.waypoints.map(p => ({ x: p.x, y: p.y })),
  next_waypoint_index: route.nextWaypointIndex, direction: route.direction, traversal: route.traversal,
} : null;
const mapSlots = (slots: SentryOrderState["slots"]) => slots.map(slot => ({ entity_id: biToNumOrStr(slot.entityId),
  offset: slot.offset ? { x: slot.offset.x, y: slot.offset.y } : null }));
export const mapConvoyOrderToJson = (order: ConvoyOrderState) => ({
  intent_id: mapUuid(order.intentId), client_cmd_id: mapUuid(order.clientCmdId),
  last_client_cmd_id: mapUuid(order.lastClientCmdId), player_id: order.playerId,
  started_tick: biToNumOrStr(order.startedTick), phase: order.traveling ? "traveling" : "assembling",
  traveling: order.traveling, anchor: order.anchor ? { x: order.anchor.x, y: order.anchor.y } : null,
  destination: order.destination ? { x: order.destination.x, y: order.destination.y } : null,
  route: mapRoute(order.route), slots: mapSlots(order.slots),
});

export const mapMoveOrderToJson = (order: MoveOrderState) => ({
  entity_id: biToNumOrStr(order.entityId), player_id: order.playerId,
  intent_id: mapUuid(order.intentId), client_cmd_id: mapUuid(order.clientCmdId),
  last_client_cmd_id: mapUuid(order.lastClientCmdId), started_tick: biToNumOrStr(order.startedTick),
  route: mapRoute(order.route),
});

export const mapEscortOrderToJson = (order: EscortOrderState) => ({
  intent_id: mapUuid(order.intentId), client_cmd_id: mapUuid(order.clientCmdId),
  player_id: order.playerId, started_tick: Number(order.startedTick), target_entity_id: Number(order.targetEntityId),
  slots: order.slots.map((slot) => ({ entity_id: Number(slot.entityId), offset: slot.offset ? { x: slot.offset.x, y: slot.offset.y } : null,
    slot_index: slot.slotIndex, status: slot.status })),
});

export const mapSentryOrderToJson = (order: SentryOrderState) => ({
  intent_id: mapUuid(order.intentId), client_cmd_id: mapUuid(order.clientCmdId),
  last_client_cmd_id: mapUuid(order.lastClientCmdId), player_id: order.playerId,
  started_tick: biToNumOrStr(order.startedTick), anchor: order.anchor ? { x: order.anchor.x, y: order.anchor.y } : null,
  phase: ["unknown", "assembling", "patrolling", "engaged", "regrouping"][order.phase] ?? "unknown",
  slots: mapSlots(order.slots), route: mapRoute(order.route),
});

const mapObservationToJson = (observation: EntityObservation) => {
  const pos = observation.pos;
  if (!pos || !Number.isFinite(pos.x) || !Number.isFinite(pos.y)) return [];
  return [{
    id: observation.entityId.toString(),
    entity_type_id: observation.entityTypeId,
    owner_player_id: observation.ownerPlayerId,
    pos: { x: pos.x, y: pos.y },
    last_seen_tick: biToNumOrStr(observation.lastSeenTick),
  }];
};

const mapKnowledgeUpdateToJson = (delta: Delta, playerId?: string) => {
  const knowledge = playerId ? delta.playerKnowledgeUpdates?.find((state) => state.playerId === playerId) : undefined;
  return {
    remembered_entity_updates: (knowledge?.upserts ?? []).flatMap(mapObservationToJson),
    forgotten_entity_ids: (knowledge?.removedEntityIds ?? []).map(biToNumOrStr),
  };
};

// Entity has entity_type_id (proto field 2); TS codegen may use camelCase
export const mapDeltaToJson = (d: Delta, playerId?: string) => ({
  type: "delta" as const,
  tick: biToNumOrStr(d.tick),
  removed_entity_ids: (d.removedEntityIds ?? []).map(biToNumOrStr),
  non_destructive_removed_entity_ids: (d.nonDestructiveRemovedEntityIds ?? []).map(biToNumOrStr),
  ...mapKnowledgeUpdateToJson(d, playerId),
  escort_order_updates: (d.escortOrderUpdates ?? []).map(mapEscortOrderToJson),
  escort_order_removals: (d.escortOrderRemovals ?? []).map((order) => ({ player_id: order.playerId, client_cmd_id: mapUuid(order.clientCmdId) })),
  convoy_order_updates: (d.convoyOrderUpdates ?? []).map(mapConvoyOrderToJson),
  convoy_order_removals: (d.convoyOrderRemovals ?? []).map(order => ({ player_id: order.playerId, client_cmd_id: mapUuid(order.clientCmdId) })),
  sentry_order_updates: (d.sentryOrderUpdates ?? []).map(mapSentryOrderToJson),
  sentry_order_removals: (d.sentryOrderRemovals ?? []).map((order) => ({ player_id: order.playerId, client_cmd_id: mapUuid(order.clientCmdId) })),
  move_order_updates: (d.moveOrderUpdates ?? []).map(mapMoveOrderToJson),
  move_order_removals: (d.moveOrderRemovals ?? []).map((order) => ({
    entity_id: biToNumOrStr(order.entityId), player_id: order.playerId, client_cmd_id: mapUuid(order.clientCmdId),
  })),
  updates: (d.updates ?? []).map((u): StreamEntity => {
    const uAny = u as { ownerPlayerId?: string; entityTypeId?: string; health?: number };
    return {
      id: biToNumOrStr(u.id),
      ...(uAny.entityTypeId ? { entity_type_id: uAny.entityTypeId } : {}),
      ...(u.pos ? { pos: { x: u.pos.x, y: u.pos.y } } : {}),
      ...(u.vel ? { vel: { x: u.vel.x, y: u.vel.y } } : {}),
      ...(u.force ? { force: { x: u.force.x, y: u.force.y } } : {}),
      ...(uAny.ownerPlayerId !== undefined ? { owner_player_id: uAny.ownerPlayerId } : {}),
      ...(uAny.health !== undefined ? { health: uAny.health } : {}),
      ...(u.damageType ? { damage_type: u.damageType } : {}),
      ...(u.clearResourceDeposit ? { resource_deposit: null } : u.resourceDeposit ? { resource_deposit: { amount: u.resourceDeposit.amount, remaining: u.resourceDeposit.remaining } } : {}),
      ...(u.clearSupply ? { supply: null } : u.supply ? { supply: { depot_id: biToNumOrStr(u.supply.depotId), delivery_depot_id: biToNumOrStr(u.supply.deliveryDepotId), missing_resources: u.supply.missingResources, operational: u.supply.operational, waiting_for: u.supply.waitingFor } } : {}),
      ...(u.resources ? { resources: u.resources.resources.map((r) => ({ resource_type: r.resourceType, amount: r.amount })) } : {}),
    };
  }),
  collector_state_updates: (d.collectorStateUpdates ?? []).map((state) => ({
    entity_id: biToNumOrStr(state.entityId),
    activity: state.activity,
    resource_type: state.resourceType,
    effective_rate_per_second: state.effectiveRatePerSecond,
    assigned_resource_type: state.assignedResourceType,
    assigned_nearest_compatible: state.assignedNearestCompatible,
    receiving_entity_id: state.receivingEntityId === undefined ? null : biToNumOrStr(state.receivingEntityId),
    route_block_code: state.routeBlockCode ?? "",
  })),
  combat_effect_state_updates: (d.combatEffectStateUpdates ?? []).map((state) => ({
    entity_id: biToNumOrStr(state.entityId),
    activity: state.activity,
    target_id: biToNumOrStr(state.targetId),
    attack_id: state.attackId,
    updated_tick: biToNumOrStr(state.updatedTick),
  })),
});

export const mapEntityToJson = (e: Entity) => {
  const eAny = e as { entityTypeId?: string; ownerPlayerId?: string; health?: number };
  return {
    id: biToNumOrStr(e.id),
    ...(eAny.entityTypeId ? { entity_type_id: eAny.entityTypeId } : {}),
    ...(e.pos ? { pos: { x: e.pos.x, y: e.pos.y } } : {}),
    ...(e.vel ? { vel: { x: e.vel.x, y: e.vel.y } } : {}),
    ...(e.force ? { force: { x: e.force.x, y: e.force.y } } : {}),
    ...(eAny.ownerPlayerId !== undefined ? { owner_player_id: eAny.ownerPlayerId } : {}),
    ...(eAny.health !== undefined ? { health: eAny.health } : {}),
    ...(e.resourceDeposit ? { resource_deposit: { amount: e.resourceDeposit.amount, remaining: e.resourceDeposit.remaining } } : {}),
    ...(e.supply ? { supply: { depot_id: biToNumOrStr(e.supply.depotId), delivery_depot_id: biToNumOrStr(e.supply.deliveryDepotId), missing_resources: e.supply.missingResources, operational: e.supply.operational, waiting_for: e.supply.waitingFor } } : {}),
    ...(e.resources ? { resources: e.resources.resources.map((r) => ({ resource_type: r.resourceType, amount: r.amount })) } : {}),
  };
};

export const mapSnapshotToJson = (s: Snapshot, playerId?: string) => {
  const knowledge = playerId ? s.playerKnowledge?.find((state) => state.playerId === playerId) : undefined;
  const player_ledgers = (s.playerLedgers ?? []).map((pl) => ({
    player_id: pl.playerId ?? "",
    resources: (pl.resources ?? []).map((r) => ({
      resource_type: r.resourceType ?? "",
      amount: biToNumOrStr(r.amount),
      spend_total: r.spendTotal,
      gain_total: r.gainTotal,
    })),
  }));
  return {
    type: "snapshot" as const,
    tick: biToNumOrStr(s.tick),
    content_revision: s.contentRevision,
    entities: (s.entities ?? []).map(mapEntityToJson),
    remembered_entities: (knowledge?.observations ?? []).flatMap(mapObservationToJson),
    player_ledgers,
    escort_orders: (s.escortOrders ?? []).map(mapEscortOrderToJson),
    sentry_orders: (s.sentryOrders ?? []).map(mapSentryOrderToJson),
    move_orders: (s.moveOrders ?? []).map(mapMoveOrderToJson),
    convoys: (s.convoys ?? []).map(mapConvoyOrderToJson),
    collector_states: (s.collectorStates ?? []).map((state) => ({
      entity_id: biToNumOrStr(state.entityId),
      activity: state.activity,
      resource_type: state.resourceType,
      effective_rate_per_second: state.effectiveRatePerSecond,
      assigned_resource_type: state.assignedResourceType,
      assigned_nearest_compatible: state.assignedNearestCompatible,
      receiving_entity_id: state.receivingEntityId === undefined ? null : biToNumOrStr(state.receivingEntityId),
      route_block_code: state.routeBlockCode ?? "",
    })),
    combat_effect_states: (s.combatEffectStates ?? []).map((state) => ({
      entity_id: biToNumOrStr(state.entityId),
      activity: state.activity,
      target_id: biToNumOrStr(state.targetId),
      attack_id: state.attackId,
      updated_tick: biToNumOrStr(state.updatedTick),
    })),
  };
};
