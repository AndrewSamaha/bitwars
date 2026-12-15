import { readAcceptedContent } from "@/lib/content/contentReloadStatus";
import { NextResponse } from "next/server";
import { redis } from "@/lib/db/connection";
import { getEnv } from "@/lib/utils";
import { requireAuthOr401 } from "@/features/users/utils/auth";
import { ENGINE_PROTOCOL_MAJOR } from "@/lib/constants";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

const DEFAULT_GAME_ID = "demo-001";

/**
 * M2 Reconnect Handshake Endpoint
 *
 * GET /api/v2/reconnect
 *
 * Returns the server-side tracking state for the authenticated player so the
 * client can reconcile its local intent queue after a reconnect without
 * duplicating or skipping intents.
 *
 * Response shape:
 * {
 *   server_tick:                number,   // tick from the latest snapshot metadata
 *   protocol_version:          number,   // engine protocol major
 *   content_version:           string,   // M4: xxh3 hex hash of content pack ("" if none)
 *   player_id:                 string,   // M7: current player id (for resource ledger display)
 *   last_processed_client_seq: number,   // last client_seq the server applied for this player
 *   active_intents: [                    // per-entity active intents belonging to this player
 *     {
 *       entity_id:      number,
 *       intent_id:      string,          // dashed UUID
 *       client_cmd_id:  string,          // dashed UUID
 *       player_id:      string,
 *       started_tick:   number,
 *       intent_kind:    string,          // move|attack|build|collect
 *       move_target?:   { x:number, y:number },
 *     },
 *     ...
 *   ]
 * }
 */
export async function GET() {
  try {
    const { auth, res } = await requireAuthOr401();
    if (res) return res;

    const playerId = auth?.playerId;
    if (!playerId) {
      return NextResponse.json({ error: "missing player context" }, { status: 401 });
    }

    const GAME_ID = getEnv("GAME_ID", DEFAULT_GAME_ID);

    const runtimeValue = await redis.get(`rts:match:${GAME_ID}:runtime`);
    const gameRuntime = runtimeValue ? JSON.parse(runtimeValue) : {};

    // Read server_tick from the latest snapshot metadata
    const snapshotMetaKey = `snapshot_meta:${GAME_ID}`;
    const meta: Record<string, string> = await (redis as any).hgetall(snapshotMetaKey) ?? {};
    const serverTick = Number(meta?.tick ?? 0);

    const acceptedContent = await readAcceptedContent();
    const contentVersion: string = acceptedContent?.content_revision ?? "";

    // Read last_processed_client_seq for this player
    const playerSeqKey = `rts:match:${GAME_ID}:player_seq`;
    const seqVal: string | null = await (redis as any).hget(playerSeqKey, playerId);
    const lastProcessedClientSeq = seqVal ? Number(seqVal) : 0;

    // Read per-entity active intents, filter to this player
    const activeIntentsKey = `rts:match:${GAME_ID}:active_intents`;
    const allFields: Record<string, string> = await (redis as any).hgetall(activeIntentsKey) ?? {};

    const activeIntents: Array<{
      entity_id: number;
      intent_id: string;
      client_cmd_id: string;
      player_id: string;
      started_tick: number;
      intent_kind: string;
      transfer_route?: { donor_id: number; target_id: number; resource_type_ids: string[] };
      move_target?: { x: number; y: number };
      move_route?: { waypoints: Array<{ x: number; y: number }>; next_waypoint_index: number; last_client_cmd_id?: string };
      collect_resource_type_id?: string;
      collect_nearest_compatible?: boolean;
      collect_travel_plan?: {
        source_entity_id: number;
        depot_entity_id: number;
        waypoint_ids: number[];
        initial_waypoint_ids: number[];
        initial_to_depot: boolean;
      };
      resupply?: { depot_id: number; target_amounts: Record<string, number> };
      colonize_planet_entity_id?: number;
      blueprint_id?: string;
      progress?: number;
    }> = [];

    for (const [, json] of Object.entries(allFields)) {
      try {
        const entry = JSON.parse(json);
        if (entry?.player_id === playerId) {
          const mt = entry?.move_target;
          activeIntents.push({
            entity_id: Number(entry.entity_id),
            intent_id: String(entry.intent_id ?? ""),
            client_cmd_id: String(entry.client_cmd_id ?? ""),
            player_id: String(entry.player_id ?? ""),
            started_tick: Number(entry.started_tick ?? 0),
            intent_kind: String(entry.intent_kind ?? ""),
            ...(entry.move_route ? { move_route: entry.move_route } : {}),
            ...(typeof entry.collect_resource_type_id === "string" ? { collect_resource_type_id: entry.collect_resource_type_id } : {}),
            ...(typeof entry.collect_nearest_compatible === "boolean" ? { collect_nearest_compatible: entry.collect_nearest_compatible } : {}),
            ...(entry.collect_travel_plan ? { collect_travel_plan: entry.collect_travel_plan } : {}),
            ...(entry.resupply ? { resupply: entry.resupply } : {}),
            ...(entry.transfer_route ? { transfer_route: entry.transfer_route } : {}),
            ...(Number.isSafeInteger(Number(entry.colonize_planet_entity_id)) && Number(entry.colonize_planet_entity_id) > 0
              ? { colonize_planet_entity_id: Number(entry.colonize_planet_entity_id) } : {}),
            ...(typeof entry.blueprint_id === "string" ? { blueprint_id: entry.blueprint_id } : {}),
            ...(Number.isFinite(Number(entry.progress)) ? { progress: Number(entry.progress) } : {}),
            ...(mt && Number.isFinite(Number(mt?.x)) && Number.isFinite(Number(mt?.y))
              ? { move_target: { x: Number(mt.x), y: Number(mt.y) } }
              : {}),
          });
        }
      } catch {
        // Skip malformed entries
      }
    }

    const escortFields: Record<string, string> = await redis.hgetall(`rts:match:${GAME_ID}:escorts`);
    const escortOrders = Object.values(escortFields).flatMap((value) => {
      try { const order = JSON.parse(value); return order.player_id === playerId ? [order] : []; }
      catch { return []; }
    });
    const sentryFields: Record<string, string> = await redis.hgetall(`rts:match:${GAME_ID}:sentries`);
    const sentryOrders = Object.values(sentryFields).flatMap((value) => {
      try { const order = JSON.parse(value); return order.player_id === playerId ? [order] : []; }
      catch { return []; }
    });
    const convoyFields: Record<string, string> = await redis.hgetall(`rts:match:${GAME_ID}:convoys`);
    const convoys = Object.values(convoyFields).flatMap(value => {
      try { const order = JSON.parse(value); return order.player_id === playerId ? [order] : []; }
      catch { return []; }
    });
    return NextResponse.json({
      run_id: gameRuntime.run_id ?? "",
      server_tick: serverTick,
      protocol_version: ENGINE_PROTOCOL_MAJOR,
      content_version: contentVersion,
      player_id: playerId,
      last_processed_client_seq: lastProcessedClientSeq,
      active_intents: activeIntents,
      escort_orders: escortOrders,
      sentry_orders: sentryOrders,
      convoys,
    });
  } catch (e: any) {
    return NextResponse.json({ error: e?.message ?? String(e) }, { status: 500 });
  }
}
