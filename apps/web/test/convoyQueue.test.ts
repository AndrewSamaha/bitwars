import { expect, it, vi, afterEach } from "vitest";
import { VisibilityFilter } from "../src/lib/db/utils/visibility";
import { IntentQueueManager, type SendIntentParams } from "../src/features/intent-queue/intentQueueManager";

afterEach(() => vi.unstubAllGlobals());

it("sends one convoy command and scopes member lifecycle events", async () => {
  const queue = new IntentQueueManager("test:convoy");
  const send = vi.fn(async (_params: SendIntentParams) => {});
  queue.setSendCallback(send);
  queue.handleConvoyCommand([2, 1], { x: 50, y: 60 });
  await queue.whenSubmitted();
  expect(send).toHaveBeenCalledTimes(1);
  const command = send.mock.calls[0]![0];
  if (command.kind !== "Convoy") throw new Error("Expected Convoy");
  expect(command.kind).toBe("Convoy");
  expect(command.entityIds).toEqual([2, 1]);
  const event = { clientCmdId: command.clientCmdId, intentId: "order", playerId: "me",
    serverTick: "10", reason: 1 };
  queue.onLifecycleEvent({ ...event, entityId: 1, state: 2 });
  expect(queue.getEntityState(1).active?.intentId).toBe("order");
  expect(queue.getEntityState(2).active?.intentId).toBeUndefined();
  queue.onLifecycleEvent({ ...event, entityId: 1, state: 6 });
  expect(queue.getEntityState(1).active).toBeNull();
  expect(queue.getEntityState(2).active?.kind).toBe("convoy");
  queue.onLifecycleEvent({ ...event, entityId: 2, state: 5 });
  expect(queue.getEntityState(2).active).toBeNull();
});

it("rejecting a whole convoy clears all optimistic members", () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({
    last_processed_client_seq: 1, active_intents: [],
  }))));
  const queue = new IntentQueueManager("test:convoy-reject");
  const send = vi.fn(async (_params: SendIntentParams) => {});
  queue.setSendCallback(send);
  queue.handleConvoyCommand([1, 2], { x: 50, y: 60 });
  queue.onLifecycleEvent({ clientCmdId: queue.getEntityState(1).active!.clientCmdId,
    intentId: "order", playerId: "me", serverTick: "10", state: 7, reason: 5 });
  expect(queue.getEntityState(1).active).toBeNull();
  expect(queue.getEntityState(2).active).toBeNull();
});

it("reconnect restores every member sharing the same command ID", async () => {
  vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({
    last_processed_client_seq: 5, active_intents: [1, 2].map((entity_id) => ({
      entity_id, client_cmd_id: "shared", intent_id: "order", started_tick: 4,
      intent_kind: "convoy", move_target: { x: 50, y: 60 },
    })),
  }))));
  const queue = new IntentQueueManager("test:convoy-reconnect");
  await queue.reconcileWithServer();
  queue.onLifecycleEvent({ entityId: 1, clientCmdId: "shared", intentId: "order",
    playerId: "me", serverTick: "10", state: 6, reason: 2 });
  expect(queue.getEntityState(1).active).toBeNull();
  expect(queue.getEntityState(2).active?.kind).toBe("convoy");
});

it("only exposes convoy snapshot summaries to their owner", () => {
  const filter = new VisibilityFilter("me", {});
  const result = filter.filterSnapshot({ type: "snapshot", tick: 1, entities: [],
    convoys: [{ player_id: "me" }, { player_id: "enemy" }] });
  expect(result.convoys).toEqual([{ player_id: "me" }]);
});

