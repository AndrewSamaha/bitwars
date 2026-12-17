
use std::collections::HashMap;

use sim::codec::to_sorted_json;
use sim::pb::intent_envelope::Payload;
use sim::pb::{Entity, MoveToLocationIntent, Vec2};
use sim::state::WorldState;
use sim::{Engine, IntentEnvelope, SimEntityTypeDef, DEFAULT_STOP_RADIUS};

fn make_cmd_id(seed: u8) -> Vec<u8> {
    let mut bytes = [0u8; 16];
    bytes[6] = 0x70 | (seed & 0x0F);
    bytes[8] = 0x80 | seed;
    for i in 0..6 {
        bytes[i] = seed.wrapping_add(i as u8);
    }
    for i in 9..16 {
        bytes[i] = seed.wrapping_mul(3).wrapping_add(i as u8);
    }
    bytes.to_vec()
}

fn make_entity(id: u64, x: f32, y: f32) -> Entity {
    Entity {
        id,
        entity_type_id: String::new(),
        pos: Some(Vec2 { x, y }),
        vel: Some(Vec2 { x: 0.0, y: 0.0 }),
        force: Some(Vec2 { x: 0.0, y: 0.0 }),
        health: 100.0,
        ..Default::default()
    }
}

fn make_move(entity_id: u64, target_x: f32, target_y: f32, cmd_id: Vec<u8>) -> IntentEnvelope {
    IntentEnvelope {
        client_cmd_id: cmd_id,
        intent_id: uuid::Uuid::now_v7().into_bytes().to_vec(),
        player_id: "movement_test".to_string(),
        client_seq: 0,
        server_tick: 0,
        protocol_version: 1,
        policy: 0,
        payload: Some(Payload::Move(MoveToLocationIntent {
            entity_id,
            target: Some(Vec2 {
                x: target_x,
                y: target_y,
            }),
            client_cmd_id: String::new(),
            player_id: String::new(),
        })),
    }
}

fn world_hash(engine: &Engine) -> u64 {
    let json = to_sorted_json(&engine.state).unwrap();
    xxhash_rust::xxh3::xxh3_64(json.as_bytes())
}

fn run_ticks(engine: &mut Engine, n: u64) -> Vec<Vec<u64>> {
    let mut all_finished = Vec::new();
    for _ in 0..n {
        let finished = engine.tick();
        engine.state.tick += 1;
        all_finished.push(finished);
    }
    all_finished
}

#[test]
fn arrival_within_stop_radius() {
    let world = WorldState::new(0, vec![make_entity(1, 0.0, 0.0)]);
    let mut engine = Engine::from_snapshot(world);

    engine.accept(&make_move(1, 10.0, 0.0, make_cmd_id(1))).unwrap();

    let mut arrival_tick = None;
    for tick in 0..20 {
        let finished = engine.tick();
        engine.state.tick += 1;
        if finished.contains(&1) {
            arrival_tick = Some(tick);
            break;
        }
    }

    let tick = arrival_tick.expect("entity should arrive");
    assert_eq!(tick, 7, "the ramp, the reserved brake cap and the floor hold arrive at loop tick 7");

    let entity = engine.state.find_entity(1).unwrap();
    let pos = entity.pos.as_ref().unwrap();
    let vel = entity.vel.as_ref().unwrap();

    assert_eq!(vel.x, 0.0, "x velocity should be zero after arrival");
    assert_eq!(vel.y, 0.0, "y velocity should be zero after arrival");

    let dist = ((10.0 - pos.x).powi(2) + pos.y.powi(2)).sqrt();
    assert!(
        (dist - DEFAULT_STOP_RADIUS).abs() < 0.01,
        "entity should be at stop boundary; distance from target = {dist}"
    );

    let snapshot_x = pos.x;
    let snapshot_y = pos.y;
    for _ in 0..10 {
        let finished = engine.tick();
        engine.state.tick += 1;
        assert!(finished.is_empty(), "no entities should finish after arrival");
    }
    let entity = engine.state.find_entity(1).unwrap();
    let pos = entity.pos.as_ref().unwrap();
    assert_eq!(pos.x, snapshot_x, "x position should not change after arrival");
    assert_eq!(pos.y, snapshot_y, "y position should not change after arrival");

    assert_eq!(world_hash(&engine), GOLDEN_ARRIVAL, "arrival golden hash");
}

