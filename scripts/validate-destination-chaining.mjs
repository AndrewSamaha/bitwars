#!/usr/bin/env node
// Service-free exact-candidate gate. No dotenv, package pretest, or live services.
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
// Ignore ALL dependency lifecycle hooks. Buf ships a native binary; Vitest uses
// esbuild's platform package without needing a postinstall. No broad approval.
run("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]);
run("pnpm", ["comments:check"]);
run("pnpm", ["run", "schema:check"]);
const generated = ["packages/shared/src/gen", "services/rts-engine/src/pb"];
run("git", ["diff", "--exit-code", "HEAD", "--", ...generated]);
const status = spawnSync("git", ["status", "--porcelain", "--untracked-files=all", "--", ...generated], { encoding: "utf8" });
if (status.status !== 0 || status.stdout.trim()) throw new Error(`Generated drift: ${status.stdout}`);
run("pnpm", ["-C", "packages/shared", "build"]);
// Imported static content only; do not run the content package's wider build.
run("node", ["packages/content/scripts/generate-preload-entity-types.js"]);
run("pnpm", ["--dir", "apps/web", "exec", "vitest", "run",
  "test/clientInputIntegration.test.ts", "test/stageInputActions.test.ts",
  "test/entityDetailActions.test.ts", "test/inputActions.test.ts",
  "test/moveRouteCutover.test.ts", "test/navigationRoutes.test.ts",
  "test/convoyOverlayStream.test.ts", "test/convoyQueue.test.ts", "test/convoyIntent.test.ts", "test/convoyReconnect.test.ts", "test/destinationChaining.test.ts",
  "test/resupplyIntent.test.ts", "test/escortQueue.test.ts", "test/escortIntent.test.ts",
  "test/intentQueueFirstConnect.test.ts", "test/moveRouting.test.ts",
  "test/laserShotStream.test.ts", "test/colonizeRemovalStream.test.ts",
  "test/messages.test.ts", "test/loginResolver.test.ts",
  "test/visibility.test.ts", "test/visibilityFog.test.ts",
]);
run("pnpm", ["--dir", "apps/web", "run", "typecheck"]);
run("cargo", ["test", "-p", "rts-engine", "--lib"]);
console.log("Destination chaining component validation passed. Native/browser/live/cross-surface acceptance is unverified.");
