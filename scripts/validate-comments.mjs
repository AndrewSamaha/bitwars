#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
function run(command, args) {
  console.log(`\n> ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", env: process.env });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status || 1);
}

run("git", ["rev-parse", "HEAD"]);
const version = spawnSync("pnpm", ["--version"], { cwd: root, encoding: "utf8" });
if (version.status !== 0 || version.stdout.trim() !== "10.15.1") {
  throw new Error("Install the repository-pinned pnpm 10.15.1 before validating");
}
run("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]);
run("pnpm", ["comments:test"]);
run("pnpm", ["comments:check"]);
console.log("Service-free comment-tooling validation passed. Gameplay, builds, live services, and tick performance are not validated.");
