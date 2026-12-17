"use client";
import { useBoot } from "@/features/gamestate/components/BootContext";
import { gameConnection } from "@/features/gamestate/connection";
import { Application, Container, Graphics, RenderTexture, Sprite, Text } from "pixi.js";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { game, type Entity } from "@/features/gamestate/world";
import { buildProgressStore } from "@/features/build-state/buildProgressStore";
import { buildProgressMetrics } from "@/features/build-state/buildProgressMetrics";
import { TooltipOverlay } from "@/features/hud/components/TooltipOverlay";
import { CoordsOverlay } from "@/features/hud/components/CoordsOverlay";
import { FpsOverlay } from "@/features/hud/components/FpsOverlay";
import { colonizeBlocker } from "@/features/hud/colonizeTargets";
import { useHUD } from "@/features/hud/components/HUDContext";
import { gestureId, isPanCode, lookupStageKey, panCodes } from "@/features/input-actions";
import { useSession } from "@/features/users/components/identity/SessionContext";
import { createHoverIndicator, drawBuildArc, drawHealthArc } from "@/features/hud/graphics/hoverIndicator";
import { SELECTED_COLOR, CLEAN_COLOR, BACKGROUND_APP_COLOR } from "@/features/hud/styles/style";
import { intentQueue, type SendIntentParams } from "@/features/intent-queue/intentQueueManager";
import { collectionRouting } from "@/features/collection-routing/collectionRouting";
import { drawCollectionRoute } from "@/features/pixijs/renderer/collectionRoute";
import { reconcileEntityRenderEffects, reconcileWorldParticleFlowEffects } from "@/features/pixijs/effects/renderEffects";
import { drawEnemyHalo, shouldDrawEnemyHalo } from "@/features/pixijs/effects/particle_flow";
import { createDespawnExplosionSystem } from "@/features/pixijs/effects/despawnExplosion";
import { contentManager } from "@/features/content/contentManager";
import { COLONIZE_COMPLETED_EVENT, BUILD_COMPLETED_EVENT, CENTER_CAMERA_ON_ENTITY_EVENT, ENTITY_DETECTED_EVENT, ENTITY_EXPLODED_EVENT, dispatchCommandFeedback } from "@/features/gamestate/events";
import {
  createGameEntityVisual,
  createGameWorldContainer,
  loadGameEntityTextures,
  gameEntityBundleKey,
  setGameEntityVisualType,
  updateGameEntityVisual,
  type EntityVisual,
} from "@/features/pixijs/renderer/entityVisuals";
import { PLAYER_PALETTES, paletteForOwner } from "@/lib/playerPalettes";
import { gameEntityScale } from "@/features/pixijs/renderer/entityScale";
import { drawRadiationRanges } from "@/features/pixijs/renderer/radiationRanges";
import { minimapMemory } from "@/features/gamestate/minimapMemory";
import { getOwnedSensorSources, isInactiveChannel } from "@/features/pixijs/renderer/visibilityFog";
import { spreadMoveTargets } from "@/features/pixijs/utils/moveTargets";
import { selectEntitiesOfTypeInView } from "@/features/pixijs/utils/typeSelection";
import { minimapOffsetToWorld, worldToMinimapOffset } from "@/features/pixijs/utils/minimap";
import { subscribeToMinimapSoundPings } from "@/features/pixijs/utils/minimapSoundPings";
import { readCameraView, saveCameraView } from "@/features/pixijs/utils/cameraSession";
import {
  CELL_SIZE,
  SEED,
  getStarCountForCell,
  getStarForCell,
  getViewportWorldAABB,
} from "@/features/pixijs/utils/proceduralBackground";

const PAN_SPEED = 400;
const MIN_ZOOM = 0.010;
const MAX_ZOOM = 2;
const ZOOM_SENSITIVITY = 0.0015;

const NON_OWNED_TINT = 0x66_66_66;
const REMEMBERED_TINT = 0x8a_93_a3;
const MINIMAP_MY_COLOR = 0x44_aa_ff;
const MINIMAP_HOSTILE_COLOR = 0xef_44_44;
const MINIMAP_NEUTRAL_COLOR = 0x88_88_88;
const MINIMAP_STAR_YELLOW_COLOR = 0xff_dd_22;
const MINIMAP_PLANET_BLUE_COLOR = 0x44_cc_66;
const BUILD_PROGRESS_SCAN_MS = 500;
const FOG_COLOR = 0x40_44_4b;
const FOG_ALPHA = 0.20;
const FOG_ZOOM_SETTLE_MS = 150;
const FOG_ZOOM_UPDATE_INTERVAL_MS = 1000 / 30;
const SONAR_PING_DURATION_MS = 900;
const MINIMAP_NOTIFICATION_DURATION_MS = 2_500;

const [panLeftLetter, panLeftArrow] = panCodes["camera.panLeft"];
const [panRightLetter, panRightArrow] = panCodes["camera.panRight"];
const [panUpLetter, panUpArrow] = panCodes["camera.panUp"];
const [panDownLetter, panDownArrow] = panCodes["camera.panDown"];
type PanCode = (typeof panCodes)[keyof typeof panCodes][number];
const DEBUG_MOVE_INPUT = process.env.NEXT_PUBLIC_DEBUG_MOVE_INPUT === "1";

function isFocusInEditable(): boolean {
  const el = document.activeElement;
  return el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement;
}

function sameOrderedIds(left: readonly string[], right: readonly string[]): boolean {
  return left.length === right.length && left.every((id, index) => id === right[index]);
}

type DestinationMode = "Move" | "Sentry" | "Convoy";
const isDestinationMode = (mode: unknown): mode is DestinationMode => mode === "Move" || mode === "Sentry" || mode === "Convoy";
type DestinationActivation = { revision: number; mode: DestinationMode; ids: string[]; chain: boolean };

