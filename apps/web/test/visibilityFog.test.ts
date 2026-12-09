import { describe, expect, it } from "vitest";
import { getOwnedSensorSources, isWithinSensorRange } from "@/features/pixijs/renderer/visibilityFog";

describe("getOwnedSensorSources", () => {
  it("uses only the current player's sensor ranges", () => {
    const sources = getOwnedSensorSources(
      [
        { owner_player_id: "me", entity_type_id: "sensor", pos: { x: 10, y: 20 } },
        { owner_player_id: "other", entity_type_id: "sensor", pos: { x: 30, y: 40 } },
        { owner_player_id: "me", entity_type_id: "bright-star", pos: { x: 50, y: 60 } },
      ],
      "me",
      (type) => type === "sensor" ? 4_000 : undefined,
    );

    expect(sources).toEqual([{ x: 10, y: 20, range: 4_000 }]);
  });

  it("does not count target visibility range as sensor coverage", () => {
    const sources = [{ x: 0, y: 0, range: 400 }];

    expect(isWithinSensorRange({ x: 300, y: 0 }, sources)).toBe(true);
    expect(isWithinSensorRange({ x: 5_000, y: 0 }, sources)).toBe(false);
  });
});

it("does not present an upgrade or colonization channel as an active sensor", () => {
  for (const kind of ["upgrade", "colonize"]) {
    expect(getOwnedSensorSources([{ owner_player_id: "me", entity_type_id: "habitat", active_intent_kind: kind, pos: { x: 0, y: 0 } }], "me", () => 400)).toEqual([]);
  }
  expect(getOwnedSensorSources([{ owner_player_id: "me", entity_type_id: "habitat", active_intent_kind: "move", pos: { x: 0, y: 0 } }], "me", () => 400)).toEqual([{ x: 0, y: 0, range: 400 }]);
});
