import { expect, it } from "vitest";
import { mountStage, unit } from "./fixtures/stageInputFixture";

it.each(["Move", "Sentry", "Convoy"] as const)("%s exits targeting only after two Shift destinations", async mode => {
  const h = await mountStage(unit(1), unit(2));
  await h.select("1", "2");
  await h.setMode(mode);
  for (const x of [220, 250]) {
    await h.pointer("pointerdown", { x, y: 145, shiftKey: true });
    await h.pointer("pointerup", { x, y: 145, shiftKey: true });
    expect(h.hud.selectors.selectedAction).toBe(mode);
  }
  await h.key("keyup", "Shift", "ShiftLeft", { shiftKey: false });
  expect(h.hud.selectors.selectedAction).toBeNull();
  expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
});

const start = { x: 220, y: 145 };
const modes = ["Move", "Sentry", "Convoy"] as const;
type Stage = Awaited<ReturnType<typeof mountStage>>;
const count = (h: Stage) => [h.queue.handleMoveCommand, h.queue.handleSentryCommand, h.queue.handleConvoyCommand]
  .reduce((n, fn) => n + fn.mock.calls.length, 0);
async function setup(mode: typeof modes[number]) {
  const h = await mountStage(unit(1), unit(2));
  await h.select("1", "2"); await h.setMode(mode); return h;
}
async function tap(h: Stage, shiftKey = true) {
  await h.pointer("pointerdown", { ...start, shiftKey });
  await h.pointer("pointerup", { ...start, shiftKey });
}
it.each(modes)("%s merely armed survives release; a plain destination is one-shot", async mode => {
  const h = await setup(mode);
  await h.key("keyup", "Shift", "ShiftLeft", { shiftKey: false });
  expect(h.hud.selectors.selectedAction).toBe(mode); expect(count(h)).toBe(0);
  await tap(h, false);
  expect(h.hud.selectors.selectedAction).toBeNull();
  expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
  expect(count(h)).toBe(mode === "Move" ? 2 : 1);
});
it.each(modes.flatMap(mode => [false, true].map(later => ({ mode, later }))))(
  "$mode permanently discards release/repress during a click (later=$later)", async ({ mode, later }) => {
    const h = await setup(mode); if (later) await tap(h);
    const before = count(h);
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    await h.key("keyup", "Shift", "ShiftLeft", { shiftKey: false });
    await h.key("keydown", "Shift", "ShiftLeft", { shiftKey: true });
    await h.pointer("pointerup", { ...start, shiftKey: true });
    expect(count(h)).toBe(before); expect(h.hud.selectors.selectedAction).toBeNull();
    expect(h.hud.selectors.selectedEntities).toEqual(["1", "2"]);
  });
it.each(modes)("%s respects dual Shift, blur, hover and equal selection during a chain", async mode => {
  const h = await setup(mode); await tap(h);
  const before = count(h);
  await h.key("keyup", "Shift", "ShiftLeft", { shiftKey: true });
  expect(h.hud.selectors.selectedAction).toBe(mode);
  await h.dispatch("blur", {}); await h.select("1", "2"); await h.refresh();
  expect(h.hud.selectors.selectedAction).toBe(mode);
  await h.key("keyup", "Shift", "ShiftRight", { shiftKey: false });
  expect(h.hud.selectors.selectedAction).toBeNull(); expect(count(h)).toBe(before);
});
it.each(modes.flatMap(mode => ["focus", "not-ready", "disconnected", "claimed"].map(guard => ({ mode, guard }))))(
  "$mode invalidates guarded release without retiring mode ($guard)", async ({ mode, guard }) => {
    const h = await setup(mode);
    await h.pointer("pointerdown", { ...start, shiftKey: true });
    if (guard === "focus") h.focus("input");
    if (guard === "not-ready") await h.ready(false);
    if (guard === "disconnected") h.connect(false);
    await h.key("keyup", "Shift", "ShiftLeft", { shiftKey: false, claimed: guard === "claimed" });
    expect(h.hud.selectors.selectedAction).toBe(mode);
    h.focus(null); await h.ready(true); h.connect(true); await h.refresh();
    await h.pointer("pointerup", { ...start, shiftKey: true });
    expect(count(h)).toBe(0); expect(h.hud.selectors.selectedAction).toBeNull();
  });
