import * as PIXI from "pixi.js";

export function isLiveSprite(s: PIXI.Sprite | undefined | null): s is PIXI.Sprite {
    return !!s && !(s as any).destroyed && !!s.position && !!s.scale;
}

