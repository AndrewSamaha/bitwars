import React, { act, useEffect } from "react";
import { create, type ReactTestRenderer } from "react-test-renderer";
import { World } from "miniplex";
import { afterEach, expect, vi } from "vitest";
import type { Entity } from "@/features/gamestate/world";
import { HUDProvider, useHUD, type HUDState } from "@/features/hud/components/HUDContext";

// Mount the actual effects and HUD state. Only renderer, transport and boot dependencies
// are doubled. Delivery is explicit (child before Stage); this is not a Pixi hit test.
// mountClient adds the real EntityDetailPanel so the window capture claim and the Stage
// bubble handler run against the same phase-aware window, as they do in the browser.
type Point = { x: number; y: number };
type Modifiers = { shiftKey?: boolean; ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean };
type PixiPointer = Point & Modifiers;
type PointerPhase = "pointerdown" | "pointermove" | "pointerup" | "pointerupoutside";

class Vector {
  constructor(public x = 0, public y = 0) {}
  set = vi.fn((x: number, y = x) => { this.x = x; this.y = y; });
}

class Container {
  label = "";
  position = new Vector();
  scale = new Vector(1, 1);
  children: Container[] = [];
  parent: Container | null = null;
  private listeners = new Map<string, Array<(event: unknown) => void>>();

  on(name: string, listener: (event: unknown) => void) {
    const listeners = this.listeners.get(name) ?? [];
    listeners.push(listener);
    this.listeners.set(name, listeners);
    return this;
  }
  emit(name: string, event: unknown) {
    const listeners = this.listeners.get(name) ?? [];
    for (const listener of listeners) listener(event);
    return listeners.length;
  }
  removeAllListeners() { this.listeners.clear(); }
  addChild(...children: Container[]) {
    this.children.push(...children);
    for (const child of children) child.parent = this;
  }
  removeChild(child: Container) {
    this.children = this.children.filter((item) => item !== child);
    child.parent = null;
  }
  destroy() { this.parent?.removeChild(this); }
  toGlobal(point: Point): Point {
    const transformed = {
      x: this.position.x + point.x * this.scale.x,
      y: this.position.y + point.y * this.scale.y,
    };
    return this.parent ? this.parent.toGlobal(transformed) : transformed;
  }
  toLocal = vi.fn((point: Point): Point => {
    const local = this.parent ? this.parent.toLocal(point) : point;
    return { x: (local.x - this.position.x) / this.scale.x, y: (local.y - this.position.y) / this.scale.y };
  });
  getBounds = vi.fn(() => {
    const { x, y } = this.toGlobal({ x: 0, y: 0 });
    return { minX: x - 2, minY: y - 2, maxX: x + 2, maxY: y + 2 };
  });
}

class Graphics extends Container {
  clear = vi.fn(() => this);
  rect = vi.fn((_x: number, _y: number, _width: number, _height: number) => this);
  fill() { return this; }
  stroke() { return this; }
  circle() { return this; }
  moveTo() { return this; }
  lineTo() { return this; }
}

let app: Application | undefined;
class Application {
  constructor() { app = this; }
  canvas = new EventTarget();
  stage = new Container();
  screen = { width: 800, height: 600 };
  renderer = { resolution: 1, on: vi.fn(), render: vi.fn() };
  ticker = { add: vi.fn<(listener: (time: { deltaMS: number }) => void) => void>() };
  async init() {}
  destroy() { this.stage.removeAllListeners(); }
}
class DetailEvent<T> extends Event {
  readonly detail: T;
  constructor(type: string, init: { detail: T }) { super(type); this.detail = init.detail; }
}
class InputElement {}
class TextAreaElement {}

// Model window-capture -> target -> window-bubble from actual registrations.
// Capture registrations go to their own target; every other registration is a
// bubble-phase listener on the window itself, so delivery order matches the DOM.
class PhaseWindow extends EventTarget {
  private captures = new Map<string, EventTarget>();

