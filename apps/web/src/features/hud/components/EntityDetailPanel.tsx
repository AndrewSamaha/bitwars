"use client"

import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { useBoot } from "@/features/gamestate/components/BootContext";
import { gameConnection } from "@/features/gamestate/connection";
import { useHUD, type HUDState } from "@/features/hud/components/HUDContext";
import { game } from "@/features/gamestate/world";
import { contentManager } from "@/features/content/contentManager";
import { CollectionAssignment } from "./CollectionAssignment";
import AvailableAction, { type ActionDef } from "@/features/hud/components/AvailableAction";
import { gestureId, hudKeys, lookupHudKey, type EntityActionId } from "@/features/input-actions";
import { intentQueue } from "@/features/intent-queue/intentQueueManager";
import { COLONIZE_STATUS_EVENT, type ColonizeStatusDetail, GAMESTATE_UPDATED_EVENT } from "@/features/gamestate/events";
import { transferableResourceAmount } from "@/features/hud/resourceInventory";
import { actionResourceSource, canAffordAction, isHubDepot, resourceDisplayKeys, spendableResourceAmount } from "@/features/hud/actionResources";
import { buildProgressStore } from "@/features/build-state/buildProgressStore";
import { buildProgressMetrics } from "@/features/build-state/buildProgressMetrics";
import { useSession } from "@/features/users/components/identity/SessionContext";
import { advanceSelfDestructConfirmation, createSelfDestructConfirmation, type SelfDestructConfirmation } from "@/features/hud/selfDestructConfirmation";

import { formatMessage } from "@/features/hud/messages";
import { colonizeBlocker, colonizeReasonText, hasColonizeTarget, planetColonizableHint } from "@/features/hud/colonizeTargets";

const GAMESTATE_UI_REFRESH_INTERVAL_MS = 100;
const cancelHint = hudKeys.cancel.slice(0, 3);

type LegacyKind = Extract<HUDState["selectedAction"], string>
  | Extract<HUDState["selectedAction"], { kind: string }>["kind"]
  | "JettisonCargo";

const legacyKind = {
  "entity.move": "Move",
  "entity.convoy": "Convoy",
  "entity.escort": "Escort",
  "entity.sentry": "Sentry",
  "entity.measureDistance": "Measure",
  "entity.assign": "Assign",
  "entity.collect": "Collect",
  "entity.resupply": "Resupply",
  "entity.deliver": "Deliver",
  "entity.transport": "Transport",
  "entity.build": "Build",
  "entity.upgrade": "Upgrade",
  "entity.colonize": "Colonize",
  "entity.research": "Research",
  "entity.repair": "Repair",
  "entity.jettisonCargo": "JettisonCargo",
  "entity.selfDestruct": "SelfDestruct",
} as const satisfies Record<EntityActionId, LegacyKind>;

function MaintenanceCosts({ entityTypeId }: { entityTypeId: string }) {
  const definition = contentManager.getEntityType(entityTypeId);
  const costs = new Map<string, number>();
  for (const [resource, amount] of [
    ...Object.entries(definition?.maintenance_cost_per_minute ?? {}),
    ...Object.entries(definition?.sensor?.cost_per_minute ?? {}),
  ]) {
    if (Number.isFinite(amount) && amount > 0) costs.set(resource, (costs.get(resource) ?? 0) + amount);
  }
  const entries = [...costs].sort(([a], [b]) =>
    (contentManager.getResourceType(a)?.order ?? 0) - (contentManager.getResourceType(b)?.order ?? 0)
    || a.localeCompare(b));
  return (
    <span className="font-mono text-muted-foreground" title="Maintenance and sensor operating costs per minute">
      maintenance: {entries.length ? entries.map(([resource, amount]) =>
        `${resource} ${amount.toLocaleString(undefined, { maximumFractionDigits: 2 })}/min`).join(", ") : "none"}
    </span>
  );
}

