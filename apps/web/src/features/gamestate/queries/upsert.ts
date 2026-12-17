import { Entity, EntitySchema } from "@/features/gamestate/schema/entity/entity";
import { EntityDocSchema } from "@/features/gamestate/schema/entity/entityDoc";
import { toEntityDoc } from "@/features/gamestate/schema/entity/mappers";
import { redis } from "@/lib/db/connection";
import { entityKey } from "@/features/gamestate/schema/keys";
import { Command } from "ioredis";

export async function upsertEntity(entity: Entity) {
  const valid = EntitySchema.parse(entity);

  const doc = toEntityDoc(valid);

  const storage = EntityDocSchema.parse(doc);

  const payload = JSON.stringify(storage);
  await redis.sendCommand(new Command("JSON.SET", [entityKey(valid.id), "$", payload]));
}

