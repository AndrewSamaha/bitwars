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

function expect(condition, message) {
  if (!condition) failures.push(message);
}

function stripTests(source) {
  const index = source.indexOf("#[cfg(test)]");
  return index < 0 ? source : source.slice(0, index);
}

const enginePath = "services/rts-engine/src/movement.rs";
const simPath = "services/rts-engine/crates/sim/src/movement.rs";
const engineSource = stripTests(read(enginePath));
const simSource = stripTests(read(simPath));
expect(engineSource.trim().length > 0, "engine controller missing");
expect(simSource.trim().length > 0, "sim controller missing");

if (failures.length === 0) {
  const engineModule = engineSource.replace(
    "use crate::pb::Vec2;",
    "#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Vec2 {\n    pub x: f32,\n    pub y: f32,\n}\n",
  );
  const scratch = mkdtempSync(resolve(tmpdir(), "acceleration-contract-"));
  try {
    mkdirSync(resolve(scratch, "src"));
    writeFileSync(
      resolve(scratch, "Cargo.toml"),
      '[package]\nname = "acceleration_contract"\nversion = "0.0.0"\nedition = "2021"\n\n[dependencies]\n',
    );
    writeFileSync(
      resolve(scratch, "src/lib.rs"),
      `
#![allow(dead_code)]
pub mod engine {
${engineModule}
}
pub mod sim {
${simSource}
}

#[cfg(test)]
mod contract {
    use crate::engine as e;
    use crate::sim as s;

    const DT: f32 = 1.0 / 20.0;
    const A: f32 = 400.0;
    const SPEEDS: [f32; 5] = [20.0, 90.0, 110.0, 400.0, 800.0];

    fn speed(v: e::Vec2) -> f32 { v.x.hypot(v.y) }

    fn full_braking_distance(max_speed: f32) -> f32 {
        e::braking_distance(max_speed, A, e::floor_speed(max_speed))
    }

    fn brake_cap_at(max_speed: f32, distance: f32) -> f32 {
        let held = e::steer(e::Vec2 { x: max_speed, y: 0.0 }, e::Vec2 { x: max_speed, y: 0.0 },
            Some(distance), max_speed, A, DT);
        speed(held)
    }

    #[test]
    fn the_brake_cap_reserves_only_the_floor_step() {
        for (max_speed, floor) in [(20.0f32, 2.0f32), (90.0, 2.0), (110.0, 2.2), (400.0, 8.0), (800.0, 16.0)] {
            let distance = full_braking_distance(max_speed);
            let expected = (max_speed * max_speed - 2.0 * A * floor * DT).sqrt().min(max_speed);
            let cap = brake_cap_at(max_speed, distance);
            assert!((cap - expected).abs() < 5e-3,
                "the cap at the full braking distance for {max_speed} is {cap}, expected {expected}");
            let beyond = brake_cap_at(max_speed, distance + floor * DT + 1e-3);
            assert!((beyond - max_speed).abs() < 1e-3,
                "no braking one floor step beyond the full braking distance for {max_speed}: {beyond}");
        }
        assert!((brake_cap_at(400.0, 199.92) - 399.5998).abs() < 5e-3,
            "the cap at d=199.92 must be 399.6");
    }

    #[test]
    fn braking_starts_at_the_full_braking_distance() {
        for max_speed in SPEEDS {
            let distance = full_braking_distance(max_speed);
            let floor = e::floor_speed(max_speed);
            let before = brake_cap_at(max_speed, distance + floor * DT + 1e-3);
            assert!((before - max_speed).abs() < 1e-3,
                "braking begins before the full braking distance for {max_speed}: {before}");
            let at = brake_cap_at(max_speed, distance);
            assert!(at < max_speed, "a destination at the full braking distance brakes for {max_speed}: {at}");
        }
    }

    fn redirect(max_speed: f32, distance: f32) -> (f32, f32, f32, usize) {
        let mut velocity = e::Vec2 { x: max_speed, y: 0.0 };
        let mut remaining = distance;
        let mut worst = 0.0f32;
        let mut ticks = 0usize;
        let mut travelled = 0.0f32;
        loop {
            velocity = e::steer(velocity, e::Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
            ticks += 1;
            let target = brake_cap_at(max_speed, remaining);
            worst = worst.max(speed(velocity) - target);
            let closing = e::closing_step(velocity, e::Vec2 { x: 0.0, y: 1.0 }, DT);
            if closing >= remaining {
                assert!(closing - remaining <= speed(velocity) * DT + 1e-3,
                    "the redirect at {max_speed}/{distance} skipped {} past its boundary", closing - remaining);
                return (speed(velocity), worst, travelled + remaining, ticks);
            }
            travelled += closing;
            remaining -= closing;
            assert!(ticks < 1_000, "the redirect at {max_speed}/{distance} never arrived");
        }
    }

    #[test]
    fn a_perpendicular_redirect_is_capped_at_the_contract_brake_target() {
        let cap = brake_cap_at(400.0, 5.0);
        assert!((cap - 61.1882).abs() < 5e-3, "the brake target at d=5 is 61.19, not 46.81: {cap}");
        let mut velocity = e::Vec2 { x: 400.0, y: 0.0 };
        velocity = e::steer(velocity, e::Vec2 { x: 0.0, y: 400.0 }, Some(5.0), 400.0, A, DT);
        assert!((speed(velocity) - 61.1882).abs() < 5e-3,
            "the first redirect tick carries {}, not the pre-turn 380", speed(velocity));
        let (final_speed, worst, reached, ticks) = redirect(400.0, 5.0);
        assert!(worst <= 1e-3, "the redirect exceeded the brake target by {worst}");
        assert!((reached - 5.0).abs() < 1e-3, "the redirect reached {reached} instead of its boundary");
        assert!(ticks <= 6, "the redirect took {ticks} ticks");
        assert!(final_speed <= e::floor_speed(400.0) + A * DT, "the arrival keeps brake speed: {final_speed}");
    }

    #[test]
    fn the_floor_still_bounds_the_final_approach() {
        for max_speed in SPEEDS {
            let floor = e::floor_speed(max_speed);
            let held = e::steer(e::Vec2 { x: floor, y: 0.0 }, e::Vec2 { x: max_speed, y: 0.0 },
                Some(floor * DT * 0.5), max_speed, A, DT);
            assert!((speed(held) - floor).abs() < 1e-4,
                "the brake path holds the floor inside one floor step for {max_speed}: {}", speed(held));
            let mut velocity = e::Vec2 { x: max_speed, y: 0.0 };
            let mut ticks = 0usize;
            loop {
                velocity = e::steer(velocity, e::Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
                ticks += 1;
                if speed(velocity) == 0.0 { break; }
                assert!(ticks < 1_000);
            }
            assert_eq!(ticks, (max_speed / (A * DT)).ceil() as usize,
                "a cancel coasts to zero without the floor for {max_speed}");
        }
    }

    #[test]
    fn engine_and_sim_agree_on_the_redirect() {
        for max_speed in SPEEDS {
            let mut engine_velocity = e::Vec2 { x: max_speed, y: 0.0 };
            let mut sim_velocity = s::Vec2 { x: max_speed, y: 0.0 };
            let mut engine_remaining = full_braking_distance(max_speed);
            let mut sim_remaining = engine_remaining;
            for _ in 0..10_000 {
                engine_velocity = e::steer(engine_velocity, e::Vec2 { x: 0.0, y: max_speed },
                    Some(engine_remaining), max_speed, A, DT);
                sim_velocity = s::steer(sim_velocity, s::Vec2 { x: 0.0, y: max_speed },
                    Some(sim_remaining), max_speed, A, DT);
                assert!((engine_velocity.x - sim_velocity.x).abs() < 1e-3 &&
                        (engine_velocity.y - sim_velocity.y).abs() < 1e-3,
                    "sim and engine diverge at {max_speed}: {:?} vs {:?}", engine_velocity, sim_velocity);
                let engine_closing = e::closing_step(engine_velocity, e::Vec2 { x: 0.0, y: 1.0 }, DT);
                let sim_closing = s::closing_step(sim_velocity, s::Vec2 { x: 0.0, y: 1.0 }, DT);
                if engine_closing >= engine_remaining {
                    assert!(sim_closing >= sim_remaining, "sim and engine arrive on different ticks at {max_speed}");
                    break;
                }
                engine_remaining -= engine_closing;
                sim_remaining -= sim_closing;
            }
        }
    }
}
`,
    );
    const result = spawnSync("cargo", ["test", "--quiet"], {
      cwd: scratch,
      encoding: "utf8",
      env: { ...process.env, CARGO_TARGET_DIR: resolve(scratch, "target") },
    });
    if (result.status !== 0) {
      failures.push(`controller contract suite failed:\n${result.stdout}${result.stderr}`);
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

const engineModule = read("services/rts-engine/src/engine/mod.rs");
const intent = read("services/rts-engine/src/engine/intent.rs");
const combat = read("services/rts-engine/src/combat.rs");
expect(engineModule.includes("fn is_velocity_commanded("),
  "the tick path needs one commanded predicate for damping");
expect(/scripted(?:_entity_ids)?\.contains\(&entity_id\)/.test(engineModule),
  "the command set must include scripted raiders");
expect(engineModule.includes("combat.engaged_entity_ids().contains(&entity_id)"),
  "the command set must include combat engagements");
expect(intent.includes("pub fn is_commanded(") && intent.includes("formation_members.contains(&entity_id)"),
  "the command set must include formation members");
expect(intent.includes("formation_members_tick"),
  "the formation member set must refresh at most once per tick");
expect(combat.includes("pub fn engaged_entity_ids("),
  "the engagement set must be readable for the damping predicate");
expect(engineModule.includes("damp_entities(cfg.friction, &mut state.entities,\n                |entity| is_velocity_commanded(") ||
  engineModule.includes("|entity| is_velocity_commanded("),
  "both tick loops must pass the commanded predicate into damping");

const dampingTests = read("services/rts-engine/src/engine/commanded_damping_tests.rs");
for (const name of [
  "a_commanded_move_ramps_at_the_authored_acceleration_under_default_friction",
  "a_convoy_member_ramps_at_the_authored_acceleration_under_default_friction",
  "a_scripted_raider_ramps_at_the_authored_acceleration_under_default_friction",
  "an_engaged_pursuer_ramps_at_the_authored_acceleration_under_default_friction",
  "uncommanded_fragments_and_knockback_keep_their_damping",
]) {
  expect(dampingTests.includes(name), `missing commanded-damping test ${name}`);
}

const engineMovementTests = read(enginePath);
for (const name of [
  "perpendicular_redirect_at_five_units_is_capped_at_the_brake_target",
  "misaligned_heading_brake_arrives_exactly_on_the_boundary_tick",
  "engine_and_sim_agree_on_a_misaligned_brake",
  "brake_cap_matches_the_contract_form",
]) {
  expect(engineMovementTests.includes(name), `missing engine controller test ${name}`);
}
for (const name of [
  "a_perpendicular_redirect_is_capped_at_the_brake_target",
  "misaligned_heading_brake_arrives_exactly_on_the_boundary_tick",
]) {
  expect(read(simPath).includes(name), `missing sim controller test ${name}`);
}

const evidence = read("docs/evidence/entity-acceleration/tick-cost.md");
expect(evidence.includes("p95") && evidence.includes("p99") && evidence.includes("Missed 50 ms"),
  "the tick-cost evidence must carry p95/p99 and missed budgets");
expect(read("docs/evidence/entity-acceleration/controller-parity.md").includes("mirror"),
  "the deliberate sim mirror must be recorded");

const validator = read("scripts/validate-entity-acceleration.mjs");
for (const command of ["comments:check", "schema:check", "contentRevisions.test.ts", "rts-engine", "sim"]) {
  expect(validator.includes(command), `the validation script must run ${command}`);
}

if (failures.length) {
  console.error(`acceleration contract cap and damping scope regression failed:\n - ${failures.join("\n - ")}`);
  process.exit(1);
}
console.log("acceleration contract cap and damping scope regression passed");
