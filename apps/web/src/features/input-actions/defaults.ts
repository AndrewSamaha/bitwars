export const hudKeys = Object.freeze({
  entity: Object.freeze({
    "entity.move": "m",
    "entity.convoy": "v",
    "entity.escort": "e",
    "entity.sentry": "p",
    "entity.assign": "a",
    "entity.collect": "c",
    "entity.resupply": "h",
    "entity.deliver": "l",
    "entity.transport": "o",
    "entity.build": "b",
    "entity.upgrade": "u",
    "entity.colonize": "y",
    "entity.research": "t",
    "entity.repair": "r",
    "entity.jettisonCargo": "j",
    "entity.selfDestruct": "s",
    "entity.measureDistance": "d",
  } as const),
  cancel: "Escape",
  optionSlots: "qwetasdfgzxcvb",
  resourceSlots: "123456789",
  nearest: "n",
  selectAll: "a",
} as const);

export const panCodes = Object.freeze({
  "camera.panUp": Object.freeze(["KeyW", "ArrowUp"] as const),
  "camera.panLeft": Object.freeze(["KeyA", "ArrowLeft"] as const),
  "camera.panDown": Object.freeze(["KeyS", "ArrowDown"] as const),
  "camera.panRight": Object.freeze(["KeyD", "ArrowRight"] as const),
});
