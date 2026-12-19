const { spawnSync } = require('node:child_process');
const { readFileSync, writeFileSync } = require('node:fs');
const { resolve } = require('node:path');
const root = resolve(__dirname, '..');
const files = new Map();
function add(path, tests, marker) {
  const file = resolve(root, 'services/rts-engine/src', path);
  const source = readFileSync(file, 'utf8');
  files.set(file, source);
  if (marker && !source.includes(marker)) throw new Error(`missing fixture in ${path}`);
  const body = typeof tests === 'function' ? tests(source) : tests;
  writeFileSync(file, marker ? source.replace(marker, body + marker) : source + body);
}
try {
  add('engine/formation.rs', `
    #[test]
    fn correction_edge_moving_slot_preserves_braked_velocity() {
        let mut guard = members().remove(0);
        guard.pos = Some(point(0.0));
        guard.vel = Some(point(90.0));
        let _ = follow_slot(&mut guard, point(1.5), true,
            MotionLimits { speed: 90.0, acceleration: 400.0 }, 0.05, 0.05);
        assert_eq!(guard.pos, Some(point(1.5)));
        assert_eq!(guard.vel, Some(point(70.0)));
    }
`, '    fn limits_for(entity: &pb::Entity)');
  add('engine/convoy.rs', `
    #[test]
    fn correction_edge_convoy_corner_records_the_member_sweep_fraction() {
        let (mut manager, mut state) = fixture();
        for def in manager.entity_types.values_mut() { def.speed = 90.0; }
        let order = &mut manager.convoys[0];
        order.traveling = true;
        order.anchor_speed = 40.0;
        let start = pb::Vec2 { x: 19.0, y: 0.0 };
        order.anchor = Some(start);
        order.route.as_mut().unwrap().edit(&[], pb::Vec2 { x: 20.0, y: 30.0 }, false).unwrap();
        for (entity, slot) in state.entities.iter_mut().zip(&order.slots) {
            entity.pos = Some(super::super::formation::translated(start, slot.offset.unwrap()));
            entity.vel = Some(pb::Vec2 { x: 40.0, y: 0.0 });
        }
        assert!(manager.tick_convoys(&mut state, 0.05).is_empty());
        assert_eq!(manager.convoys[0].route.as_ref().unwrap().next_waypoint_index, 1);
        for entity in &state.entities {
            let motion = &manager.clamped_move_motions()[&entity.id];
            assert_eq!(motion.stop, entity.pos.unwrap());
            assert!((entity.vel.unwrap().x - 60.0).abs() < 1e-5);
            assert!((motion.fraction - 1.0 / 3.0).abs() < 1e-6);
            assert_eq!(motion.stop.x - motion.start.x, 1.0);
        }
    }
`, '    #[test]\n    fn convoy_carries_member_speed_through_the_crossing_tick()');
  add('engine/commanded_damping_tests.rs', `
#[test]
fn correction_edge_resolve_engagement_before_coasting() {
    engagement_before_coasting(false);
}

#[test]
fn correction_edge_resolve_engagement_after_cancel_before_coasting() {
    engagement_before_coasting(true);
}

fn engagement_before_coasting(canceled: bool) {
    let dt = 0.05;
    let mut pack = content();
    let profile = pack.entity_types.get_mut("fighter_v1").unwrap().combat.as_mut().unwrap();
    profile.on_near_enemy_strategy = crate::content::NearEnemyStrategy::Stay;
    profile.acquisition_range = 500.0;
    for attack in &mut profile.attacks { attack.range = 1.0; }
    let mut manager = if canceled { manager_with_move(1) } else { manager_no_intent() };
    let mut attacker = entity(1, 0.0);
    attacker.vel = Some(pb::Vec2 { x: 90.0, y: 0.0 });
    if canceled { assert!(manager.finish(1).is_some()); }
    let mut foe = entity(2, 300.0);
    foe.owner_player_id = "foe".into();
    let mut entities = vec![attacker, foe];
    let mut combat = CombatSystem::default();
    prepare_velocities(100.0, &mut entities, Some(&pack), |entity| manager.is_commanded(entity.id), dt);
    assert_eq!(entities[0].vel.unwrap().x, 90.0, "no coast before acquisition (canceled={canceled})");
    assert_eq!(combat.tick(&mut entities, &pack, 1, dt).engagements.get(&1), Some(&2));
    assert_eq!(entities[0].vel.unwrap().x, 70.0, "one controller step (canceled={canceled})");
}

`);
  add('engine/mod.rs', `
    #[test]
    fn correction_edge_wireless_theta_outer_boundary_moves_into_nonzero_yield() {
        let (content, mut entities, mut node) = setup(1_601.0);
        let source = content.get("theta").and_then(|def| def.resource_node.as_ref());
        assert!(source.is_some_and(|node| node.max_effective_distance == 1_600.0));
        entities[2].entity_type_id = "theta".into();
        node.min_effective_distance = 350.0;
        node.max_effective_distance = 1_600.0;
        for _ in 0..5 {
            let (activity, rate, recipient) = advance(&content, &mut entities, &node);
            if rate > 0.0 {
                assert_eq!(activity, COLLECTOR_ACTIVITY_PROXIMITY_COLLECTING);
                assert_eq!(recipient, Some(2));
                assert!(entities[0].pos.unwrap().x < 1_600.0);
                return;
            }
            advance_entities(&mut entities, 1.0);
        }
        panic!("collector is stuck at {:?}", entities[0].pos);
    }
`, '    #[test]\n    fn moves_toward_radiation_source_even_when_wireless_depot_is_full()');
  add('delta.rs', (source) => `
    #[test]
    fn correction_edge_sub_epsilon_ramp_reaches_the_client_deterministically() {
        use prost::Message;
        let run = || {
            let mut previous = GameState { tick: 0, entities: vec![entity(1)], discovered_entities: Default::default(), generation: Default::default(), technologies: Default::default() };
            let dt = 0.05;
            previous.entities[0].pos = Some(crate::pb::Vec2::default());
            previous.entities[0].vel = Some(crate::pb::Vec2::default());
            let mut published = Vec::new();
            for tick in 1..=12 {
                let mut current = previous.clone();
                current.tick = tick;
                let hull = &mut current.entities[0];
                hull.vel = Some(crate::movement::steer(hull.vel.unwrap(), crate::pb::Vec2 { x: 90.0, y: 0.0 }, None, 90.0, 0.005, dt));
                crate::physics::advance_entity(hull, dt);
                let delta = compute_delta(&previous, &current, &HashMap::new(), &HashMap::new(),
                    &HashMap::new(), &HashMap::new(), 0.0005, ${source.includes('eps_vel: f32') ? '0.0005, ' : ''}&HashMap::new(), &HashSet::new());
                published.push(delta.encode_to_vec());
                previous = current;
            }
            (published, previous)
        };
        let (first, state) = run();
        let (second, replay) = run();
        assert_eq!(first, second);
        assert_eq!(state.entities, replay.entities);
        let client_velocity = first.iter().filter_map(|bytes| {
            let delta = Delta::decode(bytes.as_slice()).unwrap();
            delta.updates.into_iter().find_map(|update| update.vel)
        }).last().expect("no ramp velocity was published");
        assert!((client_velocity.x - 12.0 * 0.005 * 0.05).abs() <= 0.0005);
    }
`, '    #[test]\n    fn reports_deposit_depletion_and_round_trips_zero_stock()');
  const result = spawnSync('cargo', ['test', '--locked', '-p', 'rts-engine', '--lib', 'correction_edge_'], { cwd: root, stdio: 'inherit' });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
} finally {
  for (const [file, source] of files) writeFileSync(file, source);
}