#[test]
fn no_oscillation_near_boundary() {
    let world = WorldState::new(0, vec![make_entity(1, 8.0, 0.0)]);
    let mut engine = Engine::from_snapshot(world);

    engine.accept(&make_move(1, 10.0, 0.0, make_cmd_id(1))).unwrap();

    let finished = engine.tick();
    engine.state.tick += 1;
    assert!(
        !finished.contains(&1),
        "the mover is brake limited from the first tick and does not arrive yet"
    );
    let finished = engine.tick();
    engine.state.tick += 1;
    assert!(!finished.contains(&1), "the brake cap still holds the mover above the floor on the second tick");
    let finished = engine.tick();
    engine.state.tick += 1;
    assert!(finished.contains(&1), "the floor hold closes the last gap on the third tick");

    let entity = engine.state.find_entity(1).unwrap();
    let pos = entity.pos.as_ref().unwrap();
    let vel = entity.vel.as_ref().unwrap();
    assert_eq!(vel.x, 0.0);
    assert_eq!(vel.y, 0.0);

    let snapshot_x = pos.x;
    let snapshot_y = pos.y;

    for _ in 0..20 {
        let finished = engine.tick();
        engine.state.tick += 1;
        assert!(finished.is_empty());
    }
    let entity = engine.state.find_entity(1).unwrap();
    let pos = entity.pos.as_ref().unwrap();
    assert_eq!(pos.x, snapshot_x, "no oscillation: x unchanged");
    assert_eq!(pos.y, snapshot_y, "no oscillation: y unchanged");

    assert_eq!(world_hash(&engine), GOLDEN_NO_OSCILLATION, "no-oscillation golden hash");
}

#[test]
fn immediate_arrival_at_target() {
    let world = WorldState::new(0, vec![make_entity(1, 10.0, 5.0)]);
    let mut engine = Engine::from_snapshot(world);

    engine.accept(&make_move(1, 10.0, 5.0, make_cmd_id(1))).unwrap();

    let finished = engine.tick();
    engine.state.tick += 1;
    assert!(finished.contains(&1), "entity at target should finish immediately");

    let entity = engine.state.find_entity(1).unwrap();
    let vel = entity.vel.as_ref().unwrap();
    assert_eq!(vel.x, 0.0);
    assert_eq!(vel.y, 0.0);

    assert!(engine.motion_targets().is_empty(), "no active targets after arrival");
}

#[test]
fn replace_active_mid_move_no_residual() {
    let world = WorldState::new(0, vec![make_entity(1, 0.0, 0.0)]);
    let mut engine = Engine::from_snapshot(world);

    engine.accept(&make_move(1, 100.0, 0.0, make_cmd_id(1))).unwrap();

    run_ticks(&mut engine, 3);

    let entity = engine.state.find_entity(1).unwrap();
    let pos_x_after_3 = entity.pos.as_ref().unwrap().x;
    assert!(pos_x_after_3 > 0.0, "entity should have moved east");

    engine.accept(&make_move(1, 0.0, 100.0, make_cmd_id(2))).unwrap();

    let entity = engine.state.find_entity(1).unwrap();
    let vel = entity.vel.as_ref().unwrap();
    let speed = vel.x.hypot(vel.y);
    assert!((speed - 60.0).abs() < 1e-3,
        "a replacement keeps the carried velocity instead of zeroing it, got {speed}");
    assert!(vel.x > 0.0, "the old heading is still carried on the replacement tick");
    let carried = *vel;

    engine.tick();
    engine.state.tick += 1;

    let entity = engine.state.find_entity(1).unwrap();
    let vel = entity.vel.as_ref().unwrap();
    let turned = vel.x.hypot(vel.y);
    assert!(vel.y > 0.0, "the new command builds northward speed: vy={}", vel.y);
    let change = (vel.x - carried.x).hypot(vel.y - carried.y);
    assert!(change <= 20.0 + 1e-3, "the turn changes velocity by at most acceleration times dt: {change}");
    assert!(turned <= speed + 1e-3, "the turn never gains speed: {turned} over {speed}");
    assert!(
        vel.y / turned > 0.25,
        "the turn sweeps through lower speed instead of snapping: vx={}, vy={}",
        vel.x,
        vel.y
    );

    run_ticks(&mut engine, 50);
    assert_eq!(world_hash(&engine), GOLDEN_REPLACE_MID_MOVE, "replace-mid-move golden hash");
}

#[test]
fn stationary_entity_no_drift() {
    let world = WorldState::new(0, vec![make_entity(1, 5.0, 5.0)]);
    let mut engine = Engine::from_snapshot(world);

    for _ in 0..100 {
        let finished = engine.tick();
        engine.state.tick += 1;
        assert!(finished.is_empty());
    }

    let entity = engine.state.find_entity(1).unwrap();
    let pos = entity.pos.as_ref().unwrap();
    let vel = entity.vel.as_ref().unwrap();

    assert_eq!(pos.x, 5.0, "x should not drift");
    assert_eq!(pos.y, 5.0, "y should not drift");
    assert_eq!(vel.x, 0.0, "vx should remain zero");
    assert_eq!(vel.y, 0.0, "vy should remain zero");

    assert_eq!(world_hash(&engine), GOLDEN_STATIONARY, "stationary golden hash");
}

