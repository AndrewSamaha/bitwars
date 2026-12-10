import { expect, it, vi } from "vitest";
import { create, toBinary } from "@bufbuild/protobuf";
import { DeltaSchema } from "@bitwars/shared/gen/delta_pb";
import { EventsStreamRecordSchema } from "@bitwars/shared/gen/intent_pb";
import { emitEventFromBuffer } from "@/lib/db/utils/delta";
import { mapDeltaToJson } from "@/lib/db/utils/protobuf";
import type { SseChannel } from "@/lib/db/utils/sse-channel";
import { VisibilityFilter } from "@/lib/db/utils/visibility";

const largeId = 18446744073709551615n;
it("round-trips non-destructive removal IDs through protobuf and SSE without precision loss", async () => {
  const record = create(EventsStreamRecordSchema, { record: { case: "delta", value: create(DeltaSchema, {
    tick: 2n, removedEntityIds: [largeId], nonDestructiveRemovedEntityIds: [largeId],
  }) } });
  const write = vi.fn(async (_frame: string) => {});
  const errors = vi.fn();
  await emitEventFromBuffer({ write } as unknown as SseChannel, "2-0",
    Buffer.from(toBinary(EventsStreamRecordSchema, record)), errors);
  expect(errors).not.toHaveBeenCalled();
  expect(write).toHaveBeenCalledOnce();
  expect(JSON.parse(write.mock.calls[0]![0].match(/^data: (.*)$/m)![1]!)).toMatchObject({
    removed_entity_ids: [String(largeId)], non_destructive_removed_entity_ids: [String(largeId)],
  });
});

it.each(["me", "observer"])("forwards only the non-destructive markers that %s may see removed", viewer => {
  const filter = new VisibilityFilter(viewer, { scout: { sensor: { range: 100 } } });
  filter.filterSnapshot({ type: "snapshot", tick: 1, entities: [
    { id: 1, entity_type_id: "scout", owner_player_id: viewer, pos: { x: 0, y: 0 } },
    { id: String(largeId), entity_type_id: "habitat", owner_player_id: "me", pos: { x: 10, y: 0 } },
    { id: 3, entity_type_id: "habitat", owner_player_id: "other", pos: { x: 1000, y: 0 } },
  ] });
  const delta = mapDeltaToJson(create(DeltaSchema, {
    tick: 2n, removedEntityIds: [largeId, 3n],
    nonDestructiveRemovedEntityIds: [largeId, 3n, 99n],
  }));
  const projected = filter.filterDelta(delta);
  expect(projected?.removed_entity_ids).toEqual([String(largeId)]);
  expect(projected?.non_destructive_removed_entity_ids).toEqual([String(largeId)]);
  expect(projected?.hidden_entity_ids).toEqual([]);
});

it("does not disclose hidden consumption, even alongside an unrelated visible update", () => {
  const filter = new VisibilityFilter("observer", { scout: { sensor: { range: 100 } } });
  filter.filterSnapshot({ type: "snapshot", tick: 1, entities: [
    { id: 1, entity_type_id: "scout", owner_player_id: "observer", pos: { x: 0, y: 0 } },
    { id: 2, entity_type_id: "habitat", owner_player_id: "me", pos: { x: 1000, y: 0 } },
  ] });
  expect(filter.filterDelta({ type: "delta", tick: 2, updates: [],
    removed_entity_ids: [2], non_destructive_removed_entity_ids: [2],
  })).toBeUndefined();
  const projected = filter.filterDelta({ type: "delta", tick: 3, updates: [{ id: 1, health: 99 }],
    non_destructive_removed_entity_ids: [2],
  });
  expect(projected?.updates).toEqual([{ id: 1, health: 99 }]);
  expect(projected?.removed_entity_ids).toEqual([]);
  expect(projected?.non_destructive_removed_entity_ids).toEqual([]);
});

it("does not attach a consumption marker to a removal withheld by witness filtering", () => {
  const filter = new VisibilityFilter("observer", { scout: { sensor: { range: 100 } } });
  filter.filterSnapshot({ type: "snapshot", tick: 1, entities: [
    { id: 1, entity_type_id: "scout", owner_player_id: "observer", pos: { x: 0, y: 0 } },
    { id: 2, entity_type_id: "habitat", owner_player_id: "me", pos: { x: 10, y: 0 } },
  ] });
  const projected = filter.filterDelta({ type: "delta", tick: 2, updates: [],
    removed_entity_ids: [2], non_destructive_removed_entity_ids: ["2"],
  }, new Map([["2", false]]));
  expect(projected?.removed_entity_ids).toEqual([]);
  expect(projected?.hidden_entity_ids).toEqual([2]);
  expect(projected?.non_destructive_removed_entity_ids).toEqual([]);
});
