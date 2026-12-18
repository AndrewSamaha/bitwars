#!/usr/bin/env node
const { spawnSync } = require("node:child_process");
const { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { dirname, resolve } = require("node:path");

const root = resolve(__dirname, "..");
const failures = [];

function read(path) {
  return existsSync(resolve(root, path)) ? readFileSync(resolve(root, path), "utf8") : "";
}

function stripTests(source) {
  const index = source.indexOf("#[cfg(test)]");
  return index < 0 ? source : source.slice(0, index);
}

const enginePath = "services/rts-engine/src/movement.rs";
const simPath = "services/rts-engine/crates/sim/src/movement.rs";
if (!read(enginePath).trim() || !read(simPath).trim()) {
  console.error("acceleration reconciliation regression failed:\n - controller module missing");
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

    fn full_braking_distance(max_speed: f32) -> f32 {
        engine::braking_distance(max_speed, A, engine::floor_speed(max_speed))
    }

    fn coast_ticks(steer: fn(engine::Vec2, engine::Vec2, Option<f32>, f32, f32, f32) -> engine::Vec2, max_speed: f32) -> Vec<f32> {
        let mut velocity = engine::Vec2 { x: max_speed, y: 0.0 };
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, engine::Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
            speeds.push(speed(velocity));
            if speed(velocity) == 0.0 { break; }
        }
        speeds
    }

    #[test]
    fn floors_and_braking_distances_are_derived_from_max_speed() {
        for (max_speed, floor, braking) in [
            (20.0f32, 2.0f32, 0.4950f32), (90.0, 2.0, 10.1200), (110.0, 2.2, 15.1189),
            (400.0, 8.0, 199.9200), (800.0, 16.0, 799.6800),
        ] {
            assert_eq!(engine::floor_speed(max_speed), floor, "engine floor {max_speed}");
            assert_eq!(sim::floor_speed(max_speed), floor, "sim floor {max_speed}");
            let engine_distance = engine::braking_distance(max_speed, A, floor);
            assert!((engine_distance - braking).abs() < 1e-3, "engine braking distance {max_speed} = {engine_distance}");
            let sim_distance = sim::braking_distance(max_speed, A, floor);
            assert!((sim_distance - braking).abs() < 1e-3, "sim braking distance {max_speed} = {sim_distance}");
        }
    }

    #[test]
    fn first_tick_is_acceleration_times_dt_in_both_controllers() {
        for max_speed in SPEEDS {
            let first = engine::steer(engine::Vec2 { x: 0.0, y: 0.0 }, engine::Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
            assert!((speed(first) - (A * DT).min(max_speed)).abs() < 1e-3, "engine first tick {max_speed}: {}", speed(first));
            let mirrored = sim::steer(sim::Vec2 { x: 0.0, y: 0.0 }, sim::Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
            assert!((mirrored.x.hypot(mirrored.y) - speed(first)).abs() < 1e-4, "sim first tick disagrees at {max_speed}");
        }
    }

    #[test]
    fn ramp_is_a_flat_acceleration_step_and_never_exceeds_max_speed() {
        for max_speed in SPEEDS {
            let mut velocity = engine::Vec2 { x: 0.0, y: 0.0 };
            let mut ramp = Vec::new();
            for _ in 0..((max_speed / (A * DT)).ceil() as usize + 2) {
                velocity = engine::steer(velocity, engine::Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
                ramp.push(speed(velocity));
            }
            assert!(ramp.iter().all(|value| *value <= max_speed + 1e-3), "ramp exceeds max {max_speed}: {ramp:?}");
            for pair in ramp.windows(2) {
                assert!(pair[1] - pair[0] <= A * DT + 1e-3, "ramp step exceeds acceleration times dt for {max_speed}: {ramp:?}");
            }
        }
    }

    #[test]
    fn brake_limited_tail_holds_the_floor_and_closes_the_gap() {
        for max_speed in SPEEDS {
            let floor = engine::floor_speed(max_speed);
            let mut velocity = engine::Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = full_braking_distance(max_speed);
            let mut speeds = Vec::new();
            for _ in 0..10_000 {
                velocity = engine::steer(velocity, engine::Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                speeds.push(speed(velocity));
                assert!(speed(velocity) >= floor - 1e-4, "brake tail fell below the floor for {max_speed}: {speeds:?}");
                assert!(speed(velocity) <= max_speed + 1e-3, "brake tail exceeded max speed for {max_speed}: {speeds:?}");
                if speed(velocity) * DT >= remaining { break; }
                remaining -= speed(velocity) * DT;
            }
            assert!(speed(velocity) * DT >= remaining, "the brake tail never closes the gap for {max_speed}");
            assert!(speeds[speeds.len() - 1] >= floor - 1e-3,
                "the arrival tick never falls below the floor for {max_speed}: {speeds:?}");
            let peak = speeds.iter().copied().fold(0.0f32, f32::max);
            let peak_index = speeds.iter().position(|value| *value == peak).unwrap();
            assert!(speeds[peak_index..].windows(2).all(|pair| pair[1] <= pair[0] + 1e-3),
                "the brake tail re-accelerates for {max_speed}: {speeds:?}");
        }
    }

    #[test]
    fn one_floor_step_out_arrives_on_the_next_tick() {
        for max_speed in SPEEDS {
            let floor = engine::floor_speed(max_speed);
            let velocity = engine::steer(engine::Vec2 { x: floor, y: 0.0 }, engine::Vec2 { x: max_speed, y: 0.0 },
                Some(floor * DT), max_speed, A, DT);
            assert!((speed(velocity) - floor).abs() < 1e-3, "the floor does not hold one step out for {max_speed}: {}", speed(velocity));
            assert!(speed(velocity) * DT >= floor * DT, "the floor step does not close one floor step for {max_speed}");
        }
    }

    #[test]
    fn cancel_coast_ignores_the_floor_and_reaches_zero() {
        for max_speed in SPEEDS {
            let speeds = coast_ticks(engine::steer, max_speed);
            assert_eq!(speeds[speeds.len() - 1], 0.0, "coast must reach zero without the floor for {max_speed}: {speeds:?}");
            for pair in speeds.windows(2) {
                assert!(pair[0] - pair[1] <= A * DT + 1e-3, "coast exceeds acceleration times dt for {max_speed}: {speeds:?}");
            }
            let sim_speeds = {
                let mut velocity = sim::Vec2 { x: max_speed, y: 0.0 };
                let mut values = Vec::new();
                for _ in 0..10_000 {
                    velocity = sim::steer(velocity, sim::Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
                    values.push(velocity.x.hypot(velocity.y));
                    if values[values.len() - 1] == 0.0 { break; }
                }
                values
            };
            assert_eq!(speeds.len(), sim_speeds.len(), "engine and sim coast tick counts differ at {max_speed}");
            for (engine_speed, sim_speed) in speeds.iter().zip(&sim_speeds) {
                assert!((engine_speed - sim_speed).abs() < 1e-3, "engine and sim coast speeds differ at {max_speed}");
            }
        }
    }

    #[test]
    fn finite_inputs_never_exceed_max_speed_or_produce_non_finite_output() {
        for max_speed in SPEEDS {
            for factor in [0.0f32, 0.5, 1.0, 1.5, 4.0] {
                for distance in [None, Some(0.0), Some(0.01), Some(5.0), Some(10_000.0)] {
                    let output = engine::steer(engine::Vec2 { x: max_speed * factor, y: 0.0 },
                        engine::Vec2 { x: 0.0, y: max_speed }, distance, max_speed, A, DT);
                    assert!(output.x.is_finite() && output.y.is_finite(), "non-finite output at {max_speed}/{factor}/{distance:?}: {output:?}");
                    assert!(speed(output) <= max_speed + 1e-3, "output {} exceeds max at {max_speed}/{factor}/{distance:?}", speed(output));
                }
            }
        }
    }

    #[test]
    fn dt_is_the_only_tick_constant() {
        for dt in [1.0f32 / 20.0, 1.0 / 10.0, 1.0 / 60.0] {
            let first = engine::steer(engine::Vec2 { x: 0.0, y: 0.0 }, engine::Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, dt);
            assert!((speed(first) - (A * dt).min(90.0)).abs() < 1e-3, "first tick ignores dt {dt}: {}", speed(first));
        }
    }
}
`;

const scratch = mkdtempSync(resolve(tmpdir(), "acceleration-reconciliation-"));
let status = 0;
try {
  mkdirSync(resolve(scratch, "src"), { recursive: true });
  writeFileSync(resolve(scratch, "Cargo.toml"), '[package]\nname = "acceleration-reconciliation"\nversion = "0.0.0"\nedition = "2021"\n\n[workspace]\n');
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

const schema = read("packages/content/entity.schema.json");
if (!/"required"[\s\S]{0,400}"acceleration"/.test(schema)) failures.push("generated schema does not require acceleration");
if (!/"if"[\s\S]{0,400}"then"/.test(schema)) failures.push("generated schema lacks the speed/acceleration conditional");
const content = read("services/rts-engine/src/content.rs");
for (const message of [
  "acceleration must be positive when speed is positive",
  "acceleration must be zero when speed is zero",
]) {
  if (!content.includes(message)) failures.push(`content validation is missing: ${message}`);
}
const revision = read("services/rts-engine/src/content_revision.rs");
if (!/MANIFEST_FORMAT_VERSION: u32 = 3/.test(revision)) failures.push("manifest format version is not 3");
if (!revision.includes("fn migrate_v2_definitions")) failures.push("v2 migration is missing");
const script = read("scripts/validate-entity-acceleration.mjs");
const regenerate = script.indexOf("generate_content_schema");
const drift = script.indexOf('git", ["diff"');
if (regenerate < 0 || drift < 0 || regenerate > drift) {
  failures.push("validation script does not regenerate the content schema before asserting generated cleanliness");
}
for (const path of ["services/rts-engine/src/engine/tick_cost_bench.rs", "docs/evidence/entity-acceleration/tick-cost.md"]) {
  if (!read(path).trim()) failures.push(`missing added damping-order cost evidence: ${path}`);
}
for (const command of [
  '"test", "-p", "rts-engine", "--lib"',
  '"test", "-p", "sim"',
  '"comments:check"',
  '"run", "schema:check"',
]) {
  if (!script.includes(command)) failures.push(`validation script does not run: ${command}`);
}

if (failures.length > 0) {
  console.error(`\nacceleration reconciliation regression failed:\n - ${failures.join("\n - ")}`);
  process.exitCode = 1;
} else {
  console.log("acceleration reconciliation regression passed");
}
