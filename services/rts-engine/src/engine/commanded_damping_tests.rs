use crate::physics::damp_entities;
use super::*;
use crate::engine::intent::{IntentManager, IntentMetadata};
use crate::movement;

fn velocity_commanded(intents: &IntentManager, scripted: &HashSet<u64>, engagements: &HashMap<u64, u64>, id: u64) -> bool {
    intents.is_commanded(id) || scripted.contains(&id) || engagements.contains_key(&id)
}

fn content() -> ContentPack {
    ContentPack::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/content/entities.yaml"),
    )
    .unwrap()
}

fn entity(id: u64, x: f32) -> pb::Entity {
    pb::Entity {
        id,
        entity_type_id: "fighter_v1".into(),
        owner_player_id: "me".into(),
        health: 100.0,
        pos: Some(pb::Vec2 { x, y: 0.0 }),
        vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
        ..Default::default()
    }
}

fn manager_with_move(entity_id: u64) -> IntentManager {
    let pack = content();
    let mut manager = IntentManager::new(pack.entity_types.clone(), 0.75, 400.0);
    manager.try_activate(
        pb::Intent {
            kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                entity_id,
                target: Some(pb::Vec2 { x: 10_000.0, y: 0.0 }),
                ..Default::default()
            })),
        },
        IntentMetadata {
            entity_id,
            intent_id: vec![1; 16],
            client_cmd_id: vec![2; 16],
            player_id: "me".into(),
            protocol_version: ENGINE_PROTOCOL_MAJOR,
            server_tick: 0,
            policy: pb::IntentPolicy::ReplaceActive,
        },
        "",
    );
    manager
}

fn formation_manager(entity_id: u64) -> IntentManager {
    let pack = content();
    let mut manager = IntentManager::new(pack.entity_types.clone(), 0.75, 400.0);
    manager.convoys.push(pb::ConvoyOrderState {
        intent_id: vec![3; 16],
        client_cmd_id: vec![4; 16],
        player_id: "me".into(),
        anchor: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
        destination: Some(pb::Vec2 { x: 400.0, y: 0.0 }),
        route: Some(pb::NavigationRoute::move_to(pb::Vec2 { x: 400.0, y: 0.0 })),
        slots: vec![pb::ConvoySlot { entity_id, offset: Some(pb::Vec2 { x: 0.0, y: 0.0 }) }],
        ..Default::default()
    });
    manager
}

fn ramp(
    is_commanded: impl Fn(&IntentManager, &HashSet<u64>, &HashMap<u64, u64>, u64) -> bool,
    manager: &IntentManager,
    scripted: &HashSet<u64>,
    combat: &HashMap<u64, u64>,
    max_speed: f32,
) -> Vec<f32> {
    let dt = 1.0 / 20.0;
    let mut state = GameState {
        discovered_entities: Default::default(),
        generation: Default::default(),
        tick: 0,
        technologies: Default::default(),
        entities: vec![entity(1, 0.0), entity(2, 0.0)],
    };
    let mut published = Vec::new();
    for _ in 0..(max_speed / 20.0) as usize {
        damp_entities(0.3, &mut state.entities, |entity| is_commanded(manager, scripted, combat, entity.id), dt);
        for entity in &mut state.entities {
            entity.vel = Some(movement::steer(entity.vel.unwrap(), pb::Vec2 { x: max_speed, y: 0.0 }, None,
                max_speed, 400.0, dt));
        }
        advance_entities(&mut state.entities, dt);
        published.push(state.entities[0].vel.unwrap().x);
    }
    published
}

#[test]
fn a_commanded_move_ramps_at_the_authored_acceleration_under_default_friction() {
    let manager = manager_with_move(1);
    let published = ramp(velocity_commanded, &manager, &HashSet::new(), &HashMap::new(), 400.0);
    for (index, value) in published.iter().enumerate().take(19) {
        assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
            "a commanded Move builds speed at the authored acceleration: tick {} is {value}: {published:?}", index + 1);
    }
    assert!((published[19] - 400.0).abs() < 1e-4, "the commanded Move reaches 400 on tick 20: {published:?}");
}

