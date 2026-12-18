#!/usr/bin/env node
const { spawnSync } = require("node:child_process");
const { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } = require("node:fs");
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
const engineFile = read(enginePath);
const simFile = read(simPath);
if (!engineFile.trim() || !simFile.trim()) {
  console.error(`acceleration brake law regression failed:\n - missing controller module (${enginePath} or ${simPath})`);
  process.exit(1);
}
const engineSource = stripTests(engineFile)
  .replace("use crate::pb::Vec2;", "#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Vec2 {\n    pub x: f32,\n    pub y: f32,\n}\n");
const simSource = stripTests(simFile);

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
    use crate::engine_movement;
    use crate::sim_movement;

    const DT: f32 = 1.0 / 20.0;
    const A: f32 = 400.0;

    fn sim_approach(max_speed: f32, distance: f32, start: f32) -> (Vec<f32>, f32) {
        let mut velocity = sim_movement::Vec2 { x: start, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = sim_movement::steer(velocity, sim_movement::Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            let speed = velocity.x.hypot(velocity.y);
            speeds.push(speed);
            if speed * DT >= remaining {
                return (speeds, remaining);
            }
            remaining -= speed * DT;
        }
        panic!("sim approach at {max_speed} never arrived");
    }

    fn approach(
        steer: fn(engine_movement::Vec2, engine_movement::Vec2, Option<f32>, f32, f32, f32) -> engine_movement::Vec2,
        max_speed: f32,
        distance: f32,
        start: f32,
    ) -> (Vec<f32>, f32) {
        let mut velocity = engine_movement::Vec2 { x: start, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, engine_movement::Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            let speed = velocity.x.hypot(velocity.y);
            speeds.push(speed);
            if speed * DT >= remaining {
                return (speeds, remaining);
            }
            remaining -= speed * DT;
        }
        panic!("approach at {max_speed} never arrived");
    }

    #[test]
    fn floors_and_braking_distances_match_the_contract() {
        let cases = [(20.0f32, 2.0f32, 0.4950f32), (90.0, 2.0, 10.1200), (110.0, 2.2, 15.1189), (400.0, 8.0, 199.92), (800.0, 16.0, 799.68)];
        for (max_speed, floor, braking) in cases {
            assert_eq!(engine_movement::floor_speed(max_speed), floor, "engine floor {max_speed}");
            assert_eq!(sim_movement::floor_speed(max_speed), floor, "sim floor {max_speed}");
            let engine = engine_movement::braking_distance(max_speed, A, floor);
            let sim = sim_movement::braking_distance(max_speed, A, floor);
            assert!((engine - braking).abs() < 1e-3, "engine braking distance {max_speed} = {engine}");
            assert!((sim - braking).abs() < 1e-3, "sim braking distance {max_speed} = {sim}");
        }
    }

    #[test]
    fn brake_cap_tracks_the_discrete_brake_start() {
        for (max_speed, floor) in [(20.0f32, 2.0f32), (90.0, 2.0), (110.0, 2.2), (400.0, 8.0), (800.0, 16.0)] {
            let inside = engine_movement::stopping_speed_limit(floor * DT * 0.5, max_speed, A, DT);
            assert!((inside - floor).abs() < 1e-6, "engine cap inside one floor step holds the floor for {max_speed}: {inside}");
            let inside_sim = sim_movement::stopping_speed_limit(floor * DT * 0.5, max_speed, A, DT);
            assert!((inside_sim - floor).abs() < 1e-6, "sim cap inside one floor step holds the floor for {max_speed}: {inside_sim}");
            let boundary = engine_movement::stopping_speed_limit(floor * DT, max_speed, A, DT);
            assert!((boundary - floor).abs() < 1e-4, "engine cap at one floor step for {max_speed}: {boundary}");
            let braking = engine_movement::braking_distance(max_speed, A, floor);
            let entry = braking + floor * DT;
            let beyond = engine_movement::steer(
                engine_movement::Vec2 { x: max_speed, y: 0.0 },
                engine_movement::Vec2 { x: max_speed, y: 0.0 },
                Some(entry + 1e-3), max_speed, A, DT);
            assert!((beyond.x.hypot(beyond.y) - max_speed).abs() < 1e-2, "engine brakes before the discrete brake start for {max_speed}");
            let at = engine_movement::steer(
                engine_movement::Vec2 { x: max_speed, y: 0.0 },
                engine_movement::Vec2 { x: max_speed, y: 0.0 },
                Some(entry - 1e-3), max_speed, A, DT);
            assert!(at.x.hypot(at.y) < max_speed, "engine does not brake at the discrete brake start for {max_speed}");
        }
    }

    #[test]
    fn full_speed_approach_matches_the_contract_tick_table() {
        let table: [(f32, &[f32]); 5] = [
            (20.0, &[17.8885]),
            (90.0, &[89.5545, 66.6170, 42.1087, 9.4231]),
            (110.0, &[109.5993, 87.3386, 64.3000, 39.5283, 2.2000]),
            (400.0, &[399.5998, 379.0726, 358.5151, 337.9238, 317.2941, 296.6206, 275.8966, 255.1139,
                      234.2617, 213.3262, 192.2889, 171.1241, 149.7949, 128.2447, 106.3810, 84.0338,
                      60.8303, 35.5965, 8.0000]),
            (800.0, &[799.5999, 779.3433, 759.0799, 738.8092, 718.5309, 698.2446, 677.9496, 657.6456,
                      637.3318, 617.0078, 596.6727, 576.3258, 555.9661, 535.5929, 515.2048, 494.8008,
                      474.3794, 453.9390, 433.4778, 412.9939, 392.4846, 371.9473, 351.3786, 330.7745,
                      310.1303, 289.4401, 268.6968, 247.8913, 227.0120, 206.0436, 184.9654, 163.7486,
                      142.3505, 120.7047, 98.6988, 76.1150, 52.4299, 25.5284, 16.0000]),
        ];
        for (max_speed, expected) in table {
            let floor = engine_movement::floor_speed(max_speed);
            let distance = engine_movement::braking_distance(max_speed, A, floor);
            let (speeds, remaining) = approach(engine_movement::steer, max_speed, distance, max_speed);
            assert_eq!(speeds.len(), expected.len(), "engine arrival tick for {max_speed}: {speeds:?}");
            for (index, (actual, expected)) in speeds.iter().zip(expected).enumerate() {
                assert!((actual - expected).abs() < 5e-3, "engine tick {} for {max_speed}: {actual} != {expected}", index + 1);
            }
            assert!(speeds[speeds.len() - 1] * DT >= remaining - 1e-3,
                "engine arrival closes the gap for {max_speed}: {speeds:?}");
            let (sim_speeds, _) = sim_approach(max_speed, distance, max_speed);
            for (engine, sim) in speeds.iter().zip(&sim_speeds) {
                assert!((engine - sim).abs() < 1e-3, "sim and engine diverge for {max_speed}: {engine} vs {sim}");
            }
        }
    }

    #[test]
    fn brake_limited_tail_holds_the_floor_instead_of_crawling() {
        for (max_speed, floor) in [(20.0f32, 2.0f32), (90.0, 2.0), (110.0, 2.2), (400.0, 8.0), (800.0, 16.0)] {
            let distance = engine_movement::braking_distance(max_speed, A, floor);
            let (speeds, _) = approach(engine_movement::steer, max_speed, distance, max_speed);
            let arrival = speeds[speeds.len() - 1];
            assert!(arrival >= floor - 1e-4, "the arrival tick never drops below the floor for {max_speed}: {speeds:?}");
            if speeds.len() > 1 {
                let before = speeds[speeds.len() - 2];
                assert!(before > arrival + 1e-3, "the floor hold is reached from above for {max_speed}: {speeds:?}");
            } else {
                assert!(arrival > floor, "a one-tick arrival from full speed carries more than the floor for {max_speed}: {speeds:?}");
            }
            assert!(speeds.iter().all(|speed| *speed >= floor - 1e-4), "engine drops below the floor for {max_speed}: {speeds:?}");
            let peak = speeds.iter().copied().fold(0.0f32, f32::max);
            let peak_index = speeds.iter().position(|speed| *speed == peak).unwrap();
            assert!(speeds[peak_index..].windows(2).all(|pair| pair[1] <= pair[0] + 1e-3),
                "engine brake tail re-accelerates for {max_speed}: {speeds:?}");
            assert!(speeds.len() <= max_speed as usize + 3, "engine approach is unbounded for {max_speed}");
        }
    }

    #[test]
    fn one_floor_step_out_arrives_in_one_tick() {
        for (max_speed, floor) in [(20.0f32, 2.0f32), (90.0, 2.0), (110.0, 2.2), (400.0, 8.0), (800.0, 16.0)] {
            let (speeds, _) = approach(engine_movement::steer, max_speed, floor * DT, floor);
            assert_eq!(speeds.len(), 1, "engine needs one tick from one floor step out for {max_speed}: {speeds:?}");
            assert!((speeds[0] - floor).abs() < 1e-4, "engine arrival speed at one floor step for {max_speed}: {}", speeds[0]);
        }
    }

    #[test]
    fn cancel_coast_reaches_rest_without_the_floor() {
        for (max_speed, ticks) in [(20.0f32, 1usize), (90.0, 5), (110.0, 6), (400.0, 20), (800.0, 40)] {
            let mut velocity = engine_movement::Vec2 { x: max_speed, y: 0.0 };
            for _ in 0..ticks {
                velocity = engine_movement::steer(velocity, engine_movement::Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
            }
            assert_eq!(velocity.x, 0.0, "engine coast holds the floor for {max_speed}");
        }
    }

    #[test]
    fn redirected_velocity_never_exceeds_the_cap() {
        for max_speed in [20.0f32, 90.0, 110.0, 400.0, 800.0] {
            let next = engine_movement::steer(
                engine_movement::Vec2 { x: max_speed, y: 0.0 },
                engine_movement::Vec2 { x: -max_speed, y: 0.0 },
                Some(0.0), max_speed, A, DT);
            let speed = next.x.hypot(next.y);
            assert!(speed <= max_speed + 1e-3, "engine redirect exceeds max speed for {max_speed}: {speed}");
            let sim_next = sim_movement::steer(
                sim_movement::Vec2 { x: max_speed, y: 0.0 },
                sim_movement::Vec2 { x: -max_speed, y: 0.0 },
                Some(0.0), max_speed, A, DT);
            assert!(sim_next.x.hypot(sim_next.y) <= max_speed + 1e-3, "sim redirect exceeds max speed for {max_speed}");
        }
    }
}
`;

const scratch = mkdtempSync(resolve(tmpdir(), "acceleration-brake-law-"));
let status = 0;
try {
  mkdirSync(resolve(scratch, "src"), { recursive: true });
  writeFileSync(resolve(scratch, "Cargo.toml"), '[package]\nname = "acceleration-brake-law"\nversion = "0.0.0"\nedition = "2021"\n\n[workspace]\n');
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

const script = read("scripts/validate-entity-acceleration.mjs");
const regenerate = script.indexOf("generate_content_schema");
const drift = script.indexOf('git", ["diff"');
if (regenerate < 0 || drift < 0 || regenerate > drift) {
  failures.push("validation script does not regenerate the content schema before asserting generated cleanliness");
}

const generatedBefore = spawnSync("git", ["status", "--porcelain", "--untracked-files=all"], { cwd: root, encoding: "utf8" });
const touched = ["services/rts-engine/src/lib.rs", "services/rts-engine/crates/sim/src/lib.rs"];
for (const path of touched) spawnSync("touch", [resolve(root, path)]);
const build = spawnSync("cargo", ["build", "-p", "rts-engine", "-p", "sim"], { cwd: root, encoding: "utf8" });
const stderr = `${build.stderr ?? ""}`;
const introduced = [
  /unused import: `integrate`/,
  /unused variable: `entity`[\s\S]{0,200}crates\/sim\/src\/intent\.rs/,
  /resolve_acceleration[\s\S]{0,400}crates\/sim\/src\/lib\.rs/,
];
if (build.status !== 0) {
  failures.push("cargo build -p rts-engine -p sim failed");
} else {
  for (const pattern of introduced) {
    if (pattern.test(stderr)) failures.push(`compiler warning reintroduced: ${pattern}`);
  }
}
const generatedAfter = spawnSync("git", ["status", "--porcelain", "--untracked-files=all"], { cwd: root, encoding: "utf8" });
if (generatedBefore.stdout !== generatedAfter.stdout) {
  failures.push("cargo build changed tracked files");
}

if (failures.length > 0) {
  console.error(`\nacceleration brake law regression failed:\n - ${failures.join("\n - ")}`);
  process.exitCode = 1;
} else {
  console.log("acceleration brake law regression passed");
}