export default function EntityDetailPanel() {
  const boot = useBoot();
  const bootReadyRef = useRef(boot.ready);
  bootReadyRef.current = boot.ready;
  const { selectors, actions } = useHUD();
  const { effectivePlayerId } = useSession();
  const contentRevision = useSyncExternalStore(contentManager.subscribe, contentManager.getContentVersion, () => "");
  const { selectedEntities, selectedAction } = selectors;
  const actionKind = typeof selectedAction === "string" ? selectedAction : selectedAction?.kind ?? null;
  const hasOpenPicker = selectedAction !== null && typeof selectedAction === "object"
    || actionKind === "Collect" || actionKind === "Build" || actionKind === "Upgrade"
    || actionKind === "Research" || actionKind === "Colonize" || actionKind === "SelfDestruct";
  const selectedIdsKey = selectedEntities.join(",");
  const donorId = typeof selectedAction === "object" && selectedAction?.kind === "Transport" ? selectedAction.donorId : undefined;
  const statusBarRef = useRef<HTMLDivElement>(null);
  const confirmationRowRef = useRef<HTMLDivElement>(null);
  const confirmationRef = useRef<SelfDestructConfirmation | null>(null);
  const [selfDestructConfirmation, setSelfDestructConfirmation] = useState<SelfDestructConfirmation | null>(null);
  const updateConfirmation = (confirmation: SelfDestructConfirmation | null) => {
    confirmationRef.current = confirmation;
    setSelfDestructConfirmation(confirmation);
  };
  const cancelConfirmation = () => {
    updateConfirmation(null);
    actions.setSelectedAction(null);
  };
  const [, forceRerender] = useState(0);
  const [colonizeStatus, setColonizeStatus] = useState<ColonizeStatusDetail | null>(null);
  const buildStateById = useSyncExternalStore(
    buildProgressStore.subscribe,
    buildProgressStore.getSnapshot,
    buildProgressStore.getSnapshot,
  );

  useLayoutEffect(() => {
    const bar = statusBarRef.current;
    const root = document.documentElement;
    if (!bar) {
      root.style.setProperty("--bitwars-status-bar-height", "0px");
      return;
    }
    const updateHeight = () => root.style.setProperty("--bitwars-status-bar-height", `${bar.getBoundingClientRect().height}px`);
    updateHeight();
    const observer = new ResizeObserver(updateHeight);
    observer.observe(bar);
    return () => {
      observer.disconnect();
      root.style.setProperty("--bitwars-status-bar-height", "0px");
    };
  }, [selectedIdsKey]);

  // The ECS changes when the authoritative game stream applies a snapshot or
  // delta. Do not make the DOM follow Pixi's render loop; coalesce stream
  // bursts to a modest UI refresh rate instead.
  useEffect(() => {
    let lastRefreshAt = 0;
    let trailingRefresh: number | undefined;
    const refresh = () => {
      trailingRefresh = undefined;
      lastRefreshAt = performance.now();
      forceRerender((n) => (n + 1) % 1_000_000);
    };
    const onGameStateUpdated = () => {
      if (selectedEntities.length === 0) return;
      const remaining = GAMESTATE_UI_REFRESH_INTERVAL_MS - (performance.now() - lastRefreshAt);
      if (remaining <= 0) {
        refresh();
      } else if (trailingRefresh === undefined) {
        trailingRefresh = window.setTimeout(refresh, remaining);
      }
    };
    window.addEventListener(GAMESTATE_UPDATED_EVENT, onGameStateUpdated);
    return () => {
      window.removeEventListener(GAMESTATE_UPDATED_EVENT, onGameStateUpdated);
      if (trailingRefresh !== undefined) window.clearTimeout(trailingRefresh);
    };
  }, [selectedEntities, selectedIdsKey, donorId, actionKind]);

  useEffect(() => {
    if (confirmationRef.current) updateConfirmation(null);
    if (hasOpenPicker) {
      actions.setSelectedAction(null);
    }
  }, [selectedIdsKey]);

  // Build a quick lookup of current positions and entity_type_id by entity id (stringified)
  const idToPos = new Map<string, { x: number; y: number }>();
  const idToType = new Map<string, string>();
  const idToHealth = new Map<string, number>();
  const idToActiveIntent = new Map<
    string,
    {
      kind?: string;
      intentId?: string;
      startedTick?: number;
      moveTarget?: { x: number; y: number };
      colonizePlanetEntityId?: number;
      transfer?: { donorId: number; targetId: number; resourceTypeIds: string[] };
    }
  >();
  const idToCollectorState = new Map<
    string,
    {
      activity: string;
      resource_type: string;
      effective_rate_per_second: number;
      assigned_resource_type?: string;
      assigned_nearest_compatible?: boolean;
      receiving_entity_id?: number | string | null;
    }
  >();
  if (selectedEntities.length > 0) {
    try {
      for (const e of game.world.with("pos", "id")) {
        const id = String((e as any).id);
        const pos = (e as any).pos as { x: number; y: number } | undefined;
        const entityTypeId = (e as any).entity_type_id as string | undefined;
        const health = Number((e as any).health);
        const activeIntentKind = (e as any).active_intent_kind as string | undefined;
        const activeIntentId = (e as any).active_intent_id as string | undefined;
        const activeIntentStartedTick = (e as any).active_intent_started_tick as number | undefined;
        const activeIntentMoveTarget = (e as any).active_intent_move_target as { x: number; y: number } | undefined;
        const collectorState = (e as any).collector_state as
          | {
              activity?: string;
              resource_type?: string;
              effective_rate_per_second?: number;
              assigned_resource_type?: string;
              assigned_nearest_compatible?: boolean;
              receiving_entity_id?: number | string | null;
            }
          | undefined;
        if (id != null && pos) {
          idToPos.set(id, pos);
        }
        if (id != null) {
          idToType.set(id, entityTypeId ?? "—");
          if (Number.isFinite(health)) idToHealth.set(id, health);
          if (activeIntentKind) {
            idToActiveIntent.set(id, {
              kind: activeIntentKind,
              intentId: activeIntentId,
              startedTick: activeIntentStartedTick,
              moveTarget: activeIntentMoveTarget,
              transfer: intentQueue.getEntityState(Number(id))?.active?.transfer,
              colonizePlanetEntityId: activeIntentKind === "colonize" ? intentQueue.getEntityState(Number(id))?.active?.colonizePlanetEntityId : undefined,
            });
          }
          if (collectorState) {
            idToCollectorState.set(id, {
              activity: String(collectorState.activity ?? "idle"),
              resource_type: String(collectorState.resource_type ?? ""),
              effective_rate_per_second: Number(collectorState.effective_rate_per_second ?? 0),
              assigned_resource_type: String(collectorState.assigned_resource_type ?? ""),
              assigned_nearest_compatible: Boolean(collectorState.assigned_nearest_compatible),
              receiving_entity_id: collectorState.receiving_entity_id,
            });
          }
        }
      }
    } catch {}
  }

  const firstId = selectedEntities[0] ?? "";
  useEffect(() => {
    setColonizeStatus(null);
    const onStatus = (event: Event) => {
      const detail = (event as CustomEvent<ColonizeStatusDetail>).detail;
      if (detail?.actorEntityId === firstId || (detail?.state === "completed" && detail.planetEntityId === firstId)) setColonizeStatus(detail);
    };
    window.addEventListener(COLONIZE_STATUS_EVENT, onStatus);
    return () => window.removeEventListener(COLONIZE_STATUS_EVENT, onStatus);
  }, [firstId, effectivePlayerId]);
  const selectedTypesKey = selectedEntities.map((id) => idToType.get(id) ?? "").join(",");
  const buildOptions = useMemo(() => selectedEntities.length > 0
    ? (contentManager.getEntityType(idToType.get(firstId) ?? "")?.builds ?? []).filter((option) =>
        selectedEntities.slice(1).every((id) =>
          contentManager.getEntityType(idToType.get(id) ?? "")?.builds?.some((build) =>
            build.entity_type_id === option.entity_type_id,
          ),
        ),
      )
    : [], [selectedIdsKey, selectedTypesKey, contentRevision]);

  // Dynamic actions for a given entity.
  const getActionsForEntity = (entityId: string): ActionDef[] => {
    const entityTypeId = idToType.get(entityId) ?? "";
    const entityDef = contentManager.getEntityType(entityTypeId);
    const canBuild = buildOptions.length > 0;
    const health = idToHealth.get(entityId);
    const canUpgrade = selectedEntities.length === 1
      && (entityDef?.upgrades?.length ?? 0) > 0
      && typeof health === "number"
      && health >= (entityDef?.health ?? Infinity);
    const canResearch = selectedEntities.length === 1
      && (entityDef?.researches?.length ?? 0) > 0;
    const canRepair = selectedEntities.length > 0 && selectedEntities.every((id) =>
      Boolean(contentManager.getEntityType(idToType.get(id) ?? "")?.repair),
    );
    const canCollect = selectedEntities.length > 0 && selectedEntities.every((id) =>
      (contentManager.getEntityType(idToType.get(id) ?? "")?.collector?.collects?.length ?? 0) > 0,
    );
    return [
      { id: "entity.move", name: "move", enabled: true },
      ...(selectedEntities.length >= 2 ? [{ id: "entity.convoy" as const, name: "convoy", enabled: selectedEntities.length <= 256 && selectedEntities.every((id) =>
        (contentManager.getEntityType(idToType.get(id) ?? "")?.speed ?? 0) > 0) }] : []),
      { id: "entity.escort", name: "escort", enabled: selectedEntities.length >= 1 && selectedEntities.length <= 256
        && selectedEntities.every((id) => (contentManager.getEntityType(idToType.get(id) ?? "")?.speed ?? 0) > 0) },
      { id: "entity.sentry", name: "sentry", enabled: selectedEntities.length >= 1 && selectedEntities.length <= 256
        && selectedEntities.every((id) => (contentManager.getEntityType(idToType.get(id) ?? "")?.speed ?? 0) > 0) },
      { id: "entity.measureDistance", name: "distance", enabled: selectedEntities.length === 1 },
      ...(canCollect ? [{ id: "entity.assign" as const, name: "assign" }] : []),
      { id: "entity.collect", name: "collect", enabled: canCollect },
      ...(canResupply ? [{ id: "entity.resupply" as const, name: "resupply" }] : []),
      ...(canDeliver ? [{ id: "entity.deliver" as const, name: "deliver" }] : []),
      ...(canTransport ? [{ id: "entity.transport" as const, name: "transport resources" }] : []),
      { id: "entity.build", name: "build", enabled: canBuild },
      { id: "entity.upgrade", name: "upgrade", enabled: canUpgrade },
      ...(canColonize ? [{ id: "entity.colonize" as const, name: "colonize" }] : []),
      { id: "entity.research", name: "research", enabled: canResearch },
      { id: "entity.repair", name: "repair", enabled: canRepair },
      ...(canJettisonCargo ? [{ id: "entity.jettisonCargo" as const, name: "jettison cargo" }] : []),
      { id: "entity.selfDestruct", name: "self destruct", enabled: canSelfDestruct },
    ];
  };
  // Shared build options are intersected above; other action gates retain their existing behavior.
  const resupplySelection = typeof selectedAction === "object" && selectedAction?.kind === "Resupply" ? selectedAction : null;
  const deliverySelection = typeof selectedAction === "object" && selectedAction?.kind !== "Resupply" ? selectedAction : null;
  const entities = Array.from(game.world.with("id"));
  const entityTypes = contentManager.getContent()?.entity_types ?? {};
  const canSelfDestruct = !!effectivePlayerId && selectedEntities.length > 0 && selectedEntities.every(id => {
    const entity = entities.find(e => String(e.id) === id);
    return entity?.owner_player_id === effectivePlayerId && entity.remembered === undefined && (entity.health ?? 0) > 0;
  });
  useEffect(() => {
    const confirmation = confirmationRef.current;
    if (!confirmation) return;
    if (selectedAction !== "SelfDestruct") updateConfirmation(null);
    else if (!canSelfDestruct || confirmation.playerId !== effectivePlayerId) cancelConfirmation();
  }, [selectedAction, canSelfDestruct, effectivePlayerId]);
  const canJettisonCargo = !!effectivePlayerId && selectedEntities.length > 0 && selectedEntities.every(id => {
    const entity = entities.find(e => String(e.id) === id);
    const def = contentManager.getEntityType(entity?.entity_type_id ?? "");
    return entity?.owner_player_id === effectivePlayerId
      && entity.remembered === undefined && (entity.health ?? 0) > 0
      && (def?.speed ?? 0) > 0 && !def?.depot
      && Object.values(def?.max_capacity ?? {}).some(capacity => capacity > 0)
      && (entity.resources ?? []).some(resource => resource.amount > 0);
  });
  const carrierEntity = entities.find((e) => String(e.id) === firstId);
  const carrierDef = contentManager.getEntityType(idToType.get(firstId) ?? "");
  const canColonize = selectedEntities.length === 1 && !!effectivePlayerId
    && carrierEntity?.owner_player_id === effectivePlayerId && !carrierEntity.remembered
    && (carrierEntity.health ?? 0) > 0 && !!carrierDef?.colonizes;
  useEffect(() => {
    if (selectedAction === "Colonize" && !canColonize) actions.setSelectedAction(null);
  }, [selectedAction, canColonize]);
  const hoveredTarget = selectedAction === "Colonize" && selectors.hoveredEntity
    ? entities.find(entity => String(entity.id) === String(selectors.hoveredEntity?.id)) : undefined;
  const colonizeTargetBlocker = hoveredTarget
    ? colonizeBlocker(carrierEntity, hoveredTarget, carrierDef, effectivePlayerId) : null;
  const colonizeSelectionText = selectedAction !== "Colonize" ? "" : hoveredTarget
    ? colonizeTargetBlocker === null ? `Click to colonize planet #${hoveredTarget.id}.` : colonizeReasonText(colonizeTargetBlocker)
    : hasColonizeTarget(carrierEntity, entities, carrierDef, effectivePlayerId)
      ? "Select a neutral blue planet in range."
      : "No eligible planet in range. Move the habitat closer to a neutral blue planet.";
  const canResupply = selectedEntities.length > 0 && selectedEntities.every(id => {
    const def = contentManager.getEntityType(idToType.get(id) ?? "");
    return Object.values(def?.max_capacity ?? {}).some(capacity => capacity > 0);
  });
  const canTransport = selectedEntities.length === 1 && (carrierDef?.speed ?? 0) > 0 && (carrierDef?.collector != null && (carrierDef.collector.transport_rate_per_second ?? 8) > 0);
  const transportSelection = deliverySelection?.kind === "Transport" ? deliverySelection : null;
  const deliveryEntity = transportSelection
    ? entities.find((e) => String(e.id) === transportSelection.donorId) : carrierEntity;
  const deliveryDef = contentManager.getEntityType(deliveryEntity?.entity_type_id ?? "");
  const deliveryAmounts = new Map<string, number>();
  for (const entry of deliveryEntity?.resources ?? []) {
    const available = transferableResourceAmount(deliveryEntity, deliveryDef, entry.resource_type);
    if (available > 0 && (!transportSelection || (carrierDef?.max_capacity?.[entry.resource_type] ?? 0) > 0)) deliveryAmounts.set(entry.resource_type, available);
  }
  if (transportSelection) {
    for (const resource of transportSelection.resourceTypeIds) {
      if (!deliveryAmounts.has(resource)) deliveryAmounts.set(resource, 0);
    }
  }
  const deliveryOptions = [...deliveryAmounts.keys()].sort((a, b) =>
    (contentManager.getResourceType(a)?.order ?? 0) - (contentManager.getResourceType(b)?.order ?? 0)
    || a.localeCompare(b));
  const canDeliver = selectedEntities.length === 1 && (carrierDef?.speed ?? 0) > 0
    && (carrierEntity?.resources ?? []).some(resource => transferableResourceAmount(carrierEntity, carrierDef, resource.resource_type) > 0);
  const toggleDeliveryResource = (resource: string) => {
    const current = deliverySelection?.resourceTypeIds ?? [];
    if (transportSelection) {
      actions.setSelectedAction({ ...transportSelection, resourceTypeIds: current.includes(resource) ? [] : [resource] });
      return;
    }
    actions.setSelectedAction({ ...deliverySelection, kind: deliverySelection?.kind ?? "Deliver", resourceTypeIds: current.includes(resource)
      ? current.filter((id) => id !== resource) : [...current, resource] });
  };
  const availableActions = getActionsForEntity(firstId);
  const isSelectedEntityBuilding = selectedEntities.length === 1 &&
    ["build", "upgrade", "colonize", "research"].includes((idToActiveIntent.get(firstId)?.kind ?? "").toLowerCase());

  useEffect(() => {
    const source = Symbol("selected build entity");
    if (isSelectedEntityBuilding) buildProgressStore.setIds(source, [firstId]);
    return () => buildProgressStore.removeSource(source);
  }, [firstId, isSelectedEntityBuilding]);

  useEffect(() => {
    if (!isSelectedEntityBuilding || !buildStateById[firstId]) return;
    // Rendered outside a browser (test renderer, SSR) there is no animation frame
    // API; skip the paint metric instead of throwing during the effect or cleanup.
    if (typeof window === "undefined" || typeof window.requestAnimationFrame !== "function") return;
    const frame = window.requestAnimationFrame(() => {
      buildProgressMetrics.recordPanelPaint(buildStateById[firstId]?.progress_updated_at_unix_ms);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [buildStateById, firstId, isSelectedEntityBuilding]);

  const activateEntityAction = (id: EntityActionId) => {
    const val = legacyKind[id];
    if (val === "Colonize" && !canColonize) return;
    if (val === "SelfDestruct") {
      if (!canSelfDestruct || !effectivePlayerId) return;
      updateConfirmation(createSelfDestructConfirmation(selectedIdsKey, effectivePlayerId));
      actions.setSelectedAction(val);
      return;
    }
    if (confirmationRef.current) updateConfirmation(null);
    if (val === "JettisonCargo") {
      if (!canJettisonCargo) return;
      actions.setSelectedAction(null);
      for (const id of selectedEntities) intentQueue.handleJettisonCargoCommand(Number(id));
      return;
    }
    if (actionKind === val) {
      actions.setSelectedAction(null);
      return;
    }
    if (val === "Collect") {
      if (collectOptions.length === 0) return;
      if (collectOptions.length === 1) {
        panelActions["collect.chooseResource"](collectOptions[0]);
        return;
      }
    }
    actions.setSelectedAction(val === "Deliver" || val === "Transport" || val === "Resupply"
      ? { kind: val, resourceTypeIds: [] } : val);
  };

  const selectedType = idToType.get(firstId) ?? "";
  const upgradeOptions = useMemo(
    () => selectedEntities.length === 1
      ? contentManager.getEntityType(selectedType)?.upgrades ?? []
      : [],
    [selectedEntities.length, selectedType, contentRevision],
  );
  const researchOptions = useMemo(
    () => selectedEntities.length === 1
      ? contentManager.getEntityType(selectedType)?.researches ?? []
      : [],
    [selectedEntities.length, selectedType, contentRevision],
  );
  const collectOptions = useMemo(() => {
    if (selectedEntities.length === 0) return [];
    const supported = selectedEntities.map((id) =>
      new Set(contentManager.getEntityType(idToType.get(id) ?? "")?.collector?.collects ?? []),
    );
    if (supported.some((types) => types.size === 0)) return [];
    return [...supported[0]].filter((type) => supported.every((types) => types.has(type))).sort();
  }, [selectedEntities, selectedIdsKey, idToType]);
  const startCollection = (assignment: { resourceTypeId?: string; nearestCompatible: boolean }) => {
    actions.setSelectedAction(null);
    for (const id of selectedEntities) {
      const entityIdNum = Number(id);
      if (Number.isFinite(entityIdNum)) {
        intentQueue.handleCollectCommand(entityIdNum, assignment, "REPLACE_ACTIVE");
      }
    }
  };
  const canAffordCosts = (entityId: string, costs: Record<string, number>) =>
    canAffordAction(entityId, entities, entityTypes, costs);
  const canAfford = (entityTypeId: string, entityIds = selectedEntities) => {
    const costs = contentManager.getEntityType(entityTypeId)?.build_cost ?? {};
    return entityIds.length > 0 && entityIds.every((id) => canAffordCosts(id, costs));
  };
  const startBuild = (entityTypeId: string, append: boolean) => {
    if (!buildOptions.some((option) => option.entity_type_id === entityTypeId) || (!append && !canAfford(entityTypeId))) return;
    actions.setSelectedAction(null);
    for (const id of selectedEntities) {
      const entityId = Number(id);
      if (Number.isSafeInteger(entityId)) intentQueue.handleBuildCommand(entityId, entityTypeId, append);
    }
  };
  const startUpgrade = (entityTypeId: string) => {
    if (!canAfford(entityTypeId, [firstId])) return;
    actions.setSelectedAction(null);
    const entityId = Number(firstId);
    if (Number.isFinite(entityId)) intentQueue.handleUpgradeCommand(entityId, entityTypeId);
  };
  const startResearch = (technologyId: string) => {
    const costs = contentManager.getContent()?.technologies?.[technologyId]?.research_cost ?? {};
    if (!canAffordCosts(firstId, costs)) return;
    actions.setSelectedAction(null);
    const entityId = Number(firstId);
    if (Number.isFinite(entityId)) intentQueue.handleResearchCommand(entityId, technologyId);
  };

  const panelActions = {
    "build.chooseBlueprint": startBuild,
    "upgrade.chooseBlueprint": startUpgrade,
    "research.chooseTechnology": startResearch,
    "collect.chooseResource": (resourceTypeId: string) => startCollection({ resourceTypeId, nearestCompatible: false }),
    "collect.chooseNearest": () => startCollection({ nearestCompatible: true }),
    "transfer.toggleResource": toggleDeliveryResource,
    "deliver.selectAllResources": (selection: NonNullable<typeof deliverySelection>) => {
      actions.setSelectedAction({ ...selection, resourceTypeIds: deliveryOptions });
    },
    "assign.useAutomaticDepot": () => {
      selectedEntities.forEach(id => intentQueue.handleAssignCommand(Number(id), 0));
      actions.setSelectedAction(null);
    },
    "selection.selectOnly": (id: string) => actions.setSelection([id]),
  };

  const confirmSelfDestructLetter = (key: string) => {
    const confirmation = confirmationRef.current;
    if (!confirmation || selectedAction !== "SelfDestruct") return;
    if (confirmation.selectionKey !== selectedIdsKey || confirmation.playerId !== effectivePlayerId || !canSelfDestruct) {
      cancelConfirmation();
      return;
    }
    const next = advanceSelfDestructConfirmation(confirmation, key);
    if (!next || next === "confirmed") cancelConfirmation();
    else updateConfirmation(next);
    if (next === "confirmed") {
      for (const id of selectedEntities) intentQueue.handleSelfDestructCommand(Number(id));
    }
  };

  useEffect(() => {
    if (selectedAction !== "SelfDestruct" || !selfDestructConfirmation) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!confirmationRowRef.current?.contains(event.target as Node)) cancelConfirmation();
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => document.removeEventListener("pointerdown", onPointerDown, true);
  }, [selectedAction, selfDestructConfirmation]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!bootReadyRef.current || !gameConnection.check() || event.defaultPrevented) return;
      if (selectedAction === "SelfDestruct" && confirmationRef.current) {
        if (event.key === "Shift" || event.key === "Control" || event.key === "Alt" || event.key === "Meta") return;
        event.preventDefault();
        event.stopImmediatePropagation();
        if (!event.repeat) {
          if (event.key === "Escape") cancelConfirmation();
          else confirmSelfDestructLetter(event.key.toLowerCase());
        }
        return;
      }
      if (lookupHudKey("mode", event.key) === "mode.cancel" && selectedAction) {
        event.preventDefault();
        actions.setSelectedAction(null);
        return;
      }
      const target = event.target as HTMLElement | null;
      if (!selectedEntities.length || target?.closest?.("input, textarea, [contenteditable=true]")
        || event.ctrlKey || event.metaKey || event.altKey) return;

      const key = event.key.toLowerCase();
      const id = lookupHudKey("entity", key);
      const shortcut = id && availableActions.find(action => action.id === id && action.enabled !== false);
      const shortcutKind = shortcut && legacyKind[shortcut.id];
      // A different Build/Upgrade picker takes priority over any option slot.
      if (shortcut && (shortcutKind === "Build" || shortcutKind === "Upgrade") && actionKind !== shortcutKind) {
        event.preventDefault();
        if (!event.repeat) activateEntityAction(shortcut.id);
        return;
      }

      const transfer = deliverySelection && lookupHudKey("transfer", key);
      if (deliverySelection && transfer) {
        event.preventDefault();
        if (event.repeat) return;
        if (transfer.id === "deliver.selectAllResources") {
          // Transport reserves this key without selecting all resources.
          if (!transportSelection) panelActions[transfer.id](deliverySelection);
        } else {
          const resource = deliveryOptions[transfer.slot];
          if (resource) panelActions["transfer.toggleResource"](resource);
        }
        return;
      }

      const option = lookupHudKey("option", key);
      const index = option?.id === "picker.optionSlot" ? option.slot : -1;
      if (actionKind === "Collect" && (option?.id === "collect.chooseNearest" || collectOptions[index])) {
        event.preventDefault();
        if (!event.repeat) {
          if (option?.id === "collect.chooseNearest") panelActions[option.id]();
          else panelActions["collect.chooseResource"](collectOptions[index]);
        }
        return;
      }
      if (actionKind === "Build" && buildOptions[index]) {
        event.preventDefault();
        if (!event.repeat) panelActions["build.chooseBlueprint"](buildOptions[index].entity_type_id, event.shiftKey);
        return;
      }
      if (actionKind === "Upgrade" && upgradeOptions[index]) {
        event.preventDefault();
        if (!event.repeat) panelActions["upgrade.chooseBlueprint"](upgradeOptions[index].entity_type_id);
        return;
      }
      if (shortcut && !(hasOpenPicker && (shortcutKind === "JettisonCargo" || shortcutKind === "SelfDestruct"))) {
        event.preventDefault();
        if (!event.repeat) activateEntityAction(shortcut.id);
      }
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    return () => window.removeEventListener("keydown", onKeyDown, { capture: true });
  });

  if (!selectedEntities?.length) return null;

  return (
    <div
      className="fixed inset-x-4 bottom-1 z-50"
      ref={statusBarRef}
    >
      <div className="flex h-full w-full flex-col rounded-t-lg border border-b-0 border-white/15 bg-black/88 shadow-2xl backdrop-blur-sm">
        {selectedEntities.length > 0 ? (
          <div className="px-3 pb-5 pt-3">
            <ul className="text-xs space-y-1">
              {selectedEntities.length > 1
                ? selectedEntities.map((id) => (
                    <li key={id} className="flex items-center gap-3">
                      <button
                        type="button"
                        className="cursor-pointer font-mono hover:underline focus-visible:underline"
                        onClick={() => panelActions[gestureId("panel", "selectOnly")](id)}
                        aria-label={`Select only ${idToType.get(id) ?? "entity"} (id: ${id})`}
                      >
                        {idToType.get(id) ?? "—"}
                      </button>
                      <span className="font-mono text-muted-foreground">id: {id}</span>
                      <MaintenanceCosts entityTypeId={idToType.get(id) ?? ""} />
                      {entities.find(e => String(e.id) === id) && <CollectionAssignment entity={entities.find(e => String(e.id) === id)!} />}
                    </li>
                  ))
                : selectedEntities.map((id) => {
                const pos = idToPos.get(id);
                const entityTypeId = idToType.get(id) ?? "—";
                const health = idToHealth.get(id);
                const entityDef = contentManager.getEntityType(entityTypeId);
                const maxHealth = entityDef?.health;
                const selected = entities.find(e => String(e.id) === id);
                const supply = selected?.supply;
                const source = actionResourceSource(id, entities, entityTypes);
                const activeIntent = idToActiveIntent.get(id);
                const collectorState = idToCollectorState.get(id);
                const buildState = buildStateById[id];
                const shortIntentId = activeIntent?.intentId
                  ? `${activeIntent.intentId.slice(0, 8)}...`
                  : "—";
                const startedTick = Number.isFinite(activeIntent?.startedTick as number)
                  ? String(activeIntent?.startedTick)
                  : "—";
                const moveTarget = activeIntent?.moveTarget
                  ? `${activeIntent.moveTarget.x.toFixed(1)}, ${activeIntent.moveTarget.y.toFixed(1)}`
                  : "—";
                return (
                  <li key={id} className="flex items-center justify-between gap-4">
                    <span className="font-mono">{entityTypeId}</span>
                    <span className="font-mono">id: {id}</span>
                    <MaintenanceCosts entityTypeId={entityTypeId} />
                    <span className="font-mono text-muted-foreground">
                      {entityDef?.depot ? `depot · service radius ${entityDef.depot_range}` : `depot: ${source?.id ?? "none"}`}
                      {source ? ` · stock: ${(source.resources ?? []).map(r => `${r.resource_type} ${r.amount.toFixed(1)}`).join(", ")}` : ""}
                      {source && isHubDepot(entityTypes[source.entity_type_id ?? ""])
                        ? ` · spendable: ${resourceDisplayKeys(source, entities, entityTypes, contentManager.getContent()?.resource_types ?? {}).map(resource =>
                          `${resource} ${spendableResourceAmount(source, resource, entities, entityTypes).toFixed(1)}`).join(", ")}`
                        : ""}
                    </span>
                    {selected && <CollectionAssignment entity={selected} />}
                    {selected && planetColonizableHint(selected, entities, id => contentManager.getEntityType(id), effectivePlayerId)
                      && <span className="font-mono text-muted-foreground">Colonizable: select your habitat in range, then Colonize.</span>}
                    {supply?.waiting_for && <span className="font-mono text-amber-300">{supply.waiting_for} paused: missing {supply.missing_resources.join(", ")}{!supply.depot_id ? " · no depot in range" : ""}</span>}
                    <span className="font-mono text-muted-foreground">
                      {pos ? `x: ${pos.x.toFixed(1)}, y: ${pos.y.toFixed(1)}` : "pos: —"}
                    </span>
                    {health !== undefined && typeof maxHealth === "number" && maxHealth > 0 && (
                      <span className="font-mono text-muted-foreground">
                        health: {health.toFixed(1)} / {maxHealth.toFixed(1)}
                      </span>
                    )}
                    <span className="font-mono text-muted-foreground">
                      intent: {activeIntent?.kind ?? "idle"}
                    </span>
                    <span className="font-mono text-muted-foreground">
                      iid: {shortIntentId}
                    </span>
                    <span className="font-mono text-muted-foreground">
                      tick: {startedTick}
                    </span>
                    {(activeIntent?.kind === "move" || activeIntent?.kind === "convoy" || activeIntent?.kind === "sentry") && (
                      <span className="font-mono text-muted-foreground">
                        target: {moveTarget}
                      </span>
                    )}
                    {["build", "upgrade", "colonize", "research"].includes(activeIntent?.kind ?? "") && (
                      <span className="font-mono text-muted-foreground">
                        {activeIntent?.kind === "colonize" ? "Colonization channel running:" : activeIntent?.kind === "upgrade" ? "upgrading to" : activeIntent?.kind === "research" ? "researching" : "building"} {activeIntent?.kind === "colonize" && activeIntent.colonizePlanetEntityId ? `#${activeIntent.colonizePlanetEntityId}` : buildState?.blueprint_id ?? ""} {typeof buildState?.progress === "number" ? `${(buildState.progress * 100).toFixed(0)}%` : ""}
                      </span>
                    )}
                    {activeIntent?.kind === "colonize" && <progress aria-label="Colonization progress" max={1} value={buildState?.progress ?? 0} />}
                    {activeIntent?.transfer && <span className="font-mono text-muted-foreground">{activeIntent.transfer.donorId} → {activeIntent.transfer.targetId} ({activeIntent.transfer.resourceTypeIds.join(", ")})</span>}
                    {activeIntent?.kind === "transport" && activeIntent.transfer && (
                      <span className="font-mono text-muted-foreground">shipment: {activeIntent.transfer.resourceTypeIds.map((resource) => {
                        const inventory = transferableResourceAmount(entities.find((entity) => String(entity.id) === id), entityDef, resource);
                        return `${resource} ${inventory.toFixed(1)}`;
                      }).join(", ")}</span>
                    )}
                    {(activeIntent?.kind === "transport" || activeIntent?.kind === "collect" || activeIntent?.kind === "resupply") && collectorState && (
                      <span className="font-mono text-muted-foreground">{collectorState.activity.replaceAll("_", " ")}{collectorState.activity === "waiting_for_resupply" ? `: missing ${collectorState.resource_type}` : ""}</span>
                    )}
                    {collectorState && (
                      <span className="font-mono text-muted-foreground">
                        rate: {collectorState.effective_rate_per_second.toFixed(1)}/s
                      </span>
                    )}
                  </li>
                );
                })}
            </ul>
            {colonizeStatus && colonizeStatus.state !== "running" && <div role="status" className="mt-2 text-xs text-muted-foreground">
              {colonizeStatus.state === "completed" ? "Colonization completed (confirmed by server)."
                : `${formatMessage({ kind: "colonize-status", detail: colonizeStatus }).title}: ${formatMessage({ kind: "colonize-status", detail: colonizeStatus }).message}`}
            </div>}
            {/* Actions row */}
            <div className="mt-2 flex items-center gap-2">
              {availableActions.map((a) => (
                <AvailableAction
                  key={a.id}
                  action={a}
                  active={legacyKind[a.id] === actionKind}
                  onActivate={activateEntityAction}
                />
              ))}
            </div>
            {selectedAction === "Colonize" && <div role="status" className="mt-2 border-t border-white/10 pt-2 text-xs text-muted-foreground">
              Colonize: {colonizeSelectionText} The habitat is consumed on server-confirmed completion; no resources charged. [{cancelHint}] cancel
            </div>}
            {selectedAction === "SelfDestruct" && selfDestructConfirmation
              && selfDestructConfirmation.selectionKey === selectedIdsKey
              && selfDestructConfirmation.playerId === effectivePlayerId && canSelfDestruct && (
              <div ref={confirmationRowRef} className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">Confirm self-destruct sequence:</span>
                {selfDestructConfirmation.words.map((word, index) => (
                  <button key={index} type="button"
                    onClick={() => index === confirmationRef.current?.index
                      ? confirmSelfDestructLetter(word[0]!) : cancelConfirmation()}
                    className={`rounded border px-2 py-1 ${index === selfDestructConfirmation.index
                      ? "border-primary bg-primary text-primary-foreground"
                      : "border-border bg-muted text-muted-foreground"}`}>
                    [{word[0]}] {word}
                  </button>
                ))}
                <span className="text-muted-foreground">[Esc] cancel</span>
              </div>
            )}
            {selectedAction === "Assign" && <div className="mt-2 text-xs text-muted-foreground">
              Click a friendly depot to assign collection deliveries. Solar collectors require coverage; workers travel to the depot.
              <button type="button" className="ml-2 rounded border px-2 py-1" onClick={() => panelActions[gestureId("panel", "automaticDepot")]()}>Use automatic destination</button> · [{cancelHint}] cancel
            </div>}
            {resupplySelection && <div className="mt-2 text-xs text-muted-foreground">
              Click a friendly depot to fill all resources to carrying capacity · Shift-click to queue · [{cancelHint}] cancel
            </div>}
            {deliverySelection && (
              <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">{transportSelection ? `Transport${transportSelection.donorId ? ` from ${transportSelection.donorId}` : ""}:` : "Deliver:"}</span>
                {!transportSelection && <button type="button" className="rounded border border-border bg-muted px-2 py-1 hover:bg-accent disabled:opacity-40"
                  onClick={() => panelActions[gestureId("panel", "selectAll")](deliverySelection)}>
                  [{hudKeys.selectAll.toUpperCase()}]ll
                </button>}
                {deliveryOptions.map((resource, index) => (
                  <button key={resource} type="button"
                    aria-pressed={deliverySelection.resourceTypeIds.includes(resource)}
                    onClick={() => panelActions[gestureId("panel", "toggleResource")](resource)}
                    className={`rounded border px-2 py-1 ${deliverySelection.resourceTypeIds.includes(resource)
                      ? "border-primary bg-primary text-primary-foreground" : "border-border bg-muted hover:bg-accent"}`}>
                    {index < hudKeys.resourceSlots.length ? `[${hudKeys.resourceSlots[index]}] ` : ""}{contentManager.getResourceType(resource)?.display_name ?? resource}
                    {` (${(deliveryAmounts.get(resource) ?? 0).toFixed(1)})`}
                  </button>
                ))}
                <span className="text-muted-foreground">{transportSelection && !transportSelection.donorId ? "Click a friendly source depot"
                  : deliverySelection.resourceTypeIds.length ? "Click a friendly destination depot" : deliveryOptions.length ? "Select a resource first" : "Donor has no compatible resources available"} · [{cancelHint}] cancel</span>
              </div>
            )}
            {selectedAction === "Collect" && (
              <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">Collect:</span>
                <button
                  type="button"
                  onClick={() => panelActions[gestureId("panel", "nearest")]()}
                  className="rounded border border-border bg-muted px-2 py-1 hover:bg-accent"
                >
                  [{hudKeys.nearest}] nearest
                </button>
                {collectOptions.map((resourceType, index) => (
                  <button
                    key={resourceType}
                    type="button"
                    onClick={() => panelActions[gestureId("panel", "collectOption")](resourceType)}
                    className="rounded border border-border bg-muted px-2 py-1 hover:bg-accent"
                  >
                    [{hudKeys.optionSlots[index]}] {contentManager.getResourceType(resourceType)?.display_name ?? resourceType}
                  </button>
                ))}
                <span className="text-muted-foreground">[{cancelHint}] cancel</span>
              </div>
            )}
            {selectedAction === "Build" && (
              <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">Build:</span>
                {buildOptions.map((option, index) => {
                  const costs = contentManager.getEntityType(option.entity_type_id)?.build_cost ?? {};
                  const enabled = canAfford(option.entity_type_id);
                  const costText = Object.entries(costs).map(([resource, amount]) => `${amount} ${resource}`).join(", ");
                  return (
                    <button
                      key={option.entity_type_id}
                      type="button"
                      disabled={!enabled}
                      onClick={event => panelActions[gestureId("panel", "buildOption")](option.entity_type_id, event.shiftKey)}
                      className={enabled ? "rounded border border-border bg-muted px-2 py-1 hover:bg-accent" : "cursor-not-allowed rounded border border-border bg-muted/50 px-2 py-1 text-muted-foreground"}
                    >
                      [{hudKeys.optionSlots[index]?.toUpperCase()}] {option.entity_type_id} — {costText}
                    </button>
                  );
                })}
                <span className="text-muted-foreground">[{cancelHint}] cancel</span>
              </div>
            )}
            {selectedAction === "Upgrade" && (
              <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">Upgrade:</span>
                {upgradeOptions.map((option, index) => {
                  const costs = contentManager.getEntityType(option.entity_type_id)?.build_cost ?? {};
                  const enabled = canAfford(option.entity_type_id, [firstId]);
                  const costText = Object.entries(costs).map(([resource, amount]) => `${amount} ${resource}`).join(", ");
                  return (
                    <button
                      key={option.entity_type_id}
                      type="button"
                      disabled={!enabled}
                      onClick={() => panelActions[gestureId("panel", "upgradeOption")](option.entity_type_id)}
                      className={enabled ? "rounded border border-border bg-muted px-2 py-1 hover:bg-accent" : "cursor-not-allowed rounded border border-border bg-muted/50 px-2 py-1 text-muted-foreground"}
                    >
                      [{hudKeys.optionSlots[index]?.toUpperCase()}] {option.entity_type_id} — {costText}
                    </button>
                  );
                })}
                <span className="text-muted-foreground">[{cancelHint}] cancel</span>
              </div>
            )}
            {selectedAction === "Research" && (
              <div className="mt-2 flex flex-wrap items-center gap-2 border-t border-white/10 pt-2 text-xs">
                <span className="text-muted-foreground">Research:</span>
                {researchOptions.map((technologyId) => {
                  const technology = contentManager.getContent()?.technologies?.[technologyId];
                  const costs = technology?.research_cost ?? {};
                  const enabled = canAffordCosts(firstId, costs);
                  const costText = Object.entries(costs).map(([resource, amount]) => `${amount} ${resource}`).join(", ");
                  return <button key={technologyId} type="button" disabled={!enabled} onClick={() => panelActions[gestureId("panel", "researchOption")](technologyId)} className={enabled ? "rounded border border-border bg-muted px-2 py-1 hover:bg-accent" : "cursor-not-allowed rounded border border-border bg-muted/50 px-2 py-1 text-muted-foreground"}>{technology?.display_name ?? technologyId} — {costText}</button>;
                })}
                <span className="text-muted-foreground">[{cancelHint}] cancel</span>
              </div>
            )}
          </div>
        ) : (
          <div className="p-3 text-xs">No entities selected</div>
        )}
      </div>
    </div>
  );
}
