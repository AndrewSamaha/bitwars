import { expect, it } from "vitest";
import { create, fromBinary, toBinary } from "@bufbuild/protobuf";
import { SnapshotSchema } from "@bitwars/shared/gen/snapshot_pb";
import { MoveOrderStateSchema, NavigationRouteSchema, RouteTraversal } from "@bitwars/shared/gen/navigation_pb";
import { Vec2Schema } from "@bitwars/shared/gen/vec2_pb";
import { mapSnapshotToJson } from "../src/lib/db/utils/protobuf";
import { VisibilityFilter } from "../src/lib/db/utils/visibility";

it("decodes and projects a Move checkpoint's root identity and route cursor", () => {
  const order = create(MoveOrderStateSchema, {
    entityId: 42n, playerId: "me", intentId: new Uint8Array(16).fill(1),
    clientCmdId: new Uint8Array(16).fill(2), startedTick: 5n,
    route: create(NavigationRouteSchema, {
      waypoints: [create(Vec2Schema, { x: 10, y: 20 }), create(Vec2Schema, { x: 30, y: 40 })],
      nextWaypointIndex: 1, direction: 1, traversal: RouteTraversal.FINISH_AT_END,
    }),
  });
  const checkpoint = create(SnapshotSchema, { tick: 10n, moveOrders: [order] });
  const decoded = fromBinary(SnapshotSchema, toBinary(SnapshotSchema, checkpoint));
  const payload = mapSnapshotToJson(decoded);
  expect(payload.move_orders[0]).toMatchObject({ entity_id: 42, player_id: "me", started_tick: 5,
    intent_id: "01010101-0101-0101-0101-010101010101", client_cmd_id: "02020202-0202-0202-0202-020202020202",
    route: { waypoints: [{ x: 10, y: 20 }, { x: 30, y: 40 }], next_waypoint_index: 1, direction: 1 } });
});

it("filters other owners' Move route destinations from snapshots", () => {
  const filter = new VisibilityFilter("me", {});
  const payload = filter.filterSnapshot({ type: "snapshot", tick: 10, entities: [],
    move_orders: [{ player_id: "me" }, { player_id: "enemy" }] });
  expect(payload.move_orders).toEqual([{ player_id: "me" }]);
});

it("round-trips Convoy route cursor, watermark and canonical root identity in owner-only route deltas", async () => {
  const { ConvoyOrderStateSchema } = await import("@bitwars/shared/gen/navigation_pb");
  const { DeltaSchema } = await import("@bitwars/shared/gen/delta_pb");
  const { mapDeltaToJson } = await import("../src/lib/db/utils/protobuf");
  const order = create(ConvoyOrderStateSchema, { playerId:"me", intentId:new Uint8Array(16).fill(1),
    clientCmdId:new Uint8Array(16).fill(2),lastClientCmdId:new Uint8Array(16).fill(3),startedTick:5n,traveling:true,
    route:create(NavigationRouteSchema,{waypoints:[{x:0,y:0},{x:10,y:20},{x:30,y:40}],nextWaypointIndex:2,direction:1,traversal:RouteTraversal.FINISH_AT_END}),
    slots:[{entityId:1n,offset:{x:1,y:2}}],anchor:{x:10,y:20},destination:{x:30,y:40} });
  const snapshot = mapSnapshotToJson(fromBinary(SnapshotSchema,toBinary(SnapshotSchema,create(SnapshotSchema,{convoys:[order]}))));
  expect(snapshot.convoys[0]).toMatchObject({client_cmd_id:"02020202-0202-0202-0202-020202020202",last_client_cmd_id:"03030303-0303-0303-0303-030303030303",phase:"traveling",route:{next_waypoint_index:2}});
  const payload = mapDeltaToJson(create(DeltaSchema,{convoyOrderUpdates:[order,{...order,playerId:"enemy"}]}));
  const filter = new VisibilityFilter("me", {});
  filter.filterSnapshot({type:"snapshot",tick:0,entities:[]});
  expect(filter.filterDelta(payload)?.convoy_order_updates).toEqual(snapshot.convoys);
  const removal = mapDeltaToJson(create(DeltaSchema,{convoyOrderRemovals:[{playerId:"me",clientCmdId:order.clientCmdId},{playerId:"enemy",clientCmdId:order.clientCmdId}]}));
  expect(filter.filterDelta(removal)?.convoy_order_removals).toEqual([{player_id:"me",client_cmd_id:snapshot.convoys[0]!.client_cmd_id}]);
});