export default function GameStage() {
  const ref = useRef<HTMLDivElement>(null);
  const boot = useBoot();
  const bootReadyRef = useRef(boot.ready);
  bootReadyRef.current = boot.ready;
  const [ready, setReady] = useState<boolean>(game.ready);
  const [moveDebug, setMoveDebug] = useState<string>("idle");
  const { effectivePlayerId } = useSession();
  const {
    actions: { setHovered, setApp, clearApp, setCamera, setSelection, addSelection, removeSelection, setSelectedAction, setTerminalOpen },
    selectors,
    refs: { inputRef },
  } = useHUD();
  const latestSelectorsRef = useRef(selectors);
  const destinationActivationRef = useRef<DestinationActivation | null>(null);
  const destinationDismissPendingRef = useRef<DestinationActivation | null>(null);
  useLayoutEffect(() => {
    latestSelectorsRef.current = selectors;
  }, [selectors]);
  const { selectedAction, selectedEntities, actionRevision } = selectors;
  useLayoutEffect(() => {
    if (!isDestinationMode(selectedAction)) {
      destinationDismissPendingRef.current = null;
      destinationActivationRef.current = null;
      return;
    }
    if (destinationDismissPendingRef.current?.revision === actionRevision) return;
    destinationDismissPendingRef.current = null;
    const current = destinationActivationRef.current;
    if (current?.revision === actionRevision && current.mode === selectedAction && sameOrderedIds(current.ids, selectedEntities)) return;
    destinationActivationRef.current = { revision: actionRevision, mode: selectedAction, ids: [...selectedEntities], chain: false };
  }, [selectedAction, selectedEntities, actionRevision]);
  const myPlayerIdRef = useRef<string | null>(null);
  myPlayerIdRef.current = effectivePlayerId;
  const panKeysRef = useRef<Set<PanCode>>(new Set());

  useEffect(() => {
    let poll = window.setInterval(() => {
      if (game.ready) {
        setReady(true);
        window.clearInterval(poll);
      }
    }, 100);

    intentQueue.setSendCallback(async (params: SendIntentParams) => {
      if (!bootReadyRef.current || !gameConnection.check()) throw new Error("Game connection is unavailable");
      const payload =
        params.kind === "SelfDestruct"
          ? { type: "SelfDestruct", entity_id: params.entityId,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "JettisonCargo"
          ? { type: "JettisonCargo", entity_id: params.entityId,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Resupply"
          ? { type: "Resupply", entity_id: params.entityId, depot_id: params.depotId, target_amounts: params.targetAmounts,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Assign"
          ? { type: "Assign", entity_id: params.entityId, target_id: params.targetId,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Escort"
          ? { type: "Escort", entity_ids: params.entityIds, target_entity_id: params.targetEntityId,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Sentry"
          ? { type: "Sentry", entity_ids: params.entityIds, target: params.target,
              order_client_cmd_id: params.orderClientCmdId, client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Convoy"
          ? { type: "Convoy", entity_ids: params.entityIds, target: params.target,
              order_client_cmd_id: params.orderClientCmdId,
              client_cmd_id: params.clientCmdId, client_seq: params.clientSeq, policy: params.policy }
          : params.kind === "Move"
          ? {
              type: "Move",
              entity_id: params.entityId,
              target: params.target,
              ...(params.via?.length ? { via: params.via } : {}),
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            }
          : params.kind === "Collect" ? {
              type: "Collect",
              entity_id: params.entityId,
              ...(params.nearestCompatible
                ? { nearest_compatible: true }
                : { resource_type_id: params.resourceTypeId }),
              ...(params.travelPlan ? { travel_plan: {
                source_entity_id: params.travelPlan.sourceEntityId,
                depot_entity_id: params.travelPlan.depotEntityId,
                waypoint_ids: params.travelPlan.waypointIds,
                initial_waypoint_ids: params.travelPlan.initialWaypointIds,
                initial_to_depot: params.travelPlan.initialToDepot,
              } } : {}),
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : params.kind === "Build" ? {
              type: "Build",
              entity_id: params.entityId,
              blueprint_id: params.blueprintId,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : params.kind === "Colonize" ? {
              type: "Colonize",
              entity_id: params.entityId,
              planet_entity_id: params.planetEntityId,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : params.kind === "Upgrade" ? {
              type: "Upgrade",
              entity_id: params.entityId,
              target_entity_type_id: params.targetEntityTypeId,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : params.kind === "Research" ? {
              type: "Research",
              entity_id: params.entityId,
              technology_id: params.technologyId,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : params.kind === "Deliver" || params.kind === "Transport" ? {
              type: params.kind,
              donor_id: params.donorId,
              entity_id: params.entityId,
              target_id: params.targetId,
              resource_type_ids: params.resourceTypeIds,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            } : {
              type: "Repair",
              entity_id: params.entityId,
              target_id: params.targetId,
              client_cmd_id: params.clientCmdId,
              client_seq: params.clientSeq,
              policy: params.policy,
            };

      const response = await fetch('/api/v1/intent', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ ...payload, run_id: game.runId, as_player_id: myPlayerIdRef.current }),
      });
      if (!response.ok) throw new Error(`Intent request failed: ${response.status}`);
    });

    let cancelled = false;
    const initWorld = async () => {
        let renderContent = contentManager.getContent();
        if (!renderContent) throw new Error("Renderer requires accepted content");
        let textureCache = await loadGameEntityTextures(renderContent);
        if (cancelled) { textureCache.release(); return; }
        const updateMoveDebug = (message: string, payload?: Record<string, unknown>) => {
          if (!DEBUG_MOVE_INPUT) return;
          const suffix = payload ? ` ${JSON.stringify(payload)}` : "";
          setMoveDebug(`${message}${suffix}`);
        };
        const app = new Application();
        try {
          await app.init({
              background: BACKGROUND_APP_COLOR,
              resizeTo: window,
              antialias: true,
              resolution: window.devicePixelRatio || 1,
              autoDensity: true,
          });
        } catch (error) {
          textureCache.release();
          throw error;
        }
        if (cancelled) {
          app.destroy({ removeView: true }, { children: true, texture: false });
          textureCache.release();
          return;
        }
        setApp(app);
        ref.current!.appendChild(app.canvas);

        const worldContainer = createGameWorldContainer();
        worldContainer.sortableChildren = true;
        worldContainer.position.set(800, 500);
        app.stage.addChild(worldContainer);
        app.stage.eventMode = "static";
        app.stage.hitArea = app.screen;
        setCamera(worldContainer);

        const radiationRangeGraphics = new Graphics();
        radiationRangeGraphics.label = "radiationRanges";
        radiationRangeGraphics.eventMode = "none";
        radiationRangeGraphics.zIndex = -1_000_000;
        worldContainer.addChild(radiationRangeGraphics);
        const enemyHaloContainer = new Container();
        enemyHaloContainer.label = "enemyHalos";
        enemyHaloContainer.eventMode = "none";
        enemyHaloContainer.zIndex = -999_999;
        worldContainer.addChild(enemyHaloContainer);

        const laserContainer = new Container();
        laserContainer.label = "laserEffects";
        laserContainer.eventMode = "none";
        laserContainer.zIndex = 1_000_000;
        worldContainer.addChild(laserContainer);
        const particleFlowContainer = new Container();
        particleFlowContainer.label = "particleFlowEffects";
        particleFlowContainer.eventMode = "none";
        particleFlowContainer.zIndex = 1_000_001;
        worldContainer.addChild(particleFlowContainer);
        const sonarPingContainer = new Container();
        sonarPingContainer.label = "sonarPings";
        sonarPingContainer.eventMode = "none";
        sonarPingContainer.zIndex = 1_000_002;
        worldContainer.addChild(sonarPingContainer);
        const sonarPings: Array<{
          graphics: Graphics;
          position: { x: number; y: number };
          startedAt: number;
        }> = [];
        const minimapNotifications: Array<{
          entityId: string | null;
          position: { x: number; y: number };
          startedAt: number;
        }> = [];
        let latestMinimapNotification: (typeof minimapNotifications)[number] | null = null;
        const addMinimapNotification = (position: { x: number; y: number }, entityId?: number | string) => {
          const notification = {
            entityId: entityId === undefined ? null : String(entityId),
            position: { x: position.x, y: position.y },
            startedAt: performance.now(),
          };
          minimapNotifications.push(notification);
          latestMinimapNotification = notification;
        };
        const unsubscribeMinimapSoundPings = subscribeToMinimapSoundPings(addMinimapNotification);
        const onEntityDetected = (event: Event) => {
          const entity = (event as CustomEvent<Entity>).detail;
          if (!entity?.pos) return;
          const graphics = new Graphics();
          graphics.eventMode = "none";
          sonarPingContainer.addChild(graphics);
          sonarPings.push({
            graphics,
            position: { x: entity.pos.x, y: entity.pos.y },
            startedAt: performance.now(),
          });
        };
        window.addEventListener(ENTITY_DETECTED_EVENT, onEntityDetected);
        window.addEventListener(COLONIZE_COMPLETED_EVENT, onEntityDetected);
        window.addEventListener(BUILD_COMPLETED_EVENT, onEntityDetected);
        const renderSonarPings = (nowMs: number) => {
          for (let index = sonarPings.length - 1; index >= 0; index -= 1) {
            const ping = sonarPings[index];
            const progress = (nowMs - ping.startedAt) / SONAR_PING_DURATION_MS;
            if (progress >= 1) {
              ping.graphics.destroy();
              sonarPings.splice(index, 1);
              continue;
            }
            const cameraScale = worldContainer.scale.x;
            ping.graphics
              .clear()
              .circle(ping.position.x, ping.position.y, (10 + progress * 90) / cameraScale)
              .stroke({ color: 0x67_e8_f9, width: 2.5 / cameraScale, alpha: (1 - progress) ** 2 });
          }
        };
        const lasers: Array<{
          graphics: Graphics;
          origin: { x: number; y: number };
          target: { x: number; y: number };
          startedAt: number;
        }> = [];
        const LASER_TRAVEL_MS = 130;
        const LASER_TRAIL_FRACTION = 0.28;
        const onLaserShot = (event: Event) => {
          const detail = (event as CustomEvent<{ origin?: { x: number; y: number }; target?: { x: number; y: number } }>).detail;
          if (!detail?.origin || !detail.target) return;
          const graphics = new Graphics();
          graphics.eventMode = "none";
          laserContainer.addChild(graphics);
          lasers.push({
            graphics,
            origin: detail.origin,
            target: detail.target,
            startedAt: performance.now(),
          });
        };
        window.addEventListener("bitwars:laser-shot", onLaserShot);
        const renderLasers = (nowMs: number) => {
          for (let index = lasers.length - 1; index >= 0; index -= 1) {
            const laser = lasers[index];
            const progress = (nowMs - laser.startedAt) / LASER_TRAVEL_MS;
            if (progress >= 1) {
              laser.graphics.destroy();
              lasers.splice(index, 1);
              continue;
            }
            const tail = Math.max(0, progress - LASER_TRAIL_FRACTION);
            const dx = laser.target.x - laser.origin.x;
            const dy = laser.target.y - laser.origin.y;
            laser.graphics
              .clear()
              .moveTo(laser.origin.x + dx * tail, laser.origin.y + dy * tail)
              .lineTo(laser.origin.x + dx * progress, laser.origin.y + dy * progress)
              .stroke({ color: 0xff_3b_81, width: 10, alpha: 1 - progress * 0.35 });
          }
        };

        const despawnExplosions = createDespawnExplosionSystem(worldContainer);
        const onEntityExploded = (event: Event) => {
          const entity = (event as CustomEvent<Entity>).detail;
          if (!entity) return;
          despawnExplosions.explode(entity);
        };
        window.addEventListener(ENTITY_EXPLODED_EVENT, onEntityExploded);

        const renderRadiationRanges = () => {
          radiationRangeGraphics.clear();
          for (const entity of game.world.with("pos", "entity_type_id").without("remembered")) {
            if (isInactiveChannel(entity.active_intent_kind)) continue;
            const sources = contentManager.getEntityType(entity.entity_type_id ?? "")?.radiation_sources;
            drawRadiationRanges(radiationRangeGraphics, sources, entity.pos.x, entity.pos.y);
          }
        };

        let cameraRunId = "";
        let cameraPlayerId: string | null = null;
        let cameraInitialized = false;
        const saveCamera = () => {
          if (!cameraInitialized || !cameraRunId || !cameraPlayerId) return;
          const zoom = worldContainer.scale.x;
          saveCameraView(cameraRunId, cameraPlayerId, {
            x: (app.screen.width / 2 - worldContainer.position.x) / zoom,
            y: (app.screen.height / 2 - worldContainer.position.y) / zoom,
            zoom,
          });
        };
        const onVisibilityChange = () => {
          if (document.visibilityState === "hidden") saveCamera();
        };
        window.addEventListener("pagehide", saveCamera);
        document.addEventListener("visibilitychange", onVisibilityChange);
        const onCenterCameraOnEntity = (event: Event) => {
          const entity = findLiveEntityById((event as CustomEvent<string>).detail);
          if (!entity?.pos) return;
          worldContainer.position.set(
            app.screen.width / 2 - entity.pos.x * worldContainer.scale.x,
            app.screen.height / 2 - entity.pos.y * worldContainer.scale.y,
          );
          setSelection([String(entity.id)]);
        };
        window.addEventListener(CENTER_CAMERA_ON_ENTITY_EVENT, onCenterCameraOnEntity);

        const centerCameraOnOwnedEntities = (): boolean => {
          const myId = myPlayerIdRef.current;
          if (!myId) return false;
          let sumX = 0;
          let sumY = 0;
          let count = 0;
          for (const e of game.world.with("pos", "id")) {
            const ownerId = (e as any).owner_player_id as string | undefined;
            if (ownerId !== myId) continue;
            const pos = (e as any).pos as { x: number; y: number } | undefined;
            if (!pos) continue;
            sumX += pos.x;
            sumY += pos.y;
            count++;
          }
          if (count === 0) return false;
          const centerX = sumX / count;
          const centerY = sumY / count;
          worldContainer.position.set(
            app.screen.width / 2 - centerX * worldContainer.scale.x,
            app.screen.height / 2 - centerY * worldContainer.scale.y,
          );
          return true;
        };

        const voronoiBorderGraphics = new Graphics();
        voronoiBorderGraphics.label = "starfield";
        voronoiBorderGraphics.eventMode = "none";
        voronoiBorderGraphics.zIndex = -2_000_000;
        worldContainer.addChild(voronoiBorderGraphics);

        const fogRenderContainer = new Container();
        const fogGraphics = new Graphics();
        fogGraphics.eventMode = "none";
        const fogCutoutGraphics = new Graphics();
        fogCutoutGraphics.eventMode = "none";
        fogCutoutGraphics.blendMode = "erase";
        fogRenderContainer.addChild(fogGraphics, fogCutoutGraphics);
        const fogTexture = RenderTexture.create({
          width: Math.max(1, app.screen.width),
          height: Math.max(1, app.screen.height),
          resolution: app.renderer.resolution,
          antialias: true,
        });
        const fogSprite = new Sprite(fogTexture);
        fogSprite.label = "visibilityFog";
        fogSprite.eventMode = "none";
        app.stage.addChild(fogSprite);

        let lastVoronoiUpdate = -1000;
        const VORONOI_UPDATE_INTERVAL_MS = 100;

        function updateVoronoiBorders() {
          voronoiBorderGraphics.clear();
          const zoom = worldContainer.scale.x;
          if (zoom < 0.04) return;
          const dotSize = 6;
          const worldBounds = getViewportWorldAABB(worldContainer, app.screen.width, app.screen.height, CELL_SIZE);
          const minCellX = Math.floor(worldBounds.minX / CELL_SIZE);
          const maxCellX = Math.floor(worldBounds.maxX / CELL_SIZE);
          const minCellY = Math.floor(worldBounds.minY / CELL_SIZE);
          const maxCellY = Math.floor(worldBounds.maxY / CELL_SIZE);
          for (let cellY = minCellY; cellY <= maxCellY; cellY++) {
            for (let cellX = minCellX; cellX <= maxCellX; cellX++) {
              const count = getStarCountForCell(cellX, cellY, SEED);
              for (let index = 0; index < count; index++) {
                const star = getStarForCell(cellX, cellY, index, CELL_SIZE, SEED);
                voronoiBorderGraphics.rect(star.x, star.y, dotSize, dotSize).fill({ color: 0xffffff });
              }
            }
          }
        }

        const MINIMAP_RADIUS_PX = 100;
        const MINIMAP_SIZE_PX = MINIMAP_RADIUS_PX * 2;
        const MINIMAP_DISTANCE_SCALE = 45_000;
        const MINIMAP_MARGIN = 10;
        const MINIMAP_UNIT_DOT_RADIUS = 2;
        const MINIMAP_PLANET_BLUE_DOT_RADIUS = 4;
        const minimapGraphics = new Graphics();
        (minimapGraphics as any).label = "minimap";
        minimapGraphics.eventMode = "none";
        const minimapContainer = new Container();
        (minimapContainer as any).label = "minimapContainer";
        minimapContainer.addChild(minimapGraphics);
        const minimapFogRenderContainer = new Container();
        const minimapFogGraphics = new Graphics();
        minimapFogGraphics.eventMode = "none";
        const minimapFogCutoutGraphics = new Graphics();
        minimapFogCutoutGraphics.eventMode = "none";
        minimapFogCutoutGraphics.blendMode = "erase";
        minimapFogRenderContainer.addChild(minimapFogGraphics, minimapFogCutoutGraphics);
        const minimapFogTexture = RenderTexture.create({
          width: MINIMAP_SIZE_PX,
          height: MINIMAP_SIZE_PX,
          resolution: app.renderer.resolution,
          antialias: true,
        });
        const minimapFogSprite = new Sprite(minimapFogTexture);
        minimapFogSprite.label = "minimapVisibilityFog";
        minimapFogSprite.eventMode = "none";
        const minimapFogMask = new Graphics()
          .circle(MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX)
          .fill(0xffffff);
        minimapFogSprite.mask = minimapFogMask;
        minimapContainer.addChild(minimapFogSprite, minimapFogMask);
        const minimapMemoryGraphics = new Graphics();
        minimapMemoryGraphics.eventMode = "none";
        minimapContainer.addChild(minimapMemoryGraphics);
        const minimapAdversaryGraphics = new Graphics();
        minimapAdversaryGraphics.label = "minimapAdversaries";
        minimapContainer.addChild(minimapAdversaryGraphics);
        const minimapViewportGraphics = new Graphics();
        minimapViewportGraphics.eventMode = "none";
        const minimapNotificationGraphics = new Graphics();
        minimapNotificationGraphics.label = "minimapNotifications";
        minimapNotificationGraphics.eventMode = "none";
        minimapContainer.addChild(minimapViewportGraphics, minimapNotificationGraphics);
        app.stage.addChild(minimapContainer);
        const scaleBarWidth = MINIMAP_SIZE_PX * 0.9;
        const scaleBar = new Graphics();
        scaleBar.label = "worldScaleBar";
        scaleBar.eventMode = "none";
        const scaleText = new Text({
          text: "",
          style: { fontSize: 12, fill: 0xffffff },
        });
        scaleText.label = "worldScaleDistance";
        scaleText.anchor.set(0.5, 0);
        scaleText.eventMode = "none";
        app.stage.addChild(scaleBar, scaleText);

        let scaleBarDistance = 0;
        const updateScaleBar = () => {
          const centerX = app.screen.width - MINIMAP_MARGIN - MINIMAP_SIZE_PX / 2;
          const left = centerX - scaleBarWidth / 2;
          const top = MINIMAP_MARGIN + MINIMAP_SIZE_PX + 12;
          scaleBarDistance = 2 ** Math.floor(Math.log2(scaleBarWidth / worldContainer.scale.x));
          const tickX = scaleBarDistance * worldContainer.scale.x;
          scaleBar.position.set(left, top);
          scaleBar.clear()
            .moveTo(0, 0).lineTo(scaleBarWidth, 0)
            .moveTo(0, -4).lineTo(0, 4)
            .moveTo(tickX, -4).lineTo(tickX, 4)
            .stroke({ width: 1, color: 0xffffff });
          scaleText.text = `${scaleBarDistance.toLocaleString()} units`;
          scaleText.position.set(centerX, top + 7);
        };
        updateScaleBar();

        app.renderer.on("resize", updateScaleBar);

        const selectionBoxGraphics = new Graphics();
        selectionBoxGraphics.label = "selectionBox";
        selectionBoxGraphics.eventMode = "none";
        app.stage.addChild(selectionBoxGraphics);

        const measureGraphics = new Graphics();
        measureGraphics.eventMode = "none";
        const measureLabel = new Text({
          text: "",
          style: { fontFamily: "monospace", fontSize: 14, fontWeight: "bold", fill: 0xffffff,
            stroke: { color: 0x111827, width: 4 } },
        });
        measureLabel.anchor.set(1, 1);
        measureLabel.eventMode = "none";
        app.stage.addChild(measureGraphics, measureLabel);
        let measurePointer: { x: number; y: number } | null = null;
        const onMeasurePointerLeave = () => { measurePointer = null; };
        app.canvas.addEventListener("pointerleave", onMeasurePointerLeave);

        function worldToMinimapPx(
          wx: number,
          wy: number,
          centerX: number,
          centerY: number,
        ): { px: number; py: number } {
          const offset = worldToMinimapOffset(
            wx,
            wy,
            centerX,
            centerY,
            MINIMAP_RADIUS_PX,
            MINIMAP_DISTANCE_SCALE,
          );
          return { px: MINIMAP_RADIUS_PX + offset.x, py: MINIMAP_RADIUS_PX + offset.y };
        }

        function drawProjectedWorldCircle(
          graphics: Graphics,
          x: number,
          y: number,
          range: number,
          centerX: number,
          centerY: number,
        ) {
          const segments = 32;
          for (let index = 0; index <= segments; index += 1) {
            const angle = index / segments * Math.PI * 2;
            const point = worldToMinimapPx(
              x + Math.cos(angle) * range,
              y + Math.sin(angle) * range,
              centerX,
              centerY,
            );
            if (index === 0) graphics.moveTo(point.px, point.py);
            else graphics.lineTo(point.px, point.py);
          }
          graphics.fill(0xffffff);
        }

        const sensorSources = () => {
          return getOwnedSensorSources(
            game.world.with("pos", "entity_type_id").without("remembered"),
            myPlayerIdRef.current,
            (typeId) => contentManager.getEntityType(typeId)?.sensor?.range,
          );
        };

        const drawFog = (
          fog: Graphics,
          cutouts: Graphics,
          renderContainer: Container,
          texture: RenderTexture,
          width: number,
          height: number,
          sources: Array<{ x: number; y: number; range: number }>,
        ) => {
          if (texture.width !== width || texture.height !== height || texture.source.resolution !== app.renderer.resolution) {
            texture.resize(width, height, app.renderer.resolution);
          }
          fog.clear().rect(0, 0, width, height).fill({ color: FOG_COLOR, alpha: FOG_ALPHA });
          cutouts.clear();
          for (const source of sources) cutouts.circle(source.x, source.y, source.range).fill(0xffffff);
          app.renderer.render({ container: renderContainer, target: texture, clear: true });
        };

        function updateVisibilityFog() {
          const sources = sensorSources();
          drawFog(
            fogGraphics,
            fogCutoutGraphics,
            fogRenderContainer,
            fogTexture,
            app.screen.width,
            app.screen.height,
            sources.map((source) => {
              const screen = worldContainer.toGlobal(source);
              return { x: screen.x, y: screen.y, range: source.range * worldContainer.scale.x };
            }),
          );
        }

        function updateMinimap(updateFog: boolean) {
          const centerWorld = worldContainer.toLocal({
            x: app.screen.width / 2,
            y: app.screen.height / 2,
          });
          minimapContainer.position.set(
            app.screen.width - MINIMAP_SIZE_PX - MINIMAP_MARGIN,
            MINIMAP_MARGIN,
          );
          minimapGraphics.clear();
          minimapMemoryGraphics.clear();
          minimapAdversaryGraphics.clear();
          minimapViewportGraphics.clear();
          minimapNotificationGraphics.clear();
          minimapGraphics
            .circle(MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX)
            .fill({ color: 0x0a_0c_10, alpha: 0.9 })
            .stroke({ width: 1, color: 0x3a_3e_4a });
          const viewportAabb = getViewportWorldAABB(worldContainer, app.screen.width, app.screen.height, 0);
          const viewportCorners = [
            [viewportAabb.minX, viewportAabb.minY],
            [viewportAabb.maxX, viewportAabb.minY],
            [viewportAabb.maxX, viewportAabb.maxY],
            [viewportAabb.minX, viewportAabb.maxY],
          ] as const;
          const segmentsPerEdge = 8;
          for (let edgeIndex = 0; edgeIndex < viewportCorners.length; edgeIndex += 1) {
            const [startX, startY] = viewportCorners[edgeIndex];
            const [endX, endY] = viewportCorners[(edgeIndex + 1) % viewportCorners.length];
            for (let segment = 0; segment <= segmentsPerEdge; segment += 1) {
              if (edgeIndex > 0 && segment === 0) continue;
              const progress = segment / segmentsPerEdge;
              const point = worldToMinimapPx(
                startX + (endX - startX) * progress,
                startY + (endY - startY) * progress,
                centerWorld.x,
                centerWorld.y,
              );
              if (edgeIndex === 0 && segment === 0) minimapViewportGraphics.moveTo(point.px, point.py);
              else minimapViewportGraphics.lineTo(point.px, point.py);
            }
          }
          const myId = myPlayerIdRef.current;
          const liveMinimapEntities = [...game.world.with("pos", "id")];
          const liveMinimapIds = new Set(liveMinimapEntities.map(entity => String(entity.id)));
          const minimapEntities = [
            ...[...minimapMemory.entries()].filter(entity => !liveMinimapIds.has(String(entity.id))),
            ...liveMinimapEntities,
          ].sort(
            (a, b) => Number(a.entity_type_id?.trim() === "planet_blue")
              - Number(b.entity_type_id?.trim() === "planet_blue"),
          );
          for (const e of minimapEntities) {
            const pos = (e as { pos: { x: number; y: number } }).pos;
            const ownerId = (e as { owner_player_id?: string }).owner_player_id;
            const isOwned = myId != null && ownerId === myId;
            const entityTypeId = e.entity_type_id?.trim() ?? "";
            const remembered = e.remembered !== undefined;
            const isCombatTarget = contentManager.getEntityType(entityTypeId)?.combat_targetable === true;
            const color = entityTypeId === "star_yellow"
              ? MINIMAP_STAR_YELLOW_COLOR
              : entityTypeId === "planet_blue"
                ? MINIMAP_PLANET_BLUE_COLOR
                : isOwned
                  ? MINIMAP_MY_COLOR
                  : isCombatTarget
                    ? MINIMAP_HOSTILE_COLOR
                    : MINIMAP_NEUTRAL_COLOR;
            const { px, py } = worldToMinimapPx(pos.x, pos.y, centerWorld.x, centerWorld.y);
            if (Math.hypot(px - MINIMAP_RADIUS_PX, py - MINIMAP_RADIUS_PX) < MINIMAP_RADIUS_PX) {
              (color === MINIMAP_HOSTILE_COLOR
                ? minimapAdversaryGraphics
                : remembered ? minimapMemoryGraphics : minimapGraphics)
                .circle(px, py, entityTypeId === "planet_blue"
                  ? MINIMAP_PLANET_BLUE_DOT_RADIUS
                  : MINIMAP_UNIT_DOT_RADIUS)
                .fill({ color, alpha: remembered ? 0.45 : 1 });
            }
          }
          if (updateFog) {
            minimapFogGraphics.clear()
              .circle(MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX, MINIMAP_RADIUS_PX)
              .fill({ color: FOG_COLOR, alpha: FOG_ALPHA });
            minimapFogCutoutGraphics.clear();
            for (const source of sensorSources()) {
              drawProjectedWorldCircle(
                minimapFogCutoutGraphics,
                source.x,
                source.y,
                source.range,
                centerWorld.x,
                centerWorld.y,
              );
            }
            app.renderer.render({ container: minimapFogRenderContainer, target: minimapFogTexture, clear: true });
          }
          minimapViewportGraphics.stroke({ width: 1.5, color: 0x6a_aa_ff, alpha: 0.9 });
          const nowMs = performance.now();
          for (let index = minimapNotifications.length - 1; index >= 0; index -= 1) {
            const notification = minimapNotifications[index];
            const progress = (nowMs - notification.startedAt) / MINIMAP_NOTIFICATION_DURATION_MS;
            if (progress >= 1) {
              minimapNotifications.splice(index, 1);
              continue;
            }
            const { px, py } = worldToMinimapPx(
              notification.position.x,
              notification.position.y,
              centerWorld.x,
              centerWorld.y,
            );
            if (Math.hypot(px - MINIMAP_RADIUS_PX, py - MINIMAP_RADIUS_PX) > MINIMAP_RADIUS_PX) continue;
            minimapNotificationGraphics
              .circle(px, py, 3 + progress * 24)
              .stroke({ color: 0xef_44_44, width: 2, alpha: 1 - progress * 0.7 });
          }
        }

        const waypointGraphics = new Graphics();
        waypointGraphics.label = "waypoints";
        waypointGraphics.eventMode = "none";
        waypointGraphics.zIndex = -1;
        worldContainer.addChild(waypointGraphics);
        const knownRoutePositions = new Map<number, { x: number; y: number }>();

        const buildProgressSource = Symbol("rendered build entities");
        let lastBuildProgressScanAt = -BUILD_PROGRESS_SCAN_MS;
        const refreshBuildProgressIds = (nowMs: number) => {
          if (nowMs - lastBuildProgressScanAt < BUILD_PROGRESS_SCAN_MS) return;
          lastBuildProgressScanAt = nowMs;
          const entityIds = Array.from(game.world.with("id"))
            .filter((entity) => ["build", "upgrade", "colonize", "research"].includes(String((entity as any).active_intent_kind).toLowerCase()))
            .map((entity) => String((entity as any).id));
          buildProgressStore.setIds(buildProgressSource, entityIds);
        };

        const centerCameraOnPoint = (worldX: number, worldY: number) => {
          worldContainer.position.set(
            app.screen.width / 2 - worldX * worldContainer.scale.x,
            app.screen.height / 2 - worldY * worldContainer.scale.y,
          );
        };
        const minimapActions = { "camera.centerOnPoint": centerCameraOnPoint };

        const handleStageKey = (match: NonNullable<ReturnType<typeof lookupStageKey>>): boolean => {
          switch (match.id) {
            case "terminal.openAndFocus":
              setTerminalOpen(true);
              requestAnimationFrame(() => inputRef.current?.focus());
              return true;
            case "selection.cycleOwned": {
              const myId = myPlayerIdRef.current;
              if (!myId) return false;
              const ownedIds = Array.from(game.world.with("id"))
                .filter((entity) => (entity as any).owner_player_id === myId)
                .map((entity) => String((entity as any).id));
              if (ownedIds.length === 0) return false;
              const currentIndex = ownedIds.indexOf(latestSelectorsRef.current.firstSelectedId ?? "");
              setSelection([ownedIds[(currentIndex + 1) % ownedIds.length]!]);
              return true;
            }
            case "camera.centerOnSelection": {
              const { firstSelectedId } = latestSelectorsRef.current;
              const entity = firstSelectedId ? findLiveEntityById(firstSelectedId) : null;
              if (!entity?.pos) return false;
              centerCameraOnPoint(entity.pos.x, entity.pos.y);
              return true;
            }
            case "camera.jumpToLatestMinimapAlert": {
              const notification = latestMinimapNotification;
              if (!notification) return false;
              centerCameraOnPoint(notification.position.x, notification.position.y);
              const entity = notification.entityId ? findLiveEntityById(notification.entityId) : null;
              const myPlayerId = myPlayerIdRef.current;
              if (entity && myPlayerId && entity.owner_player_id === myPlayerId && entity.id !== undefined) {
                setSelection([String(entity.id)]);
              }
              return true;
            }
            case "camera.panLeft":
            case "camera.panRight":
            case "camera.panUp":
            case "camera.panDown":
              panKeysRef.current.add(match.code);
              return true;
          }
        };

        const closeDestinationActivation = (press: DestinationPress | null): boolean => {
          const activation = destinationActivationRef.current;
          if (!activation) return false;
          if (press?.activation && press.activation !== activation) {
            press.shiftReleased = true;
            press.discarded = true;
            return false;
          }
          if (!activation.chain && !press?.destination) return false;
          destinationActivationRef.current = null;
          destinationDismissPendingRef.current = activation;
          if (press) {
            press.shiftReleased = true;
            press.discarded = true;
          }
          return true;
        };
        const invalidateDestinationShift = (press: DestinationPress | null = destinationPress): boolean => {
          if (press) {
            if (!press.shift) return false;
            press.shiftReleased = true;
          }
          return closeDestinationActivation(press);
        };
        const commitDestinationDismissal = () => {
          if (!destinationDismissPendingRef.current) return;
          if (latestSelectorsRef.current.selectedAction !== destinationDismissPendingRef.current.mode
            || latestSelectorsRef.current.actionRevision !== destinationDismissPendingRef.current.revision) {
            destinationDismissPendingRef.current = null;
            return;
          }
          setSelectedAction(null);
        };
        const releaseDestinationShift = (press: DestinationPress | null = destinationPress) => {
          const closed = invalidateDestinationShift(press);
          commitDestinationDismissal();
          return closed;
        };
        const dismissDestinationForEscape = () => {
          if (destinationPress) destinationPress.discarded = true;
          if (!destinationActivationRef.current) return;
          destinationDismissPendingRef.current = destinationActivationRef.current;
          destinationActivationRef.current = null;
        };

        const onKeyDown = (ev: KeyboardEvent) => {
          if (ev.key !== "Shift" && ev.shiftKey === false && destinationPress?.shift) destinationPress.shiftReleased = true;
          if (!bootReadyRef.current || !gameConnection.check() || isFocusInEditable()) return;
          if (ev.key === "Escape") {
            if (destinationPress) destinationPress.cancelled = true;
            if (!ev.defaultPrevented) {
              dismissDestinationForEscape();
            }
          }
          if (ev.key !== "Shift" && ev.shiftKey === false) {
            if (selectionDrag?.shift) selectionDrag.shiftReleased = true;
            if (!ev.defaultPrevented) invalidateDestinationShift();
            else if (destinationPress?.shift) destinationPress.shiftReleased = true;
          }
          if (ev.defaultPrevented) {
            return;
          }
          commitDestinationDismissal();
          const match = lookupStageKey(ev.key, ev.code);
          if (match && handleStageKey(match)) ev.preventDefault();
        };
        const onKeyUp = (ev: KeyboardEvent) => {
          if (isPanCode(ev.code)) {
            panKeysRef.current.delete(ev.code);
          }
          if (ev.key === "Shift" && ev.shiftKey === false) {
            if (selectionDrag?.shift) selectionDrag.shiftReleased = true;
            if (destinationPress?.shift) destinationPress.shiftReleased = true;
            if (ev.defaultPrevented || !bootReadyRef.current || !gameConnection.check() || isFocusInEditable()) return;
            invalidateDestinationShift();
            commitDestinationDismissal();
          }
        };
        window.addEventListener('keydown', onKeyDown);
        window.addEventListener('keyup', onKeyUp);

        let fogRefreshAfterZoomAt = 0;
        let lastFogUpdateAt = -Infinity;
        const onWheel = (event: WheelEvent) => {
          event.preventDefault();

          const bounds = app.canvas.getBoundingClientRect();
          if (bounds.width === 0 || bounds.height === 0) return;
          const pointer = {
            x: (event.clientX - bounds.left) * (app.screen.width / bounds.width),
            y: (event.clientY - bounds.top) * (app.screen.height / bounds.height),
          };
          const worldPoint = worldContainer.toLocal(pointer);
          const delta = event.deltaY * (event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : 1);
          const currentZoom = worldContainer.scale.x;
          const nextZoom = Math.min(
            MAX_ZOOM,
            Math.max(MIN_ZOOM, currentZoom * Math.exp(-delta * ZOOM_SENSITIVITY)),
          );
          if (nextZoom === currentZoom) return;

          worldContainer.scale.set(nextZoom);
          worldContainer.position.set(
            pointer.x - worldPoint.x * nextZoom,
            pointer.y - worldPoint.y * nextZoom,
          );
          fogRefreshAfterZoomAt = performance.now() + FOG_ZOOM_SETTLE_MS;
          updateScaleBar();
        };
        app.canvas.addEventListener("wheel", onWheel, { passive: false });

        const paletteIdByOwner = new Map<string, string>();
        const requestedPaletteOwners = new Set<string>();

        const requestOwnerPalettes = (ownerIds: string[]) => {
          const unrequested = ownerIds.filter((id) => !requestedPaletteOwners.has(id));
          if (unrequested.length === 0) return;
          const batch = unrequested.slice(0, 100);
          batch.forEach((id) => requestedPaletteOwners.add(id));
          void fetch("/api/players/palettes", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ ids: batch }),
          }).then(async (response) => {
            if (!response.ok) throw new Error(`Player palette lookup failed (${response.status})`);
            return response.json() as Promise<{ palettes: Record<string, string> }>;
          }).then(({ palettes }) => {
            for (const [ownerId, paletteId] of Object.entries(palettes)) paletteIdByOwner.set(ownerId, paletteId);
          }).catch(() => {
          });
        };

        const renderById = new Map<string, EntityVisual>();
        const enemyHalos = new Map<string, Graphics>();

        const normalizeId = (id: number | string | undefined | null): string | null => {
          if (id === undefined || id === null) return null;
          return String(id);
        };

        const findLiveEntityById = (id: string) => {
          for (const e of game.world.with("id")) {
            if (String((e as any).id) === id) return e as any;
          }
          return null;
        };

        const drawMeasurement = () => {
          measureGraphics.clear();
          measureLabel.visible = false;
          const sel = latestSelectorsRef.current;
          if (sel.selectedAction !== "Measure" || sel.selectionCount !== 1 || !measurePointer) return;
          const entity = findLiveEntityById(sel.firstSelectedId ?? "");
          if (!entity?.pos) return;
          const start = worldContainer.toGlobal(entity.pos);
          const end = measurePointer;
          const target = worldContainer.toLocal(end);
          const distance = Math.hypot(target.x - entity.pos.x, target.y - entity.pos.y);
          measureGraphics.moveTo(start.x, start.y).lineTo(end.x, end.y)
            .stroke({ width: 2, color: 0xffd166, alpha: 0.95 });
          measureLabel.text = `${distance.toFixed(1)} units`;
          measureLabel.position.set(end.x - 8, end.y - 8);
          measureLabel.visible = true;
        };

        const destroyRenderRef = (id: string) => {
          const halo = enemyHalos.get(id);
          if (halo) {
            halo.destroy();
            enemyHalos.delete(id);
          }
          const ref = renderById.get(id);
          if (!ref) return;
          try {
            ref.container.removeAllListeners();
            ref.container.parent?.removeChild(ref.container);
            ref.container.destroy({ children: true });
          } catch {}
          renderById.delete(id);
        };

        const render = () => {
          const playerId = myPlayerIdRef.current;
          const nowMs = performance.now();
          let renderedBuildUpdatedAt: number | undefined;
          renderRadiationRanges();
          const liveById = new Map<string, any>();
          for (const e of game.world.with("id", "pos")) {
            const id = normalizeId((e as any).id);
            if (!id) continue;
            liveById.set(id, e as any);
            if (!renderById.has(id)) {
              const typeId = ((e as any).entity_type_id as string | undefined) ?? "";
              const visual = createGameEntityVisual(textureCache, typeId);
              const entityContainer = visual.container;
              entityContainer.eventMode = "static";
              worldContainer.addChild(entityContainer);

              entityContainer
                .on("mouseover", () => {
                  const live = findLiveEntityById(id);
                  if (!live) return;
                  if (latestSelectorsRef.current.selectedAction !== "Colonize" && !live.remembered && contentManager.getEntityType(live.entity_type_id ?? "")?.suppress_hover) return;
                  (live as any).hover = true;
                  (live as any).pixiContainer = entityContainer;
                  setHovered(live);
                })
                .on("mouseout", () => {
                  const live = findLiveEntityById(id);
                  if (live) (live as any).hover = false;
                  setHovered(null);
                })
                .on("pointerdown", (ev: any) => {
                  const sel = latestSelectorsRef.current;
                  const originalEvent = ev.nativeEvent ?? ev.originalEvent ?? ev;
                  if (isDestinationMode(sel.selectedAction)) {
                    destinationHit = { id, shift: !!originalEvent?.shiftKey };
                    return;
                  }
                  entityPress = { id, shift: !!originalEvent?.shiftKey,
                    colonizeActorId: sel.selectedAction === "Colonize" ? sel.firstSelectedId ?? undefined : undefined };
                });
              renderById.set(id, visual);
            }
          }
          requestOwnerPalettes([...new Set([...liveById.values()]
            .map((entity) => entity.owner_player_id)
            .filter((ownerId): ownerId is string => typeof ownerId === "string" && ownerId !== "universe" && ownerId !== "raiders"))]);

          for (const id of Array.from(renderById.keys())) {
            if (!liveById.has(id)) {
              destroyRenderRef(id);
            }
          }

          for (const [id, e] of liveById.entries()) {
            const ref = renderById.get(id);
            if (!ref) continue;
            const container = ref.container;
            if (!container || (container as any).destroyed) {
              destroyRenderRef(id);
              continue;
            }
            (e as any).pixiContainer = container;
            if ((e as any).scale === undefined) (e as any).scale = 1;

            const typeId = ((e as any).entity_type_id as string | undefined) ?? "";
            const remembered = e.remembered !== undefined;
            const suppressHover = latestSelectorsRef.current.selectedAction !== "Colonize" && !remembered && contentManager.getEntityType(typeId)?.suppress_hover === true;
            if (suppressHover && (e as any).hover) {
              (e as any).hover = false;
              setHovered(null);
            }
            if (typeId !== ref.lastEntityTypeId || ref.lastAssetKey !== gameEntityBundleKey(textureCache, typeId)) {
              setGameEntityVisualType(ref, textureCache, typeId);
            }
            if (!remembered) updateGameEntityVisual(ref, nowMs);
            container.position.set(e.pos.x, e.pos.y);
            const scale = (e as any).scale ?? 1;
            const visual = renderContent?.entity_types[typeId]?.visual;
            const visualScale = visual?.scale ?? 1;
            container.scale.set(gameEntityScale(scale, visualScale));
            container.zIndex = renderContent?.entity_types[typeId]?.z_index ?? 0;
            container.alpha = remembered ? 0.45 : 1;

            const vel = e.vel as { x: number; y: number } | undefined;
            const rotateDeg = visual?.rotate_deg ?? 0;
            const rotateOffset = rotateDeg * Math.PI / 180;
            if (vel) {
              const { x: vx, y: vy } = vel;
              if (vx !== 0 || vy !== 0) {
                container.rotation = Math.atan2(vy, vx) + rotateOffset;
              } else {
                container.rotation = rotateOffset;
              }
            } else {
              container.rotation = rotateOffset;
            }

            const primary = ref.sprite;
            const myId = myPlayerIdRef.current;
            const ownerId = (e as any).owner_player_id;
            const isOwned = myId != null && ownerId !== undefined && ownerId === myId;
            const isSystemOwner = ownerId === "universe" || ownerId === "raiders";
            if (ref.playerColorSprites) {
              const showPlayerColors = typeof ownerId === "string" && ownerId.length > 0 && !isSystemOwner;
              ref.playerColorSprites.primary.visible = showPlayerColors;
              ref.playerColorSprites.secondary.visible = showPlayerColors;
              if (showPlayerColors) {
                const palette = PLAYER_PALETTES.find((item) => item.id === paletteIdByOwner.get(ownerId)) ?? paletteForOwner(ownerId);
                ref.playerColorSprites.primary.tint = remembered ? REMEMBERED_TINT : palette.primary;
                ref.playerColorSprites.secondary.tint = remembered ? REMEMBERED_TINT : palette.secondary;
              }
            }
            const baseTint = remembered ? REMEMBERED_TINT : isOwned || isSystemOwner ? CLEAN_COLOR : NON_OWNED_TINT;
            const health = Number((e as Entity).health);
            const depotDef = contentManager.getEntityType(typeId);
            const maxHealth = depotDef?.health;
            const hasHealth = Number.isFinite(health) && typeof maxHealth === "number" && maxHealth > 0;
            const isSelected = latestSelectorsRef.current.isSelected(id);
            const haloVisible = shouldDrawEnemyHalo(e as Entity, playerId, scaleBarDistance, depotDef?.combat_targetable === true);
            let halo = enemyHalos.get(id);
            if (haloVisible) {
              if (!halo) {
                halo = new Graphics();
                halo.eventMode = "none";
                halo.label = `enemyHalo:${id}`;
                enemyHaloContainer.addChild(halo);
                enemyHalos.set(id, halo);
              }
              halo.position.set(e.pos.x, e.pos.y);
              drawEnemyHalo(halo, nowMs);
            } else if (halo) {
              halo.destroy();
              enemyHalos.delete(id);
            }
            let depotCoverage = container.children.find(c => c.label === "depotCoverage") as Graphics | undefined;
            if (isOwned && !remembered && isSelected && depotDef?.depot && depotDef.depot_range) {
              if (!depotCoverage) { depotCoverage = new Graphics(); depotCoverage.label = "depotCoverage"; container.addChild(depotCoverage); }
              const scale = Math.abs(container.scale.x) || 1;
              depotCoverage.clear().circle(0, 0, depotDef.depot_range / scale).stroke({ width: 2 / scale, color: 0x55ccaa, alpha: 0.5 });
            } else if (depotCoverage) { depotCoverage.destroy(); }

            let attackCoverage = container.children.find(c => c.label === "attackCoverage") as Graphics | undefined;
            const attackRanges = isOwned && !remembered && isSelected
              ? [...new Set((depotDef?.combat?.attacks ?? []).map(attack =>
                attack.type === "dismantle"
                  ? (depotDef?.hull_radius ?? 0) + Math.max(0, attack.contact_tolerance ?? 0)
                  : attack.range ?? 0,
              ))].filter(range => Number.isFinite(range) && range > 0)
              : [];
            if (attackRanges.length) {
              if (!attackCoverage) {
                attackCoverage = new Graphics();
                attackCoverage.label = "attackCoverage";
                attackCoverage.eventMode = "none";
                container.addChild(attackCoverage);
              }
              const scale = Math.abs(container.scale.x) || 1;
              attackCoverage.clear();
              for (const range of attackRanges) {
                const radius = range / scale;
                const dashCount = Math.max(12, Math.ceil(2 * Math.PI * range / 24));
                const step = 2 * Math.PI / dashCount;
                for (let dash = 0; dash < dashCount; dash++) {
                  const start = dash * step;
                  attackCoverage.moveTo(Math.cos(start) * radius, Math.sin(start) * radius);
                  attackCoverage.arc(0, 0, radius, start, start + step * 0.6);
                }
              }
              attackCoverage.stroke({ width: 2 / scale, color: 0xff4444, alpha: 0.7 });
            } else if (attackCoverage) { attackCoverage.destroy(); }

            const shouldShowHealthArc = !remembered && hasHealth && ((e as any).hover || isSelected || (isOwned && health < maxHealth));
            const buildState = buildProgressStore.getSnapshot()[id];
            const buildProgress = buildState?.progress;
            const isBuilding = ["build", "upgrade", "colonize", "research"].includes(String((e as any).active_intent_kind).toLowerCase());
            reconcileEntityRenderEffects(container, e as Entity, performance.now());
            if (((e as any).hover || isSelected) && !suppressHover) {
              if (primary) (primary as any).tint = isOwned || isSystemOwner ? SELECTED_COLOR : NON_OWNED_TINT;
              let hoverIndicator = container.children.find((c) => c.label === 'hoverIndicator') as Graphics | undefined;
              if (isOwned && !hoverIndicator) {
                hoverIndicator = createHoverIndicator();
                container.addChild(hoverIndicator);
              }
              if ((e as any).hover) setHovered(e);
            } else {
              if (primary) (primary as any).tint = baseTint;
              const existing = container.children.find((c) => c.label === 'hoverIndicator');
              if (existing) existing.parent?.removeChild(existing);
            }
            if (ref.invariantColorSprite) ref.invariantColorSprite.tint = primary.tint;

            let healthArc = container.children.find((c) => c.label === "healthArc") as Graphics | undefined;
            if (shouldShowHealthArc && hasHealth) {
              if (!healthArc) {
                healthArc = new Graphics();
                healthArc.label = "healthArc";
                healthArc.eventMode = "none";
                container.addChild(healthArc);
              }
              drawHealthArc(healthArc, health, maxHealth);
              healthArc.rotation = -container.rotation;
            } else if (healthArc) {
              healthArc.parent?.removeChild(healthArc);
              healthArc.destroy();
            }

            let buildArc = container.children.find((c) => c.label === "buildArc") as Graphics | undefined;
            if (isBuilding && Number.isFinite(buildProgress)) {
              renderedBuildUpdatedAt ??= buildState?.progress_updated_at_unix_ms;
              if (!buildArc) {
                buildArc = new Graphics();
                buildArc.label = "buildArc";
                buildArc.eventMode = "none";
                container.addChild(buildArc);
              }
              drawBuildArc(buildArc, buildProgress!);
              buildArc.rotation = -container.rotation;
            } else if (buildArc) {
              buildArc.parent?.removeChild(buildArc);
              buildArc.destroy();
            }
          }

          reconcileWorldParticleFlowEffects(
            particleFlowContainer,
            [...liveById.values()].filter((entity) => !entity.remembered),
            nowMs,
          );

          waypointGraphics.clear();
          let knownPositionsLoaded = false;
          const renderedSentryRoots = new Set<string>();
          for (const entityId of intentQueue.getActiveEntityIds()) {
            if (!latestSelectorsRef.current.isSelected(String(entityId))) continue;
            const active = intentQueue.getEntityState(entityId).active;
            if (active?.kind === "collect") {
              const plan = collectionRouting.getPlan(entityId);
              if (!plan) continue;
              if (!knownPositionsLoaded) {
                knownRoutePositions.clear();
                for (const entity of minimapMemory.entries()) knownRoutePositions.set(Number(entity.id), entity.pos);
                for (const [id, entity] of liveById) knownRoutePositions.set(Number(id), entity.pos);
                knownPositionsLoaded = true;
              }
              drawCollectionRoute(waypointGraphics, plan, knownRoutePositions);
              continue;
            }
            if (active?.kind === "escort") {
              const leader = liveById.get(String(active.escortTargetId));
              const guard = liveById.get(String(entityId));
              const slot = active.escort?.slots.find((slot) => Number(slot.entity_id) === entityId);
              if (leader?.pos && guard?.pos) {
                const x = leader.pos.x + (slot?.offset?.x ?? 0), y = leader.pos.y + (slot?.offset?.y ?? 0);
                waypointGraphics.moveTo(guard.pos.x, guard.pos.y).lineTo(x, y).stroke({ width: 1, color: 0x66ccff, alpha: 0.6 });
                waypointGraphics.circle(x,y,4).stroke({ width: 1, color: 0x66ccff });
                waypointGraphics.circle(leader.pos.x, leader.pos.y, (contentManager.getEntityType(leader.entity_type_id ?? "")?.hull_radius ?? 10) + 5)
                  .stroke({ width: 1, color: 0x66ccff });
              }
              continue;
            }
            if (active?.kind === "sentry" || active?.kind === "convoy") {
              if (renderedSentryRoots.has(active.clientCmdId)) continue;
              renderedSentryRoots.add(active.clientCmdId);
            }
            const waypoints = intentQueue.getWaypoints(entityId);
            let prevX: number | undefined;
            let prevY: number | undefined;

            if (active?.kind !== "sentry" && active?.kind !== "convoy") {
              const entity = liveById.get(String(entityId));
              if (entity) { prevX = entity.pos.x; prevY = entity.pos.y; }
            }

            for (let i = 0; i < waypoints.length; i++) {
              const wp = waypoints[i]!;
              const g = waypointGraphics;
              const waypointColor = wp.pending ? 0xf5b942 : wp.active ? 0x44ff44 : 0x888888;
              if (prevX !== undefined && prevY !== undefined) {
                g.moveTo(prevX, prevY);
                g.lineTo(wp.x, wp.y);
                g.stroke({ width: 1, color: waypointColor, alpha: 0.5 });
              }

              if (wp.active) {
                g.moveTo(wp.x, wp.y - 8);
                g.lineTo(wp.x + 8, wp.y);
                g.lineTo(wp.x, wp.y + 8);
                g.lineTo(wp.x - 8, wp.y);
                g.closePath();
                g.stroke({ width: 2, color: waypointColor });
              } else {
                g.circle(wp.x, wp.y, 6);
                g.stroke({ width: 1.5, color: waypointColor });
              }

              prevX = wp.x;
              prevY = wp.y;
            }
          }
          return renderedBuildUpdatedAt;
        };

        type SelectionDrag = { startX: number; startY: number; shift: boolean; shiftReleased: boolean; cancelled: boolean };
        type CameraDrag = { startX: number; startY: number; cameraX: number; cameraY: number; moved: boolean };
        type EntityPress = { id: string; shift: boolean; colonizeActorId?: string };
        type MinimapDrag = { worldX: number; worldY: number; moved: boolean };
        type DestinationPress = {
          activation: DestinationActivation | null;
          destination: boolean;
          shift: boolean;
          ctrl: boolean;
          shiftReleased: boolean;
          cancelled: boolean;
          discarded: boolean;
          hit: EntityPress | null;
        };
        let selectionDrag: SelectionDrag | null = null;
        let cameraDrag: CameraDrag | null = null;
        let entityPress: EntityPress | null = null;
        let selectionTapId: string | null = null;
        let minimapDrag: MinimapDrag | null = null;
        let destinationPress: DestinationPress | null = null;
        let destinationHit: { id: string; shift: boolean } | null = null;
        const SELECTION_DRAG_THRESHOLD_PX = 4;

        const moveCameraToMinimapPoint = (global: { x: number; y: number }, draggedWorld?: MinimapDrag) => {
          const point = minimapContainer.toLocal(global);
          const offset = minimapOffsetToWorld(
            point.x - MINIMAP_RADIUS_PX,
            point.y - MINIMAP_RADIUS_PX,
            MINIMAP_RADIUS_PX,
            MINIMAP_DISTANCE_SCALE,
          );
          const center = worldContainer.toLocal({ x: app.screen.width / 2, y: app.screen.height / 2 });
          const worldX = draggedWorld ? draggedWorld.worldX - offset.x : center.x + offset.x;
          const worldY = draggedWorld ? draggedWorld.worldY - offset.y : center.y + offset.y;
          minimapActions[gestureId("minimap", draggedWorld ? "drag" : "click")](worldX, worldY);
        };

        const drawSelectionBox = (startX: number, startY: number, endX: number, endY: number) => {
          const x = Math.min(startX, endX);
          const y = Math.min(startY, endY);
          const width = Math.abs(endX - startX);
          const height = Math.abs(endY - startY);
          selectionBoxGraphics.clear();
          selectionBoxGraphics.rect(x, y, width, height).fill({ color: 0x44_aa_ff, alpha: 0.12 });
          selectionBoxGraphics.rect(x, y, width, height).stroke({ width: 1, color: 0x88_cc_ff, alpha: 0.9 });
        };

        const selectPressedEntity = (press: EntityPress) => {
          const live = findLiveEntityById(press.id);
          const ownerId = (live as any)?.owner_player_id;
          if (!live || myPlayerIdRef.current == null || ownerId !== myPlayerIdRef.current) return;
          selectionTapId = press.id;
          if (press.shift) {
            if (latestSelectorsRef.current.isSelected(press.id)) removeSelection([press.id]);
            else addSelection([press.id]);
          } else {
            setSelection([press.id]);
          }
        };

        const selectTypeInView = (id: string, shift: boolean) => {
          const typeId = findLiveEntityById(id)?.entity_type_id;
          const playerId = myPlayerIdRef.current;
          if (!typeId || !playerId) return;
          const candidates = [];
          for (const entity of game.world.with("id")) {
            const visual = renderById.get(String(entity.id));
            if (visual) candidates.push({ entity, bounds: visual.container.getBounds() });
          }
          const ids = selectEntitiesOfTypeInView(candidates, typeId, playerId, app.screen);
          if (shift) addSelection(ids);
          else setSelection(ids);
        };

        const dispatchMove = (global: { x: number; y: number }, shift: boolean, ctrl: boolean) => {
          const sel = latestSelectorsRef.current;
          if (!sel.hasSelection) {
            if (DEBUG_MOVE_INPUT) console.debug("[MoveInput] ignored: no selection");
            updateMoveDebug("ignored:no_selection");
            return false;
          }
          const local = worldContainer.toLocal(global);
          const target = { x: Number(local.x), y: Number(local.y) };
          if (sel.selectedAction === "Sentry") {
            intentQueue.handleSentryCommand(sel.selectedEntities.map(Number), target, { shift, ctrl });
            if (!shift && !ctrl) setSelectedAction(null);
            return true;
          }
          if (sel.selectedAction === "Convoy") {
            intentQueue.handleConvoyCommand(sel.selectedEntities.map(Number), target, { shift, ctrl });
            if (!shift) setSelectedAction(null);
            return true;
          }
          const targets = spreadMoveTargets(target, sel.selectedEntities.map((id) => {
            const entityTypeId = findLiveEntityById(id)?.entity_type_id ?? "";
            return contentManager.getEntityType(entityTypeId)?.hull_radius ?? 0;
          }));

          let submitted = 0;
          for (const [index, id] of sel.selectedEntities.entries()) {
            const entityIdNum = Number(id);
            if (!Number.isFinite(entityIdNum)) continue;
            intentQueue.handleMoveCommand(entityIdNum, targets[index]!, { shift, ctrl });
            submitted += 1;
          }
          if (DEBUG_MOVE_INPUT) {
            console.debug("[MoveInput] dispatched", { entityIds: sel.selectedEntities, x: target.x, y: target.y, shift, ctrl });
          }
          updateMoveDebug("dispatched", { entityIds: sel.selectedEntities, x: target.x, y: target.y, shift, ctrl });
          if (!shift && !ctrl) setSelectedAction(null);
          return submitted > 0;
        };

        const dispatchAssign = (targetId: string) => {
          const sel = latestSelectorsRef.current;
          const target = findLiveEntityById(targetId);
          const depot = contentManager.getEntityType(target?.entity_type_id ?? "");
          if (!target || target.remembered || target.health <= 0 || target.owner_player_id !== myPlayerIdRef.current || !depot?.depot) return;
          if (!sel.selectedEntities.every(id => {
            const actor = findLiveEntityById(id);
            const def = contentManager.getEntityType(actor?.entity_type_id ?? "");
            if (!actor || actor.owner_player_id !== myPlayerIdRef.current || !def?.collector) return false;
            return (def.collector.collects ?? []).some(r => (depot.max_capacity?.[r] ?? 0) > 0)
              && (((def.collector.transport_rate_per_second ?? 8) > 0) || (!!actor.pos && !!target.pos
                && Math.hypot(actor.pos.x - target.pos.x, actor.pos.y - target.pos.y) <= (depot.depot_range ?? 0)));
          })) return;
          sel.selectedEntities.forEach(id => intentQueue.handleAssignCommand(Number(id), Number(targetId)));
          setSelectedAction(null);
        };

        const dispatchDeliver = (targetId: string, shift = false, ctrl = false) => {
          const sel = latestSelectorsRef.current;
          const delivery = typeof sel.selectedAction === "object" ? sel.selectedAction : null;
          if (!delivery) return;
          if (targetId === sel.firstSelectedId) { setSelectedAction(null); return; }
          const target = findLiveEntityById(targetId);
          if (delivery.kind === "Resupply") {
            const depotDef = contentManager.getEntityType(target?.entity_type_id ?? "");
            if (!target || target.remembered || target.health <= 0 || target.owner_player_id !== myPlayerIdRef.current || !depotDef?.depot) return;
            const orders = sel.selectedEntities.map(id => {
              const actor = findLiveEntityById(id);
              const def = contentManager.getEntityType(actor?.entity_type_id ?? "");
              const amounts = Object.fromEntries(Object.entries(def?.max_capacity ?? {}).filter(([, capacity]) => capacity > 0));
              return { id, actor, amounts };
            });
            if (!orders.every(({ actor, amounts }) => actor && !actor.remembered && actor.health > 0
              && actor.owner_player_id === myPlayerIdRef.current && Object.keys(amounts).length > 0
              && Object.keys(amounts).every(resource => (depotDef.max_capacity?.[resource] ?? 0) > 0))) return;
            for (const { id, amounts } of orders) {
              intentQueue.handleResupplyCommand(Number(id), Number(targetId), amounts, shift || ctrl, ctrl);
            }
            setSelectedAction(null);
            return;
          }
          if (delivery.kind === "Transport" && !delivery.donorId) {
            const carrier = findLiveEntityById(sel.firstSelectedId ?? "");
            const capacity = contentManager.getEntityType(carrier?.entity_type_id ?? "")?.max_capacity ?? {};
            const targetCapacity = contentManager.getEntityType(target?.entity_type_id ?? "")?.max_capacity ?? {};
            if (!target || !contentManager.getEntityType(target.entity_type_id ?? "")?.depot || target.remembered || target.owner_player_id !== myPlayerIdRef.current || target.health <= 0
              || !Object.keys(targetCapacity).some(resource => targetCapacity[resource] > 0 && (capacity[resource] ?? 0) > 0)) return;
            setSelectedAction({ kind: "Transport", donorId: targetId, resourceTypeIds: [] });
            return;
          }
          if (!delivery.resourceTypeIds.length) return;
          const definition = contentManager.getEntityType(target?.entity_type_id ?? "");
          if (!target || !contentManager.getEntityType(target.entity_type_id ?? "")?.depot || target.remembered || target.owner_player_id !== myPlayerIdRef.current || target.health <= 0
            || (delivery.kind === "Transport" ? targetId === delivery.donorId
                || !delivery.resourceTypeIds.every(resource => (definition?.max_capacity?.[resource] ?? 0) > 0)
              : !delivery.resourceTypeIds.some((r) => (definition?.max_capacity?.[r] ?? 0)
                > (target.resources?.find((entry: { resource_type: string; amount: number }) => entry.resource_type === r)?.amount ?? 0)))) return;
          const entityId = Number(sel.firstSelectedId);
          if (Number.isSafeInteger(entityId) && Number.isSafeInteger(Number(targetId))) {
            intentQueue.handleDeliverCommand(entityId, Number(targetId), delivery.resourceTypeIds, delivery.kind === "Transport" ? Number(delivery.donorId) : undefined);
          }
          setSelectedAction(null);
        };

        const dispatchEscort = (targetId: string) => {
          const sel = latestSelectorsRef.current;
          const leader = findLiveEntityById(targetId);
          if (!leader || leader.remembered || leader.health <= 0 || leader.owner_player_id !== myPlayerIdRef.current
            || (contentManager.getEntityType(leader.entity_type_id ?? "")?.speed ?? 0) <= 0
            || sel.selectedEntities.includes(targetId)) {
            dispatchCommandFeedback({ kind: "escort-invalid-target" });
            return;
          }
          intentQueue.handleEscortCommand(sel.selectedEntities.map(Number), Number(targetId));
          setSelectedAction(null);
        };

        const dispatchColonize = (targetId: string) => {
          const sel = latestSelectorsRef.current;
          if (sel.selectedEntities.length !== 1) return;
          const actor = findLiveEntityById(sel.firstSelectedId ?? "");
          const target = findLiveEntityById(targetId);
          const blocker = colonizeBlocker(actor, target,
            contentManager.getEntityType(actor?.entity_type_id ?? ""), myPlayerIdRef.current);
          if (blocker !== null) {
            dispatchCommandFeedback({ kind: "colonize-blocked", reason: blocker });
            return;
          }
          intentQueue.handleColonizeCommand(Number(actor!.id), Number(target!.id));
          setSelectedAction(null);
        };

        const dispatchRepair = (targetId: string) => {
          const sel = latestSelectorsRef.current;
          const target = findLiveEntityById(targetId);
          const maxHealth = contentManager.getEntityType(target?.entity_type_id ?? "")?.health ?? 0;
          if (!target || target.owner_player_id !== myPlayerIdRef.current
            || target.health <= 0 || target.health >= maxHealth) {
            setSelectedAction(null);
            return;
          }
          for (const id of sel.selectedEntities) {
            const entityId = Number(id);
            const targetEntityId = Number(targetId);
            const entityTypeId = findLiveEntityById(id)?.entity_type_id ?? "";
            if (id !== targetId && Number.isFinite(entityId) && Number.isFinite(targetEntityId)
              && contentManager.getEntityType(entityTypeId)?.repair) {
              intentQueue.handleRepairCommand(entityId, targetEntityId);
            }
          }
          setSelectedAction(null);
        };

        const selectInBox = (startX: number, startY: number, endX: number, endY: number, shift: boolean) => {
          const minX = Math.min(startX, endX);
          const maxX = Math.max(startX, endX);
          const minY = Math.min(startY, endY);
          const maxY = Math.max(startY, endY);
          const selectedIds: string[] = [];
          for (const [id, visual] of renderById) {
            const live = findLiveEntityById(id);
            if (!live || (live as any).owner_player_id !== myPlayerIdRef.current) continue;
            const bounds = visual.container.getBounds();
            if (bounds.maxX >= minX && bounds.minX <= maxX && bounds.maxY >= minY && bounds.minY <= maxY) {
              selectedIds.push(id);
            }
          }
          if (shift) addSelection(selectedIds);
          else setSelection(selectedIds);
        };

        const worldActions = {
          "camera.panByDrag": (x: number, y: number) => worldContainer.position.set(x, y),
          "selection.previewBox": drawSelectionBox,
          "selection.selectInBox": selectInBox,
          "selection.selectTypeInView": selectTypeInView,
          "selection.toggleOrReplace": selectPressedEntity,
          "selection.clear": () => setSelection([]),
          "mode.cancel": () => setSelectedAction(null),
          "target.setDestination": dispatchMove,
          "target.assignDepot": dispatchAssign,
          "target.escortLeader": dispatchEscort,
          "target.transferDepot": dispatchDeliver,
          "target.repairEntity": dispatchRepair,
          "target.colonizePlanet": dispatchColonize,
        };

        const releasePressedEntity = (press: EntityPress, shift: boolean, ctrl: boolean) => {
          const { selectedAction } = latestSelectorsRef.current;
          if (selectedAction === "Colonize") {
            if (press.colonizeActorId === latestSelectorsRef.current.firstSelectedId) worldActions[gestureId("world", "colonizeTap")](press.id);
          } else if (press.colonizeActorId) return;
          else if (selectedAction === "Assign") worldActions[gestureId("world", "assignTap")](press.id);
          else if (selectedAction === "Escort") worldActions[gestureId("world", "escortTap")](press.id);
          else if (selectedAction && typeof selectedAction === "object") {
            worldActions[gestureId("world", "transferTap")](press.id, shift, ctrl);
          } else if (selectedAction === "Repair") worldActions[gestureId("world", "repairTap")](press.id);
          else worldActions[gestureId("world", "selectionTap")](press);
        };

        const finishDestinationPress = (press: DestinationPress, ev: any, outside: boolean) => {
          if (press.cancelled || press.discarded) return;
          if (!press.destination) {
            if (press.hit) worldActions[gestureId("world", "selectionTap")](press.hit);
            else if (!press.shift) worldActions[gestureId("world", "clearTap")]();
            return;
          }
          const activation = destinationActivationRef.current;
          const releaseEvent = ev.nativeEvent ?? ev.originalEvent ?? ev;
          const shiftAtRelease = releaseEvent?.shiftKey;
          if (press.shift && (press.shiftReleased || shiftAtRelease === false)) {
            closeDestinationActivation(press);
            commitDestinationDismissal();
            return;
          }
          if (outside && press.shift) return;
          if (!activation || latestSelectorsRef.current.selectedAction !== activation.mode) return;
          if (press.activation && press.activation !== activation) return;
          const submitted = worldActions[gestureId("world", "destinationTap")](
            { x: ev.global.x, y: ev.global.y }, press.shift, press.shift ? press.ctrl : false,
          );
          if (!submitted) return;
          if (press.shift) activation.chain = true;
          else if (!press.shift && !press.ctrl) {
            destinationActivationRef.current = null;
            destinationDismissPendingRef.current = activation;
          }
        };

        const onDoubleClick = (event: MouseEvent) => {
          if (event.button !== 0 || !selectionTapId) return;
          worldActions[gestureId("world", "doubleClick")](selectionTapId, event.shiftKey);
        };
        app.canvas.addEventListener("dblclick", onDoubleClick);

        app.stage.on('pointerdown', (ev: any) => {
          selectionTapId = null;
          destinationPress = null;
          cameraDrag = null;
          if (selectionDrag) selectionBoxGraphics.clear();
          selectionDrag = null;
          minimapDrag = null;
          const childHit = destinationHit;
          destinationHit = null;
          try {
            const global = ev.global;
            const minimapPoint = minimapContainer.toLocal(global);
            if (Math.hypot(
              minimapPoint.x - MINIMAP_RADIUS_PX,
              minimapPoint.y - MINIMAP_RADIUS_PX,
            ) <= MINIMAP_RADIUS_PX) {
              const center = worldContainer.toLocal({
                x: app.screen.width / 2,
                y: app.screen.height / 2,
              });
              const offset = minimapOffsetToWorld(
                minimapPoint.x - MINIMAP_RADIUS_PX,
                minimapPoint.y - MINIMAP_RADIUS_PX,
                MINIMAP_RADIUS_PX,
                MINIMAP_DISTANCE_SCALE,
              );
              if (latestSelectorsRef.current.selectedAction === "Colonize" || entityPress?.colonizeActorId) entityPress = null;
              minimapDrag = { worldX: center.x + offset.x, worldY: center.y + offset.y, moved: false };
              return;
            }

            const origEvent = ev.nativeEvent ?? ev.originalEvent ?? ev;
            const downShift = !!origEvent?.shiftKey;
            const downShiftUp = origEvent?.shiftKey === false;
            if (downShiftUp) releaseDestinationShift();
            const sel = latestSelectorsRef.current;
            const shift = downShift;
            const ctrl = !!origEvent?.ctrlKey || !!origEvent?.metaKey;
            const destination = isDestinationMode(sel.selectedAction) && Boolean(destinationActivationRef.current);
            if (isDestinationMode(sel.selectedAction) || childHit) {
              if (destination) entityPress = null;
              destinationPress = {
                activation: destination ? destinationActivationRef.current : null,
                destination,
                shift,
                ctrl,
                shiftReleased: downShiftUp,
                cancelled: false,
                discarded: false,
                hit: destination || !childHit ? null : childHit,
              };
            }
            if (shift) {
              selectionDrag = {
                startX: global.x, startY: global.y, shift, cancelled: false,
                shiftReleased: false,
              };
              return;
            }
            cameraDrag = {
              startX: global.x, startY: global.y,
              cameraX: worldContainer.position.x, cameraY: worldContainer.position.y,
              moved: false,
            };
          } catch (e) {
            console.error('move intent failed', e);
          }
        });

        app.stage.on("pointermove", (ev: any) => {
          const minimapPoint = minimapContainer.toLocal(ev.global);
          measurePointer = Math.hypot(
            minimapPoint.x - MINIMAP_RADIUS_PX,
            minimapPoint.y - MINIMAP_RADIUS_PX,
          ) <= MINIMAP_RADIUS_PX ? null : { x: ev.global.x, y: ev.global.y };
          const pointer = ev.nativeEvent ?? ev.originalEvent ?? ev;
          if (measurePointer && !minimapDrag && pointer.shiftKey === false
            && bootReadyRef.current && gameConnection.check()) {
            if (destinationPress?.shift) destinationPress.shiftReleased = true;
            if (!selectionDrag || destinationActivationRef.current?.chain) releaseDestinationShift();
          }
          if (minimapDrag) {
            minimapDrag.moved = true;
            moveCameraToMinimapPoint(ev.global, minimapDrag);
            return;
          }
          if (cameraDrag) {
            const dx = ev.global.x - cameraDrag.startX;
            const dy = ev.global.y - cameraDrag.startY;
            if (Math.abs(dx) >= SELECTION_DRAG_THRESHOLD_PX || Math.abs(dy) >= SELECTION_DRAG_THRESHOLD_PX) {
              cameraDrag.moved = true;
            }
            if (cameraDrag.moved) {
              worldActions[gestureId("world", "panDrag")](cameraDrag.cameraX + dx, cameraDrag.cameraY + dy);
            }
            return;
          }
          if (!selectionDrag) return;
          worldActions[gestureId("world", "boxPreview")](selectionDrag.startX, selectionDrag.startY, ev.global.x, ev.global.y);
        });

        const onPointerUp = (ev: any, outside: boolean) => {
          if (minimapDrag) {
            moveCameraToMinimapPoint(ev.global, minimapDrag.moved ? minimapDrag : undefined);
            minimapDrag = null;
            return;
          }
          const pan = cameraDrag;
          if (pan) {
            cameraDrag = null;
            const managed = destinationPress;
            destinationPress = null;
            destinationHit = null;
            if (pan.moved) {
              if (latestSelectorsRef.current.selectedAction === "Colonize" || entityPress?.colonizeActorId) entityPress = null;
              return;
            }
            const press = entityPress;
            entityPress = null;
            if (managed) {
              finishDestinationPress(managed, ev, outside);
              return;
            }
            if (press) {
              releasePressedEntity(press, !!ev.shiftKey, !!ev.ctrlKey);
              return;
            }
            const { selectedAction } = latestSelectorsRef.current;
            if (selectedAction === "Repair" || selectedAction === "Colonize" || (selectedAction && typeof selectedAction === "object")) {
              worldActions[gestureId("world", "cancelTap")]();
            } else if (selectedAction !== "Escort" && selectedAction !== "Assign") {
              worldActions[gestureId("world", "clearTap")]();
            }
            return;
          }
          const drag = selectionDrag;
          if (!drag) return;
          selectionDrag = null;
          const press = entityPress;
          entityPress = null;
          const managed = destinationPress;
          destinationPress = null;
          destinationHit = null;
          selectionBoxGraphics.clear();
          if (drag.shift && ev.shiftKey === false) releaseDestinationShift(managed);

          const endX = ev.global.x;
          const endY = ev.global.y;
          const width = Math.abs(endX - drag.startX);
          const height = Math.abs(endY - drag.startY);
          if (width < SELECTION_DRAG_THRESHOLD_PX && height < SELECTION_DRAG_THRESHOLD_PX) {
            if (managed) {
              finishDestinationPress(managed, ev, outside);
              return;
            }
            if (press) {
              releasePressedEntity(press, !!ev.shiftKey, !!ev.ctrlKey);
              return;
            }
            const { selectedAction } = latestSelectorsRef.current;
            if (selectedAction === "Colonize" || (selectedAction && typeof selectedAction === "object")) {
              worldActions[gestureId("world", "cancelTap")]();
              return;
            }
            if (drag.shift && (drag.shiftReleased || ev.shiftKey === false)) return;
            if (selectedAction === "Escort" || selectedAction === "Assign") return;
            if (isDestinationMode(selectedAction)) {
              return;
            }
            if (!drag.shift) worldActions[gestureId("world", "clearTap")]();
            return;
          }

          const dismissedDestination = managed?.destination && !managed.discarded
            && latestSelectorsRef.current.selectedAction === null;
          if (managed?.cancelled || drag.cancelled || dismissedDestination) {
            commitDestinationDismissal();
            return;
          }
          worldActions[gestureId("world", "boxRelease")](drag.startX, drag.startY, endX, endY, drag.shift);
        };
        app.stage.on("pointerup", (ev: any) => onPointerUp(ev, false));
        app.stage.on("pointerupoutside", (ev: any) => onPointerUp(ev, true));

        const unregisterContentRenderer = contentManager.registerRenderer(async (content, isCurrent) => {
          const nextTextures = await loadGameEntityTextures(content);
          if (cancelled || !isCurrent()) {
            nextTextures.release();
            return {};
          }
          const previousTextures = textureCache;
          textureCache = nextTextures;
          renderContent = content;
          render();
          updateVisibilityFog();
          updateMinimap(true);
          previousTextures.release();
          return nextTextures.assetBundles;
        });

        app.ticker.add((ticker) => {
            if (!bootReadyRef.current || !game.ready || !gameConnection.check()) {
              game.last = performance.now();
              panKeysRef.current.clear();
              return;
            }
            const playerId = myPlayerIdRef.current;
            if (game.runId && playerId && (cameraRunId !== game.runId || cameraPlayerId !== playerId)) {
              saveCamera();
              cameraRunId = game.runId;
              cameraPlayerId = playerId;
              const view = readCameraView(cameraRunId, cameraPlayerId, MIN_ZOOM, MAX_ZOOM);
              worldContainer.scale.set(view?.zoom ?? 1);
              cameraInitialized = view !== null;
              if (view) {
                worldContainer.position.set(
                  app.screen.width / 2 - view.x * view.zoom,
                  app.screen.height / 2 - view.y * view.zoom,
                );
              }
              updateScaleBar();
            }
            if (!cameraInitialized && game.runId && playerId) {
              cameraInitialized = centerCameraOnOwnedEntities();
            }
            const keys = panKeysRef.current;
            if (keys.size > 0) {
              let dx = 0;
              let dy = 0;
              if (keys.has(panLeftLetter) || keys.has(panLeftArrow)) dx += 1;
              if (keys.has(panRightLetter) || keys.has(panRightArrow)) dx -= 1;
              if (keys.has(panUpLetter) || keys.has(panUpArrow)) dy += 1;
              if (keys.has(panDownLetter) || keys.has(panDownArrow)) dy -= 1;
              if (dx !== 0 || dy !== 0) {
                const len = Math.hypot(dx, dy);
                const norm = len > 0 ? 1 / len : 1;
                const dt = ticker.deltaMS / 1000;
                worldContainer.position.x += (dx * norm * PAN_SPEED * dt);
                worldContainer.position.y += (dy * norm * PAN_SPEED * dt);
              }
            }
            const now = performance.now();
            refreshBuildProgressIds(now);
            voronoiBorderGraphics.visible = worldContainer.scale.x >= 0.04;
            if (now - lastVoronoiUpdate > VORONOI_UPDATE_INTERVAL_MS) {
              updateVoronoiBorders();
              lastVoronoiUpdate = now;
            }

            game.tick(performance.now());
            renderLasers(performance.now());
            renderSonarPings(performance.now());
            despawnExplosions.update(performance.now());
            const renderedBuildUpdatedAt = render();
            buildProgressMetrics.recordRenderedFrame(renderedBuildUpdatedAt);
            drawMeasurement();

            const zooming = now < fogRefreshAfterZoomAt;
            const updateFog = !zooming || now - lastFogUpdateAt >= FOG_ZOOM_UPDATE_INTERVAL_MS;
            updateMinimap(updateFog);
            if (updateFog) {
              updateVisibilityFog();
              lastFogUpdateAt = now;
            }

        });

        let destroyed = false;
        return () => {
          if (destroyed) return;
          destroyed = true;
          unregisterContentRenderer();
          saveCamera();
          window.removeEventListener("pagehide", saveCamera);
          document.removeEventListener("visibilitychange", onVisibilityChange);
          buildProgressStore.removeSource(buildProgressSource);
          app.canvas.removeEventListener("dblclick", onDoubleClick);
          app.canvas.removeEventListener("wheel", onWheel);
          app.canvas.removeEventListener("pointerleave", onMeasurePointerLeave);
          for (const id of Array.from(renderById.keys())) {
            destroyRenderRef(id);
          }
          window.removeEventListener(CENTER_CAMERA_ON_ENTITY_EVENT, onCenterCameraOnEntity);
          window.removeEventListener("bitwars:laser-shot", onLaserShot);
          window.removeEventListener(ENTITY_DETECTED_EVENT, onEntityDetected);
          window.removeEventListener(COLONIZE_COMPLETED_EVENT, onEntityDetected);
          window.removeEventListener(BUILD_COMPLETED_EVENT, onEntityDetected);
          window.removeEventListener(ENTITY_EXPLODED_EVENT, onEntityExploded);
          unsubscribeMinimapSoundPings();
          despawnExplosions.destroy();
          fogTexture.destroy(true);
          minimapFogTexture.destroy(true);
          if ((app as unknown as { renderer: unknown | null }).renderer) {
            app.destroy({ removeView: true }, { children: true, texture: false });
          }
          textureCache.release();
          clearApp(app);
          window.removeEventListener("keydown", onKeyDown);
          window.removeEventListener("keyup", onKeyUp);
        };
    }
    let cleanup: (() => void) | undefined;
    (async () => {
      cleanup = await initWorld();
      if (cancelled && cleanup) cleanup();
    })().catch((error) => {
      if (!cancelled) contentManager.reportRendererFailure(error);
      console.error("Failed to initialize game renderer", error);
    });
    return () => {
      cancelled = true;
      if (cleanup) cleanup();
      window.clearInterval(poll);
      setReady(false);
    };
  }, []);

  return (
    <div className="relative w-full min-h-screen">
      <div ref={ref} className="absolute inset-0" />
      {ready && DEBUG_MOVE_INPUT && (
        <div className="pointer-events-none absolute right-4 top-4 z-50 rounded bg-black/75 px-2 py-1 font-mono text-[11px] text-green-300">
          move-input: {moveDebug}
        </div>
      )}
      {ready && (
        <div className="pointer-events-none absolute bottom-0 left-4 z-50 flex items-end gap-2">
          <CoordsOverlay />
          <FpsOverlay />
        </div>
      )}
      {ready && <TooltipOverlay />}

    </div>
  );
}