#[test]
fn a_convoy_member_ramps_at_the_authored_acceleration_under_default_friction() {
    let mut manager = formation_manager(1);
    manager.refresh_formation_members(0);
    let published = ramp(velocity_commanded, &manager, &HashSet::new(), &HashMap::new(), 400.0);
    for (index, value) in published.iter().enumerate().take(19) {
        assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
            "a Convoy member builds speed at the authored acceleration: tick {} is {value}: {published:?}", index + 1);
    }
}

#[test]
fn a_scripted_raider_ramps_at_the_authored_acceleration_under_default_friction() {
    let manager = manager_with_move(1);
    let scripted: HashSet<u64> = [2_u64].into_iter().collect();
    let published = ramp(velocity_commanded, &manager, &scripted, &HashMap::new(), 400.0);
    let entity_two = ramp_two(manager_no_intent(), &scripted);
    for (index, value) in entity_two.iter().enumerate().take(19) {
        assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
            "a scripted raider builds speed at the authored acceleration: tick {} is {value}: {entity_two:?}", index + 1);
    }
    assert!(published.len() == 20);
}

fn manager_no_intent() -> IntentManager {
    let pack = content();
    IntentManager::new(pack.entity_types.clone(), 0.75, 400.0)
}

fn ramp_two(manager: IntentManager, scripted: &HashSet<u64>) -> Vec<f32> {
    let dt = 1.0 / 20.0;
    let mut state = GameState {
        discovered_entities: Default::default(),
        generation: Default::default(),
        tick: 0,
        technologies: Default::default(),
        entities: vec![entity(2, 0.0)],
    };
    let mut published = Vec::new();
    for _ in 0..20 {
        damp_entities(0.3, &mut state.entities, |entity| velocity_commanded(&manager, scripted, &HashMap::new(), entity.id), dt);
        for entity in &mut state.entities {
            entity.vel = Some(movement::steer(entity.vel.unwrap(), pb::Vec2 { x: 400.0, y: 0.0 }, None, 400.0, 400.0, dt));
        }
        advance_entities(&mut state.entities, dt);
        published.push(state.entities[0].vel.unwrap().x);
    }
    published
}

#[test]
fn an_engaged_pursuer_ramps_at_the_authored_acceleration_under_default_friction() {
    let dt = 1.0 / 20.0;
    let pack = content();
    let mut combat = CombatSystem::default();
    let mut entities = vec![
        pb::Entity { id: 1, entity_type_id: "fighter_v1".into(), owner_player_id: "a".into(),
            health: 100.0, pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default() },
        pb::Entity { id: 2, entity_type_id: "fighter_v1".into(), owner_player_id: "b".into(),
            health: 100.0, pos: Some(pb::Vec2 { x: 300.0, y: 0.0 }), vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default() },
    ];
    let engagements = combat.tick(&mut entities, &pack, 0, dt).engagements;
    assert!(engagements.contains_key(&1), "entity 1 engages entity 2");
    let manager = manager_no_intent();
    let mut state = GameState {
        discovered_entities: Default::default(),
        generation: Default::default(),
        tick: 0,
        technologies: Default::default(),
        entities,
    };
    let mut published = Vec::new();
    for _ in 0..20 {
        damp_entities(0.3, &mut state.entities, |entity| velocity_commanded(&manager, &HashSet::new(), &engagements, entity.id), dt);
        let pursuit = state.entities[0].vel.unwrap();
        let next = movement::steer(pursuit, pb::Vec2 { x: 400.0, y: 0.0 }, None, 400.0, 400.0, dt);
        state.entities[0].vel = Some(next);
        advance_entities(&mut state.entities, dt);
        published.push(state.entities[0].vel.unwrap().x);
    }
    for (index, value) in published.iter().enumerate().take(19) {
        assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
            "an engaged pursuer builds speed at the authored acceleration: tick {} is {value}: {published:?}", index + 1);
    }
}

