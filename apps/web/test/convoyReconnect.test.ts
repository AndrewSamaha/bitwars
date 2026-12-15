import { afterEach, expect, it, vi } from "vitest";
const connection = vi.hoisted(() => ({
  get:vi.fn(async()=>JSON.stringify({run_id:"world"})),hget:vi.fn(async()=>"7"),
  hgetall:vi.fn(async (key:string)=> key.endsWith(":convoys") ? {
    me:JSON.stringify({player_id:"me",client_cmd_id:"root",last_client_cmd_id:"edit",route:{waypoints:[{x:10,y:20},{x:30,y:40}],next_waypoint_index:1},slots:[{entity_id:1}]}),
    enemy:JSON.stringify({player_id:"enemy",route:{waypoints:[{x:999,y:999}]}}),broken:"not json",
  } : {}),
}));
vi.mock("@/lib/db/connection",()=>({redis:connection}));
vi.mock("@/lib/content/contentReloadStatus",()=>({readAcceptedContent:vi.fn(async()=>null)}));
vi.mock("@/lib/utils",()=>({getEnv:(_name:string,fallback:string)=>fallback}));
vi.mock("@/features/users/utils/auth",()=>({requireAuthOr401:vi.fn(async()=>({auth:{playerId:"me"},res:null}))}));
import { GET } from "../src/app/api/v2/reconnect/route";
afterEach(()=>vi.clearAllMocks());
it("returns only the authenticated owner's Convoy route and command watermark on reconnect",async()=>{
  const response=await GET();expect(response.status).toBe(200);
  const body=await response.json();
  expect(body.last_processed_client_seq).toBe(7);
  expect(body.convoys).toEqual([{player_id:"me",client_cmd_id:"root",last_client_cmd_id:"edit",route:{waypoints:[{x:10,y:20},{x:30,y:40}],next_waypoint_index:1},slots:[{entity_id:1}]}]);
  expect(JSON.stringify(body)).not.toContain("999");
});
