#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrakeTarget {
    pub speed: f32,
    pub floor: f32,
}

pub fn floor_speed(max_speed: f32) -> f32 {
    (0.02 * max_speed).max(2.0).min(max_speed)
}

pub fn braking_distance(speed: f32, acceleration: f32, floor: f32) -> f32 {
    (speed * speed - floor * floor) / (2.0 * acceleration)
}

pub fn stopping_speed_limit(distance: f32, max_speed: f32, acceleration: f32, dt: f32) -> f32 {
    let floor = floor_speed(max_speed);
    let step = acceleration * dt;
    if step <= 0.0 {
        return max_speed;
    }
    if step >= max_speed {
        let reserve = floor * dt;
        return (floor * floor + 2.0 * acceleration * (distance - reserve).max(0.0)).sqrt().min(max_speed);
    }
    let available = (distance / dt - 1.5 * floor).max(0.0);
    let offset = floor + 0.5 * step;
    let ticks = (2.0 * available / ((offset * offset + 2.0 * step * available).sqrt() + offset)).floor();
    let used = ticks * (offset + 0.5 * ticks * step);
    let fraction = (available - used) / (floor + (ticks + 1.0) * step);
    (floor + (ticks + fraction) * step).clamp(floor, max_speed)
}

pub fn brake_target(distance: f32, max_speed: f32, acceleration: f32, dt: f32) -> BrakeTarget {
    BrakeTarget { speed: stopping_speed_limit(distance, max_speed, acceleration, dt), floor: floor_speed(max_speed) }
}

pub fn closing_step(velocity: Vec2, direction: Vec2, dt: f32) -> f32 {
    let length = direction.x.hypot(direction.y);
    if length == 0.0 {
        return 0.0;
    }
    ((velocity.x * direction.x + velocity.y * direction.y) / length).max(0.0) * dt
}

pub fn arrival_fraction(direction: Vec2, remaining: f32, radius: f32, velocity: Vec2, dt: f32) -> Option<f32> {
    if remaining <= 0.0 {
        return Some(0.0);
    }
    let forward = (velocity.x * direction.x + velocity.y * direction.y) * dt;
    if forward < remaining {
        return None;
    }
    let lateral = (velocity.x * direction.y - velocity.y * direction.x) * dt;
    let gap = remaining + radius;
    let cross = gap * lateral;
    let discriminant = (forward * radius).powi(2) - (cross - lateral * radius) * (cross + lateral * radius);
    if discriminant < 0.0 {
        return (lateral.abs() <= 4.0 * f32::EPSILON * forward).then_some(remaining / forward);
    }
    let fraction = remaining * (gap + radius) / (gap * forward + discriminant.sqrt());
    (fraction <= 1.0).then_some(fraction)
}

pub fn steer(velocity: Vec2, command: Vec2, distance: Option<f32>, max_speed: f32, acceleration: f32, dt: f32) -> Vec2 {
    let current = velocity.x.hypot(velocity.y);
    let requested = command.x.hypot(command.y);
    let commanded = requested.min(max_speed);
    let step = acceleration * dt;
    let target = distance
        .map_or(commanded, |remaining| commanded.min(stopping_speed_limit(remaining, max_speed, acceleration, dt)));
    let speed = rate_limit(current, target, step);
    let desired = if requested > 0.0 {
        Vec2 { x: command.x / requested * speed, y: command.y / requested * speed }
    } else if current > 0.0 {
        Vec2 { x: velocity.x / current * speed, y: velocity.y / current * speed }
    } else {
        Vec2 { x: 0.0, y: 0.0 }
    };
    clamp_speed(redirect(velocity, desired, step), max_speed)
}

fn redirect(velocity: Vec2, desired: Vec2, step: f32) -> Vec2 {
    let dx = desired.x - velocity.x;
    let dy = desired.y - velocity.y;
    let delta = dx.hypot(dy);
    if delta <= step || delta == 0.0 {
        return desired;
    }
    let scale = step / delta;
    Vec2 { x: velocity.x + dx * scale, y: velocity.y + dy * scale }
}

fn clamp_speed(velocity: Vec2, ceiling: f32) -> Vec2 {
    let magnitude = velocity.x.hypot(velocity.y);
    if magnitude <= ceiling || magnitude == 0.0 {
        return velocity;
    }
    let scale = ceiling / magnitude;
    Vec2 { x: velocity.x * scale, y: velocity.y * scale }
}

