import type { Entity } from "./world";
import type { CommandFeedback } from "@/features/hud/messages";

/** Emitted after the client ECS has incorporated an authoritative state update. */
export const GAMESTATE_UPDATED_EVENT = "bitwars:gamestate-updated";
export const LASER_SHOT_EVENT = "bitwars:laser-shot";
export const ENTITY_EXPLODED_EVENT = "bitwars:entity-exploded";
export const ENTITY_DETECTED_EVENT = "bitwars:entity-detected";
export const COLONIZE_COMPLETED_EVENT = "bitwars:colonize-completed";
export const COLONIZE_STATUS_EVENT = "bitwars:colonize-status";
export const BUILD_COMPLETED_EVENT = "bitwars:build-completed";
export const MINIMUM_DISTANCE_VIOLATION_EVENT = "bitwars:minimum-distance-violation";
export const BUILD_REJECTED_EVENT = "bitwars:build-rejected";
export const COLLECTION_REJECTED_EVENT = "bitwars:collection-rejected";
export const COLLECTION_ROUTING_BLOCKED_EVENT = "bitwars:collection-routing-blocked";
export const TRANSFER_ENDPOINT_LOST_EVENT = "bitwars:transfer-endpoint-lost";
export const COLLECTION_WAITING_EVENT = "bitwars:collection-waiting";
export const COLLECTION_DROPOFF_BLOCKED_EVENT = "bitwars:collection-dropoff-blocked";
export const COLLECTION_DESTINATION_CHANGED_EVENT = "bitwars:collection-destination-changed";
export const COLLECT_COMMAND_EVENT = "bitwars:collect-command";
export const CENTER_CAMERA_ON_ENTITY_EVENT = "bitwars:center-camera-on-entity";
export const ENTITY_UNDER_ATTACK_EVENT = "bitwars:entity-under-attack";
export const ENTITY_RESOURCE_STARVATION_EVENT = "bitwars:entity-resource-starvation";
export const ENTITY_RADIATION_DAMAGE_EVENT = "bitwars:entity-radiation-damage";
export const COMMAND_FEEDBACK_EVENT = "bitwars:command-feedback";

export type GameStateUpdatedDetail = { entityIds?: string[] };
export type MinimumDistanceViolationDetail = {
  collectorEntityId: string;
  blockingEntityId: string;
  requiredDistance: number;
  actualDistance: number;
};
export type BuildRejectedDetail = {
  actorEntityId: string;
  reason: number;
  blueprintId: string;
  missingTechnologyIds: string[];
  resourceShortfalls: { resourceTypeId: string; required: number; available: number }[];
};
export type CollectionRejectedDetail = {
  actorEntityId: string;
  code: string;
  resourceTypeId?: string;
  sourceEntityId?: string;
  depotEntityId?: string;
};
export type CollectionRoutingBlockedDetail = {
  entityId: number;
  reasonCode: string;
  reason: string;
  resourceTypeId?: string;
  sourceEntityId?: number;
  depotEntityId?: number;
};
export type CollectionWaitingDetail = { collectorEntityId: string };
export type CollectCommandDetail = { entityId: number; resourceTypeId?: string; nearestCompatible: boolean; depotEntityId?: number };
export type CollectionDestinationChangedDetail = { entityId: number; fromDepotId: number; toDepotId: number };

export function collectionCapacityStatus(
  resources: Entity["resources"],
  capacities: Record<string, number>,
  resourceTypeId: string,
): "available" | "full" | "unavailable" {
  const capacity = capacities[resourceTypeId] ?? 0;
  if (capacity <= 0) return "unavailable";
  const amount = resources?.find(entry => entry.resource_type === resourceTypeId)?.amount ?? 0;
  return amount >= capacity ? "full" : "available";
}

export function shouldNotifyCollectionWaiting(
  previousActivity: string | undefined,
  nextActivity: string,
  entityTypeId: string | undefined,
  ownerPlayerId: string | undefined,
  currentPlayerId: string | null,
) {
  return previousActivity !== "waiting_for_turn"
    && nextActivity === "waiting_for_turn"
    && (entityTypeId === "collector_solar" || entityTypeId === "collector_solar_v2")
    && Boolean(currentPlayerId)
    && ownerPlayerId === currentPlayerId;
}

export function dispatchGameStateUpdated(entityIds?: string[]) {
  window.dispatchEvent(
    new CustomEvent<GameStateUpdatedDetail>(GAMESTATE_UPDATED_EVENT, {
      detail: entityIds ? { entityIds } : undefined,
    }),
  );
}

/** Emitted when an authoritative removal should be presented as an entity explosion. */
export function dispatchEntityExploded(entity: Entity) {
  window.dispatchEvent(new CustomEvent<Entity>(ENTITY_EXPLODED_EVENT, { detail: entity }));
}

export function dispatchEntityUnderAttack(entity: Entity) {
  window.dispatchEvent(new CustomEvent<Entity>(ENTITY_UNDER_ATTACK_EVENT, { detail: entity }));
}

