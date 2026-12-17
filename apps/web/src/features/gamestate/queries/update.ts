import { redis } from "../../../lib/db/connection";

const entityKey = (id: string) => `entity:${id}`;
const geoKey    = (gameId: string) => `geo:game:${gameId}`;

export async function updateEntityPosition(
  id: string,
  gameId: string,
  x: number,
  y: number,
  updatedAt = new Date()
) {
  const k = entityKey(id);
  const iso = updatedAt.toISOString();

  const exists = await redis.exists(k);
  if (!exists) throw new Error(`Entity ${id} not found`);

  const res = await redis
    .multi([
      ["JSON.SET", k, "$.x", String(x)],
      ["JSON.SET", k, "$.y", String(y)],
      ["JSON.SET", k, "$.updatedAt", JSON.stringify(iso)],
    ])
    .exec();
  if (res === null) {
    throw new Error("Failed to update entity position (transaction aborted).");
  }
}

