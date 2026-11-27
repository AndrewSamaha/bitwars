import { createHmac, randomBytes, randomUUID, timingSafeEqual } from "node:crypto";
import { cookies } from "next/headers";

const SESSION = "bitwars_battle_session";
const SESSION_SECONDS = 12 * 60 * 60;
export const DASHED_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
export const REVISION_HASH = /^[0-9a-f]{64}$/;
const NO_STORE = { "Cache-Control": "private, no-store" };
// Dev route modules may reload independently; share the key for the lifetime of Next.
const sessionState = globalThis as typeof globalThis & { battleSessionKey?: Buffer };

interface Config { origin: string; secure: boolean }

export function battleConfig(): Config | null {
  if (process.env.NODE_ENV !== "development") return null;
  try {
    const url = new URL(process.env.BATTLE_ORIGIN ?? `http://localhost:${process.env.PORT || "3000"}`);
    if (!["http:", "https:"].includes(url.protocol) || url.href !== `${url.origin}/`) return null;
    return { origin: url.origin, secure: url.protocol === "https:" };
  } catch { return null; }
}

function sign(config: Config, data: string) {
  const key = sessionState.battleSessionKey ??= randomBytes(32);
  return createHmac("sha256", key).update("bitwars/battle/session/v1\0").update(config.origin).update("\0").update(data).digest();
}

async function sessionOwner(config: Config) {
  const value = (await cookies()).get(SESSION)?.value;
  const parts = value?.split(".");
  if (!parts || parts.length !== 3) return null;
  const [owner, expires, mac] = parts;
  if (!DASHED_ID.test(owner) || !/^\d{10,12}$/.test(expires) || !REVISION_HASH.test(mac)) return null;
  const expiry = Number(expires);
  if (expiry <= Date.now() / 1000 || expiry > Date.now() / 1000 + SESSION_SECONDS) return null;
  return timingSafeEqual(sign(config, `${owner}.${expires}`), Buffer.from(mac, "hex")) ? owner : null;
}

export function battleError(status: number, code: string, message: string) {
  return Response.json({ code, message }, { status, headers: NO_STORE });
}

export async function authorizeBattle(request?: Request) {
  const config = battleConfig();
  if (!config) return battleError(404, "battle_unavailable", "Battle is available only in development with a valid origin.");
  if (request && (request.headers.get("origin") !== config.origin || request.headers.get("sec-fetch-site") === "cross-site")) {
    return battleError(403, "wrong_origin", `Open Battle at ${config.origin} to make this request.`);
  }
  const existingOwner = await sessionOwner(config);
  if (existingOwner) return existingOwner;
  if (!request) return battleError(401, "unauthorized", "Open Battle and start a new setup to establish a browser session, then retry.");

  // A same-origin write can start a session. Reads never create one.
  const owner = randomUUID();
  const data = `${owner}.${Math.floor(Date.now() / 1000) + SESSION_SECONDS}`;
  (await cookies()).set(SESSION, `${data}.${sign(config, data).toString("hex")}`, {
    httpOnly: true, sameSite: "strict", secure: config.secure, path: "/api/content/battle", maxAge: SESSION_SECONDS,
  });
  return owner;
}
