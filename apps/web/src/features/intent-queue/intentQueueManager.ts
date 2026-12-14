/** Server-owned route display, pending command previews, and ordered submissions. */
import { v7 as uuidv7 } from "uuid";
import { dispatchCommandFeedback, COLLECT_COMMAND_EVENT, type CollectCommandDetail } from "@/features/gamestate/events";
import type { Assignment, TravelPlan } from "@/features/collection-routing/planner";
import { WAYPOINT_MIGRATION_MESSAGE } from "@/features/hud/messages";

export type CollectionRouter = {
  request(entityId: number, assignment: Assignment, send: (travelPlan?: TravelPlan) => void): void;
  cancel(entityId: number): void;
  reassign(entityId: number, targetId: number): void;
  cargoChanged(entityId: number): void;
  reset(): void;
};
export type MoveRouter = {
  request(entityId: number, target: { x: number; y: number }, modifiers: { shift: boolean; ctrl: boolean },
    send: (via: Array<{ x: number; y: number }>) => void): void;
  cancel(entityId: number): void;
  reset(): void;
};

// ── Types ──────────────────────────────────────────────────────────────────

export type IntentPolicyName = "REPLACE_ACTIVE" | "APPEND" | "CLEAR_THEN_APPEND";

export type PendingMoveCommand = {
  clientCmdId: string;
  entityId: number;
  target: { x: number; y: number };
  via?: Array<{ x: number; y: number }>;
  policy: IntentPolicyName;
  createdAt: number;
  finished?: boolean;
};

export type MoveRouteSummary = {
  waypoints: Array<{ x: number; y: number }>;
  next_waypoint_index: number;
  last_client_cmd_id?: string;
  direction?: number;
};
export type MoveOrderPayload = {
  entity_id: number | string;
  player_id: string;
  intent_id: string;
  client_cmd_id: string;
  last_client_cmd_id?: string;
  started_tick: number | string;
  route: MoveRouteSummary | null;
};
export type MoveOrderRemovalPayload = {
  entity_id: number | string;
  player_id: string;
  client_cmd_id: string;
};

export type SentryOrderPayload = {
  intent_id: string; client_cmd_id: string; last_client_cmd_id: string;
  player_id: string; started_tick: number | string; phase: string;
  anchor: { x: number; y: number } | null;
  slots: Array<{ entity_id: number | string; offset: { x: number; y: number } | null }>;
  route: MoveRouteSummary | null;
};
export type ConvoyOrderPayload = SentryOrderPayload & { destination?: { x: number; y: number } | null; traveling?: boolean };
export type ConvoyOrderRemovalPayload = { client_cmd_id: string; player_id: string };

export type SentryOrderRemovalPayload = { client_cmd_id: string; player_id: string };

export type EscortOrderPayload = {
  intent_id: string; client_cmd_id: string; player_id: string; started_tick: number | string;
  target_entity_id: number | string;
  slots: Array<{ entity_id: number | string; offset: { x: number; y: number } | null; slot_index: number; status: string }>;
};
export type EscortOrderRemovalPayload = { client_cmd_id: string; player_id: string };

export type ActiveIntentKind = "escort" | "sentry" | "convoy" | "move" | "collect" | "build" | "colonize" | "upgrade" | "repair" | "research" | "deliver" | "transport" | "resupply" | "unknown";

export type ActiveIntentInfo = {
  clientCmdId: string;
  entityId: number;
  /** Collect intents keep an entity busy but do not have a location to render. */
  kind: ActiveIntentKind;
  target?: { x: number; y: number };
  route?: MoveRouteSummary;
  sentry?: SentryOrderPayload;
  convoy?: ConvoyOrderPayload;
  escort?: EscortOrderPayload;
  escortTargetId?: number;
  colonizePlanetEntityId?: number;
  transfer?: { donorId: number; targetId: number; resourceTypeIds: string[] };
  resupply?: { depotId: number; targetAmounts: Record<string, number> };
  intentId?: string;      // server-assigned, set on ACCEPTED
  serverTick?: string;    // set on ACCEPTED
};

export type QueuedOrder =
  | { kind: "Move"; target: { x: number; y: number } }
  | { kind: "Build"; blueprintId: string }
  | { kind: "Resupply"; depotId: number; targetAmounts: Record<string, number> };

export type PerEntityState = {
  queuedOrders?: QueuedOrder[];
  collectionRoutingHold?: { playerId: string; assignment: Assignment; plan?: TravelPlan; holdClientCmdId: string };
  queuedAfter?: string;
  pendingMoves: PendingMoveCommand[];
  active: ActiveIntentInfo | null;
};

type PersistedState = {
  schemaVersion?: number;
  migrationNotice?: string | null;
  runId?: string;
  clientSeq: number;
  entities: Record<string, PerEntityState>;
};