#[test]
fn uncommanded_fragments_and_knockback_keep_their_damping() {
    let manager = manager_no_intent();
    let dt = 1.0 / 20.0;
    let mut state = GameState {
        discovered_entities: Default::default(),
        generation: Default::default(),
        tick: 0,
        technologies: Default::default(),
        entities: vec![entity(1, 0.0), entity(2, 0.0)],
    };
    state.entities[1].vel = Some(pb::Vec2 { x: 100.0, y: 0.0 });
    damp_entities(0.3, &mut state.entities, |entity| velocity_commanded(&manager, &HashSet::new(), &HashMap::new(), entity.id), dt);
    let fragment = state.entities[1].vel.unwrap().x;
    assert!((fragment - 100.0 * (-0.3f32 * dt).exp()).abs() < 1e-4,
        "an uncommanded fragment still damps: {fragment}");
    assert!(fragment < 100.0, "damping reduces uncommanded speed");
}

#[test]
fn canceled_move_coasts_at_the_authored_rate_without_a_floor() {
    let pack = content();
    let mut manager = manager_with_move(1);
    let mut state = GameState {
        entities: vec![pb::Entity { id: 1, entity_type_id: "worker".into(), owner_player_id: "me".into(),
            pos: Some(pb::Vec2::default()), vel: Some(pb::Vec2 { x: 90.0, y: 0.0 }), health: 100.0,
            ..Default::default() }],
        tick: 0, technologies: Default::default(), discovered_entities: Default::default(),
        generation: Default::default(),
    };
    let dt = 0.05;
    let scripted = HashSet::new();
    assert!(manager.finish(1).is_some());
    assert!(manager.active_intents().is_empty());
    let mut combat = CombatSystem::default();
    for (speed, position) in [(70.0, 3.5), (50.0, 6.0), (30.0, 7.5), (10.0, 8.0), (0.0, 8.0)] {
        prepare_velocities(100.0, &mut state.entities, Some(&pack),
            |entity| velocity_commanded(&manager, &scripted, &HashMap::new(), entity.id), dt);
        combat.tick(&mut state.entities, &pack, state.tick, dt);
        manager.advance_ordinary_entities(&mut state, dt);
        assert_eq!(state.entities[0].pos.unwrap().x, position);
        assert_eq!(state.entities[0].vel.unwrap().x, speed);
    }
}

#[test]
fn stationary_build_brakes_inherited_move_and_final_move_blocks_pursuit_for_one_tick() {
    let pack = content();
    let mut manager = manager_with_move(1);
    let mut hostile = entity(2, 900.0);
    hostile.owner_player_id = "enemy".into();
    let mut state = GameState {
        entities: vec![entity(1, 0.0), hostile],
        tick: 0, technologies: Default::default(), discovered_entities: Default::default(),
        generation: Default::default(),
    };
    let cfg = GameConfig::default();
    let commands = NpcCommands::default();
    let mut combat = CombatSystem::default();
    let metadata = manager.active_intents()[&1].metadata.clone();
    state.entities[0].entity_type_id = "worker".into();
    state.entities[0].vel.as_mut().unwrap().x = 90.0;
    manager.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Build(pb::BuildIntent { entity_id: 1, ..Default::default() })) },
        metadata, "worker");
    for expected in [70.0, 50.0, 30.0, 10.0, 0.0] {
        tick_combat_with_orders(&mut combat, &manager, &mut state, &pack, 0.05, &commands, cfg.friction);
        assert_eq!(state.entities[0].vel.unwrap().x, expected);
    }
    manager = manager_with_move(1);
    let radius = 0.75;
    state.entities[0] = entity(1, 10_000.0 - radius - 0.1);
    state.entities[1].pos.as_mut().unwrap().x = 10_900.0;
    for tick in 0..2 {
        state.tick = tick;
        let finished = manager.follow_targets(&mut state, 400.0, 0.05);
        assert_eq!(finished.len(), usize::from(tick == 0));
        tick_combat_with_orders(&mut combat, &manager, &mut state, &pack, 0.05, &commands, cfg.friction);
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(state.entities[0].vel.unwrap().x, tick as f32 * 20.0);
        assert_eq!(state.entities[0].pos.unwrap().x, 10_000.0 - radius + tick as f32);
    }
}
