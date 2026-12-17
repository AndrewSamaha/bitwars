use crate::pb::Vec2;

pub fn floor_speed(max_speed: f32) -> f32 {
    (0.02 * max_speed).max(2.0).min(max_speed)
}

pub fn braking_distance(speed: f32, acceleration: f32, floor: f32) -> f32 {
    (speed * speed - floor * floor) / (2.0 * acceleration)
}

pub fn stopping_speed_limit(distance: f32, max_speed: f32, acceleration: f32, floor: f32, dt: f32) -> f32 {
    max_speed.min((floor * floor + 2.0 * acceleration * (distance - floor * dt).max(0.0)).sqrt())
}

pub fn steer(velocity: Vec2, command: Vec2, distance: Option<f32>, max_speed: f32, acceleration: f32, dt: f32) -> Vec2 {
    let floor = floor_speed(max_speed);
    let current = velocity.x.hypot(velocity.y);
    let requested = command.x.hypot(command.y);
    let commanded = requested.min(max_speed);
    let step = acceleration * dt;
    let (speed, brake_limited, remaining) = match distance {
        None => (rate_limit(current, commanded, step), false, f32::INFINITY),
        Some(remaining) => {
            let cap = stopping_speed_limit(remaining, max_speed, acceleration, floor, dt);
            (rate_limit(current, commanded.min(cap), step), cap < commanded, remaining)
        }
    };
    let speed = if brake_limited && remaining > floor * dt && speed < floor { floor } else { speed };
    let desired = if requested > 0.0 {
        Vec2 { x: command.x / requested * speed, y: command.y / requested * speed }
    } else if current > 0.0 {
        Vec2 { x: velocity.x / current * speed, y: velocity.y / current * speed }
    } else {
        Vec2 { x: 0.0, y: 0.0 }
    };
    let steered = redirect(velocity, desired, step);
    if current <= max_speed { steered } else { clamp_speed(steered, max_speed) }
}

fn redirect(velocity: Vec2, desired: Vec2, step: f32) -> Vec2 {
    let dx = desired.x - velocity.x;
    let dy = desired.y - velocity.y;
    let delta = dx.hypot(dy);
    if delta <= step || delta == 0.0 { return desired; }
    let scale = step / delta;
    Vec2 { x: velocity.x + dx * scale, y: velocity.y + dy * scale }
}

fn clamp_speed(velocity: Vec2, max_speed: f32) -> Vec2 {
    let magnitude = velocity.x.hypot(velocity.y);
    if magnitude <= max_speed || magnitude == 0.0 { return velocity; }
    let scale = max_speed / magnitude;
    Vec2 { x: velocity.x * scale, y: velocity.y * scale }
}