export type SendIntentParams =
  | { kind: "Colonize"; entityId: number; planetEntityId: number;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "SelfDestruct"; entityId: number;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "JettisonCargo"; entityId: number;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "Resupply"; entityId: number; depotId: number; targetAmounts: Record<string, number>;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "Assign"; entityId: number; targetId: number;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "Escort"; entityIds: number[]; targetEntityId: number;
      clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | { kind: "Sentry"; entityIds: number[]; target: { x: number; y: number };
      orderClientCmdId?: string; clientCmdId: string; clientSeq: number; policy: IntentPolicyName }
  | {
      kind: "Convoy";
      orderClientCmdId?: string;
      entityIds: number[];
      target: { x: number; y: number };
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Deliver" | "Transport";
      donorId?: number;
      entityId: number;
      targetId: number;
      resourceTypeIds: string[];
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Move";
      entityId: number;
      target: { x: number; y: number };
      via?: Array<{ x: number; y: number }>;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Collect";
      entityId: number;
      resourceTypeId?: string;
      nearestCompatible: boolean;
      travelPlan?: TravelPlan;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Build";
      entityId: number;
      blueprintId: string;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Upgrade";
      entityId: number;
      targetEntityTypeId: string;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Repair";
      entityId: number;
      targetId: number;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    }
  | {
      kind: "Research";
      entityId: number;
      technologyId: string;
      clientCmdId: string;
      clientSeq: number;
      policy: IntentPolicyName;
    };

type SendCallback = (params: SendIntentParams) => Promise<void>;
type StateChangeListener = () => void;

// ── M2: Reconnect handshake response shape ─────────────────────────────────

export type ReconnectHandshake = {
  sentry_orders?: SentryOrderPayload[];
  convoys?: ConvoyOrderPayload[];
  escort_orders?: EscortOrderPayload[];
  run_id?: string;
  server_tick: number;
  protocol_version: number;
  content_version: string;          // M4: xxh3 hex hash of server content pack
  player_id?: string;               // M7: current player id (for resource ledger)
  last_processed_client_seq: number;
  active_intents: Array<{
    entity_id: number;
    intent_id: string;
    client_cmd_id: string;
    player_id: string;
    started_tick: number;
    intent_kind?: string;
    transfer_route?: { donor_id: number; target_id: number; resource_type_ids: string[] };
    resupply?: { depot_id: number; target_amounts: Record<string, number> };
    move_target?: { x: number; y: number };
    move_route?: MoveRouteSummary;
    collect_resource_type_id?: string;
    collect_nearest_compatible?: boolean;
    collect_travel_plan?: {
      source_entity_id: number | string;
      depot_entity_id: number | string;
      waypoint_ids: Array<number | string>;
      initial_waypoint_ids: Array<number | string>;
      initial_to_depot: boolean;
    };
    colonize_planet_entity_id?: number;
    blueprint_id?: string;
    progress?: number;
  }>;
};

// ── Lifecycle state / reason numeric values (matches proto enum) ───────────

const LIFECYCLE_STATE_ACCEPTED   = 2;
const LIFECYCLE_STATE_FINISHED   = 5;
const LIFECYCLE_STATE_CANCELED   = 6;
const LIFECYCLE_STATE_REJECTED   = 7;


// ── Manager ────────────────────────────────────────────────────────────────

export class IntentQueueManager {
  private escortOrders = new Map<string, EscortOrderPayload>();
  private convoyOrders = new Map<string, ConvoyOrderPayload>();
  private convoySelections = new Map<string, string>();
  private sentryOrders = new Map<string, SentryOrderPayload>();
  private sentrySelections = new Map<string, string>();
  private clientSeq = 0;
  private stateRevision = 0;
  private submissionTail: Promise<void> = Promise.resolve();
  private pendingCommands = new Map<string, SendIntentParams>();
  private migrationNotice: string | null = null;
  private runId = "";
  private worldGeneration = 0;
  private entities = new Map<string, PerEntityState>();
  private storageKey: string;
  private sendCallback: SendCallback | null = null;
  private collectionRouter: CollectionRouter | null = null;
  private moveRouter: MoveRouter | null = null;
  private listeners = new Set<StateChangeListener>();
  private cmdToColonizePlanet = new Map<string, number>();
  private cmdToEntity = new Map<string, number>();
  private cmdToKind = new Map<string, "escort" | "sentry" | "convoy" | "move" | "collect" | "build" | "colonize" | "upgrade" | "repair" | "research" | "deliver" | "transport" | "resupply">();

  constructor(storageKey = "bitwars:intent-queue") {
    this.storageKey = storageKey;
    this.restore();
  }

  resetForWorld(runId?: string) {
    if (runId && runId === this.runId) return;
    this.runId = runId ?? "";
    this.worldGeneration++;
    this.collectionRouter?.reset();
    this.moveRouter?.reset();
    this.clientSeq = 0;
    this.entities.clear();
    this.convoyOrders.clear();
    this.convoySelections.clear();
    this.sentryOrders.clear();
    this.escortOrders.clear();
    this.sentrySelections.clear();
    this.pendingCommands.clear();
    this.cmdToEntity.clear();
    this.cmdToColonizePlanet.clear();
    this.cmdToKind.clear();
    this.persist();
    this.notify();
  }

  // ── Wiring ─────────────────────────────────────────────────────────────

  /** Provide the callback that actually POSTs an intent to the server. */
  setSendCallback(cb: SendCallback) {
    this.sendCallback = cb;
  }

  setCollectionRouter(router: CollectionRouter | null) {
    this.collectionRouter = router;
  }
  setMoveRouter(router: MoveRouter | null) {
    this.moveRouter = router;
  }

  /** Subscribe to state changes (for React re-renders). Returns unsubscribe. */
  subscribe(listener: StateChangeListener): () => void {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  }

  // ── Public API ─────────────────────────────────────────────────────────

  /** Convoy supports finite append only, never Ctrl/Meta clear-then-append. */
  handleConvoyCommand(entityIds: number[], target: { x: number; y: number }, modifiers = { shift: false, ctrl: false }) {
    this.handleFormationDestination("Convoy", entityIds, target, modifiers);
  }

  handleEscortCommand(entityIds: number[], targetEntityId: number) {
    const ids = [...new Set(entityIds)].sort((a,b) => a-b);
    if (!ids.length || ids.length > 256 || ids.includes(targetEntityId)) return;
    const clientCmdId = uuidv7();
    for (const id of ids) {
      const state = this.getOrCreate(id);
      state.pendingMoves = [];
      state.queuedOrders = []; state.queuedAfter = undefined;
      state.active = { clientCmdId, entityId: id, kind: "escort", escortTargetId: targetEntityId };
    }
    this.cmdToKind.set(clientCmdId, "escort");
    this.clientSeq++;
    void this.submit({ kind: "Escort", entityIds: ids, targetEntityId, clientCmdId,
      clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
    this.persist(); this.notify();
  }

  applyEscortOrders(orders: EscortOrderPayload[], removals: EscortOrderRemovalPayload[] = [], replace = false) {
    this.stateRevision++;
    const removed = new Set(removals.map((o) => o.client_cmd_id));
    if (replace) {
      const present = new Set(orders.map((o) => o.client_cmd_id));
      for (const root of this.escortOrders.keys()) if (!present.has(root)) removed.add(root);
      for (const state of this.entities.values()) if (state.active?.kind === "escort"
        && !present.has(state.active.clientCmdId) && !this.pendingCommands.has(state.active.clientCmdId)) removed.add(state.active.clientCmdId);
    }
    for (const root of removed) {
      this.escortOrders.delete(root);
      for (const state of this.entities.values()) if (state.active?.kind === "escort" && state.active.clientCmdId === root) state.active = null;
    }
    for (const order of orders) {
      this.escortOrders.set(order.client_cmd_id, order);
      const ids = new Set(order.slots.map((s) => Number(s.entity_id)));
      for (const [id,state] of this.entities) if (state.active?.kind === "escort" && state.active.clientCmdId === order.client_cmd_id
        && !ids.has(Number(id))) state.active = null;
      for (const slot of order.slots) {
        const state = this.getOrCreate(Number(slot.entity_id));
        if (state.active && state.active.clientCmdId !== order.client_cmd_id && this.pendingCommands.has(state.active.clientCmdId)) continue;
        state.active = { kind: "escort", entityId: Number(slot.entity_id), clientCmdId: order.client_cmd_id,
          intentId: order.intent_id, serverTick: String(order.started_tick), escort: order, escortTargetId: Number(order.target_entity_id) };
        this.pendingCommands.delete(order.client_cmd_id);
      }
      this.cmdToKind.set(order.client_cmd_id, "escort");
    }
    this.persist(); this.notify();
  }

  /** Keep group identity bound to its full selected membership when editing. */
  handleSentryCommand(entityIds: number[], target: { x: number; y: number }, modifiers: { shift: boolean; ctrl: boolean }) {
    this.handleFormationDestination("Sentry", entityIds, target, modifiers);
  }

  private handleFormationDestination(command: "Sentry" | "Convoy", entityIds: number[], target: { x: number; y: number }, modifiers: { shift: boolean; ctrl: boolean }) {
    const kind = command === "Sentry" ? "sentry" : "convoy";
    const selections = command === "Sentry" ? this.sentrySelections : this.convoySelections;
    const ids = [...entityIds].sort((a, b) => a - b);
    if (ids.length === 0) return;
    const selection = ids.join(",");
    const current = this.getOrCreate(ids[0]!).active;
    const root = current?.kind === kind && selections.get(current.clientCmdId) === selection
      && ids.every((id) => this.getOrCreate(id).active?.clientCmdId === current.clientCmdId)
      ? current.clientCmdId : undefined;
    const policy: IntentPolicyName = root && (modifiers.shift || (command === "Sentry" && modifiers.ctrl))
      ? command === "Sentry" && modifiers.ctrl ? "CLEAR_THEN_APPEND" : "APPEND" : "REPLACE_ACTIVE";
    const clientCmdId = uuidv7();
    for (const id of ids) {
      const state = this.getOrCreate(id);
      if (policy === "REPLACE_ACTIVE") {
        state.pendingMoves = [];
        state.queuedOrders = []; state.queuedAfter = undefined;
        state.active = { clientCmdId, entityId: id, kind, target };
      }
      state.pendingMoves.push({ entityId: id, clientCmdId, target, policy, createdAt: Date.now() });
    }
    if (policy === "REPLACE_ACTIVE") selections.set(clientCmdId, selection);
    this.cmdToKind.set(clientCmdId, kind);
    this.clientSeq++;
    void this.submit({ kind: command, entityIds: command === "Convoy" ? entityIds : ids, target, clientCmdId, clientSeq: this.clientSeq,
      orderClientCmdId: policy === "REPLACE_ACTIVE" ? undefined : root, policy });
    this.persist(); this.notify();
  }

  applySentryOrders(orders: SentryOrderPayload[], removals: SentryOrderRemovalPayload[] = [], replace = false) {
    this.applyFormationRoutes("sentry", orders, removals, replace);
  }

  applyConvoyOrders(orders: ConvoyOrderPayload[], removals: ConvoyOrderRemovalPayload[] = [], replace = false) {
    this.applyFormationRoutes("convoy", orders, removals, replace);
  }

  private applyFormationRoutes(kind: "sentry" | "convoy", orders: SentryOrderPayload[], removals: SentryOrderRemovalPayload[], replace: boolean) {
    const ordersByRoot = kind === "sentry" ? this.sentryOrders : this.convoyOrders;
    const selections = kind === "sentry" ? this.sentrySelections : this.convoySelections;
    this.stateRevision++;
    const removed = new Set(removals.map((order) => order.client_cmd_id));
    if (replace) {
      const present = new Set(orders.map((order) => order.client_cmd_id));
      for (const root of ordersByRoot.keys()) if (!present.has(root)) removed.add(root);
      for (const state of this.entities.values()) {
        if (state.active?.kind === kind && !present.has(state.active.clientCmdId)
          && !this.pendingCommands.has(state.active.clientCmdId)) removed.add(state.active.clientCmdId);
      }
    }
    for (const root of removed) {
      ordersByRoot.delete(root); selections.delete(root);
      for (const state of this.entities.values()) if (state.active?.kind === kind && state.active.clientCmdId === root) {
        state.active = null; state.pendingMoves = state.pendingMoves.filter((item) => !item.finished && item.clientCmdId !== root);
      }
    }
    for (const order of orders) {
      if (!order.route) continue;
      ordersByRoot.set(order.client_cmd_id, order);
      const ids = order.slots.map((slot) => Number(slot.entity_id)).sort((a,b) => a-b);
      selections.set(order.client_cmd_id, ids.join(","));
      const memberIds = new Set(ids);
      for (const [id, state] of this.entities) {
        if (state.active?.kind === kind && state.active.clientCmdId === order.client_cmd_id && !memberIds.has(Number(id))) {
          state.active = null; state.pendingMoves = [];
        }
      }
      const target = order.route.waypoints[order.route.next_waypoint_index];
      for (const slot of order.slots) {
        const state = this.getOrCreate(Number(slot.entity_id));
        if (state.active && state.active.clientCmdId !== order.client_cmd_id
          && (this.pendingCommands.has(state.active.clientCmdId) || state.pendingMoves.some((item) => item.clientCmdId === state.active?.clientCmdId))) continue;
        state.active = { kind, entityId: Number(slot.entity_id), clientCmdId: order.client_cmd_id,
          intentId: order.intent_id, serverTick: String(order.started_tick), ...(kind === "sentry" ? { sentry: order } : { convoy: order }), route: order.route,
          target: target ? { x: target.x + (slot.offset?.x ?? 0), y: target.y + (slot.offset?.y ?? 0) } : undefined };
        this.retirePendingMoves(state, order.last_client_cmd_id || order.client_cmd_id);
      }
      this.cmdToKind.set(order.client_cmd_id, kind);
    }
    this.persist(); this.notify();
  }

  /** Send each Move (including planned intermediate legs) as one server-owned route mutation. */
  handleMoveCommand(entityId: number, target: { x: number; y: number },
    modifiers: { shift: boolean; ctrl: boolean }, via?: Array<{ x: number; y: number }>) {
    const existing = this.getOrCreate(entityId);
    if ((modifiers.shift || modifiers.ctrl) && (existing.active?.kind !== "move" || existing.queuedOrders?.length)
      && this.deferOrder(entityId, { kind: "Move", target }, modifiers.ctrl)) return;
    if (via === undefined && this.moveRouter) {
      this.moveRouter.request(entityId, target, modifiers, plannedVia => this.handleMoveCommand(entityId, target, modifiers, plannedVia));
      return;
    }
    const policy: IntentPolicyName = modifiers.ctrl ? "CLEAR_THEN_APPEND"
      : modifiers.shift ? "APPEND" : "REPLACE_ACTIVE";
    const clientCmdId = uuidv7();
    const state = this.getOrCreate(entityId);
    if (policy === "REPLACE_ACTIVE") {
      state.pendingMoves = [];
      state.queuedOrders = []; state.queuedAfter = undefined;
      state.active = { clientCmdId, entityId, kind: "move", target };
    }
    state.pendingMoves.push({ clientCmdId, entityId, target, via, policy, createdAt: Date.now() });
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "move");
    this.clientSeq++;
    void this.submit({ kind: "Move", entityId, target, via, clientCmdId, clientSeq: this.clientSeq, policy });
    this.persist(); this.notify();
  }

  /**
   * Send a maintained Collect intent immediately.
   * Collect does not participate in the local waypoint queue.
   */
  handleCollectCommand(
    entityId: number,
    assignment: { resourceTypeId?: string; nearestCompatible: boolean },
    policy: IntentPolicyName = "REPLACE_ACTIVE",
  ) {
    this.moveRouter?.cancel(entityId);
    if (typeof window !== "undefined") {
      window.dispatchEvent(new CustomEvent<CollectCommandDetail>(COLLECT_COMMAND_EVENT, {
        detail: { entityId, ...assignment },
      }));
    }
    const send = (travelPlan?: TravelPlan) => {
      if (travelPlan?.initialToDepot && typeof window !== "undefined") {
        window.dispatchEvent(new CustomEvent<CollectCommandDetail>(COLLECT_COMMAND_EVENT, {
          detail: { entityId, ...assignment, depotEntityId: travelPlan.depotEntityId },
        }));
      }
      this.sendCollectNow(entityId, uuidv7(), assignment, policy, travelPlan);
    };
    if (this.collectionRouter) this.collectionRouter.request(entityId, assignment, send);
    else send();
  }

  submitPlannedCollection(entityId: number, assignment: Assignment, travelPlan: TravelPlan) {
    void this.sendCollectNow(entityId, uuidv7(), assignment, "REPLACE_ACTIVE", travelPlan);
  }

  setCollectionRoutingHold(entityId: number, hold: PerEntityState["collectionRoutingHold"]) {
    this.getOrCreate(entityId).collectionRoutingHold = hold;
    this.persist();
  }

  /** Assignment is a setting: leave active work and queued moves intact. */
  handleAssignCommand(entityId: number, targetId: number) {
    const clientCmdId = uuidv7();
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.persist();
    void this.submit({ kind: "Assign", entityId, targetId, clientCmdId,
      clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  handleSelfDestructCommand(entityId: number) {
    const clientCmdId = uuidv7();
    const state = this.getOrCreate(entityId);
    state.queuedOrders = []; state.queuedAfter = undefined;
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.persist(); this.notify();
    void this.submit({ kind: "SelfDestruct", entityId, clientCmdId,
      clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  /** Discard cargo without changing active work, assignments, or local queues. */
  handleJettisonCargoCommand(entityId: number) {
    const clientCmdId = uuidv7();
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.persist();
    void this.submit({ kind: "JettisonCargo", entityId, clientCmdId,
      clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  handleResupplyCommand(entityId: number, depotId: number, targetAmounts: Record<string, number>, append = false, clear = false) {
    const order: QueuedOrder = { kind: "Resupply", depotId, targetAmounts: { ...targetAmounts } };
    if (append && this.deferOrder(entityId, order, clear)) return;
    const clientCmdId = uuidv7();
    const state = this.getOrCreate(entityId);
    state.pendingMoves = []; state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "resupply", resupply: { depotId, targetAmounts: { ...targetAmounts } } };
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId); this.cmdToKind.set(clientCmdId, "resupply");
    void this.submit({ kind: "Resupply", entityId, depotId, targetAmounts: { ...targetAmounts },
      clientCmdId, clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
    this.persist(); this.notify();
  }

  private deferOrder(entityId: number, order: QueuedOrder, clear = false): boolean {
    const state = this.getOrCreate(entityId);
    if (!state.active && !state.queuedOrders?.length) return false;
    if (clear) state.queuedOrders = [];
    state.queuedAfter ??= state.active?.clientCmdId;
    (state.queuedOrders ??= []).push(order);
    this.persist(); this.notify();
    return true;
  }

  private startNextOrder(entityId: number) {
    const state = this.getOrCreate(entityId);
    if (state.active) return;
    const order = state.queuedOrders?.shift();
    if (!order) { state.queuedAfter = undefined; return; }
    const remaining = state.queuedOrders ?? [];
    if (order.kind === "Move") this.handleMoveCommand(entityId, order.target, { shift: false, ctrl: false });
    else if (order.kind === "Build") this.handleBuildCommand(entityId, order.blueprintId);
    else this.handleResupplyCommand(entityId, order.depotId, order.targetAmounts);
    state.queuedOrders = remaining;
    state.queuedAfter = this.getOrCreate(entityId).active?.clientCmdId;
    this.persist(); this.notify();
  }

  /** Deliver currently held resources in one trip. */
  handleDeliverCommand(entityId: number, targetId: number, resourceTypeIds: string[], donorId?: number) {
    const clientCmdId = uuidv7();
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: donorId ? "transport" : "deliver", ...(donorId ? { transfer: { donorId, targetId, resourceTypeIds } } : {}) };
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, donorId ? "transport" : "deliver");
    this.persist();
    this.notify();
    void this.submit({ kind: donorId ? "Transport" : "Deliver", donorId, entityId, targetId, resourceTypeIds,
      clientCmdId, clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  /** Start repairing a selected friendly target immediately. */
  handleRepairCommand(entityId: number, targetId: number) {
    const clientCmdId = uuidv7();
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "repair" };
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "repair");
    this.persist();
    this.notify();
    void this.submit({
      kind: "Repair",
      entityId,
      targetId,
      clientCmdId,
      clientSeq: this.clientSeq,
      policy: "REPLACE_ACTIVE",
    });
  }

  /** Start a content-defined production action immediately. */
  handleBuildCommand(entityId: number, blueprintId: string, append = false) {
    if (append && this.deferOrder(entityId, { kind: "Build", blueprintId })) return;
    const clientCmdId = uuidv7();
    this.clientSeq += 1;
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "build" };
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "build");
    this.persist();
    this.notify();
    void this.submit({
      kind: "Build",
      entityId,
      blueprintId,
      clientCmdId,
      clientSeq: this.clientSeq,
      policy: "REPLACE_ACTIVE",
    });
  }

  /** Submit only an intent: never transform entities or transfer inventory locally. */
  handleColonizeCommand(entityId: number, planetEntityId: number) {
    const clientCmdId = uuidv7();
    this.clientSeq++;
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "colonize", colonizePlanetEntityId: planetEntityId };
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "colonize");
    this.cmdToColonizePlanet.set(clientCmdId, planetEntityId);
    this.persist(); this.notify();
    void this.submit({ kind: "Colonize", entityId, planetEntityId, clientCmdId,
      clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  getColonizeTargetForClientCmd(clientCmdId: string): number | undefined {
    return this.cmdToColonizePlanet.get(clientCmdId);
  }

  /** Start an in-place, content-defined upgrade immediately. */
  handleUpgradeCommand(entityId: number, targetEntityTypeId: string) {
    const clientCmdId = uuidv7();
    this.clientSeq += 1;
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "upgrade" };
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "upgrade");
    this.persist();
    this.notify();
    void this.submit({
      kind: "Upgrade",
      entityId,
      targetEntityTypeId,
      clientCmdId,
      clientSeq: this.clientSeq,
      policy: "REPLACE_ACTIVE",
    });
  }

  /** Start research at a content-defined research-capable entity. */
  handleResearchCommand(entityId: number, technologyId: string) {
    const clientCmdId = uuidv7();
    this.clientSeq += 1;
    const state = this.getOrCreate(entityId);
    state.pendingMoves = [];
    state.queuedOrders = []; state.queuedAfter = undefined;
    state.active = { clientCmdId, entityId, kind: "research" };
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "research");
    this.persist(); this.notify();
    void this.submit({ kind: "Research", entityId, technologyId, clientCmdId, clientSeq: this.clientSeq, policy: "REPLACE_ACTIVE" });
  }

  /** Rehydrate authoritative action/route state; never replay local waypoints. */
  async reconcileWithServer(retryStale = true): Promise<ReconnectHandshake | null> {
    const generation = this.worldGeneration;
    const revision = this.stateRevision;
    let handshake: ReconnectHandshake;
    try {
      const response = await fetch("/api/v2/reconnect");
      if (!response.ok) return null;
      handshake = await response.json();
    } catch { return null; }
    if (generation !== this.worldGeneration && handshake.run_id !== this.runId) return null;
    if (handshake.run_id && handshake.run_id !== this.runId) this.resetForWorld(handshake.run_id);
    this.clientSeq = Math.max(this.clientSeq, handshake.last_processed_client_seq);
    if (revision !== this.stateRevision) {
      return retryStale && this.pendingCommands.size === 0 ? this.reconcileWithServer(false) : null;
    }
    const serverByEntity = new Map(handshake.active_intents.map((item) => [item.entity_id, item]));
    for (const id of new Set([...this.entities.keys()].map(Number).concat([...serverByEntity.keys()]))) {
      const state = this.getOrCreate(id);
      // An HTTP request may have enqueued a command that the engine has not
      // ingested yet. Keep its optimistic root until lifecycle/route delivery.
      if (state.active && this.pendingCommands.has(state.active.clientCmdId)) continue;
      const item = serverByEntity.get(id);
      if (!item) {
        const root = state.active?.clientCmdId;
        state.active = null;
        state.pendingMoves = state.pendingMoves.filter((item) => !item.finished && item.clientCmdId !== root);
        continue;
      }
      if (state.queuedAfter && state.queuedAfter !== item.client_cmd_id) {
        state.queuedOrders = []; state.queuedAfter = undefined;
      }
      const kindName = item.intent_kind?.toLowerCase() ?? "unknown";
      const kind = ["escort", "sentry", "convoy", "move", "collect", "build", "colonize", "repair", "upgrade", "research", "deliver", "transport", "resupply"].includes(kindName)
        ? kindName as ActiveIntentKind : "unknown";
      state.active = { entityId: id, clientCmdId: item.client_cmd_id, intentId: item.intent_id,
        serverTick: String(item.started_tick), kind,
        ...(kind === "colonize" ? { colonizePlanetEntityId: item.colonize_planet_entity_id } : {}),
        ...((kind === "move" || kind === "convoy" || kind === "sentry") && item.move_target ? { target: item.move_target } : {}),
        ...(kind === "move" && item.move_route ? { route: item.move_route } : {}),
        ...(item.resupply ? { resupply: { depotId: item.resupply.depot_id, targetAmounts: item.resupply.target_amounts } } : {}),
        ...(item.transfer_route ? { transfer: { donorId: item.transfer_route.donor_id,
          targetId: item.transfer_route.target_id, resourceTypeIds: item.transfer_route.resource_type_ids } } : {}),
      };
      if (kind !== "escort" && kind !== "convoy" && kind !== "sentry") this.cmdToEntity.set(item.client_cmd_id, id);
      if (kind !== "unknown") this.cmdToKind.set(item.client_cmd_id, kind);
      if (kind === "colonize" && item.colonize_planet_entity_id) this.cmdToColonizePlanet.set(item.client_cmd_id, item.colonize_planet_entity_id);
      this.retirePendingMoves(state, item.move_route?.last_client_cmd_id || item.client_cmd_id);
    }
    for (const [id, state] of this.entities) {
      if (!state.active && state.queuedOrders?.length) this.startNextOrder(Number(id));
    }
    this.applySentryOrders(handshake.sentry_orders ?? [], [], true);
    if (handshake.convoys) this.applyConvoyOrders(handshake.convoys, [], true);
    this.applyEscortOrders(handshake.escort_orders ?? [], [], true);
    this.persist(); this.notify();
    return handshake;
  }

  /** Apply owner-filtered snapshot/delta routes, preserving newer local commands. */
  applyMoveOrders(orders: MoveOrderPayload[], removals: MoveOrderRemovalPayload[] = [], replace = false) {
    this.stateRevision++;
    if (replace) {
      const present = new Set(orders.map((order) => Number(order.entity_id)));
      for (const [id, state] of this.entities) {
        if (!present.has(Number(id)) && state.active?.kind === "move"
          && !this.pendingCommands.has(state.active.clientCmdId)) {
          const root = state.active.clientCmdId;
          state.active = null;
          state.pendingMoves = state.pendingMoves.filter((item) => !item.finished && item.clientCmdId !== root);
        }
      }
    }
    for (const removal of removals) {
      const state = this.entities.get(String(removal.entity_id));
      if (state?.active?.clientCmdId === removal.client_cmd_id) {
        state.active = null;
        this.pendingCommands.delete(removal.client_cmd_id);
        state.pendingMoves = state.pendingMoves.filter((item) => !item.finished && item.clientCmdId !== removal.client_cmd_id);
      }
    }
    for (const order of orders) {
      if (!order.route) continue;
      const state = this.getOrCreate(Number(order.entity_id));
      if (state.active && state.active.clientCmdId !== order.client_cmd_id
        && (this.pendingCommands.has(state.active.clientCmdId)
          || state.pendingMoves.some((item) => item.clientCmdId === state.active?.clientCmdId))) continue;
      state.active = { entityId: Number(order.entity_id), kind: "move",
        clientCmdId: order.client_cmd_id, intentId: order.intent_id, serverTick: String(order.started_tick),
        route: order.route, target: order.route.waypoints[order.route.next_waypoint_index] };
      this.cmdToEntity.set(order.client_cmd_id, Number(order.entity_id));
      this.cmdToKind.set(order.client_cmd_id, "move");
      this.retirePendingMoves(state, order.last_client_cmd_id || order.client_cmd_id);
    }
    this.persist(); this.notify();
  }

  onLifecycleEvent(event: { entityId?: number; routeEdit?: boolean; clientCmdId: string;
    intentId: string; playerId: string; serverTick: string; state: number; reason: number }) {
    this.stateRevision++;
    const command = this.pendingCommands.get(event.clientCmdId);
    const pendingEntity = this.cmdToEntity.get(event.clientCmdId);
    const pendingState = pendingEntity == null ? undefined : this.entities.get(String(pendingEntity));
    if (event.routeEdit) {
      if (event.state === LIFECYCLE_STATE_REJECTED && typeof window !== "undefined") {
        const kind = this.cmdToKind.get(event.clientCmdId);
        dispatchCommandFeedback({ kind: "destination-edit-rejected", reason: event.reason,
          command: kind === "move" ? "Move" : kind === "sentry" ? "Sentry" : kind === "convoy" ? "Convoy" : "Destination" });
      }
      for (const state of this.entities.values()) {
        if (event.state === LIFECYCLE_STATE_FINISHED) {
          const preview = state.pendingMoves.find((item) => item.clientCmdId === event.clientCmdId);
          if (preview) preview.finished = true;
        } else if (event.state === LIFECYCLE_STATE_REJECTED) {
          state.pendingMoves = state.pendingMoves.filter((item) => item.clientCmdId !== event.clientCmdId);
        }
      }
    } else {
      if (event.state === LIFECYCLE_STATE_ACCEPTED && command?.kind === "Move" && pendingState) {
        const newer = pendingState.active && this.pendingCommands.get(pendingState.active.clientCmdId);
        if (!newer || newer.clientSeq <= command.clientSeq) {
          pendingState.active = { entityId: command.entityId, kind: "move", clientCmdId: event.clientCmdId,
            intentId: event.intentId, serverTick: event.serverTick, target: command.target };
        }
      }
      for (const [id, state] of this.entities) {
        if (event.entityId && Number(id) !== event.entityId) continue;
        if (state.active?.clientCmdId !== event.clientCmdId) continue;
        if (event.state === LIFECYCLE_STATE_ACCEPTED) {
          state.active.intentId = event.intentId; state.active.serverTick = event.serverTick;
        } else if ([LIFECYCLE_STATE_FINISHED, LIFECYCLE_STATE_CANCELED, LIFECYCLE_STATE_REJECTED].includes(event.state)) {
          state.active = null;
          state.pendingMoves = state.pendingMoves.filter((item) => !item.finished && item.clientCmdId !== event.clientCmdId);
        }
      }
      if (event.state === LIFECYCLE_STATE_REJECTED) {
        for (const state of this.entities.values()) state.pendingMoves = state.pendingMoves.filter((item) => item.clientCmdId !== event.clientCmdId);
      }
    }
    if ([LIFECYCLE_STATE_ACCEPTED, LIFECYCLE_STATE_FINISHED, LIFECYCLE_STATE_CANCELED, LIFECYCLE_STATE_REJECTED].includes(event.state)) {
      this.pendingCommands.delete(event.clientCmdId);
    }
    if (!event.routeEdit && [LIFECYCLE_STATE_FINISHED, LIFECYCLE_STATE_CANCELED, LIFECYCLE_STATE_REJECTED].includes(event.state)) {
      for (const [id, state] of this.entities) {
        if (state.queuedAfter !== event.clientCmdId) continue;
        if (event.state === LIFECYCLE_STATE_FINISHED) this.startNextOrder(Number(id));
        else { state.queuedOrders = []; state.queuedAfter = undefined; }
      }
    }
    this.persist(); this.notify();
    if (event.state === LIFECYCLE_STATE_REJECTED && !event.routeEdit) void this.reconcileWithServer();
  }

  private retirePendingMoves(state: PerEntityState, clientCmdId: string) {
    const index = state.pendingMoves.findIndex((item) => item.clientCmdId === clientCmdId);
    if (index >= 0) {
      for (const item of state.pendingMoves.splice(0, index + 1)) this.pendingCommands.delete(item.clientCmdId);
    }
  }

  getMigrationNotice() { return this.migrationNotice; }
  dismissMigrationNotice() { this.migrationNotice = null; this.persist(); this.notify(); }
  whenSubmitted() { return this.submissionTail; }

  /** All command kinds share the same sequence-ordered HTTP submission chain. */
  private submit(params: SendIntentParams): Promise<void> {
    if (params.kind === "Assign") this.collectionRouter?.reassign(params.entityId, params.targetId);
    else if (params.kind === "JettisonCargo") this.collectionRouter?.cargoChanged(params.entityId);
    else if (params.kind !== "Collect") {
      const ids = (params.kind === "Escort" || params.kind === "Convoy" || params.kind === "Sentry") ? params.entityIds : [params.entityId];
      for (const id of ids) this.collectionRouter?.cancel(id);
    }
    if (params.kind !== "Move" && params.kind !== "Assign" && params.kind !== "JettisonCargo") {
      const ids = (params.kind === "Escort" || params.kind === "Convoy" || params.kind === "Sentry") ? params.entityIds : [params.entityId];
      for (const id of ids) this.moveRouter?.cancel(id);
    }
    const generation = this.worldGeneration;
    const commandIds = (params.kind === "Escort" || params.kind === "Convoy" || params.kind === "Sentry") ? params.entityIds : [params.entityId];
    for (const id of commandIds) if (this.getOrCreate(id).collectionRoutingHold) this.setCollectionRoutingHold(id, undefined);
    const callback = this.sendCallback;
    this.pendingCommands.set(params.clientCmdId, params);
    this.stateRevision++;
    const send = async () => {
      if (generation !== this.worldGeneration) return;
      try {
        if (!callback) throw new Error("Intent transport is unavailable");
        await callback(params);
      } catch {
        if (generation !== this.worldGeneration) return;
        if ((params.kind === "Move" || params.kind === "Sentry" || params.kind === "Convoy") && typeof window !== "undefined") {
          dispatchCommandFeedback({ kind: "destination-command-uncertain", command: params.kind });
        }
        this.pendingCommands.delete(params.clientCmdId);
        const ids = (params.kind === "Escort" || params.kind === "Convoy" || params.kind === "Sentry") ? params.entityIds : [params.entityId];
        for (const id of ids) {
          const state = this.getOrCreate(id);
          state.pendingMoves = state.pendingMoves.filter((item) => item.clientCmdId !== params.clientCmdId);
          if (state.queuedAfter === params.clientCmdId) {
            state.queuedOrders = []; state.queuedAfter = undefined;
          }
        }
        this.persist(); this.notify();
        // Acceptance may have happened before the HTTP connection failed.
        void this.reconcileWithServer();
      }
    };
    this.submissionTail = this.submissionTail.then(send, send);
    return this.submissionTail;
  }

  // ── Accessors ──────────────────────────────────────────────────────────

  getEntityState(entityId: number): PerEntityState {
    return this.getOrCreate(entityId);
  }

  getAllEntityStates(): Map<string, PerEntityState> {
    return this.entities;
  }

  getClientSeq(): number {
    return this.clientSeq;
  }

  getEntityIdForClientCmd(clientCmdId: string): number | null {
    const v = this.cmdToEntity.get(clientCmdId);
    return typeof v === "number" ? v : null;
  }

  getKindForClientCmd(clientCmdId: string): "escort" | "sentry" | "convoy" | "move" | "collect" | "build" | "colonize" | "upgrade" | "repair" | "research" | "deliver" | "transport" | "resupply" | null {
    return this.cmdToKind.get(clientCmdId) ?? null;
  }

  /** Entity IDs with an active order or pending waypoint preview. */
  getActiveEntityIds(): number[] {
    const ids: number[] = [];
    for (const [key, state] of this.entities) {
      if (state.active || state.pendingMoves.length > 0) {
        ids.push(Number(key));
      }
    }
    return ids;
  }

  /** Remaining authoritative destinations plus unsatisfied edit previews. */
  getWaypoints(entityId: number): Array<{ x: number; y: number; active: boolean; pending: boolean }> {
    const state = this.entities.get(String(entityId));
    if (!state) return [];
    if ((state.active?.kind === "sentry" || state.active?.kind === "convoy") && state.active.route) {
      const route = state.active.route;
      let points = route.waypoints.map((point, index) => ({ ...point, active: index === route.next_waypoint_index, pending: false }));
      for (const item of state.pendingMoves) {
        if (item.policy === "REPLACE_ACTIVE") points = [];
        else if (item.policy === "CLEAR_THEN_APPEND") {
          const origin = points[0]; const current = points.find((point) => point.active);
          points = origin ? [{ ...origin, active: current === origin }] : [];
          if (current && current !== origin) points.push(current);
        }
        for (const via of item.via ?? []) points.push({ ...via, active: points.length === 0, pending: true });
        points.push({ ...item.target, active: points.length === 0, pending: true });
      }
      return points;
    }
    let out: Array<{ x: number; y: number; active: boolean; pending: boolean }> = [];
    if (state.active?.kind === "move" && state.active.route) {
      out = state.active.route.waypoints.slice(state.active.route.next_waypoint_index)
        .map((point, index) => ({ ...point, active: index === 0, pending: false }));
    } else if ((state.active?.kind === "move" || state.active?.kind === "convoy" || state.active?.kind === "sentry") && state.active.target) {
      out = [{ ...state.active.target, active: true, pending: false }];
    }
    for (const command of state.pendingMoves) {
      if (command.policy === "REPLACE_ACTIVE") out = [];
      else if (command.policy === "CLEAR_THEN_APPEND") out = out.slice(0, 1);
      for (const via of command.via ?? []) out.push({ ...via, active: out.length === 0, pending: true });
      out.push({ ...command.target, active: out.length === 0, pending: true });
    }
    return out;
  }

  // ── Internal ───────────────────────────────────────────────────────────

  private getOrCreate(entityId: number): PerEntityState {
    const key = String(entityId);
    let state = this.entities.get(key);
    if (!state) {
      state = { pendingMoves: [], active: null };
      this.entities.set(key, state);
    }
    return state;
  }

  private async sendCollectNow(
    entityId: number,
    clientCmdId: string,
    assignment: { resourceTypeId?: string; nearestCompatible: boolean },
    policy: IntentPolicyName,
    travelPlan?: TravelPlan,
  ) {
    const state = this.getOrCreate(entityId);
    // Collection replaces the move plan; subsequent Move edits are validated
    // by the server against this maintained order.
    if (policy === "REPLACE_ACTIVE" || policy === "CLEAR_THEN_APPEND") {
      state.pendingMoves = [];
      state.queuedOrders = []; state.queuedAfter = undefined;
    }
    this.clientSeq++;
    this.cmdToEntity.set(clientCmdId, entityId);
    this.cmdToKind.set(clientCmdId, "collect");
    state.active = { clientCmdId, entityId, kind: "collect" };
    this.persist();
    this.notify();
    if (!this.sendCallback) return;
    try {
      await this.submit({
        kind: "Collect",
        entityId,
        resourceTypeId: assignment.resourceTypeId,
        nearestCompatible: assignment.nearestCompatible,
        travelPlan,
        clientCmdId,
        clientSeq: this.clientSeq,
        policy,
      });
    } catch (err) {
      console.error("[IntentQueue] send collect failed", err);
    }
  }

  private notify() {
    for (const listener of this.listeners) {
      try { listener(); } catch { /* ignore */ }
    }
  }

  private persist() {
    try {
      const data: PersistedState = { schemaVersion: 2, migrationNotice: this.migrationNotice,
        clientSeq: this.clientSeq, runId: this.runId,
        entities: Object.fromEntries([...this.entities].map(([id, state]) =>
          [id, { active: state.active?.kind === "sentry" || state.active?.kind === "convoy"
            // Confirmed group routes are hydrated from the server, not duplicated
            // into browser storage once per member (O(m*w) serialization).
            ? { ...state.active, route: undefined, sentry: undefined, convoy: undefined } : state.active,
            pendingMoves: [], queuedOrders: state.queuedOrders, queuedAfter: state.queuedAfter, collectionRoutingHold: state.collectionRoutingHold }])) };
      localStorage.setItem(this.storageKey, JSON.stringify(data));
    } catch { /* SSR guard / quota exceeded */ }
  }

  private restore() {
    try {
      if (typeof localStorage === "undefined") return;
      const raw = localStorage.getItem(this.storageKey);
      if (!raw) return;
      const data = JSON.parse(raw) as PersistedState;
      this.clientSeq = data.clientSeq || 0;
      this.runId = data.runId || "";
      this.migrationNotice = data.migrationNotice ?? null;
      if (data.schemaVersion !== 2 && Object.values(data.entities || {}).some((state) =>
        ((state as unknown as { queue?: unknown[] }).queue?.length ?? 0) > 0)) {
        this.migrationNotice = WAYPOINT_MIGRATION_MESSAGE;
      }
      this.entities = new Map(Object.entries(data.entities || {}).map(([id, state]) =>
        [id, { active: state.active ?? null, pendingMoves: [], queuedOrders: state.queuedOrders ?? [], queuedAfter: state.queuedAfter, collectionRoutingHold: state.collectionRoutingHold }]));
      for (const [id, state] of this.entities) {
        const active = state.active;
        if (active?.kind === "colonize" && active.colonizePlanetEntityId) {
          this.cmdToEntity.set(active.clientCmdId, Number(id));
          this.cmdToKind.set(active.clientCmdId, "colonize");
          this.cmdToColonizePlanet.set(active.clientCmdId, active.colonizePlanetEntityId);
        }
      }
      this.persist();
    } catch { /* Ignore corrupt browser storage; reconnect restores server state. */ }
  }

}

// ── Module singleton (like `game` in world.ts) ────────────────────────────

export const intentQueue = new IntentQueueManager();