  override addEventListener(...[type, listener, options]: Parameters<EventTarget["addEventListener"]>) {
    if (typeof options === "boolean" ? options : options?.capture) {
      const target = this.captures.get(type) ?? new EventTarget();
      target.addEventListener(type, listener);
      this.captures.set(type, target);
    } else {
      super.addEventListener(type, listener, options);
    }
  }

  override removeEventListener(...[type, listener, options]: Parameters<EventTarget["removeEventListener"]>) {
    if (typeof options === "boolean" ? options : options?.capture) {
      this.captures.get(type)?.removeEventListener(type, listener);
    } else {
      super.removeEventListener(type, listener, options);
    }
  }

  deliver(event: Event, target: EventTarget, stopped: () => boolean) {
    // In a browser event.target is the same node at all three phases.
    Object.defineProperty(event, "target", { value: target, configurable: true });
    this.captures.get(event.type)?.dispatchEvent(event);
    const claimedBeforeBubble = event.defaultPrevented;
    if (!stopped()) target.dispatchEvent(event);
    if (!stopped()) this.dispatchEvent(event);
    return { claimedBeforeBubble };
  }
}

const state = { boot: { ready: true }, connected: true, playerId: "me" };
const game = { ready: true, runId: "", last: 0, world: new World<Entity>(), tick: vi.fn() };
const queue = {
  setSendCallback: vi.fn(),
  getActiveEntityIds: () => [],
  getEntityState: () => undefined,
  handleMoveCommand: vi.fn(),
  handleSentryCommand: vi.fn(),
  handleConvoyCommand: vi.fn(),
  handleAssignCommand: vi.fn(),
  handleEscortCommand: vi.fn(),
  handleRepairCommand: vi.fn(),
  handleResupplyCommand: vi.fn(),
  handleDeliverCommand: vi.fn(),
  handleJettisonCargoCommand: vi.fn(),
  handleCollectCommand: vi.fn(),
  handleBuildCommand: vi.fn(),
  handleUpgradeCommand: vi.fn(),
  handleColonizeCommand: vi.fn(),
  handleResearchCommand: vi.fn(),
  handleSelfDestructCommand: vi.fn(),
};

const makeEntityTypes = () => ({
  worker: { speed: 5, health: 50, hull_radius: 3, repair: true, collector: { collects: ["ore"] }, max_capacity: { ore: 11, gas: 0 } },
  hauler: { speed: 3, health: 100, hull_radius: 7, max_capacity: { ore: 30, gas: 5 } },
  depot: { depot: true, depot_range: 100, health: 100, max_capacity: { ore: 100, gas: 100 } },
});
type EntityTypes = ReturnType<typeof makeEntityTypes> & Record<string, Record<string, unknown>>;
// Mutable so combined fixtures can add blueprints and eligibility without a second mock set.
const content = {
  entity_types: makeEntityTypes() as EntityTypes,
  technologies: {} as Record<string, Record<string, unknown>>,
  resource_types: {} as Record<string, Record<string, unknown>>,
};
const contentVersion = { value: "1" };

