import { act } from "react";
import type { ReactTestInstance } from "react-test-renderer";
import { expect, it, vi } from "vitest";
import { ColonizeRejectionReason as Reason } from "@bitwars/shared/gen/intent_pb";
import { mountClient, unit } from "./fixtures/stageInputFixture";
import { colonizeReasonText } from "@/features/hud/colonizeTargets";
import { COLONIZE_COMPLETED_EVENT, COLONIZE_STATUS_EVENT, COMMAND_FEEDBACK_EVENT } from "@/features/gamestate/events";
import { buildProgressStore } from "@/features/build-state/buildProgressStore";
import { drawBuildArc } from "@/features/hud/graphics/hoverIndicator";
import { gestureId } from "@/features/input-actions";
import type { Entity } from "@/features/gamestate/world";

const point = { x: 222, y: 145 };
const text = (node: ReactTestInstance): string => node.children.map(child => typeof child === "string" ? child : text(child)).join("");
type Client = Awaited<ReturnType<typeof mountClient>>;
const actions = (h: Client) => h.root.root.findAllByType("div").filter(node => node.props.role === "button");
const name = (node: ReactTestInstance) => text(node.findAllByType("span")[1]!);
const highlighted = (h: Client) => actions(h).filter(node => node.props["aria-pressed"]).map(name);
const click = async (h: Client, label: string) => {
  await act(async () => { actions(h).find(node => name(node) === label)!.props.onClick(); });
};
const tap = async (h: Client, target?: Entity, position = point) => {
  await h.pointer("pointerdown", position, { child: target });
  await h.pointer("pointerup", position);
};
const hover = async (h: Client, target: Entity | null) => {
  await act(async () => h.hud.actions.setHovered(target));
};
async function setup(fields: Entity = {}) {
  const actor = unit(1, 1280, 800, { entity_type_id: "habitat", health: 100, resources: [{ resource_type: "minerals", amount: 25 }] });
  const planet = unit(2, 1408, 800, { entity_type_id: "planet_blue", owner_player_id: "universe", health: 100,
    resource_deposit: { amount: 500, remaining: 300 }, ...fields });
  const h = await mountClient([actor, planet], ["1"]);
  h.content.entity_types.habitat = { speed: 5, health: 100, max_capacity: { minerals: 100 },
    builds: [{ entity_type_id: "worker" }], upgrades: [{ entity_type_id: "hauler" }],
    colonizes: { entity_type_id: "planet_blue", duration_seconds: 120, range: 1200 } };
  h.content.entity_types.planet_blue = { health: 100, speed: 0 };
  await h.refresh();
  return { h, actor, planet };
}

it.each(["button", "key"])("Colonize is an exclusive top-level action with its own child row (%s)", async path => {
  const { h } = await setup();
  expect(actions(h).map(name)).toEqual(expect.arrayContaining(["colonize", "build", "upgrade", "move"]));
  expect(highlighted(h)).toEqual([]);
  const activate = async (label: string, key: string) => {
    if (path === "button") await click(h, label);
    else expect(await h.deliverKey(key)).toMatchObject({ claimed: true });
  };
  for (const [other, key, child] of [["build", "b", "Build:"], ["upgrade", "u", "Upgrade:"], ["move", "m", null]] as const) {
    await activate("colonize", "y");
    expect(highlighted(h)).toEqual(["colonize"]);
    const childRow = h.root.root.findAllByProps({ role: "status" }).find(node => text(node).startsWith("Colonize:"))!;
    // The button is wrapped by AvailableAction; its parent is the host actions row.
    const topRow = actions(h)[0]!.parent!.parent!;
    // Compare identities without asking failure formatting to serialize React fiber trees.
    expect(childRow.parent === topRow.parent).toBe(true);
    expect(topRow.parent!.children.indexOf(childRow)).toBe(topRow.parent!.children.indexOf(topRow) + 1);
    expect(text(childRow)).toContain("Select a neutral blue planet in range.");
    if (child) expect(text(h.root.root)).not.toContain(child);
    await activate(other, key);
    expect(highlighted(h)).toEqual([other]);
    expect(text(h.root.root)).not.toContain("Colonize: Select");
    if (child) expect(text(h.root.root)).toContain(child);
  }
  await activate("colonize", "y");
  await activate("colonize", "y");
  expect(highlighted(h)).toEqual([]);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
});

