import { Application, type ApplicationOptions } from "pixi.js";

export async function createPixiStoryApplication(options: Partial<ApplicationOptions>) {
  const app = new Application();
  await app.init({
    antialias: true,
    autoDensity: true,
    resolution: window.devicePixelRatio || 1,
    ...options,
  });
  return app;
}