vi.mock("pixi.js", () => ({
  Application, Container, Graphics, Sprite: Container,
  Text: class extends Container { anchor = new Vector(); },
  RenderTexture: { create: ({ width, height, resolution }: { width: number; height: number; resolution: number }) => ({
    width, height, source: { resolution }, destroy: vi.fn(),
  }) },
}));
vi.mock("@/features/gamestate/world", () => ({ game }));
vi.mock("@/features/gamestate/components/BootContext", () => ({ useBoot: () => state.boot }));
vi.mock("@/features/gamestate/connection", () => ({ gameConnection: { check: () => state.connected } }));
vi.mock("@/features/users/components/identity/SessionContext", () => ({ useSession: () => ({ effectivePlayerId: state.playerId }) }));
vi.mock("@/features/intent-queue/intentQueueManager", () => ({ intentQueue: queue }));
vi.mock("@/features/collection-routing/collectionRouting", () => ({ collectionRouting: {} }));
vi.mock("@/features/pixijs/renderer/collectionRoute", () => ({ drawCollectionRoute: vi.fn() }));
vi.mock("@/features/content/contentManager", () => ({ contentManager: {
  getContent: () => content,
  getContentVersion: () => contentVersion.value,
  subscribe: () => () => {},
  getEntityType: (id: string) => content.entity_types[id],
  getResourceType: (id: string) => content.resource_types[id],
  registerRenderer: () => () => {},
  reportRendererFailure: vi.fn(),
} }));
vi.mock("@/features/pixijs/renderer/entityVisuals", () => ({
  createGameWorldContainer: () => new Container(),
  loadGameEntityTextures: async () => ({ release: vi.fn() }),
  createGameEntityVisual: (_cache: unknown, type: string) => ({ container: new Container(), lastEntityTypeId: type, lastAssetKey: type }),
  gameEntityBundleKey: (_cache: unknown, type: string) => type,
  setGameEntityVisualType: vi.fn(),
  updateGameEntityVisual: vi.fn(),
}));
vi.mock("@/features/pixijs/effects/renderEffects", () => ({ reconcileEntityRenderEffects: vi.fn(), reconcileWorldParticleFlowEffects: vi.fn() }));
vi.mock("@/features/pixijs/effects/despawnExplosion", () => ({ createDespawnExplosionSystem: () => ({ update() {}, destroy() {}, explode() {} }) }));
vi.mock("@/features/pixijs/effects/particle_flow", () => ({ drawEnemyHalo: vi.fn(), shouldDrawEnemyHalo: () => false }));
vi.mock("@/features/pixijs/renderer/radiationRanges", () => ({ drawRadiationRanges: vi.fn() }));
vi.mock("@/features/hud/graphics/hoverIndicator", () => ({ createHoverIndicator: () => new Graphics(), drawHealthArc: vi.fn(), drawBuildArc: vi.fn() }));
vi.mock("@/features/hud/components/CoordsOverlay", () => ({ CoordsOverlay: () => null }));
vi.mock("@/features/hud/components/FpsOverlay", () => ({ FpsOverlay: () => null }));
vi.mock("@/features/hud/components/TooltipOverlay", () => ({ TooltipOverlay: () => null }));
vi.mock("@/features/hud/components/CollectionAssignment", () => ({ CollectionAssignment: () => null }));
// useSyncExternalStore needs a stable snapshot identity between publications.
// Only mount resets it and setBuildProgress replaces it before notifying subscribers;
// mutating it in place would prevent React from observing published progress.
let buildProgressSnapshot: Record<string, { blueprint_id: string; progress: number }> = {};
const progressListeners = new Set<() => void>();
vi.mock("@/features/build-state/buildProgressStore", () => ({ buildProgressStore: {
  subscribe: (listener: () => void) => { progressListeners.add(listener); return () => progressListeners.delete(listener); },
  getSnapshot: () => buildProgressSnapshot,
  // Track consumer registrations without polling; setBuildProgress supplies server values.
  setIds: vi.fn(), removeSource: vi.fn(),
} }));
vi.mock("@/features/build-state/buildProgressMetrics", () => ({ buildProgressMetrics: { recordRenderedFrame() {}, recordPanelPaint() {} } }));
vi.mock("@/features/input-actions", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/features/input-actions")>();
  return { ...actual, gestureId: vi.fn(actual.gestureId), lookupStageKey: vi.fn(actual.lookupStageKey), isPanCode: vi.fn(actual.isPanCode) };
});

export function unit(id: number, x = 1280, y = 800, fields: Entity = {}): Entity {
  return { id, pos: { x, y }, owner_player_id: "me", entity_type_id: "worker", health: 45, ...fields };
}

