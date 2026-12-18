#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const candidate = process.argv[2] ?? spawnSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).stdout.trim();
const baseline = process.argv[3] ?? "d4482855c2ce071f1f53c4bd64b9301fb14b7b89";
const dir = mkdtempSync(resolve(tmpdir(), "acceleration-tick-cost-"));
const harness = readFileSync(resolve(root, "services/rts-engine/src/engine/tick_cost_bench.rs"));
console.log(`Offline artifacts: ${dir}`);
function run(command, args, cwd, env = process.env, tag = "run") {
  const result = spawnSync(command, args, { cwd, env, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (result.status !== 0) {
    writeFileSync(resolve(dir, `${tag}-failed.log`), `${result.stdout}${result.stderr}`);
    console.error(result.stdout.slice(-4000), result.stderr.slice(-4000));
    throw new Error(`${command} exited ${result.status}`);
  }
  return result;
}
for (const [label, sha] of [["baseline", baseline], ["candidate", candidate]]) {
  const checkout = resolve(dir, label);
  mkdirSync(checkout);
  const archive = spawnSync("git", ["archive", "--format=tar", sha], { cwd: root, maxBuffer: 64 * 1024 * 1024 });
  if (archive.status !== 0) throw new Error("git archive failed");
  const unpack = spawnSync("tar", ["-xf", "-", "-C", checkout], { input: archive.stdout });
  if (unpack.status !== 0) throw new Error("archive extraction failed");
  const physics = readFileSync(resolve(checkout, "services/rts-engine/src/physics.rs"), "utf8");
  const benchSource = physics.includes("fn integrate_commanded(")
    ? harness.toString()
    : harness.toString().replace(
        "crate::physics::integrate_commanded(cfg, state, |entity| commanded.contains(&entity.id), dt);",
        "crate::physics::integrate(cfg, state, dt);");
  writeFileSync(resolve(checkout, "services/rts-engine/src/engine/tick_cost_bench.rs"), benchSource);
  const module = resolve(checkout, "services/rts-engine/src/engine/mod.rs");
  const engineModule = readFileSync(module, "utf8");
  if (!engineModule.includes("mod tick_cost_bench;")) {
    writeFileSync(module, `${engineModule}\n#[cfg(test)]\n#[allow(unexpected_cfgs)]\nmod tick_cost_bench;\n`);
  }
  const env = { ...process.env, CARGO_TARGET_DIR: resolve(dir, `target-${label}`), TICK_COST_LABEL: label };
  const result = run("cargo", ["test", "--locked", "--release", "-p", "rts-engine", "--lib",
    "offline_tick_cost", "--", "--ignored", "--nocapture"], checkout, env, label);
  writeFileSync(resolve(dir, `${label}.log`), `${result.stdout}${result.stderr}`);
  const line = result.stdout.split("\n").find((entry) => entry.startsWith("TICKCOST"));
  if (!line) throw new Error(`no TICKCOST line for ${label}`);
  console.log(line);
  writeFileSync(resolve(dir, `${label}.txt`), `${line}\n`);
}
console.log(`Raw logs and harness copy: ${dir}`);
