// Singleton miniplex world
import { gameConnection } from "./connection";
import { World } from "miniplex";
import * as PIXI from "pixi.js";

export type ContainerRef = { pixiContainer: PIXI.Container };
export type Scale = { scale: number };

// Proto-compatible component shapes coming from the stream
export type ProtoPosition = { pos: { x: number; y: number } };
export type ProtoVelocity = { vel: { x: number; y: number } };
export type EntityId = { id: number | string };
export type EntityTypeId = { entity_type_id?: string };
export type OwnerPlayerId = { owner_player_id?: string };
export type Health = { health?: number };
export type ResourceAmountView = { resource_type: string; amount: number };
/** Client-only radiation presentation state. */
export type RadiationDamagePresentation = {
  radiation_damage_last_at?: number;
  radiation_shed_started_at?: number;
};
/** Last-known server observation, never an actionable live entity. */
export type FogMemoryView = { remembered?: { last_seen_tick: string | number } };
export const RADIATION_DAMAGE_VISUAL_LINGER_MS = 2_000;
export type UIState = { hover: boolean };
export type ActiveIntentView = {
  active_intent_kind?: "move" | "attack" | "build" | "collect" | string;
  active_intent_id?: string;
  active_intent_started_tick?: number;
  active_intent_move_target?: { x: number; y: number };
};
export type CollectorStateView = {
  collector_state?: {
    activity: string;
    route_block_code?: string;
    resource_type: string;
    effective_rate_per_second: number;
    assigned_resource_type?: string;
    assigned_nearest_compatible?: boolean;
    receiving_entity_id?: number | string | null;
    updated_tick?: number;
  };
};
export type CombatEffectStateView = {
  combat_effect_state?: {
    activity: string;
    target_id: number | string;
    attack_id: string;
    updated_tick?: number | string;
  };
};

// Entity uses proto-shaped components (pos, vel, id, entity_type_id, owner_player_id) and render extras
export type Entity = Partial<
  ProtoPosition &
  /** Last streamed position, kept separate from render-loop motion extrapolation. */
  { authoritative_pos?: { x: number; y: number } } &
  ProtoVelocity &
  EntityId &
  EntityTypeId &
  OwnerPlayerId &
  Health &
  { supply?: { depot_id: number | string; delivery_depot_id?: number | string; missing_resources: string[]; operational: boolean; waiting_for: string }; resources?: ResourceAmountView[]; resource_deposit?: { amount: number; remaining: number } | null } &
  FogMemoryView &
  RadiationDamagePresentation &
  ActiveIntentView &
  CollectorStateView &
  CombatEffectStateView &
  ContainerRef &
  Scale &
  { selectable?: true } &
  UIState
>;

class GameWorld {
  world = new World<Entity>();
  last = performance.now();
  // Render/tick should wait until the first snapshot has been applied
  ready = false;
  runId = "";
  paused = false;

  tick(now: number) {
    const dt = (now - this.last) / 1000; // seconds
    this.last = now;
    if (this.paused || !gameConnection.check(now)) return;

    // Proto-shaped movement (pos: {x,y}, vel: {x,y})
    for (const e of this.world.with("pos", "vel").without("remembered")) {
      if (e.pos && e.vel) {
        e.pos.x += e.vel.x * dt;
        e.pos.y += e.vel.y * dt;
      }
    }
  }
}

export const game = new GameWorld(); // module-singleton
