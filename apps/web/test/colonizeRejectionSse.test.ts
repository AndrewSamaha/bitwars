import { expect, it, vi } from "vitest";
import { create, toBinary } from "@bufbuild/protobuf";
import { parse as parseUuid } from "uuid";
import { ColonizeRejectionReason, EventsStreamRecordSchema, LifecycleEventSchema, LifecycleState } from "@bitwars/shared/gen/intent_pb";
import { emitEventFromBuffer } from "@/lib/db/utils/delta";
import type { SseChannel } from "@/lib/db/utils/sse-channel";
import type { VisibilityFilter } from "@/lib/db/utils/visibility";

it.each([LifecycleState.REJECTED, LifecycleState.CANCELED])("forwards typed colonization failures only to their owner (state %s)", async state => {
  const commandId = "0199aabb-ccdd-7ee1-8abc-0123456789ab";
  const record = create(EventsStreamRecordSchema, { record: { case: "lifecycle", value: create(LifecycleEventSchema, {
    entityId: 1n, playerId: "me", clientCmdId: parseUuid(commandId), serverTick: 42n, state,
    colonizeRejection: { reason: ColonizeRejectionReason.OUT_OF_RANGE, planetEntityId: 2n },
  }) } });
  const write = vi.fn(async (_frame: string) => {});
  const channel = { write } as unknown as SseChannel;
  const error = vi.fn();
  const bytes = Buffer.from(toBinary(EventsStreamRecordSchema, record));
  await emitEventFromBuffer(channel, "42-0", bytes, error, { playerId: "observer" } as VisibilityFilter);
  expect(write).not.toHaveBeenCalled();
  await emitEventFromBuffer(channel, "42-0", bytes, error, { playerId: "me" } as VisibilityFilter);
  expect(error).not.toHaveBeenCalled();
  const frame = write.mock.calls[0]![0];
  expect(frame).toContain("event: lifecycle");
  expect(JSON.parse(frame.match(/^data: (.*)$/m)![1]!)).toMatchObject({
    entityId: "1", clientCmdId: commandId, state,
    colonizeRejection: { reason: ColonizeRejectionReason.OUT_OF_RANGE, planetEntityId: "2" },
  });
});
