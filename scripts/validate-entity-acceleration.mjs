#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
process.chdir(root);
function run(command, args) {
  console.log(`\n> ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", env: process.env });
  if (result.error) throw result.error;
  console.log(`exit: ${result.status ?? result.signal}`);
  if (result.status !== 0) process.exit(result.status || 1);
}
run("git", ["rev-parse", "HEAD"]);
const version = spawnSync("pnpm", ["--version"], { encoding: "utf8" });
if (version.status !== 0 || version.stdout.trim() !== "10.15.1") {
  throw new Error("Install the repository-pinned pnpm 10.15.1 before validating");
}
run("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]);
run("pnpm", ["-C", "packages/shared", "build"]);
run("node", ["packages/content/scripts/generate-preload-entity-types.js"]);
run("cargo", ["run", "--quiet", "-p", "rts-engine", "--bin", "generate_content_schema", "--", "packages/content/entity.schema.json"]);
run("cargo", ["run", "--quiet", "-p", "rts-engine", "--bin", "generate_content_schema", "--", "--technology", "packages/content/technology.schema.json"]);
run("pnpm", ["comments:check"]);
run("pnpm", ["run", "schema:check"]);
const generated = [
  "packages/shared/src/gen",
  "services/rts-engine/src/pb",
  "packages/content/entity.schema.json",
  "packages/content/technology.schema.json",
  "packages/content/preload-entity-types.ts",
];
run("git", ["diff", "--exit-code", "HEAD", "--", ...generated]);
const status = spawnSync("git", ["status", "--porcelain", "--untracked-files=all", "--", ...generated], { encoding: "utf8" });
if (status.status !== 0 || status.stdout.trim()) throw new Error(`Generated drift: ${status.stdout}`);
run("pnpm", ["--dir", "apps/web", "exec", "vitest", "run",
  "test/contentManager.test.ts", "test/contentRevisions.test.ts", "test/contentVisuals.test.ts", "test/moveRouting.test.ts",
  "test/collectionRouting.test.ts", "test/collectionRoutingLifecycle.test.ts",
  "test/collectionCargoHud.test.ts", "test/depotLogistics.test.ts",
  "test/navigationRoutes.test.ts", "test/destinationChaining.test.ts",
  "test/convoyIntent.test.ts", "test/convoyOverlayStream.test.ts", "test/convoyReconnect.test.ts",
  "test/convoyQueue.test.ts", "test/escortIntent.test.ts", "test/resupplyIntent.test.ts",
  "test/moveRouteCutover.test.ts", "test/moveRadiationEscape.test.ts",
]);
run("pnpm", ["--dir", "apps/web", "run", "typecheck"]);
run("cargo", ["test", "-p", "rts-engine", "--lib"]);
run("cargo", ["test", "-p", "sim"]);
console.log(
  "Entity acceleration component validation passed. " +
  "Rendered browser, live gameplay and cross-surface behaviour are unverified and deferred to human testing.",
);