it("only exposes Colonize for one live owned capable habitat, never a remembered one", async () => {
  const { h, actor } = await setup();
  for (const fields of [{ health: 0 }, { owner_player_id: "them" }, { remembered: { last_seen_tick: 1 } }]) {
    Object.assign(actor, fields);
    await h.refresh();
    expect(actions(h).map(name)).not.toContain("colonize");
    expect(await h.deliverKey("y")).toMatchObject({ claimed: false });
    Object.assign(actor, { health: 100, owner_player_id: "me", remembered: undefined });
  }
  await h.select("1", "2");
  expect(actions(h).map(name)).not.toContain("colonize");
  await h.select("1");
  delete h.content.entity_types.habitat!.colonizes;
  await h.refresh();
  expect(actions(h).map(name)).not.toContain("colonize");
});

it.each([
  ["wrong type", { entity_type_id: "depot" }, Reason.TARGET_WRONG_TYPE],
  ["owned", { owner_player_id: "them" }, Reason.TARGET_NOT_NEUTRAL],
  ["dead", { health: 0 }, Reason.TARGET_DEAD],
  ["empty", { resource_deposit: { amount: 500, remaining: 0 } }, Reason.TARGET_NO_DEPOSIT],
  ["missing deposit", { resource_deposit: null }, Reason.TARGET_NO_DEPOSIT],
  ["out of range", { pos: { x: 2481, y: 800 } }, Reason.OUT_OF_RANGE],
  ["last known", { remembered: { last_seen_tick: 1 } }, Reason.TARGET_MISSING],
] as const)("shows the %s blocker before committing and sends no intent", async (_label, fields, reason) => {
  const { h, planet } = await setup(fields);
  await click(h, "colonize");
  expect(text(h.root.root)).toContain("No eligible planet in range.");
  await hover(h, planet);
  expect(text(h.root.root)).toContain(colonizeReasonText(reason));
  const feedback = vi.fn();
  h.browser.addEventListener(COMMAND_FEEDBACK_EVENT, feedback);
  await tap(h, planet);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
  expect(highlighted(h)).toEqual(["colonize"]);
  expect((feedback.mock.calls[0]![0] as CustomEvent).detail).toEqual({ kind: "colonize-blocked", reason });
});

it("targets through the named Stage path exactly once and never predicts world outcomes", async () => {
  const { h, actor, planet } = await setup();
  const completed = vi.fn();
  h.browser.addEventListener(COLONIZE_COMPLETED_EVENT, completed);
  await h.deliverKey("y");
  await hover(h, planet);
  expect(text(h.root.root)).toContain("Click to colonize planet #2.");
  await tap(h, planet);
  expect(gestureId).toHaveBeenCalledWith("world", "colonizeTap");
  expect(h.queue.handleColonizeCommand.mock.calls).toEqual([[1, 2]]);
  expect(highlighted(h)).toEqual([]);
  expect(h.game.world.entities.includes(actor)).toBe(true);
  expect(planet.entity_type_id).toBe("planet_blue");
  expect(planet.owner_player_id).toBe("universe");
  expect(planet.resource_deposit?.remaining).toBe(300);
  expect(actor.resources).toEqual([{ resource_type: "minerals", amount: 25 }]);
  await h.tick(180_000);
  expect(completed).not.toHaveBeenCalled();
  expect(planet.owner_player_id).toBe("universe");
});

it.each(["Escape", "repeat activation", "empty space", "switch action"])("closes target selection without dispatch on %s", async how => {
  const { h } = await setup();
  await click(h, "colonize");
  if (how === "Escape") await h.deliverKey("Escape");
  if (how === "repeat activation") await h.deliverKey("y");
  if (how === "empty space") await tap(h);
  if (how === "switch action") await h.deliverKey("m");
  expect(h.hud.selectors.selectedAction).toBe(how === "switch action" ? "Move" : null);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
});

it("does not submit a stale target after a camera pan or a minimap gesture", async () => {
  const { h, planet } = await setup();
  await click(h, "colonize");
  await h.pointer("pointerdown", point, { child: planet });
  await h.pointer("pointermove", { x: 240, y: 145 });
  await h.pointer("pointerup", { x: 240, y: 145 });
  await tap(h);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
  await click(h, "colonize");
  await tap(h, planet, { x: 690, y: 110 });
  await tap(h);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
});

