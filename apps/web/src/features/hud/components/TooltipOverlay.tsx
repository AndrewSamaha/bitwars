// TooltipOverlay.tsx

import { useEffect, useState, useSyncExternalStore } from "react";
import * as PIXI from "pixi.js";
import { CollectionAssignment } from "./CollectionAssignment";
import { game } from "@/features/gamestate/world";
import { planetColonizableHint } from "@/features/hud/colonizeTargets";
import { useSession } from "@/features/users/components/identity/SessionContext";
import { useHUD } from "./HUDContext";
import { usePlayer } from "@/features/users/components/identity/PlayerContext";
import { contentManager } from "@/features/content/contentManager";
import { GAMESTATE_UPDATED_EVENT, type GameStateUpdatedDetail } from "@/features/gamestate/events";

export function TooltipOverlay() {
  const { selectors: { hoveredEntity, app } } = useHUD();
  const { player } = usePlayer();
  const { effectivePlayerId } = useSession();
  useSyncExternalStore(contentManager.subscribe, contentManager.getContentVersion, () => "");
  const [pos, setPos] = useState<{x:number;y:number}|null>(null);
  const [playerNamesById, setPlayerNamesById] = useState<Record<string, string>>({});
  const [, forceRerender] = useState(0);

  useEffect(() => {
    let mounted = true;

    const loadPlayerNames = async () => {
      const names: Record<string, string> = {};
      if (player?.id && player.name) names[player.id] = player.name;

      try {
        const res = await fetch("/api/players/getActive", {
          method: "GET",
          headers: { Accept: "application/json" },
          cache: "no-store",
        });
        if (res.ok) {
          const activePlayers = (await res.json()) as Array<{ id?: unknown; name?: unknown }>;
          if (Array.isArray(activePlayers)) {
            for (const activePlayer of activePlayers) {
              if (typeof activePlayer.id === "string" && typeof activePlayer.name === "string") {
                names[activePlayer.id] = activePlayer.name;
              }
            }
          }
        }
      } catch {
        // The current player name is still available if the active-player lookup fails.
      }

      if (mounted) setPlayerNamesById(names);
    };

    void loadPlayerNames();
    return () => {
      mounted = false;
    };
  }, [player?.id, player?.name]);

  useEffect(() => {
    if (!app) return;
    if (!hoveredEntity) {
        setPos(null);
        return;
    }
    if (hoveredEntity.pos === undefined) {
        setPos(null);
        return;
    }
    const container = (hoveredEntity as any).pixiContainer as PIXI.Container | undefined;
    if (!container) {
        setPos(null);
        return;
    }
    const localPoint = new PIXI.Point(0, -40);
    const globalPoint = container.toGlobal(localPoint);

    setPos({ x: globalPoint.x, y: globalPoint.y });

  }, [hoveredEntity, app]);

  const hoveredEntityId = hoveredEntity ? String((hoveredEntity as any).id ?? "") : "";
  useEffect(() => {
    if (!hoveredEntityId) return;
    const onGameStateUpdated = (event: Event) => {
      const changedIds = (event as CustomEvent<GameStateUpdatedDetail>).detail?.entityIds;
      if (hoveredEntity?.entity_type_id === "planet_blue" || !changedIds || changedIds.includes(hoveredEntityId)) {
        forceRerender((n) => (n + 1) % 1_000_000);
      }
    };
    window.addEventListener(GAMESTATE_UPDATED_EVENT, onGameStateUpdated);
    return () => window.removeEventListener(GAMESTATE_UPDATED_EVENT, onGameStateUpdated);
  }, [hoveredEntityId, hoveredEntity?.entity_type_id]);

  if (!hoveredEntity || !pos) {
    return null
  };
  const collectorState = (hoveredEntity as any).collector_state as
    | {
        activity?: string;
        resource_type?: string;
        effective_rate_per_second?: number;
      }
    | undefined;
  const activity = String(collectorState?.activity ?? "idle");
  const resourceType = String(collectorState?.resource_type ?? "");
  const effectiveRate = Number(collectorState?.effective_rate_per_second ?? 0);
  const ownerPlayerId = String((hoveredEntity as any).owner_player_id ?? "");
  const ownerPlayerName = playerNamesById[ownerPlayerId];
  const entityTypeId = String((hoveredEntity as any).entity_type_id ?? "");
  const health = Number((hoveredEntity as any).health);
  const maxHealth = contentManager.getEntityType(entityTypeId)?.health;
  const healthFraction = typeof maxHealth === "number" && maxHealth > 0 ? health / maxHealth : null;
  const inventory = ownerPlayerId === player?.id ? ((hoveredEntity as any).resources as Array<{resource_type: string; amount: number}> | undefined) : undefined;
  const capacities = (contentManager.getEntityType(entityTypeId) as any)?.max_capacity as Record<string, number> | undefined;
  const deposit = (hoveredEntity as any).resource_deposit as { amount: number; remaining: number } | null | undefined;
  const depositResource = contentManager.getEntityType(entityTypeId)?.resource_node?.resource_type;
  const remembered = hoveredEntity.remembered !== undefined;
  const colonizable = entityTypeId === "planet_blue" && planetColonizableHint(hoveredEntity,
    Array.from(game.world.with("id")), id => contentManager.getEntityType(id), effectivePlayerId);

  return (
    <div
      style={{
        position: "absolute",
        left: pos.x + 10,
        top: pos.y + 10,
        pointerEvents: "none",
        background: "rgba(12,12,16,0.9)",
        border: "1px solid rgba(255,255,255,0.1)",
        padding: 8,
        borderRadius: 6,
        fontSize: 12
      }}
    >
      {colonizable && <div className="text-xs text-muted-foreground">Colonizable: select your habitat in range, then Colonize.</div>}
      {remembered && <div><b>Last known</b></div>}
      {ownerPlayerName && <div><b>owner:</b> {ownerPlayerName}</div>}
      <div><b>{entityTypeId || "—"}</b></div>
      <div><b>id:</b> {(hoveredEntity as any).id}</div>
      {ownerPlayerId === player?.id && <CollectionAssignment entity={hoveredEntity} tooltip />}
      {Number.isFinite(health) && (
        <div>
          <b>health:</b> {health.toFixed(1)}
          {typeof maxHealth === "number" && maxHealth > 0
            ? ` / ${maxHealth.toFixed(1)} (${Math.round(Math.min(1, Math.max(0, healthFraction ?? 0)) * 100)}%)`
            : ""}
        </div>
      )}
      {!remembered && deposit && depositResource && (
        <div><b>{depositResource}:</b> {deposit.remaining.toFixed(1)} / {deposit.amount.toFixed(1)}</div>
      )}
      {ownerPlayerId === player?.id && Object.entries(capacities ?? {}).filter(([, capacity]) => capacity > 0).map(([resource_type, capacity]) => {
        const amount = inventory?.find((resource) => resource.resource_type === resource_type)?.amount ?? 0;
        return <div key={resource_type}><b>{resource_type}:</b> {Number(amount).toFixed(1)} / {capacity}</div>;
      })}
      {ownerPlayerId === player?.id && hoveredEntity.supply && <div><b>depot:</b> {String(hoveredEntity.supply.depot_id || "none")}
        {hoveredEntity.supply.waiting_for && ` · ${hoveredEntity.supply.waiting_for} paused: missing ${hoveredEntity.supply.missing_resources.join(", ")}`}</div>}
      <div><b>pos:</b> {Math.round(hoveredEntity.pos?.x ?? 0)}, {Math.round(hoveredEntity.pos?.y ?? 0)}</div>
      <div><b>vel:</b> {Math.round(hoveredEntity.vel?.x ?? 0)}, {Math.round(hoveredEntity.vel?.y ?? 0)}</div>
      {collectorState && <div><b>collector:</b> {activity}{resourceType ? ` (${resourceType})` : ""}</div>}
      {collectorState && (
        <div><b>rate:</b> {effectiveRate.toFixed(1)}/s</div>
      )}
    </div>
  );
}
