import { NextRequest, NextResponse } from "next/server";
import { redis } from "@/lib/db/connection";
import { CollectIntentSchema, CollectionTravelPlanSchema, ColonizeIntentSchema, JettisonCargoIntentSchema, SelfDestructIntentSchema, ResupplyIntentSchema, AssignDepotIntentSchema, EscortIntentSchema, SentryIntentSchema, ConvoyIntentSchema, BuildIntentSchema, DeliverIntentSchema, IntentEnvelopeSchema, IntentPolicy, MoveToLocationIntentSchema, RepairIntentSchema, ResearchIntentSchema, UpgradeIntentSchema } from "@bitwars/shared/gen/intent_pb";
import { Vec2Schema } from "@bitwars/shared/gen/vec2_pb";
import { toBinary, create } from "@bufbuild/protobuf";
import { parse as parseUuid, validate as validateUuid, version as uuidVersion } from "uuid";
import { requireAuthOr401 } from "@/features/users/utils/auth";
import { ENGINE_PROTOCOL_MAJOR } from "@/lib/constants";
import { getPlayerSessionState } from "@/features/users/server/session-state";

// Map string policy names to proto enum values
const POLICY_MAP: Record<string, IntentPolicy> = {
  REPLACE_ACTIVE: IntentPolicy.REPLACE_ACTIVE,
  APPEND: IntentPolicy.APPEND,
  CLEAR_THEN_APPEND: IntentPolicy.CLEAR_THEN_APPEND,
};


// POST /api/v1/intent
// Body (JSON):
    // {
    //   "type": "Move" | "Collect" | "Build",
    //   "entity_id": 1,
    //   "target": { "x": 50.0, "y": 75.0 }, // Move only
    //   "via": [{ "x": 40.0, "y": 60.0 }], // optional Move intermediates
    //   "client_cmd_id": "uuidv7-...",
    //   "client_seq": 1,
    //   "policy": "REPLACE_ACTIVE" | "APPEND" | "CLEAR_THEN_APPEND"   (optional, default REPLACE_ACTIVE)
    // }