it("registers the channel for panel and Stage progress, renders server values, and never completes from progress", async () => {
  const { h, actor, planet } = await setup();
  actor.active_intent_kind = "colonize";
  await h.refresh();
  expect(buildProgressStore.setIds).toHaveBeenCalledWith(expect.any(Symbol), ["1"]);
  vi.mocked(buildProgressStore.setIds).mockClear();
  const nextScanAt = performance.now() + 1_000;
  vi.spyOn(performance, "now").mockReturnValue(nextScanAt);
  await h.tick();
  expect(buildProgressStore.setIds).toHaveBeenCalledWith(expect.any(Symbol), ["1"]);
  await h.setBuildProgress("1", 0.4);
  expect(text(h.root.root)).toContain("Colonization channel running:");
  expect(text(h.root.root)).toContain("40%");
  expect(h.root.root.findByProps({ "aria-label": "Colonization progress" }).props.value).toBe(0.4);
  await h.tick();
  expect(drawBuildArc).toHaveBeenCalledWith(expect.anything(), 0.4);
  const completed = vi.fn();
  h.browser.addEventListener(COLONIZE_COMPLETED_EVENT, completed);
  await h.setBuildProgress("1", 1);
  await h.tick(180_000);
  expect(completed).not.toHaveBeenCalled();
  expect(highlighted(h)).toEqual([]); // Executing is not selected (DSGN-001.b).
  expect(planet.owner_player_id).toBe("universe");
  expect(h.game.world.entities.includes(actor)).toBe(true);
  await h.dispatch(COLONIZE_STATUS_EVENT, { actorEntityId: "1", planetEntityId: "2", state: "cancelled", reason: Reason.OUT_OF_RANGE });
  expect(text(h.root.root)).toContain("Colonization cancelled");
  expect(text(h.root.root)).toContain(colonizeReasonText(Reason.OUT_OF_RANGE));
});

it("shows the planet's colonizable hint only with a live player habitat in range", async () => {
  const { h, actor, planet } = await setup();
  await h.select("2"); // Inspect a planet panel; no orders are issued from it.
  expect(text(h.root.root)).toContain("Colonizable: select your habitat in range");
  actor.pos = { x: 10_000, y: 10_000 };
  await h.refresh();
  expect(text(h.root.root)).not.toContain("Colonizable:");
  actor.pos = { ...planet.pos! };
  actor.remembered = { last_seen_tick: 1 };
  await h.refresh();
  expect(text(h.root.root)).not.toContain("Colonizable:");
});

it("forwards the queued Colonize intent through the Stage HTTP adapter unchanged", async () => {
  const { h } = await setup();
  const send = h.queue.setSendCallback.mock.lastCall![0] as (params: unknown) => Promise<void>;
  const request = vi.fn(async (_url: string, _init: RequestInit) => ({ ok: true }));
  vi.stubGlobal("fetch", request);
  await send({ kind: "Colonize", entityId: 1, planetEntityId: 2, clientCmdId: "command", clientSeq: 12, policy: "REPLACE_ACTIVE" });
  expect(request).toHaveBeenCalledWith("/api/v1/intent", expect.objectContaining({ method: "POST" }));
  const init = request.mock.calls[0]![1] as RequestInit;
  expect(JSON.parse(init.body as string)).toEqual(expect.objectContaining({
    type: "Colonize", entity_id: 1, planet_entity_id: 2, client_cmd_id: "command", client_seq: 12, policy: "REPLACE_ACTIVE",
  }));
});

it("rechecks endpoints at the pointer release rather than trusting the selection preview", async () => {
  const { h, planet } = await setup();
  await click(h, "colonize");
  await hover(h, planet);
  expect(text(h.root.root)).toContain("Click to colonize");
  await h.pointer("pointerdown", point, { child: planet });
  planet.owner_player_id = "other";
  await h.pointer("pointerup", point);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
  expect(highlighted(h)).toEqual(["colonize"]);
});

it.each(["Escape", "switch", "selection change"])("never reinterprets a Colonize press after %s before release", async how => {
  const { h, planet } = await setup();
  await click(h, "colonize");
  await h.pointer("pointerdown", point, { child: planet });
  if (how === "Escape") await h.deliverKey("Escape");
  if (how === "switch") await h.deliverKey("m");
  if (how === "selection change") await h.select("2");
  await h.pointer("pointerup", point);
  expect(h.queue.handleColonizeCommand).not.toHaveBeenCalled();
  expect(h.queue.handleMoveCommand).not.toHaveBeenCalled();
});

it("shows completion only on delivery of the confirmed lifecycle status", async () => {
  const { h } = await setup();
  expect(text(h.root.root)).not.toContain("Colonization completed");
  await h.dispatch(COLONIZE_STATUS_EVENT, { actorEntityId: "1", planetEntityId: "2", state: "completed" });
  expect(text(h.root.root)).toContain("Colonization completed (confirmed by server).");
});