export function dispatchEntityResourceStarvation(entity: Entity) {
  window.dispatchEvent(new CustomEvent<Entity>(ENTITY_RESOURCE_STARVATION_EVENT, { detail: entity }));
}

export function dispatchEntityRadiationDamage(entity: Entity) {
  window.dispatchEvent(new CustomEvent<Entity>(ENTITY_RADIATION_DAMAGE_EVENT, { detail: entity }));
}

/** Emitted when a non-owned entity enters this client's sensor coverage. */
export function dispatchEntityDetected(entity: Entity) {
  if (!entity.pos) return;
  window.dispatchEvent(new CustomEvent<Entity>(ENTITY_DETECTED_EVENT, { detail: entity }));
}

/** Emitted when this client's build intent has completed. */
export function dispatchBuildCompleted(entity: Entity) {
  if (!entity.pos) return;
  window.dispatchEvent(new CustomEvent<Entity>(BUILD_COMPLETED_EVENT, { detail: entity }));
}

export function dispatchMinimumDistanceViolation(detail: MinimumDistanceViolationDetail) {
  window.dispatchEvent(new CustomEvent<MinimumDistanceViolationDetail>(MINIMUM_DISTANCE_VIOLATION_EVENT, { detail }));
}

export function dispatchBuildRejected(detail: BuildRejectedDetail) {
  window.dispatchEvent(new CustomEvent<BuildRejectedDetail>(BUILD_REJECTED_EVENT, { detail }));
}

export function dispatchCollectionRejected(detail: CollectionRejectedDetail) {
  window.dispatchEvent(new CustomEvent<CollectionRejectedDetail>(COLLECTION_REJECTED_EVENT, { detail }));
}

export function dispatchCollectionRoutingBlocked(detail: CollectionRoutingBlockedDetail) {
  window.dispatchEvent(new CustomEvent<CollectionRoutingBlockedDetail>(COLLECTION_ROUTING_BLOCKED_EVENT, { detail }));
}

export function dispatchCollectionWaiting(detail: CollectionWaitingDetail) {
  window.dispatchEvent(new CustomEvent<CollectionWaitingDetail>(COLLECTION_WAITING_EVENT, { detail }));
}
export function dispatchCollectionDestinationChanged(detail: CollectionDestinationChangedDetail) {
  window.dispatchEvent(new CustomEvent<CollectionDestinationChangedDetail>(COLLECTION_DESTINATION_CHANGED_EVENT, { detail }));
}

export function dispatchCommandFeedback(detail: CommandFeedback) {
  window.dispatchEvent(new CustomEvent<CommandFeedback>(COMMAND_FEEDBACK_EVENT, { detail }));
}
export function dispatchCenterCameraOnEntity(entityId: string) {
  window.dispatchEvent(new CustomEvent<string>(CENTER_CAMERA_ON_ENTITY_EVENT, { detail: entityId }));
}

export function dispatchTransferEndpointLost(carrierEntityId: string) {
  window.dispatchEvent(new CustomEvent(TRANSFER_ENDPOINT_LOST_EVENT, { detail: { carrierEntityId } }));
}

/** IDs remain decimal strings across the SSE and presentation boundaries. */
export type LaserShotDetail = {
  origin: { x: number; y: number };
  target: { x: number; y: number };
  attackerId?: string;
  targetId?: string;
};

export function laserEntityId(value: unknown): string | undefined {
  if (typeof value !== "string" || !/^[1-9][0-9]*$/.test(value)) return;
  if (value.length > 20 || BigInt(value) > 18446744073709551615n) return;
  return value;
}

/** Convert the existing laser_shot SSE payload without inferring entities from positions. */
export function dispatchLaserShot(payload: {
  type?: string; origin?: LaserShotDetail["origin"]; target?: LaserShotDetail["target"];
  attacker_id?: unknown; target_id?: unknown;
}) {
  if (payload.type !== "laser_shot" || !payload.origin || !payload.target) return;
  window.dispatchEvent(new CustomEvent<LaserShotDetail>(LASER_SHOT_EVENT, { detail: {
    origin: payload.origin, target: payload.target,
    attackerId: laserEntityId(payload.attacker_id), targetId: laserEntityId(payload.target_id),
  } }));
}

export type ColonizeStatusDetail = {
  actorEntityId: string;
  planetEntityId?: string;
  state: "running" | "cancelled" | "rejected" | "completed";
  reason?: number;
  lifecycleReason?: number;
};

export function dispatchColonizeStatus(detail: ColonizeStatusDetail) {
  window.dispatchEvent(new CustomEvent<ColonizeStatusDetail>(COLONIZE_STATUS_EVENT, { detail }));
}

/** The focus target is the surviving planet, never the consumed habitat. */
export function dispatchColonizeCompleted(planet: Entity) {
  window.dispatchEvent(new CustomEvent<Entity>(COLONIZE_COMPLETED_EVENT, { detail: planet }));
}
