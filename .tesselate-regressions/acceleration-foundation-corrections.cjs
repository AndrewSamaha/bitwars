#!/usr/bin/env node
const { spawnSync } = require("node:child_process");
const { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { dirname, resolve } = require("node:path");

const root = resolve(__dirname, "..");
const failures = [];

function read(path) {
  try {
    return readFileSync(resolve(root, path), "utf8");
  } catch {
    return "";
  }
}

function stripTests(source) {
  const index = source.indexOf("#[cfg(test)]");
  return index < 0 ? source : source.slice(0, index);
}

const enginePath = "services/rts-engine/src/movement.rs";
const simPath = "services/rts-engine/crates/sim/src/movement.rs";
if (!read(enginePath).trim() || !read(simPath).trim()) {
  console.error("acceleration foundation corrections regression failed:\n - controller module missing");
  process.exit(1);
}

const engineSource = stripTests(read(enginePath))
  .replace("use crate::pb::Vec2;", "#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Vec2 {\n    pub x: f32,\n    pub y: f32,\n}\n");
const simSource = stripTests(read(simPath));

const contract = `
#![allow(dead_code)]
pub mod engine_movement {
${engineSource}
}
pub mod sim_movement {
${simSource}
}

#[cfg(test)]
mod contract {
    use crate::engine_movement as engine;
    use crate::sim_movement as sim;

    const DT: f32 = 1.0 / 20.0;
    const A: f32 = 400.0;
    const SPEEDS: [f32; 5] = [20.0, 90.0, 110.0, 400.0, 800.0];

    fn speed(v: engine::Vec2) -> f32 { v.x.hypot(v.y) }

    fn cap(distance: f32, max_speed: f32) -> f32 {
        engine::stopping_speed_limit(distance, max_speed, A, DT)
    }

    fn closing(velocity: engine::Vec2) -> f32 {
        velocity.y.max(0.0) * DT
    }

    fn misaligned(max_speed: f32, heading_degrees: f32) -> (bool, f32, f32, usize, f32, f32, f32) {
        let boundary = engine::braking_distance(max_speed, A, engine::floor_speed(max_speed));
        let angle = heading_degrees.to_radians();
        let mut position = engine::Vec2 { x: 0.0, y: 0.0 };
        let mut velocity = engine::Vec2 { x: max_speed * angle.sin(), y: max_speed * angle.cos() };
        let mut ticks = 0usize;
        let mut capped = true;
        let mut worst = 0.0f32;
        let mut entry_cap = 0.0f32;
        loop {
            let remaining = (boundary - position.y).max(0.0);
            let target = cap(remaining, max_speed).max(engine::floor_speed(max_speed));
            entry_cap = target;
            velocity = engine::steer(velocity, engine::Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
            ticks += 1;
            worst = worst.max(speed(velocity) - target);
            if speed(velocity) > target + 1e-3 { capped = false; }
            position.x += velocity.x * DT;
            position.y += velocity.y * DT;
            if closing(velocity) >= remaining {
                return (capped, worst, position.y - boundary, ticks, speed(velocity), velocity.y, entry_cap);
            }
            assert!(ticks < 10_000, "the misaligned brake at {max_speed} never arrived");
        }
    }

    #[test]
    fn a_misaligned_heading_cannot_exceed_the_brake_target() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 10.0, 30.0, 45.0, 60.0, 90.0] {
                let (capped, worst, _, ticks, _, _, _) = misaligned(max_speed, heading);
                assert!(capped, "heading {heading} at {max_speed} exceeded the brake target by {worst} after {ticks} ticks");
            }
        }
    }

    #[test]
    fn a_misaligned_heading_arrives_within_one_step_and_holds_the_floor() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 10.0, 30.0, 45.0, 60.0, 90.0] {
                let (_, _, overshoot, ticks, final_speed, closing_speed, entry_cap) = misaligned(max_speed, heading);
                assert!(overshoot <= final_speed * DT + 1e-3,
                    "heading {heading} at {max_speed} crossed the boundary by {overshoot} in one step of {final_speed} u/s");
                assert!(ticks <= max_speed as usize + 2, "heading {heading} at {max_speed} took {ticks} ticks");
                assert!(closing_speed <= entry_cap + 1e-3,
                    "heading {heading} at {max_speed} closes at {closing_speed}, above the brake target {entry_cap}");
                assert!(final_speed > 0.0,
                    "heading {heading} at {max_speed} arrives at rest instead of the boundary tick");
            }
        }
    }

    #[test]
    fn a_supplied_floor_cannot_lower_the_brake_target() {
        for max_speed in SPEEDS {
            let floor = engine::floor_speed(max_speed);
            for distance in [floor * DT, 1.0, 1e6] {
                for supplied in [0.0f32, 1.0, 1e6] {
                    let value = engine::stopping_speed_limit(distance, max_speed, A, DT);
                    let held = engine::steer(engine::Vec2 { x: floor, y: 0.0 },
                        engine::Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                    assert!(speed(held) >= floor.min(value) - 1e-4,
                        "steer held {} below the target at {distance} for {max_speed} with supplied floor {supplied}", speed(held));
                    assert!(speed(held) >= floor - 1e-4,
                        "steer held {} below the floor {floor} at {distance} for {max_speed}", speed(held));
                }
                let sim_held = sim::steer(sim::Vec2 { x: sim::floor_speed(max_speed), y: 0.0 },
                    sim::Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!(sim_held.x.hypot(sim_held.y) >= sim::floor_speed(max_speed) - 1e-4,
                    "the sim mirror dropped below its floor at {distance} for {max_speed}");
            }
        }
    }

    #[test]
    fn the_sim_mirror_agrees_on_the_misaligned_brake() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 30.0, 90.0] {
                let angle = heading.to_radians();
                let boundary = sim::braking_distance(max_speed, A, sim::floor_speed(max_speed));
                let mut position = sim::Vec2 { x: 0.0, y: 0.0 };
                let mut velocity = sim::Vec2 { x: max_speed * angle.sin(), y: max_speed * angle.cos() };
                let mut engine_velocity = engine::Vec2 { x: velocity.x, y: velocity.y };
                let mut ticks = 0usize;
                loop {
                    let remaining = (boundary - position.y).max(0.0);
                    velocity = sim::steer(velocity, sim::Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
                    engine_velocity = engine::steer(engine_velocity, engine::Vec2 { x: 0.0, y: max_speed },
                        Some(remaining), max_speed, A, DT);
                    ticks += 1;
                    assert!((speed(engine_velocity) - velocity.x.hypot(velocity.y)).abs() < 1e-4,
                        "sim and engine disagree at {max_speed}/{heading}: {} vs {}",
                        speed(engine_velocity), velocity.x.hypot(velocity.y));
                    position.x += velocity.x * DT;
                    position.y += velocity.y * DT;
                    if velocity.y.max(0.0) * DT >= remaining { break; }
                    assert!(ticks < 10_000, "the sim misaligned brake at {max_speed} never arrived");
                }
            }
        }
    }
}
`;

const scratch = mkdtempSync(resolve(tmpdir(), "acceleration-foundation-corrections-"));
let status = 0;
try {
  mkdirSync(resolve(scratch, "src"), { recursive: true });
  writeFileSync(resolve(scratch, "Cargo.toml"), '[package]\nname = "acceleration-foundation-corrections"\nversion = "0.0.0"\nedition = "2021"\n\n[workspace]\n');
  writeFileSync(resolve(scratch, "src/lib.rs"), contract);
  const result = spawnSync("cargo", ["test", "--offline", "--quiet"], {
    cwd: scratch, stdio: "inherit", env: { ...process.env, CARGO_TARGET_DIR: resolve(scratch, "target") },
  });
  if (result.error) throw result.error;
  status = result.status ?? 1;
} catch (error) {
  console.error(error);
  status = 1;
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
if (status !== 0) failures.push("controller contract");

const physics = read("services/rts-engine/src/physics.rs");
if (!/fn integrate_commanded\(/.test(physics)) failures.push("damping cannot skip commanded hulls");
if (!/is_commanded: impl Fn\(&crate::pb::Entity\) -> bool/.test(physics)) {
  failures.push("damping does not take a commanded predicate");
}
if (!physics.includes("fn default_friction_does_not_slow_the_authored_ramp")) {
  failures.push("the default-friction ramp test is missing");
}
if (!physics.includes("fn uncommanded_fragments_keep_their_damping_while_commanded_hulls_do_not")) {
  failures.push("the fragment damping test is missing");
}
const tickPath = read("services/rts-engine/src/engine/mod.rs");
for (const marker of ["fn is_velocity_commanded(", "|entity| is_velocity_commanded("]) {
  if (!tickPath.includes(marker)) failures.push("the tick path does not skip commanded hulls");
}
if (!read("services/rts-engine/src/engine/commanded_damping_tests.rs").includes("a_commanded_move_ramps_at_the_authored_acceleration_under_default_friction")) {
  failures.push("the commanded-class ramp test is missing");
}

const draft = read("services/rts-engine/src/battle/draft.rs");
for (const message of [
  "Acceleration must be zero when speed is zero.",
  "Acceleration must be positive when speed is positive.",
]) {
  if (!draft.includes(message)) failures.push(`battle variants are missing: ${message}`);
}
if (!draft.includes("if speed <= 0.0 { def.acceleration = 0.0; }")) {
  failures.push("a stationary battle variant retains its base acceleration");
}
if (!draft.includes("fn a_zero_speed_variant_materializes_without_acceleration")) {
  failures.push("the battle materialization test is missing");
}

const files = read("apps/web/src/lib/content/contentRevisionFiles.ts");
if (!/format_version: 3;/.test(files) || !files.includes("manifest: { format_version: 3, definitions, entities }")) {
  failures.push("the staged manifest literal is not format 3");
}
const revisionsTest = read("apps/web/test/contentRevisions.test.ts");
if (!revisionsTest.includes("stages the loader-supported manifest format version")) {
  failures.push("the staged manifest version is not asserted against the loader");
}
const script = read("scripts/validate-entity-acceleration.mjs");
if (!script.includes('"test/contentRevisions.test.ts"')) {
  failures.push("the validation script does not run contentRevisions.test.ts");
}
for (const command of ['"comments:check"', '"run", "schema:check"', '"test", "-p", "rts-engine", "--lib"', '"test", "-p", "sim"']) {
  if (!script.includes(command)) failures.push(`the validation script does not run: ${command}`);
}
const evidence = read("docs/evidence/entity-acceleration/tick-cost.md");
if (!evidence.includes("integrate_commanded")) failures.push("the tick-cost evidence does not describe the delivered damping path");

if (failures.length > 0) {
  console.error(`\nacceleration foundation corrections regression failed:\n - ${failures.join("\n - ")}`);
  process.exitCode = 1;
} else {
  console.log("acceleration foundation corrections regression passed");
}
