import { ColonizeRejectionReason as Reason } from "@bitwars/shared/gen/intent_pb";
import type { Entity } from "@/features/gamestate/world";
import type { EntityTypeDef } from "@/features/content/contentManager";

/** Presentation-only preflight from player-visible server state. Acceptance is always the engine's. */
export function colonizeBlocker(
  actor: Entity | undefined, target: Entity | undefined,
  definition: EntityTypeDef | undefined, playerId: string | null | undefined,
): Reason | null {
  if (!actor || actor.remembered) return Reason.ACTOR_MISSING;
  if (!playerId || actor.owner_player_id !== playerId) return Reason.ACTOR_NOT_OWNED;
  if (!(Number(actor.health) > 0)) return Reason.ACTOR_DEAD;
  const option = definition?.colonizes;
  if (!option) return Reason.ACTOR_UNSUPPORTED;
  if (!target || target.remembered) return Reason.TARGET_MISSING;
  if (target.entity_type_id !== option.entity_type_id) return Reason.TARGET_WRONG_TYPE;
  if (target.owner_player_id !== "universe" && target.owner_player_id !== "neutral") return Reason.TARGET_NOT_NEUTRAL;
  if (!(Number(target.health) > 0)) return Reason.TARGET_DEAD;
  if (!(Number(target.resource_deposit?.amount) > 0) || !(Number(target.resource_deposit?.remaining) > 0)) return Reason.TARGET_NO_DEPOSIT;
  const actorPos = actor.authoritative_pos ?? actor.pos;
  const targetPos = target.authoritative_pos ?? target.pos;
  if (!actorPos || !targetPos || !(option.range > 0)
    || ![actorPos.x, actorPos.y, targetPos.x, targetPos.y, option.range].every(Number.isFinite)
    || Math.hypot(actorPos.x - targetPos.x, actorPos.y - targetPos.y) > option.range) return Reason.OUT_OF_RANGE;
  return null;
}

export function colonizeReasonText(reason: Reason | number): string {
  switch (reason) {
    case Reason.ACTOR_MISSING: return "The habitat is no longer available.";
    case Reason.ACTOR_NOT_OWNED: return "You do not own this habitat.";
    case Reason.ACTOR_DEAD: return "The habitat is dead.";
    case Reason.ACTOR_UNSUPPORTED: return "This entity cannot colonize planets.";
    case Reason.TARGET_MISSING: return "The target is no longer visible or available.";
    case Reason.TARGET_WRONG_TYPE: return "Target is not a blue planet.";
    case Reason.TARGET_NOT_NEUTRAL: return "Target is already owned; choose a neutral blue planet.";
    case Reason.TARGET_DEAD: return "Target planet is dead.";
    case Reason.TARGET_NO_DEPOSIT: return "Target has no remaining food deposit.";
    case Reason.OUT_OF_RANGE: return "Target is out of range. Move the habitat closer.";
    case Reason.CONTENT_CHANGED: return "The colonization option changed. Select a new target.";
    case Reason.INTERRUPTED: return "Colonization was interrupted.";
    default: return "The server could not colonize this target.";
  }
}

export function hasColonizeTarget(actor: Entity | undefined, entities: Entity[], definition: EntityTypeDef | undefined, playerId: string | null | undefined) {
  return entities.some(target => colonizeBlocker(actor, target, definition, playerId) === null);
}

export function planetColonizableHint(planet: Entity, entities: Entity[], getDefinition: (id: string) => EntityTypeDef | undefined, playerId: string | null | undefined) {
  if (planet.entity_type_id !== "planet_blue" || planet.remembered) return false;
  return entities.some(actor => colonizeBlocker(actor, planet, getDefinition(actor.entity_type_id ?? ""), playerId) === null);
}