fn rate_limit(current: f32, target: f32, step: f32) -> f32 {
    if target >= current {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 20.0;
    const A: f32 = 400.0;
    const SPEEDS: [f32; 5] = [20.0, 90.0, 110.0, 400.0, 800.0];
    const FLOORS: [f32; 5] = [2.0, 2.0, 2.2, 8.0, 16.0];
    const BRAKING: [f32; 5] = [0.4950, 10.1200, 15.1189, 199.9200, 799.6800];
    const RAMP_TICKS: [usize; 5] = [1, 5, 6, 20, 40];
    fn speed(v: Vec2) -> f32 {
        v.x.hypot(v.y)
    }

    fn stopping_distance(mut speed: f32, floor: f32) -> f32 {
        let mut distance = 1.5 * floor * DT;
        while speed >= floor + A * DT {
            distance += speed * DT;
            speed -= A * DT;
        }
        distance + (speed - floor) / (A * DT) * (floor + A * DT) * DT
    }

    fn full_braking_distance(max_speed: f32) -> f32 {
        braking_distance(max_speed, A, floor_speed(max_speed))
    }

    struct Approach {
        speeds: Vec<f32>,
        remaining: f32,
        closing: f32,
    }

    fn approach(max_speed: f32, distance: f32, start_speed: f32) -> Approach {
        let mut velocity = Vec2 { x: start_speed, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            speeds.push(speed(velocity));
            let closing = closing_step(velocity, Vec2 { x: 1.0, y: 0.0 }, DT);
            if closing >= remaining {
                return Approach { speeds, remaining, closing };
            }
            remaining -= closing;
        }
        panic!("mover at {max_speed} never reached its stop boundary");
    }

    #[test]
    fn floors_and_full_braking_distances_derive_from_max_speed() {
        for ((max_speed, floor), braking) in SPEEDS.into_iter().zip(FLOORS).zip(BRAKING) {
            assert_eq!(floor_speed(max_speed), floor, "floor for {max_speed}");
            let distance = full_braking_distance(max_speed);
            assert!((distance - braking).abs() < 1e-3, "braking distance {max_speed} = {distance}");
        }
        assert_eq!(floor_speed(1.0), 1.0, "a max speed below the floor caps the floor at max speed");
    }

    #[test]
    fn brake_cap_matches_the_contract_form() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let distance = full_braking_distance(max_speed);
            let cap = stopping_speed_limit(distance, max_speed, A, DT);
            if max_speed <= A * DT {
                assert!((braking_distance(cap, A, floor) + floor * DT - distance).abs() < 0.001);
            } else {
                assert!((stopping_distance(cap, floor) - distance).abs() < 0.001);
            }
            assert_eq!(
                stopping_speed_limit(0.0, max_speed, A, DT),
                floor,
                "a zero-distance cap is the floor for {max_speed}"
            );
            assert_eq!(
                stopping_speed_limit(floor * DT, max_speed, A, DT),
                floor,
                "the cap reserves one floor step for {max_speed}"
            );
            assert_eq!(
                stopping_speed_limit(floor * DT * 0.25, max_speed, A, DT),
                floor,
                "inside the reserve the cap never falls below the floor for {max_speed}"
            );
            let reserved = stopping_speed_limit(stopping_distance(max_speed, floor), max_speed, A, DT);
            assert!(
                (reserved - max_speed).abs() < 1e-3,
                "the cap at the discrete braking distance is max speed for {max_speed}: {reserved}"
            );
            let mut previous = 0.0;
            for step in 0..200 {
                let cap = stopping_speed_limit(step as f32, max_speed, A, DT);
                assert!(cap >= previous - 1e-3, "the cap is monotone for {max_speed}: {cap} after {previous}");
                assert!(cap >= floor, "the cap never falls below the floor for {max_speed}: {cap}");
                assert!(cap <= max_speed, "the cap never exceeds max speed for {max_speed}: {cap}");
                previous = cap;
            }
        }
    }

    #[test]
    fn stopping_speed_limit_derives_the_floor_that_steer_holds() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            for distance in [0.0f32, floor * DT * 0.5, floor * DT, 1.0, full_braking_distance(max_speed), 1e6] {
                let cap = stopping_speed_limit(distance, max_speed, A, DT);
                assert!(
                    cap >= floor - 1e-6,
                    "a caller cannot obtain a cap {cap} below the floor {floor} at {distance} for {max_speed}"
                );
                let held =
                    steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!(
                    speed(held) >= cap.min(floor) - 1e-4,
                    "steer holds {} below the derived cap {cap} at {distance} for {max_speed}",
                    speed(held)
                );
                let target = brake_target(distance, max_speed, A, DT);
                assert_eq!(target.floor, floor, "the brake target pairs the derived floor for {max_speed}");
                assert_eq!(target.speed, cap, "the brake target speed is the derived cap for {max_speed}");
            }
        }
    }

    #[test]
    fn braking_starts_at_the_full_braking_distance() {
        for max_speed in SPEEDS {
            let distance = full_braking_distance(max_speed);
            let before = steer(
                Vec2 { x: max_speed, y: 0.0 },
                Vec2 { x: max_speed, y: 0.0 },
                Some(stopping_distance(max_speed, floor_speed(max_speed)) + 1e-3),
                max_speed,
                A,
                DT,
            );
            assert!(
                (speed(before) - max_speed).abs() < 1e-3,
                "no braking beyond the discrete brake start for {max_speed}: {}",
                speed(before)
            );
            let at =
                steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(
                speed(at) < max_speed,
                "a destination at the full braking distance brakes on the first tick for {max_speed}: {}",
                speed(at)
            );
        }
    }

    #[test]
    fn first_tick_is_acceleration_times_dt() {
        let first = steer(Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, DT);
        assert!((speed(first) - 20.0).abs() < 1e-4, "first tick speed {}", speed(first));
        assert!(first.y.abs() < 1e-6, "first tick keeps the commanded heading");
    }

    #[test]
    fn ramp_reaches_max_speed_in_the_derived_tick_count() {
        for (max_speed, ticks) in SPEEDS.into_iter().zip(RAMP_TICKS) {
            let mut velocity = Vec2 { x: 0.0, y: 0.0 };
            let mut ramp = Vec::new();
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
                ramp.push(speed(velocity));
                assert!(speed(velocity) <= max_speed + 1e-3, "speed exceeds max {max_speed}: {ramp:?}");
            }
            assert!(
                (ramp[ticks - 1] - max_speed).abs() < 1e-3,
                "max {max_speed} not reached at tick {ticks}: {ramp:?}"
            );
            for (index, value) in ramp.iter().enumerate().take(ticks - 1) {
                assert!(
                    (value - 20.0 * (index + 1) as f32).abs() < 1e-3,
                    "tick {} is acceleration times dt for {max_speed}: {ramp:?}",
                    index + 1
                );
            }
            if ticks > 1 {
                assert!(ramp[ticks - 2] < max_speed, "max {max_speed} reached before tick {ticks}: {ramp:?}");
            }
        }
    }

    #[test]
    fn discrete_approaches_respect_the_entire_braking_curve() {
        for (max_speed, ticks) in SPEEDS.into_iter().zip([[1, 1], [7, 6], [9, 7], [29, 21], [57, 41]]) {
            for (initial, expected_ticks) in [0.0, max_speed].into_iter().zip(ticks) {
                let mut remaining = full_braking_distance(max_speed);
                let result = approach(max_speed, remaining, initial);
                let floor = floor_speed(max_speed);
                let mut previous = initial;
                for &actual in &result.speeds {
                    let expected = (previous + A * DT).min(max_speed);
                    assert!((actual - previous).abs() <= A * DT + 0.001);
                    assert!(actual >= floor && actual <= expected + 0.001);
                    if max_speed > A * DT && actual < expected - 0.001 && actual > floor {
                        let travel = stopping_distance(actual, floor);
                        assert!((travel - remaining).abs() < 0.001);
                    }
                    previous = actual;
                    remaining -= actual * DT;
                }
                if max_speed > A * DT {
                    assert_eq!(previous, floor);
                }
                assert!(result.closing >= result.remaining && result.remaining > 0.0);
                assert!(result.speeds.len() <= max_speed as usize + 3);
                assert_eq!(result.speeds.len(), expected_ticks);
            }
        }
    }

    #[test]
    fn every_brake_limited_tick_stays_within_the_cap() {
        for max_speed in SPEEDS {
            let distance = full_braking_distance(max_speed);
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = distance;
            for _ in 0..10_000 {
                let cap = stopping_speed_limit(remaining, max_speed, A, DT);
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                assert!(
                    speed(velocity) <= cap + 0.003,
                    "tick speed {} exceeds the cap {cap} at {remaining} for {max_speed}",
                    speed(velocity)
                );
                let closing = closing_step(velocity, Vec2 { x: 1.0, y: 0.0 }, DT);
                if closing >= remaining {
                    break;
                }
                remaining -= closing;
            }
        }
    }

    #[test]
    fn floor_hold_is_reachable_inside_the_final_floor_step() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            for remaining in [floor * DT * 0.9, floor * DT * 0.5, floor * DT * 0.25] {
                let held =
                    steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                let coasted = rate_limit(floor, 0.0, A * DT);
                assert!(coasted < floor, "the coast path falls below the floor for {max_speed}");
                assert!(
                    (speed(held) - floor).abs() < 1e-4,
                    "the brake path holds the floor at {remaining} for {max_speed}: {}",
                    speed(held)
                );
                assert!(speed(held) * DT >= remaining, "the floor step closes {remaining} for {max_speed}");
            }
            let boundary =
                steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(floor * DT), max_speed, A, DT);
            assert!((speed(boundary) - floor).abs() < 1e-4, "one floor step out holds the floor for {max_speed}");
            let beyond = steer(
                Vec2 { x: floor, y: 0.0 },
                Vec2 { x: max_speed, y: 0.0 },
                Some(floor * DT * 8.0),
                max_speed,
                A,
                DT,
            );
            assert!(speed(beyond) > floor, "the floor does not cap a mover eight floor steps out for {max_speed}");
        }
    }

    #[test]
    fn arrival_takes_one_tick_from_one_floor_step_out() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let result = approach(max_speed, floor * DT, floor);
            assert_eq!(
                result.speeds.len(),
                1,
                "one floor step out arrives on the tick for {max_speed}: {:?}",
                result.speeds
            );
            assert!((result.speeds[0] - floor).abs() < 1e-4, "the arrival tick holds the floor for {max_speed}");
        }
    }

    #[test]
    fn cancel_coast_ignores_the_floor() {
        for (max_speed, ticks) in SPEEDS.into_iter().zip(RAMP_TICKS) {
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut speeds = Vec::new();
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
                speeds.push(speed(velocity));
            }
            assert_eq!(speeds.len(), ticks);
            assert_eq!(speeds[ticks - 1], 0.0, "coast must reach zero without the floor for {max_speed}: {speeds:?}");
            let steps: Vec<f32> = speeds.windows(2).map(|pair| pair[0] - pair[1]).collect();
            assert!(
                steps.iter().all(|delta| *delta <= 20.0 + 1e-3 && *delta > 0.0),
                "coast never exceeds acceleration times dt per tick for {max_speed}: {speeds:?}"
            );
            assert_eq!(
                speed(steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT)),
                0.0,
                "coasted entity rests instead of holding the floor for {max_speed}"
            );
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
    fn overspeed_entry_decays_by_at_most_one_step() {
        for max_speed in SPEEDS {
            let start = max_speed + A * DT;
            let travel = steer(Vec2 { x: start, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
            assert!(
                speed(travel) <= max_speed + 1e-3,
                "an overspeed travel entry exceeds max {max_speed}: {}",
                speed(travel)
            );
            assert!(
                speed(travel) >= start - A * DT - 1e-3,
                "an overspeed travel entry drops faster than one step: {}",
                speed(travel)
            );
            let distance = full_braking_distance(max_speed);
            let cap = stopping_speed_limit(distance, max_speed, A, DT);
            let brake =
                steer(Vec2 { x: start, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(
                speed(brake) <= max_speed + 1e-3,
                "an overspeed brake entry exceeds max {max_speed}: {}",
                speed(brake)
            );
            assert!(
                speed(brake) >= start - A * DT - (max_speed - cap) - 1e-3,
                "an overspeed brake entry drops below the brake target for {max_speed}: {}",
                speed(brake)
            );
        }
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
}

#[test]
fn braking_and_redirects_respect_one_vector_step() {
    for dt in [0.025, 0.05, 0.1] {
        for speed in [20.0, 90.0, 110.0, 400.0, 800.0] {
            for angle in [0.0f32, 0.3, 1.57, 3.14] {
                let mut v = Vec2 { x: speed * angle.cos(), y: speed * angle.sin() };
                let mut d = braking_distance(speed, 400.0, floor_speed(speed));
                for _ in 0..400 {
                    let next = steer(v, Vec2 { x: speed, y: 0.0 }, Some(d), speed, 400.0, dt);
                    assert!((next.x - v.x).hypot(next.y - v.y) <= 400.0 * dt + 0.001, "{v:?} -> {next:?}");
                    d -= next.x * dt;
                    if d <= 0.0 {
                        break;
                    }
                    v = next;
                }
                assert!(d <= 0.0);
            }
        }
    }
}