it.each(modes)("%s recovers missed keyup without turning the next press into a destination", async mode => {
  const h = await setup(mode); await tap(h); const before = count(h);
  await tap(h, false);
  expect(count(h)).toBe(before); expect(h.hud.selectors.selectedAction).toBeNull();
  expect(h.hud.selectors.selectedEntities).toEqual([]);
});
it.each(modes)("%s never dismisses a newer activation on an old click release", async mode => {
  const h = await setup(mode);
  await h.pointer("pointerdown", { ...start, shiftKey: true });
  await h.setMode(null); await h.setMode(mode);
  await h.pointer("pointerup", { ...start, shiftKey: false });
  expect(count(h)).toBe(0); expect(h.hud.selectors.selectedAction).toBe(mode);
});
it.each(modes)("%s honors pan, real box, outside and minimap gesture ownership", async mode => {
  const h = await setup(mode);
  await h.pointer("pointerdown", start); await h.pointer("pointermove", {x:250,y:145});
  await h.pointer("pointerup", start); expect(count(h)).toBe(0);
  await h.pointer("pointerdown", {...start,shiftKey:true});
  await h.pointer("pointerupoutside", {...start,shiftKey:true}); expect(count(h)).toBe(0);
  await h.pointer("pointerdown", {x:690,y:110,shiftKey:true});
  await h.pointer("pointerup", {x:690,y:110,shiftKey:true}); expect(count(h)).toBe(0);
  await h.pointer("pointerdown", {...start,shiftKey:true});
  await h.pointer("pointerup", {x:400,y:300,shiftKey:true}); expect(count(h)).toBe(0);
});

it.each(modes)("%s invalidates a click across same-batch dismissal/rearm", async mode => {
  const { act } = await import("react");
  const h = await setup(mode);
  await h.pointer("pointerdown", {...start,shiftKey:true});
  await act(async () => { h.hud.actions.setSelectedAction(null); h.hud.actions.setSelectedAction(mode); });
  await h.pointer("pointerup", {...start,shiftKey:false});
  expect(count(h)).toBe(0); expect(h.hud.selectors.selectedAction).toBe(mode);
});
it.each(modes)("%s pins real ordered selection changes, not equal rebuilt arrays", async mode => {
  const h = await setup(mode);
  await h.pointer("pointerdown", {...start,shiftKey:true}); await h.select("2","1");
  await h.pointer("pointerup", {...start,shiftKey:true});
  expect(count(h)).toBe(0); expect(h.hud.selectors.selectedAction).toBe(mode);
  await tap(h); expect(count(h)).toBe(mode === "Move" ? 2 : 1);
});

it.each(modes)("%s recovers a missed keyup from explicit world motion, not a hover render", async mode => {
  const h = await setup(mode); await tap(h); const before=count(h);
  await h.refresh(); expect(h.hud.selectors.selectedAction).toBe(mode);
  await h.pointer("pointermove",{x:250,y:145,shiftKey:false});
  expect(h.hud.selectors.selectedAction).toBeNull(); expect(count(h)).toBe(before);
  expect(h.hud.selectors.selectedEntities).toEqual(["1","2"]);
});
it.each(modes)("%s keeps a real box owned by selection after a delivered Shift release", async mode => {
  const h = await mountStage(unit(1,0,0),unit(2,1472,864));
  await h.select("1"); await h.setMode(mode);
  await h.pointer("pointerdown",{x:200,y:130,shiftKey:true});
  await h.pointer("pointermove",{x:225,y:150,shiftKey:true});
  await h.key("keyup","Shift","ShiftLeft",{shiftKey:false});
  await h.pointer("pointerup",{x:230,y:150,shiftKey:false});
  expect(count(h)).toBe(0); expect(h.hud.selectors.selectedEntities).toEqual(["1","2"]);
  expect(h.hud.selectors.selectedAction).toBeNull();
});
