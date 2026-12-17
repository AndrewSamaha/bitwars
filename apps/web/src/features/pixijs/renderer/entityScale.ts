export const GAME_WORLD_SCALE = 0.5;

export function gameEntityScale(entityScale = 1, visualScale = 1) {
  return entityScale * visualScale / 2;
}

export function gameScreenEntityScale(entityScale = 1, visualScale = 1) {
  return GAME_WORLD_SCALE * gameEntityScale(entityScale, visualScale);
}