fn rate_limit(current: f32, target: f32, step: f32) -> f32 {
    if target >= current { (current + step).min(target) } else { (current - step).max(target) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 20.0;
    const A: f32 = 400.0;
    const SPEEDS: [f32; 5] = [20.0, 90.0, 110.0, 400.0, 800.0];

    fn speed(v: Vec2) -> f32 {
        v.x.hypot(v.y)
    }

    fn travel(max_speed: f32, distance: f32, start_speed: f32) -> Vec<f32> {
        let mut velocity = Vec2 { x: start_speed, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            speeds.push(speed(velocity));
            let step = speed(velocity) * DT;
            if step >= remaining {
                return speeds;
            }
            remaining -= step;
        }
        panic!("mover at {max_speed} never reached its stop boundary");
    }

    #[test]
    fn first_tick_is_acceleration_times_dt() {
        let first = steer(Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, DT);
        assert!((speed(first) - 20.0).abs() < 1e-4, "first tick speed {}", speed(first));
        assert!(first.y.abs() < 1e-6, "first tick keeps the commanded heading");
    }

    #[test]
    fn ramp_reaches_max_speed_in_the_derived_tick_count() {
        for (max_speed, ticks) in [(20.0f32, 1usize), (90.0, 5), (110.0, 6), (400.0, 20), (800.0, 40)] {
            let mut velocity = Vec2 { x: 0.0, y: 0.0 };
            let mut ramp = Vec::new();
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
                ramp.push(speed(velocity));
                assert!(speed(velocity) <= max_speed + 1e-3, "speed exceeds max {max_speed}: {ramp:?}");
            }
            assert!((ramp[ticks - 1] - max_speed).abs() < 1e-3, "max {max_speed} not reached at tick {ticks}: {ramp:?}");
            assert!(ramp[0] <= 20.0 + 1e-3, "first tick is acceleration times dt: {ramp:?}");
            if ticks > 1 {
                assert!(ramp[ticks - 2] < max_speed, "max {max_speed} reached before tick {ticks}: {ramp:?}");
            }
        }
    }

    #[test]
    fn braking_starts_at_the_full_braking_distance() {
        for (max_speed, expected) in [(20.0f32, 0.4950f32), (90.0, 10.1200), (110.0, 15.1189), (400.0, 199.9200), (800.0, 799.6800)] {
            let distance = braking_distance(max_speed, A, floor_speed(max_speed));
            assert!((distance - expected).abs() < 1e-3, "braking distance {max_speed} = {distance}");
            let at_boundary = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(speed(at_boundary) < max_speed, "braking must start at the full braking distance for {max_speed}");
            let beyond = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance + 1.0), max_speed, A, DT);
            assert!((speed(beyond) - max_speed).abs() < 1e-3, "no braking beyond the braking distance for {max_speed}");
        }
        let worker = steer(Vec2 { x: 90.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, Some(10.12), 90.0, A, DT);
        assert!((speed(worker) - 89.55).abs() < 1e-2, "worker brake-start speed {}", speed(worker));
    }

    #[test]
    fn floor_holds_until_one_tick_remains() {
        for max_speed in SPEEDS {
            let floor = floor_speed(max_speed);
            let speeds = travel(max_speed, braking_distance(max_speed, A, floor), max_speed);
            let lowest = speeds.iter().copied().fold(f32::INFINITY, f32::min);
            assert!(lowest >= floor - 1e-4, "brake-limited speed {lowest} fell below floor {floor} for {max_speed}");
            for distance in [0.0f32, floor * DT * 0.5, floor * DT] {
                let held = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!((speed(held) - floor).abs() < 1e-4, "floor hold at distance {distance} for {max_speed}: {}", speed(held));
                assert!(speed(held) * DT >= distance - 1e-6, "floor step must close {distance} for {max_speed}");
            }
        }
    }

    #[test]
    fn final_tick_closes_the_gap() {
        for max_speed in SPEEDS {
            let floor = floor_speed(max_speed);
            let distance = braking_distance(max_speed, A, floor);
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = distance;
            let mut speeds = Vec::new();
            let mut arrival = None;
            for tick in 1..=10_000usize {
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                speeds.push(speed(velocity));
                let step = speed(velocity) * DT;
                if step >= remaining {
                    arrival = Some((tick, remaining));
                    break;
                }
                remaining -= step;
            }
            let (tick, residual) = arrival.expect("one-tick final arrival");
            assert!(residual <= speed(velocity) * DT, "final step must cover residual {residual} for {max_speed}");
            assert!(tick <= max_speed as usize + 3, "unbounded approach for {max_speed}: {tick} ticks");
            let tail = &speeds[..speeds.len() - 1];
            assert!(tail.windows(2).all(|pair| pair[1] <= pair[0] + 1e-3), "brake tail re-accelerated for {max_speed}: {speeds:?}");
            assert!(speeds.iter().all(|s| *s <= max_speed + 1e-3), "brake tail exceeded max for {max_speed}");
        }
        for (max_speed, from_rest, from_speed) in [
            (20.0f32, 1usize, 1usize), (90.0, 5, 3), (110.0, 6, 4), (400.0, 25, 17), (800.0, 52, 35),
        ] {
            let distance = braking_distance(max_speed, A, floor_speed(max_speed));
            assert_eq!(travel(max_speed, distance, 0.0).len(), from_rest,
                "approach from rest to the full braking distance arrives on the derived tick for {max_speed}");
            assert_eq!(travel(max_speed, distance, max_speed).len(), from_speed,
                "approach from full speed to the full braking distance arrives on the derived tick for {max_speed}");
        }
    }

    #[test]
    fn cancel_coast_ignores_the_floor() {
        for (max_speed, ticks) in [(20.0f32, 1usize), (90.0, 5), (110.0, 6), (400.0, 20), (800.0, 40)] {
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut speeds = Vec::new();
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
                speeds.push(speed(velocity));
            }
            assert_eq!(speeds.len(), ticks);
            assert_eq!(speeds[ticks - 1], 0.0, "coast must reach zero without the floor for {max_speed}: {speeds:?}");
            let steps: Vec<f32> = speeds.windows(2).map(|pair| pair[0] - pair[1]).collect();
            assert!(steps.iter().all(|delta| *delta <= 20.0 + 1e-3 && *delta > 0.0),
                "coast never exceeds acceleration times dt per tick for {max_speed}: {speeds:?}");
            assert!(steps.iter().take(steps.len().saturating_sub(1)).all(|delta| (delta - 20.0).abs() < 1e-3),
                "every full coast tick removes acceleration times dt for {max_speed}: {speeds:?}");
            assert!(speed(steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT)) == 0.0,
                "coasted entity rests instead of holding the floor for {max_speed}");
        }
    }

    #[test]
    fn dt_is_never_assumed_to_be_twenty_hertz() {
        for dt in [1.0f32 / 20.0, 1.0 / 10.0, 1.0 / 60.0] {
            let first = steer(Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, dt);
            assert!((speed(first) - (A * dt).min(90.0)).abs() < 1e-3, "first tick follows dt {dt}: {}", speed(first));
            let mut velocity = Vec2 { x: 0.0, y: 0.0 };
            let mut ticks = 0usize;
            while speed(velocity) < 90.0 - 1e-3 {
                velocity = steer(velocity, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, dt);
                ticks += 1;
            }
            assert_eq!(ticks, (90.0 / (A * dt)).ceil() as usize, "ramp tick count follows dt {dt}");
        }
    }

    #[test]
    fn direction_change_sweeps_through_lower_speeds() {
        let mut velocity = Vec2 { x: 90.0, y: 0.0 };
        let mut crossed_zero = false;
        for _ in 0..20 {
            let next = steer(velocity, Vec2 { x: -90.0, y: 0.0 }, None, 90.0, A, DT);
            let change = (next.x - velocity.x).hypot(next.y - velocity.y);
            assert!(change <= 20.0 + 1e-3, "direction change exceeded acceleration times dt: {change}");
            if next.x <= 0.0 && velocity.x > 0.0 {
                crossed_zero = true;
            }
            velocity = next;
        }
        assert!(crossed_zero, "a reversal passes through zero");
        assert!((velocity.x + 90.0).abs() < 1e-3, "reversal reaches the opposite heading: {velocity:?}");
    }

    #[test]
    fn output_speed_never_exceeds_max_speed() {
        for (velocity, command, distance) in [
            (Vec2 { x: 90.0, y: 0.0 }, Vec2 { x: 500.0, y: 0.0 }, None),
            (Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 5_000.0, y: 0.0 }, None),
            (Vec2 { x: 80.0, y: 0.0 }, Vec2 { x: 0.0, y: 0.0 }, Some(0.05)),
            (Vec2 { x: 80.0, y: 0.0 }, Vec2 { x: 80.0, y: 0.0 }, Some(0.0)),
        ] {
            let next = steer(velocity, command, distance, 90.0, A, DT);
            assert!(speed(next) <= 90.0 + 1e-3, "output {} exceeds max speed", speed(next));
        }
    }

    #[test]
    fn sim_and_engine_agree_on_the_shared_scenario() {
        for max_speed in SPEEDS {
            let distance = braking_distance(max_speed, A, floor_speed(max_speed));
            let mut engine_velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut sim_velocity = sim::movement::Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = distance;
            for _ in 0..max_speed as usize + 5 {
                engine_velocity = steer(engine_velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                sim_velocity = sim::movement::steer(sim_velocity, sim::movement::Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                assert!((speed(engine_velocity) - sim_velocity.x).abs() < 1e-3,
                    "sim and engine disagree at {max_speed}: {} vs {}", speed(engine_velocity), sim_velocity.x);
                remaining -= speed(engine_velocity) * DT;
                if remaining <= 0.0 {
                    break;
                }
            }
        }
    }
}