export async function POST(req: NextRequest) {
  try {
    const body = await req.json().catch(() => ({}));

    const { auth, res } = await requireAuthOr401();
    if (res) return res;

    const authenticatedPlayerId = auth?.playerId as string | undefined;
    if (!authenticatedPlayerId) {
      return NextResponse.json({ error: "missing player context" }, { status: 401 });
    }
    if (await getPlayerSessionState(authenticatedPlayerId) === "logging-out") {
      return NextResponse.json({ error: "logout in progress" }, { status: 409 });
    }
    // Temporary unrestricted `su` support. Authorization must validate this
    // override before it is enabled outside development.
    const actingAsId = typeof body?.as_player_id === "string" ? body.as_player_id.trim() : "";
    const playerId = actingAsId || authenticatedPlayerId;

    const gameId = process.env.GAME_ID || "demo-001";
    const stream = `rts:match:${gameId}:intents`;
    const runtimeValue = await redis.get(`rts:match:${gameId}:runtime`);
    const gameRuntime = runtimeValue ? JSON.parse(runtimeValue) : null;
    if (gameRuntime?.run_id && body.run_id !== gameRuntime.run_id) {
      return NextResponse.json({ error: "world changed; wait for the new snapshot" }, { status: 409 });
    }

    const t = (body?.type ?? "").toString();
    if (t !== "JettisonCargo" && t !== "SelfDestruct" && t !== "Escort" && t !== "Sentry" && t !== "Convoy" && t !== "Move" && t !== "Collect" && t !== "Build" && t !== "Upgrade" && t !== "Repair" && t !== "Research" && t !== "Deliver" && t !== "Transport" && t !== "Assign" && t !== "Resupply" && t !== "Colonize") {
      return NextResponse.json({ error: "unsupported type; expected Escort, Sentry, Convoy, Move, Collect, Build, Upgrade, Repair, Research, Deliver, Transport, Assign, Resupply, Colonize, SelfDestruct, or JettisonCargo" }, { status: 400 });
    }

    const entityIdVal = body?.entity_id;
    if ((t === "SelfDestruct" || t === "JettisonCargo") && (!Number.isSafeInteger(entityIdVal) || entityIdVal <= 0)) {
      return NextResponse.json({ error: `${t} requires a positive integer entity_id` }, { status: 400 });
    }
    const target = body?.target ?? {};
    const clientCmdId = (body?.client_cmd_id ?? "").toString();
    const clientSeqVal = Number(body?.client_seq);

    if (t !== "Escort" && t !== "Sentry" && t !== "Convoy" && entityIdVal === undefined) {
      return NextResponse.json({ error: "missing required field: entity_id" }, { status: 400 });
    }
    if (t === "Move" && (target?.x === undefined || target?.y === undefined)) {
      return NextResponse.json({ error: "missing required fields for Move: target.x, target.y" }, { status: 400 });
    }
    if (t === "Move" && (!Number.isFinite(target.x) || !Number.isFinite(target.y)
      || (body.via !== undefined && (!Array.isArray(body.via) || body.via.length > 255
        || body.via.some((point: unknown) => !point || typeof point !== "object"
          || !("x" in point) || typeof point.x !== "number" || !Number.isFinite(point.x)
          || !("y" in point) || typeof point.y !== "number" || !Number.isFinite(point.y)))))) {
      return NextResponse.json({ error: "Move requires a finite target and at most 255 finite intermediate destinations" }, { status: 400 });
    }
    if (t === "Build" && !String(body?.blueprint_id ?? "").trim()) {
      return NextResponse.json({ error: "missing required field for Build: blueprint_id" }, { status: 400 });
    }
    if (t === "Upgrade" && !String(body?.target_entity_type_id ?? "").trim()) {
      return NextResponse.json({ error: "missing required field for Upgrade: target_entity_type_id" }, { status: 400 });
    }
    if (t === "Research" && !String(body?.technology_id ?? "").trim()) {
      return NextResponse.json({ error: "missing required field for Research: technology_id" }, { status: 400 });
    }
    if ((t === "Repair" || t === "Deliver" || t === "Transport") && (!Number.isInteger(Number(body?.target_id)) || Number(body.target_id) <= 0)) {
      return NextResponse.json({ error: `target_id must be a positive integer for ${t}` }, { status: 400 });
    }
    if (t === "Colonize" && (!Number.isSafeInteger(Number(entityIdVal)) || Number(entityIdVal) <= 0
      || !Number.isSafeInteger(Number(body?.planet_entity_id)) || Number(body.planet_entity_id) <= 0
      || Number(body.planet_entity_id) === Number(entityIdVal))) {
      return NextResponse.json({ error: "Colonize requires a positive habitat entity_id and a distinct positive planet_entity_id" }, { status: 400 });
    }
    if ((t === "Deliver" || t === "Transport") && (!Array.isArray(body.resource_type_ids)
      || body.resource_type_ids.length === 0 || body.resource_type_ids.length > 64
      || body.resource_type_ids.some((id: unknown) => typeof id !== "string" || !id.trim()))) {
      return NextResponse.json({ error: "Deliver requires at least one resource_type_ids entry" }, { status: 400 });
    }
    if (t === "Resupply" && (!Number.isSafeInteger(Number(entityIdVal)) || Number(entityIdVal) <= 0
      || !Number.isSafeInteger(body.depot_id) || body.depot_id <= 0
      || !body.target_amounts || typeof body.target_amounts !== "object" || Array.isArray(body.target_amounts)
      || Object.keys(body.target_amounts).length === 0 || Object.keys(body.target_amounts).length > 64
      || Object.entries(body.target_amounts).some(([id, amount]) => !id.trim() || typeof amount !== "number" || !Number.isFinite(amount) || amount < 0)
      || !Object.values(body.target_amounts).some(amount => typeof amount === "number" && amount > 0))) {
      return NextResponse.json({ error: "Resupply requires a positive entity_id and depot_id, and finite nonnegative target_amounts with at least one positive target" }, { status: 400 });
    }
    if (t === "Assign" && (!Number.isSafeInteger(Number(entityIdVal)) || Number(entityIdVal) <= 0
      || !Number.isSafeInteger(body.target_id) || body.target_id < 0)) {
      return NextResponse.json({ error: "Assign requires a positive entity_id and nonnegative target_id (0 for automatic)" }, { status: 400 });
    }
    if (t === "Transport" && (!Number.isSafeInteger(Number(body?.donor_id)) || Number(body.donor_id) <= 0)) {
      return NextResponse.json({ error: "Transport requires a positive donor_id" }, { status: 400 });
    }
    const resourceTypeId = typeof body?.resource_type_id === "string" ? body.resource_type_id.trim() : "";
    const nearestCompatible = body?.nearest_compatible === true;
    if (t === "Collect" && (nearestCompatible ? Boolean(resourceTypeId) : !resourceTypeId)) {
      return NextResponse.json({ error: "Collect requires exactly one of resource_type_id or nearest_compatible" }, { status: 400 });
    }
    const travelPlan = body?.travel_plan;
    if (t === "Collect" && travelPlan !== undefined && (
      !travelPlan || typeof travelPlan !== "object" || Array.isArray(travelPlan)
      || !Number.isSafeInteger(travelPlan.source_entity_id) || travelPlan.source_entity_id <= 0
      || !Number.isSafeInteger(travelPlan.depot_entity_id) || travelPlan.depot_entity_id <= 0
      || typeof travelPlan.initial_to_depot !== "boolean"
      || ![travelPlan.waypoint_ids, travelPlan.initial_waypoint_ids].every(
        ids => Array.isArray(ids) && ids.length <= 256
          && ids.every((id: unknown) => Number.isSafeInteger(id) && Number(id) > 0))
    )) {
      return NextResponse.json({ error: "Collect travel_plan requires positive source/depot IDs, up to 256 positive waypoint IDs per leg, and initial_to_depot" }, { status: 400 });
    }

    if (!validateUuid(clientCmdId) || uuidVersion(clientCmdId) !== 7) {
      return NextResponse.json({ error: "client_cmd_id must be a UUIDv7 string" }, { status: 400 });
    }

    if (!Number.isInteger(clientSeqVal) || clientSeqVal <= 0) {
      return NextResponse.json({ error: "client_seq must be a positive integer" }, { status: 400 });
    }

    // M1: Parse policy from body (default to REPLACE_ACTIVE)
    const policyStr = (body?.policy ?? "REPLACE_ACTIVE").toString().toUpperCase();
    const policy = POLICY_MAP[policyStr] ?? IntentPolicy.REPLACE_ACTIVE;

    if (t === "Convoy" && (!Array.isArray(body.entity_ids) || body.entity_ids.length < (policy === IntentPolicy.APPEND ? 1 : 2)
      || body.entity_ids.length > 256 || new Set(body.entity_ids).size !== body.entity_ids.length
      || body.entity_ids.some((id: unknown) => !Number.isSafeInteger(id) || Number(id) <= 0)
      || !Number.isFinite(target.x) || !Number.isFinite(target.y)
      || !["REPLACE_ACTIVE", "APPEND"].includes(policyStr)
      || (policy === IntentPolicy.APPEND && (!validateUuid(body.order_client_cmd_id ?? "") || uuidVersion(body.order_client_cmd_id) !== 7))
      || (policy === IntentPolicy.REPLACE_ACTIVE && body.order_client_cmd_id != null))) {
      return NextResponse.json({ error: "Convoy requires unique member IDs, a finite target, and REPLACE_ACTIVE or root-bound APPEND" }, { status: 400 });
    }
    if (t === "Sentry" && (!Array.isArray(body.entity_ids) || body.entity_ids.length < 1 || body.entity_ids.length > 256
      || new Set(body.entity_ids).size !== body.entity_ids.length
      || body.entity_ids.some((id: unknown) => !Number.isSafeInteger(id) || Number(id) <= 0)
      || !Number.isFinite(target.x) || !Number.isFinite(target.y)
      || (policy !== IntentPolicy.REPLACE_ACTIVE && (!validateUuid(body.order_client_cmd_id ?? "") || uuidVersion(body.order_client_cmd_id) !== 7)))) {
      return NextResponse.json({ error: "Sentry requires 1–256 unique member IDs, a finite target, and the root command UUID for edits" }, { status: 400 });
    }
    if (t === "Escort" && (!Array.isArray(body.entity_ids) || body.entity_ids.length < 1 || body.entity_ids.length > 256
      || new Set(body.entity_ids).size !== body.entity_ids.length
      || body.entity_ids.some((id: unknown) => !Number.isSafeInteger(id) || Number(id) <= 0)
      || !Number.isSafeInteger(body.target_entity_id) || body.target_entity_id <= 0
      || body.entity_ids.includes(body.target_entity_id) || policyStr !== "REPLACE_ACTIVE")) {
      return NextResponse.json({ error: "Escort requires 1–256 unique member IDs, a separate target entity ID, and REPLACE_ACTIVE" }, { status: 400 });
    }
    const entityId = t === "Escort" || t === "Sentry" || t === "Convoy" ? 0n : BigInt(entityIdVal);

    const clientCmdArray = Array.from(parseUuid(clientCmdId));
    const clientCmdBytes = Uint8Array.from(clientCmdArray);
    if (clientCmdBytes.length !== 16) {
      return NextResponse.json({ error: "client_cmd_id must decode to 16 bytes" }, { status: 400 });
    }

    let bytes: Uint8Array;
    if (t === "JettisonCargo") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal), protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "jettisonCargo", value: create(JettisonCargoIntentSchema, { entityId }) },
      }));
    } else if (t === "SelfDestruct") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal), protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "selfDestruct", value: create(SelfDestructIntentSchema, { entityId }) },
      }));
    } else if (t === "Assign") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal), protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "assignDepot", value: create(AssignDepotIntentSchema, { entityId, targetId: BigInt(body.target_id) }) },
      }));
    } else if (t === "Escort") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal), protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "escort", value: create(EscortIntentSchema, {
          entityIds: body.entity_ids.map((id: number) => BigInt(id)), targetEntityId: BigInt(body.target_entity_id),
        }) },
      }));
    } else if (t === "Sentry") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal), protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "sentry", value: create(SentryIntentSchema, {
          entityIds: body.entity_ids.map((id: number) => BigInt(id)), destination: create(Vec2Schema, target),
          orderClientCmdId: body.order_client_cmd_id ? Uint8Array.from(parseUuid(body.order_client_cmd_id)) : new Uint8Array(),
        }) },
      }));
    } else if (t === "Convoy") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal),
        protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "convoy", value: create(ConvoyIntentSchema, {
          orderClientCmdId: body.order_client_cmd_id ? Uint8Array.from(parseUuid(body.order_client_cmd_id)) : new Uint8Array(),
          entityIds: body.entity_ids.map((id: number) => BigInt(id)),
          destination: create(Vec2Schema, { x: target.x, y: target.y }),
        }) },
      }));
    } else if (t === "Move") {
      const targetMsg = create(Vec2Schema, { x: Number(target.x), y: Number(target.y) });
      const move = create(MoveToLocationIntentSchema, {
        entityId,
        target: targetMsg,
        via: (body.via ?? []).map((point: { x: number; y: number }) => create(Vec2Schema, point)),
      });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes,
        intentId: new Uint8Array(),
        playerId,
        clientSeq: BigInt(clientSeqVal),
        serverTick: 0n,
        protocolVersion: ENGINE_PROTOCOL_MAJOR,
        policy,
        payload: { case: "move", value: move },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else if (t === "Collect") {
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, playerId, clientSeq: BigInt(clientSeqVal),
        protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "collect", value: create(CollectIntentSchema, {
          entityId, resourceTypeId, nearestCompatible,
          travelPlan: travelPlan === undefined ? undefined : create(CollectionTravelPlanSchema, {
            sourceEntityId: BigInt(travelPlan.source_entity_id),
            depotEntityId: BigInt(travelPlan.depot_entity_id),
            waypointIds: travelPlan.waypoint_ids.map((id: number) => BigInt(id)),
            initialWaypointIds: travelPlan.initial_waypoint_ids.map((id: number) => BigInt(id)),
            initialToDepot: travelPlan.initial_to_depot,
          }),
        }) },
      }));
    } else if (t === "Build") {
      const build = create(BuildIntentSchema, {
        entityId,
        blueprintId: String(body.blueprint_id),
        // Habitat production has no player-selected location. Keep the existing
        // wire field populated for compatibility with BuildIntent.
        location: create(Vec2Schema, { x: 0, y: 0 }),
      });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes,
        intentId: new Uint8Array(),
        playerId,
        clientSeq: BigInt(clientSeqVal),
        serverTick: 0n,
        protocolVersion: ENGINE_PROTOCOL_MAJOR,
        policy,
        payload: { case: "build", value: build },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else if (t === "Upgrade") {
      const upgrade = create(UpgradeIntentSchema, {
        entityId,
        targetEntityTypeId: String(body.target_entity_type_id),
      });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes,
        intentId: new Uint8Array(),
        playerId,
        clientSeq: BigInt(clientSeqVal),
        serverTick: 0n,
        protocolVersion: ENGINE_PROTOCOL_MAJOR,
        policy,
        payload: { case: "upgrade", value: upgrade },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else if (t === "Colonize") {
      // Forward the intent only; the engine decides eligibility and completion.
      bytes = toBinary(IntentEnvelopeSchema, create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, intentId: new Uint8Array(), playerId,
        clientSeq: BigInt(clientSeqVal), serverTick: 0n, protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "colonize", value: create(ColonizeIntentSchema, {
          entityId, planetEntityId: BigInt(Number(body.planet_entity_id)),
        }) },
      }));
    } else if (t === "Resupply") {
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, intentId: new Uint8Array(), playerId,
        clientSeq: BigInt(clientSeqVal), serverTick: 0n, protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "resupply", value: create(ResupplyIntentSchema, {
          entityId, depotId: BigInt(body.depot_id), targetAmounts: body.target_amounts,
        }) },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else if (t === "Deliver" || t === "Transport") {
      const delivery = create(DeliverIntentSchema, {
        entityId, targetId: BigInt(body.target_id),
        donorId: t === "Transport" ? BigInt(body.donor_id) : 0n,
        resourceTypeIds: [...new Set<string>(body.resource_type_ids)],
      });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, intentId: new Uint8Array(), playerId,
        clientSeq: BigInt(clientSeqVal), serverTick: 0n, protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "deliver", value: delivery },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else if (t === "Research") {
      const research = create(ResearchIntentSchema, { entityId, technologyId: String(body.technology_id) });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes, intentId: new Uint8Array(), playerId,
        clientSeq: BigInt(clientSeqVal), serverTick: 0n, protocolVersion: ENGINE_PROTOCOL_MAJOR, policy,
        payload: { case: "research", value: research },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    } else {
      const repair = create(RepairIntentSchema, {
        entityId,
        targetId: BigInt(body.target_id),
      });
      const envelope = create(IntentEnvelopeSchema, {
        clientCmdId: clientCmdBytes,
        intentId: new Uint8Array(),
        playerId,
        clientSeq: BigInt(clientSeqVal),
        serverTick: 0n,
        protocolVersion: ENGINE_PROTOCOL_MAJOR,
        policy,
        payload: { case: "repair", value: repair },
      });
      bytes = toBinary(IntentEnvelopeSchema, envelope);
    }

    const id = await (redis as any).xaddBuffer(stream, "MAXLEN", "~", 10000, "*", "data", Buffer.from(bytes), "run_id", body.run_id || "");

    return NextResponse.json({ ok: true, id: id?.toString?.() ?? String(id) });
  } catch (e: any) {
    return NextResponse.json({ error: e?.message ?? String(e) }, { status: 500 });
  }
}
