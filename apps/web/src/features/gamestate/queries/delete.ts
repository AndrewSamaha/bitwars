import { redis } from "../../../lib/db/connection";
import { entityKey, geoKey } from "../schema/keys";

export async function deleteEntity(id: string, gameId: string) {
  await redis.del(entityKey(id));
  await redis.zrem(geoKey(gameId), id);
}