it("chains rapid pending destinations against one root instead of replacing", async () => {
  const queue = new IntentQueueManager("test:convoy-chain");
  const send = vi.fn(async (_params: SendIntentParams) => {});
  queue.setSendCallback(send);
  queue.handleConvoyCommand([2, 1], { x: 10, y: 20 }, { shift: true, ctrl: false });
  queue.handleConvoyCommand([1, 2], { x: 30, y: 40 }, { shift: true, ctrl: true });
  await queue.whenSubmitted();
  const [first, second] = send.mock.calls.map(([command]) => command);
  expect(first!.policy).toBe("REPLACE_ACTIVE");
  expect(second).toMatchObject({ kind: "Convoy", policy: "APPEND", orderClientCmdId: first!.clientCmdId });
  expect(second!.clientCmdId).not.toBe(first!.clientCmdId);
  expect(second!.clientSeq).toBe(first!.clientSeq + 1);
  expect(queue.getEntityState(1).active?.clientCmdId).toBe(first!.clientCmdId);
});

it("keeps confirmed Convoy routes on edit rejection and protects a newer replacement against stale removals", async () => {
  const queue = new IntentQueueManager("test:convoy-reconcile");
  const send = vi.fn(async (_params: SendIntentParams) => {}); queue.setSendCallback(send);
  const order = {intent_id:"intent",client_cmd_id:"root",last_client_cmd_id:"root",player_id:"me",started_tick:1,phase:"traveling",anchor:{x:0,y:0},
    slots:[1,2].map(entity_id=>({entity_id,offset:{x:0,y:0}})),route:{waypoints:[{x:0,y:0},{x:10,y:20}],next_waypoint_index:1,direction:1}};
  queue.applyConvoyOrders([order]);
  queue.handleConvoyCommand([1,2],{x:30,y:40},{shift:true,ctrl:false}); await queue.whenSubmitted();
  const edit = send.mock.calls[0]![0];
  expect(edit).toMatchObject({policy:"APPEND",orderClientCmdId:"root"});
  queue.onLifecycleEvent({routeEdit:true,clientCmdId:edit.clientCmdId,intentId:"edit",playerId:"me",serverTick:"2",state:7,reason:5});
  expect(queue.getEntityState(1).active?.route).toEqual(order.route);
  expect(queue.getEntityState(1).pendingMoves).toEqual([]);
  queue.handleConvoyCommand([1,2],{x:50,y:60});
  const newer = queue.getEntityState(1).active!.clientCmdId;
  queue.applyConvoyOrders([order],[{client_cmd_id:"root",player_id:"me"}]);
  expect(queue.getEntityState(1).active!.clientCmdId).toBe(newer);
});

it("retires only acknowledged previews and reconciles authoritative one-survivor membership", async () => {
  const queue = new IntentQueueManager("test:convoy-watermark");
  const send = vi.fn(async (_params: SendIntentParams) => {}); queue.setSendCallback(send);
  queue.handleConvoyCommand([1,2],{x:10,y:20},{shift:true,ctrl:false});
  queue.handleConvoyCommand([1,2],{x:30,y:40},{shift:true,ctrl:false}); await queue.whenSubmitted();
  const [root,edit] = send.mock.calls.map(([p])=>p);
  const order = {intent_id:"intent",client_cmd_id:root!.clientCmdId,last_client_cmd_id:root!.clientCmdId,player_id:"me",started_tick:1,phase:"traveling",anchor:{x:0,y:0},
    slots:[1,2].map(entity_id=>({entity_id,offset:{x:0,y:0}})),route:{waypoints:[{x:0,y:0},{x:10,y:20}],next_waypoint_index:1,direction:1}};
  queue.applyConvoyOrders([order]); expect(queue.getEntityState(2).pendingMoves.map(p=>p.clientCmdId)).toEqual([edit!.clientCmdId]);
  queue.applyConvoyOrders([{...order,last_client_cmd_id:edit!.clientCmdId,slots:[order.slots[1]!]}]);
  expect(queue.getEntityState(1).active).toBeNull(); expect(queue.getEntityState(2).pendingMoves).toEqual([]);
  queue.handleConvoyCommand([2],{x:50,y:60},{shift:true,ctrl:true}); await queue.whenSubmitted();
  expect(send.mock.calls[2]![0]).toMatchObject({policy:"APPEND",orderClientCmdId:root!.clientCmdId,entityIds:[2]});
});

