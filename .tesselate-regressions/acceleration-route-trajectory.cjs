const { spawnSync } = require('node:child_process');
const { readFileSync, writeFileSync } = require('node:fs');
const { resolve } = require('node:path');
const root = resolve(__dirname, '..');
const file = resolve(root, 'services/rts-engine/src/engine/navigation.rs');
const source = readFileSync(file, 'utf8');
const marker = '    #[test]\n    fn a_corner_carries_entry_velocity_and_turns_on_the_next_tick()';
if (!source.includes(marker)) throw new Error('missing navigation test fixture');
const tests = `
    #[test]
    fn correction_route_short_turn_sweep_uses_carried_velocity() {
        for (start, waypoint, next, entry, cap) in [
            (9.0, 10.0, pb::Vec2 { x: 10.0, y: 30.0 }, 40.0, 90.0),
            (9.5, 10.0, pb::Vec2 { x: 9.0, y: 0.25 }, 70.0, 90.0),
        ] {
            let (mut manager, mut state) = fixture();
            manager.default_speed = cap;
            manager.edit_move_route(1, next, &[], pb::IntentPolicy::Append)
                .unwrap().unwrap();
            state.entities[0].pos = Some(point(start));
            state.entities[0].vel = Some(point(entry));
            assert!(manager.follow_targets(&mut state, cap, 0.05).is_empty());
            manager.advance_ordinary_entities(&mut state, 0.05);
            let velocity = state.entities[0].vel.unwrap();
            assert_eq!(velocity, point(entry + 20.0));
            assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
            let sweep = &manager.clamped_move_motions()[&1];
            assert_eq!(sweep.start, point(start));
            assert_eq!(sweep.stop, state.entities[0].pos.unwrap());
            assert_eq!(sweep.stop, point(waypoint));
            assert!(sweep.fraction > 0.0 && sweep.fraction < 1.0);
            assert!((f64::from(velocity.x * 0.05) * sweep.fraction - f64::from(waypoint - start)).abs() < 1e-6);
        }
    }
    #[test]
    fn correction_route_steers_to_next_waypoint_when_entering_inside_radius() {
        for (target, expected_speed, expected_position) in [(-40.0, -10.0, 10.0), (9.45, -2.0, 10.45)] {
            let (mut manager, mut state) = fixture();
            manager.default_speed = 90.0;
            manager.edit_move_route(1, point(target), &[], pb::IntentPolicy::Append).unwrap().unwrap();
            state.entities[0].pos = Some(point(10.5));
            state.entities[0].vel = Some(point(10.0));
            if let Some(pb::action_state::Exec::Move(mov)) = manager.current_action.get_mut(&1).unwrap().action.exec.as_mut() {
                mov.target.as_mut().unwrap().stop_radius = 1.0;
            }
            assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
            assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
            assert_eq!(state.entities[0].vel, Some(point(expected_speed)));
            manager.advance_ordinary_entities(&mut state, 0.05);
            assert_eq!(state.entities[0].pos, Some(point(expected_position)));
        }
    }

    #[test]
    fn correction_route_brakes_on_short_final_leg() {
        let (mut manager, mut state) = fixture();
        manager.default_speed = 90.0;
        manager.edit_move_route(1, point(11.0), &[], pb::IntentPolicy::Append).unwrap().unwrap();
        state.entities[0].pos = Some(point(10.0));
        state.entities[0].vel = Some(point(80.0));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
        let brake_cap = (724.0_f32).sqrt();
        assert!((state.entities[0].vel.unwrap().x - brake_cap).abs() < 1e-5);
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(state.entities[0].pos, Some(point(11.0)));
        assert_eq!(manager.follow_targets(&mut state, 90.0, 0.05).len(), 1);
        assert_eq!(state.entities[0].vel, Some(point(0.0)));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
    }
`;
try {
  writeFileSync(file, source.replace(marker, tests + marker));
  const result = spawnSync('cargo', ['test', '--locked', '-p', 'rts-engine', '--lib', 'correction_route_'], { cwd: root, stdio: 'inherit' });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
} finally {
  writeFileSync(file, source);
}
