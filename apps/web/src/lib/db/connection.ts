import Redis from "ioredis";

const url = process.env.GAMESTATE_REDIS_URL || "redis://127.0.0.1:6379";
export const redis = new Redis(url, {
  connectTimeout: 2_000,
  commandTimeout: 2_000,
  maxRetriesPerRequest: 1,
});

export const streamRedis = new Redis(url, {
  connectTimeout: 2_000,
  commandTimeout: 20_000,
  maxRetriesPerRequest: 1,
});