it("serializes rapid pending edits and never falls back to replacement after ambiguous transport failure", async () => {
  vi.stubGlobal("fetch",vi.fn(async()=>new Response(JSON.stringify({last_processed_client_seq:0,active_intents:[],convoys:[]}))));
  const queue = new IntentQueueManager("test:convoy-transport");
  let release!: () => void;
  const first = new Promise<void>(resolve=>{release=resolve;});
  let sends=0;
  const send=vi.fn(async (_params:SendIntentParams)=>{ if(++sends===1){await first;throw new Error("ambiguous acceptance");} });
  queue.setSendCallback(send);
  queue.handleConvoyCommand([1,2],{x:10,y:20},{shift:true,ctrl:false});
  queue.handleConvoyCommand([1,2],{x:30,y:40},{shift:true,ctrl:false});
  await Promise.resolve(); expect(send).toHaveBeenCalledTimes(1);
  const root=send.mock.calls[0]![0].clientCmdId;
  release(); await queue.whenSubmitted();
  expect(send.mock.calls.map(([command])=>command.policy)).toEqual(["REPLACE_ACTIVE","APPEND"]);
  expect(send.mock.calls[1]![0]).toMatchObject({orderClientCmdId:root});
});

it("keeps full group routes authoritative without serializing them once per member into browser storage", () => {
  const storage=new Map<string,string>();
  vi.stubGlobal("localStorage",{getItem:(key:string)=>storage.get(key)??null,setItem:(key:string,value:string)=>storage.set(key,value)});
  const queue=new IntentQueueManager("test:convoy-storage");
  const order={intent_id:"intent",client_cmd_id:"root",last_client_cmd_id:"edit",player_id:"me",started_tick:1,phase:"traveling",anchor:{x:0,y:0},
    slots:[1,2].map(entity_id=>({entity_id,offset:{x:0,y:0}})),route:{waypoints:[{x:0,y:0},{x:10,y:20},{x:30,y:40}],next_waypoint_index:1,direction:1}};
  queue.applyConvoyOrders([order]);
  expect(queue.getEntityState(1).active?.route).toEqual(order.route);
  const persisted=JSON.parse(storage.get("test:convoy-storage")!);
  expect(persisted.entities["1"].active).toMatchObject({kind:"convoy",clientCmdId:"root",target:{x:10,y:20}});
  expect(persisted.entities["1"].active.route).toBeUndefined();
  expect(persisted.entities["1"].active.convoy).toBeUndefined();
  const restored=new IntentQueueManager("test:convoy-storage");
  expect(restored.getEntityState(1).active?.route).toBeUndefined();
  restored.applyConvoyOrders([order]);
  expect(restored.getEntityState(1).active?.route).toEqual(order.route);
});

it("reports a stale edit through existing feedback without clearing accepted root presentation", () => {
  const events=new EventTarget();vi.stubGlobal("window",events);
  const received=vi.fn();events.addEventListener("bitwars:command-feedback",event=>received((event as CustomEvent).detail));
  const queue=new IntentQueueManager("test:convoy-stale-feedback");queue.setSendCallback(async()=>{});
  const order={intent_id:"intent",client_cmd_id:"root",last_client_cmd_id:"root",player_id:"me",started_tick:1,phase:"traveling",anchor:{x:0,y:0},
    slots:[1,2].map(entity_id=>({entity_id,offset:{x:0,y:0}})),route:{waypoints:[{x:0,y:0},{x:10,y:20}],next_waypoint_index:1,direction:1}};
  queue.applyConvoyOrders([order]);queue.handleConvoyCommand([1,2],{x:30,y:40},{shift:true,ctrl:false});
  const edit=queue.getEntityState(1).pendingMoves[0]!.clientCmdId;
  queue.onLifecycleEvent({routeEdit:true,clientCmdId:edit,intentId:"edit",playerId:"me",serverTick:"2",state:7,reason:14});
  expect(received).toHaveBeenCalledWith({kind:"destination-edit-rejected",command:"Convoy",reason:14});
  expect(queue.getEntityState(1).active?.clientCmdId).toBe("root");
  expect(queue.getEntityState(1).pendingMoves).toEqual([]);
});
