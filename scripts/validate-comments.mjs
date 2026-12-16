#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
function run(command, args, env = process.env) {
  console.log(`\n> ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", env });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status || 1);
}

run("git", ["rev-parse", "HEAD"]);
const version = spawnSync("pnpm", ["--version"], { cwd: root, encoding: "utf8" });
if (version.status !== 0 || version.stdout.trim() !== "10.15.1") {
  throw new Error("Install the repository-pinned pnpm 10.15.1 before validating");
}
run("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"]);
const afterInstall = { ...process.env, COMMENTS_REGRESSION_SKIP_INSTALL: "1" };
run("pnpm", ["comments:test"], afterInstall);
run("node", [".tesselate-regressions/html-annex-b-comments.mjs"], afterInstall);
run("node", [".tesselate-regressions/html-annex-b-statement-comments.mjs"], afterInstall);
run("node", [".tesselate-regressions/html-annex-b-empty-baseline.cjs"], afterInstall);
run("node", [".tesselate-regressions/comment-closing-tag-prose.cjs"], afterInstall);
run("node", [".tesselate-regressions/comment-after-jsx-data.cjs"], afterInstall);
run("node", [".tesselate-regressions/comment-masked-string-bypass.cjs"], afterInstall);
run("node", [".tesselate-regressions/comment-midline-closing-markers.cjs"], afterInstall);
run("pnpm", ["comments:check"]);
run("git", ["diff", "--exit-code", "HEAD", "--", "scripts/comments/baseline.json"]);
console.log("Service-free comment-tooling validation passed. Gameplay, builds, live services, and tick performance are not validated.");