let root: ReactTestRenderer | undefined;
afterEach(async () => {
  if (root) await act(async () => root?.unmount());
  root = undefined;
  app = undefined;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

type MountOptions = {
  entities: Entity[];
  selected?: string[];
  includePanel?: boolean;
};

async function mount({ entities, selected, includePanel = false }: MountOptions) {
  vi.clearAllMocks();
  buildProgressSnapshot = {};
  content.entity_types = makeEntityTypes();
  content.technologies = {};
  content.resource_types = {};
  contentVersion.value = "1";
  state.playerId = "me";
  game.world = new World<Entity>();
  for (const entity of entities) game.world.add(entity);
  game.ready = true;
  state.boot.ready = state.connected = true;
  const browser = Object.assign(new PhaseWindow(), {
    setInterval: () => 1,
    clearInterval() {},
    setTimeout: () => 1,
    clearTimeout() {},
  });
  const doc = Object.assign(new EventTarget(), {
    activeElement: null as object | null,
    documentElement: { style: { setProperty: () => {} } },
  });
  const raf: FrameRequestCallback[] = [];
  vi.stubGlobal("React", React);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("window", browser);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("CustomEvent", DetailEvent);
  vi.stubGlobal("HTMLInputElement", InputElement);
  vi.stubGlobal("HTMLTextAreaElement", TextAreaElement);
  vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => raf.push(cb));
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.stubGlobal("fetch", async (url: string) => {
    if (url !== "/api/players/palettes") throw new Error(`Unexpected stage test request: ${url}`);
    return { ok: true, json: async () => ({ palettes: {} }) };
  });
  const windowRegistrations = vi.spyOn(browser, "addEventListener");
  const query = vi.spyOn(game.world, "with");
  let hud!: ReturnType<typeof useHUD>;
  function Probe() { hud = useHUD(); return null; }
  function SelectEntities() {
    useEffect(() => { hud.actions.setSelection(selected ?? []); }, []);
    return null;
  }
  const { default: GameStage } = await import("@/features/pixijs/components/GameStage");
  const { default: EntityDetailPanel } = includePanel
    ? await import("@/features/hud/components/EntityDetailPanel")
    : { default: undefined };
  const tree = () => React.createElement(HUDProvider, { persist: false, children: [
    React.createElement(Probe, { key: "probe" }),
    ...(includePanel ? [
      React.createElement(SelectEntities, { key: "selection" }),
      React.createElement(EntityDetailPanel as React.ComponentType, { key: "panel" }),
    ] : []),
    React.createElement(GameStage, { key: "stage" }),
  ] });
  const nodeMock = () => ({ appendChild: vi.fn(), getBoundingClientRect: () => ({ height: 0 }), contains: () => false });
  await act(async () => {
    root = create(tree(), { createNodeMock: nodeMock });
  });
  if (!app) throw new Error("Stage did not initialize");
  const { stage, canvas, ticker } = app;
  expect(ticker.add).toHaveBeenCalledTimes(1);
  const world = stage.children[0]!;
  const minimap = stage.children.find((child) => child.label === "minimapContainer")!;
  const box = stage.children.find((child) => child.label === "selectionBox") as Graphics;
  const frame = ticker.add.mock.calls[0]![0];
  const tick = async (deltaMS = 10) => { await act(async () => frame({ deltaMS })); };
  world.position.set(200, 120);
  world.scale.set(1 / 64, 1 / 32);
  await tick(); // Materialize entity child listeners and the rendered minimap transform.
  world.position.set.mockClear();
  world.toLocal.mockClear();
  minimap.toLocal.mockClear();
  query.mockClear();

  const pointer = async (
    phase: PointerPhase,
    { x, y, ...suppliedModifiers }: PixiPointer,
    options: { child?: Entity; source?: "nativeEvent" | "originalEvent" | "federated" } = {},
  ) => {
    // Real pointer events always report boolean modifier flags, at both ends.
    const modifiers = { ...noModifiers, ...suppliedModifiers };
    const ev = { global: { x, y }, ...modifiers };
    // Pixi exposes both its federated modifier properties and an underlying event.
    const source = options.source ?? "nativeEvent";
    const delivered = source === "federated" ? ev : { ...ev, [source]: modifiers };
    await act(async () => {
      if (options.child) {
        const child = options.child.pixiContainer as unknown as Container;
        expect(child.emit(phase, delivered)).toBe(1);
      }
      expect(stage.emit(phase, delivered)).toBe(1);
    });
  };
  // A browser KeyboardEvent always carries boolean modifier flags; a bare Event
  // leaves them undefined, which would silently skip the handler's Shift branch
  // and record a build payload production can never send.
  const noModifiers: Required<Modifiers> = { shiftKey: false, ctrlKey: false, metaKey: false, altKey: false };
  const key = async (type: "keydown" | "keyup", key: string, code: string, props: Modifiers & { repeat?: boolean; claimed?: boolean } = {}) => {
    const ev = Object.assign(new Event(type, { cancelable: true }), noModifiers, { key, code }, props);
    if (props.claimed) ev.preventDefault(); // Model an upstream claim, not the HUD priority test.
    await act(async () => { browser.dispatchEvent(ev); });
    return ev.defaultPrevented;
  };
  const deliverKey = async (key: string, props: Modifiers & { code?: string; repeat?: boolean; prevented?: boolean } = {}) => {
    const { code, prevented, ...modifiers } = props;
    const target = Object.assign(new EventTarget(), { closest: () => null });
    const event = Object.assign(new Event("keydown", { bubbles: true, cancelable: true }),
      noModifiers, modifiers, { key, code });
    if (prevented) event.preventDefault();
    const stop = vi.spyOn(event, "stopImmediatePropagation");
    const stopped = () => stop.mock.calls.length > 0 || event.cancelBubble;
    let claimedBeforeBubble = false;
    await act(async () => { claimedBeforeBubble = browser.deliver(event, target, stopped).claimedBeforeBubble; });
    return { claimed: claimedBeforeBubble, stopped: stopped(), prevented: event.defaultPrevented };
  };
  const doubleClick = async (button = 0, shiftKey = false) => {
    await act(async () => { canvas.dispatchEvent(Object.assign(new Event("dblclick"), { button, shiftKey })); });
  };

  return {
    game, queue, stage, world, minimap, box, query, pointer, key, deliverKey, doubleClick, tick, raf, windowRegistrations,
    browser, content, get root() { return root!; },
    get hud() { return hud; },
    setBuildProgress: async (id: string, progress: number) => {
      buildProgressSnapshot = { ...buildProgressSnapshot, [id]: { blueprint_id: "planet_blue_inhabitated", progress } };
      await act(async () => { for (const listener of progressListeners) listener(); });
    },
    setMode: async (mode: HUDState["selectedAction"]) => { await act(async () => hud.actions.setSelectedAction(mode)); },
    select: async (...ids: string[]) => { await act(async () => hud.actions.setSelection(ids)); },
    player: (id: string) => { state.playerId = id; },
    refresh: async () => {
      contentVersion.value = String(Number(contentVersion.value) + 1);
      await act(async () => root?.update(tree()));
    },
    focus: (where: "input" | "textarea" | "contenteditable" | null) => {
      doc.activeElement = where === "input" ? new InputElement() : where === "textarea" ? new TextAreaElement()
        : where === "contenteditable" ? { isContentEditable: true } : null;
    },
    ready: async (ready: boolean) => {
      state.boot.ready = ready;
      await act(async () => root?.update(tree()));
    },
    connect: (connected: boolean) => { state.connected = connected; },
    dispatch: async <T,>(type: string, detail: T) => {
      await act(async () => { browser.dispatchEvent(new DetailEvent(type, { detail })); });
    },
  };
}

export async function mountStage(...entities: Entity[]) {
  return mount({ entities });
}

/** Mount the reviewed Stage slice together with the reviewed EntityDetailPanel seam. */
export async function mountClient(entities: Entity[], selected: string[]) {
  return mount({ entities, selected, includePanel: true });
}
