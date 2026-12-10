import { ColonizeRejectionReason, LifecycleReason, LifecycleState } from "@bitwars/shared/gen/intent_pb";
import type { Entity } from "./world";
import { dispatchColonizeCompleted, dispatchColonizeStatus, type ColonizeStatusDetail } from "./events";

type Lifecycle = {
  clientCmdId: string; state: number; reason: number; entityId?: number | string;
  playerId?: string; colonizeRejection?: { reason: number; planetEntityId?: number | string };
};
type CommandLookup = {
  getKindForClientCmd(id: string): string | null;
  getEntityIdForClientCmd(id: string): number | null;
  getColonizeTargetForClientCmd(id: string): number | undefined;
};

/** Joins live lifecycle delivery with world truth, in either arrival order. No replay or prediction. */
export class ColonizeLifecyclePresentation {
  private delivered = new Set<string>();
  private pending = new Map<string, ColonizeStatusDetail>();

  constructor(
    private publish = dispatchColonizeStatus,
    private completed = dispatchColonizeCompleted,
  ) {}

  reset() { this.delivered.clear(); this.pending.clear(); }

  receive(payload: Lifecycle, queue: CommandLookup, playerId: string | null, entities: ReadonlyMap<string, Entity>) {
    if (!playerId || payload.playerId !== playerId) return;
    if (queue.getKindForClientCmd(payload.clientCmdId) !== "colonize" && !payload.colonizeRejection) return;
    const actorId = payload.entityId || queue.getEntityIdForClientCmd(payload.clientCmdId);
    const planetId = payload.colonizeRejection?.planetEntityId || queue.getColonizeTargetForClientCmd(payload.clientCmdId);
    if (!actorId) return;
    const key = `${payload.clientCmdId}:${payload.state}`;
    if (this.delivered.has(key)) return;
    this.delivered.add(key);
    // Bound live-delivery deduplication to recent events, not the lifetime of the match.
    if (this.delivered.size > 2048) this.delivered.delete(this.delivered.values().next().value!);
    const detail: ColonizeStatusDetail = {
      actorEntityId: String(actorId), planetEntityId: planetId ? String(planetId) : undefined,
      state: payload.state === LifecycleState.FINISHED ? "completed"
        : payload.state === LifecycleState.CANCELED ? "cancelled"
        : payload.state === LifecycleState.REJECTED ? "rejected" : "running",
      reason: payload.colonizeRejection?.reason ?? (payload.reason === LifecycleReason.ENTITY_BUSY
        ? undefined : ColonizeRejectionReason.INTERRUPTED),
      lifecycleReason: payload.reason,
    };
    if (payload.state === LifecycleState.FINISHED) {
      if (detail.planetEntityId) this.pending.set(payload.clientCmdId, detail);
      this.flush(entities, playerId);
    } else if ([LifecycleState.ACCEPTED, LifecycleState.IN_PROGRESS, LifecycleState.CANCELED, LifecycleState.REJECTED].includes(payload.state)) {
      this.publish(detail);
    }
  }

  flush(entities: ReadonlyMap<string, Entity>, playerId: string | null) {
    for (const [id, detail] of this.pending) {
      const planet = entities.get(detail.planetEntityId!);
      if (entities.has(detail.actorEntityId) || !planet || planet.remembered
        || planet.entity_type_id !== "planet_blue_inhabitated" || planet.owner_player_id !== playerId) continue;
      this.pending.delete(id);
      this.publish(detail);
      this.completed(planet);
    }
  }
}