#[test]
fn two_entities_same_target() {
    let world = WorldState::new(
        0,
        vec![make_entity(1, 0.0, 0.0), make_entity(2, 20.0, 0.0)],
    );
    let mut engine = Engine::from_snapshot(world);

    engine.accept(&make_move(1, 10.0, 0.0, make_cmd_id(1))).unwrap();
    engine.accept(&make_move(2, 10.0, 0.0, make_cmd_id(2))).unwrap();

    let mut arrived = [false; 2];
    let mut arrival_ticks = [None; 2];
    for tick in 0..30 {
        let finished = engine.tick();
        engine.state.tick += 1;
        if finished.contains(&1) { arrived[0] = true; arrival_ticks[0] = Some(tick); }
        if finished.contains(&2) { arrived[1] = true; arrival_ticks[1] = Some(tick); }
        if arrived[0] && arrived[1] { break; }
    }

    assert!(arrived[0], "entity 1 should arrive");
    assert!(arrived[1], "entity 2 should arrive");
    assert_eq!(arrival_ticks, [Some(7), Some(7)], "equal distances arrive on the same tick");

    for id in [1, 2] {
        let entity = engine.state.find_entity(id).unwrap();
        let pos = entity.pos.as_ref().unwrap();
        let vel = entity.vel.as_ref().unwrap();
        let dist = ((10.0 - pos.x).powi(2) + pos.y.powi(2)).sqrt();
        assert!(
            (dist - DEFAULT_STOP_RADIUS).abs() < 0.01,
            "entity {id} should be at stop boundary, dist={dist}"
        );
        assert_eq!(vel.x, 0.0);
        assert_eq!(vel.y, 0.0);
    }

    run_ticks(&mut engine, 10);
    assert_eq!(world_hash(&engine), GOLDEN_TWO_SAME_TARGET, "two-entities-same-target golden hash");
}

#[test]
fn per_entity_type_speed() {
    let fast_entity = Entity {
        id: 1,
        entity_type_id: "fast".into(),
        pos: Some(Vec2 { x: 0.0, y: 0.0 }),
        vel: Some(Vec2 { x: 0.0, y: 0.0 }),
        force: Some(Vec2 { x: 0.0, y: 0.0 }),
        health: 100.0,
        ..Default::default()
    };
    let slow_entity = Entity {
        id: 2,
        entity_type_id: "slow".into(),
        pos: Some(Vec2 { x: 0.0, y: 0.0 }),
        vel: Some(Vec2 { x: 0.0, y: 0.0 }),
        force: Some(Vec2 { x: 0.0, y: 0.0 }),
        health: 100.0,
        ..Default::default()
    };

    let state = WorldState::new(0, vec![fast_entity, slow_entity]);

    let mut types = HashMap::new();
    types.insert("fast".to_string(), SimEntityTypeDef { speed: 180.0, stop_radius: 0.75, acceleration: 400.0 });
    types.insert("slow".to_string(), SimEntityTypeDef { speed: 30.0, stop_radius: 0.75, acceleration: 400.0 });

    let mut engine = Engine::from_snapshot(state).with_entity_types(types);

    let move1 = make_move(1, 50.0, 0.0, make_cmd_id(50));
    let move2 = make_move(2, 50.0, 0.0, make_cmd_id(51));
    engine.accept(&move1).unwrap();
    engine.accept(&move2).unwrap();

    let mut fast_arrival_tick: Option<u64> = None;
    let mut slow_arrival_tick: Option<u64> = None;

    for _ in 0..600 {
        let finished = engine.tick();
        engine.state.tick += 1;
        if finished.contains(&1) && fast_arrival_tick.is_none() {
            fast_arrival_tick = Some(engine.state.tick);
        }
        if finished.contains(&2) && slow_arrival_tick.is_none() {
            slow_arrival_tick = Some(engine.state.tick);
        }
        if fast_arrival_tick.is_some() && slow_arrival_tick.is_some() {
            break;
        }
    }

    let ft = fast_arrival_tick.expect("fast entity should arrive");
    let st = slow_arrival_tick.expect("slow entity should arrive");
    assert!(
        ft < st,
        "fast entity (speed=180) should arrive before slow (speed=30): fast={ft}, slow={st}"
    );
    assert!(
        ft * 2 < st,
        "the ramp compresses the arrival ratio while preserving the ordering: fast={ft}, slow={st}"
    );
    assert_eq!((ft, st), (16, 36), "the ramp plus brake tail arrives at tick 17 and 37 for these speeds");

    run_ticks(&mut engine, 10);
    assert_eq!(world_hash(&engine), GOLDEN_PER_TYPE_SPEED, "per-entity-type-speed golden hash");
}

const GOLDEN_ARRIVAL: u64 = 12069917469287616190;
const GOLDEN_NO_OSCILLATION: u64 = 16664281733873065139;
const GOLDEN_REPLACE_MID_MOVE: u64 = 14791929345569112349;
const GOLDEN_STATIONARY: u64 = 16753721005208475270;
const GOLDEN_TWO_SAME_TARGET: u64 = 16835983421871453608;
const GOLDEN_PER_TYPE_SPEED: u64 = 6752168761538280811;

