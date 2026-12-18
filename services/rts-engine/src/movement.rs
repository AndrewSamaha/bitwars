use crate::pb::Vec2;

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

pub fn brake_target(distance: f32, max_speed: f32, acceleration: f32, dt: f32) -> BrakeTarget {
    let floor = floor_speed(max_speed);
    let curve = stopping_speed_limit(distance, max_speed, acceleration, floor, dt);
    BrakeTarget { speed: curve.max(floor), floor }
}

pub fn stopping_speed_limit(distance: f32, max_speed: f32, acceleration: f32, floor: f32, dt: f32) -> f32 {
    let floor = floor.max(floor_speed(max_speed));
    let reserve = acceleration * dt;
    let curve = -reserve
        + (reserve * reserve + floor * floor + 2.0 * acceleration * distance.max(0.0)).sqrt();
    curve.min(max_speed)
}

pub fn closing_step(velocity: Vec2, direction: Vec2, dt: f32) -> f32 {
    let length = direction.x.hypot(direction.y);
    if length == 0.0 {
        return 0.0;
    }
    ((velocity.x * direction.x + velocity.y * direction.y) / length).max(0.0) * dt
}

pub fn steer(velocity: Vec2, command: Vec2, distance: Option<f32>, max_speed: f32, acceleration: f32, dt: f32) -> Vec2 {
    let current = velocity.x.hypot(velocity.y);
    let requested = command.x.hypot(command.y);
    let commanded = requested.min(max_speed);
    let step = acceleration * dt;
    let (speed, ceiling) = match distance {
        None => {
            let speed = rate_limit(current, commanded, step);
            (speed, speed.max(current).min(max_speed))
        }
        Some(remaining) => {
            let target = brake_target(remaining, max_speed, acceleration, dt);
            let brake_limited = target.speed < commanded;
            let rate = rate_limit(current, commanded.min(target.speed), step);
            let speed = if brake_limited && remaining > 0.0 && commanded >= target.floor && rate < target.floor {
                target.floor
            } else {
                rate
            };
            let ceiling = if brake_limited { speed.max(current - step) } else { speed.max(current) };
            (speed, ceiling.min(max_speed))
        }
    };
    let desired = if requested > 0.0 {
        Vec2 { x: command.x / requested * speed, y: command.y / requested * speed }
    } else if current > 0.0 {
        Vec2 { x: velocity.x / current * speed, y: velocity.y / current * speed }
    } else {
        Vec2 { x: 0.0, y: 0.0 }
    };
    let steered = redirect(velocity, desired, step);
    clamp_speed(steered, ceiling)
}

fn redirect(velocity: Vec2, desired: Vec2, step: f32) -> Vec2 {
    let dx = desired.x - velocity.x;
    let dy = desired.y - velocity.y;
    let delta = dx.hypot(dy);
    if delta <= step || delta == 0.0 { return desired; }
    let scale = step / delta;
    Vec2 { x: velocity.x + dx * scale, y: velocity.y + dy * scale }
}

fn clamp_speed(velocity: Vec2, ceiling: f32) -> Vec2 {
    let magnitude = velocity.x.hypot(velocity.y);
    if magnitude <= ceiling || magnitude == 0.0 { return velocity; }
    let scale = ceiling / magnitude;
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
    const FLOORS: [f32; 5] = [2.0, 2.0, 2.2, 8.0, 16.0];
    const BRAKING: [f32; 5] = [0.4950, 10.1200, 15.1189, 199.9200, 799.6800];
    const RAMP_TICKS: [usize; 5] = [1, 5, 6, 20, 40];
    const FULL_SPEED_APPROACH: [(f32, &[f32]); 5] = [
        (20.0, &[8.2843, 2.0]),
        (90.0, &[72.1954, 54.9145, 38.4432, 23.3345, 10.7327, 2.6978, 2.0]),
        (110.0, &[91.8034, 73.9567, 56.6133, 40.0422, 24.7591, 11.8279, 3.2357, 2.2]),
        (400.0, &[380.4997, 361.0249, 341.5785, 322.1635, 302.7837, 283.4435, 264.1483, 244.9043,
                  225.7196, 206.604, 187.5697, 168.633, 149.8149, 131.1439, 112.6602, 94.4217,
                  76.5166, 59.0872, 42.3803, 26.8625, 13.4902, 8.0]),
        (800.0, &[780.25, 760.5062, 740.7692, 721.0391, 701.3164, 681.6016, 661.8949, 642.197,
                  622.5084, 602.8296, 583.1613, 563.5041, 543.8589, 524.2265, 504.6079, 485.0041,
                  465.4163, 445.8458, 426.2942, 406.7631, 387.2545, 367.7706, 348.314, 328.8877,
                  309.4953, 290.1408, 270.8293, 251.5668, 232.3606, 213.2197, 194.1556, 175.183,
                  156.321, 137.5952, 119.0412, 100.7096, 82.6763, 65.0609, 48.0656, 32.0606,
                  17.7873, 16.0]),
    ];
    const REST_APPROACH_TICKS: [usize; 5] = [2, 8, 9, 30, 58];

    fn speed(v: Vec2) -> f32 {
        v.x.hypot(v.y)
    }

    fn full_braking_distance(max_speed: f32) -> f32 {
        braking_distance(max_speed, A, floor_speed(max_speed))
    }

    struct Approach {
        speeds: Vec<f32>,
        remaining: f32,
    }

    fn approach(max_speed: f32, distance: f32, start_speed: f32) -> Approach {
        let mut velocity = Vec2 { x: start_speed, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            speeds.push(speed(velocity));
            let step = speed(velocity) * DT;
            if step >= remaining {
                return Approach { speeds, remaining };
            }
            remaining -= step;
        }
        panic!("mover at {max_speed} never reached its stop boundary");
    }

    #[test]
    fn floors_and_full_braking_distances_derive_from_max_speed() {
        for (max_speed, floor, braking) in SPEEDS.into_iter().zip(FLOORS).zip(BRAKING).map(|((s, f), b)| (s, f, b)) {
            assert_eq!(floor_speed(max_speed), floor, "floor for {max_speed}");
            let distance = full_braking_distance(max_speed);
            assert!((distance - braking).abs() < 1e-3, "braking distance {max_speed} = {distance}");
        }
        assert_eq!(floor_speed(1.0), 1.0, "a max speed below the floor caps the floor at max speed");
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
            assert!((ramp[ticks - 1] - max_speed).abs() < 1e-3, "max {max_speed} not reached at tick {ticks}: {ramp:?}");
            for (index, value) in ramp.iter().enumerate().take(ticks - 1) {
                assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-3,
                    "tick {} is acceleration times dt for {max_speed}: {ramp:?}", index + 1);
            }
            if ticks > 1 {
                assert!(ramp[ticks - 2] < max_speed, "max {max_speed} reached before tick {ticks}: {ramp:?}");
            }
        }
    }

    #[test]
    fn braking_starts_at_the_full_braking_distance_plus_one_full_step() {
        for max_speed in SPEEDS {
            let distance = full_braking_distance(max_speed);
            let entry = distance + max_speed * DT;
            let beyond = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(entry + 1e-3), max_speed, A, DT);
            assert!((speed(beyond) - max_speed).abs() < 1e-2, "no braking before the discrete brake start for {max_speed}: {}", speed(beyond));
            let at = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(entry - 1e-3), max_speed, A, DT);
            assert!(speed(at) < max_speed, "braking starts at the discrete brake start for {max_speed}");
            let at_full_distance = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(speed(at_full_distance) < max_speed, "a destination at the full braking distance brakes on the first tick for {max_speed}");
        }
    }

    #[test]
    fn brake_target_reserves_one_acceleration_step() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let reserved = brake_target(floor * DT, max_speed, A, DT);
            assert!((reserved.speed - floor).abs() < 1e-4, "the target equals the floor one floor step out for {max_speed}: {}", reserved.speed);
            let closer = brake_target(floor * DT * 0.5, max_speed, A, DT);
            assert!((closer.speed - floor).abs() < 1e-4,
                "inside one floor step the paired target holds the floor for {max_speed}: {}", closer.speed);
            let curve = stopping_speed_limit(floor * DT * 0.5, max_speed, A, floor, DT);
            assert!(curve < floor, "the raw curve inside one floor step stays below the floor for {max_speed}: {curve}");
            let beyond = brake_target(floor * DT * 4.0, max_speed, A, DT);
            assert!(beyond.speed > floor, "beyond one floor step the target stays above the floor for {max_speed}: {}", beyond.speed);
        }
    }

    #[test]
    fn full_speed_approach_matches_the_contract_tick_table() {
        for (max_speed, expected) in FULL_SPEED_APPROACH {
            let result = approach(max_speed, full_braking_distance(max_speed), max_speed);
            assert_eq!(result.speeds.len(), expected.len(), "arrival tick for {max_speed}: {:?}", result.speeds);
            for (tick, (actual, expected)) in result.speeds.iter().zip(expected).enumerate() {
                assert!((actual - expected).abs() < 5e-3,
                    "tick {} for {max_speed} is {actual}, expected {expected}: {:?}", tick + 1, result.speeds);
            }
            assert!((result.speeds[result.speeds.len() - 1] - floor_speed(max_speed)).abs() < 1e-3,
                "the arrival tick holds the floor for {max_speed}");
            assert!(result.speeds[result.speeds.len() - 1] * DT >= result.remaining, "the final step closes the gap for {max_speed}");
        }
    }

    #[test]
    fn rest_approach_peaks_below_max_speed_and_brakes_monotonically() {
        for (max_speed, arrival) in SPEEDS.into_iter().zip(REST_APPROACH_TICKS) {
            let floor = floor_speed(max_speed);
            let result = approach(max_speed, full_braking_distance(max_speed), 0.0);
            assert_eq!(result.speeds.len(), arrival, "approach from rest to the full braking distance for {max_speed}: {:?}", result.speeds);
            let peak = result.speeds.iter().copied().fold(0.0f32, f32::max);
            assert!(peak <= max_speed + 1e-3, "peak {peak} exceeds max {max_speed}");
            let peak_index = result.speeds.iter().position(|value| *value == peak).unwrap();
            assert!(result.speeds[peak_index..].windows(2).all(|pair| pair[1] <= pair[0] + 1e-3),
                "the brake tail never re-accelerates for {max_speed}: {:?}", result.speeds);
            assert!(result.speeds.iter().all(|value| *value >= floor - 1e-4),
                "no brake-limited tick falls below the floor for {max_speed}: {:?}", result.speeds);
            assert!(result.speeds[result.speeds.len() - 1] * DT >= result.remaining, "the final step closes the gap for {max_speed}");
            assert!(result.speeds.len() <= max_speed as usize + 3, "the approach is bounded for {max_speed}");
        }
    }

    #[test]
    fn brake_limited_approach_holds_the_floor_on_the_arrival_tick() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let result = approach(max_speed, full_braking_distance(max_speed), max_speed);
            assert!(result.remaining > 0.0, "the arrival tick still has a remaining distance for {max_speed}");
            assert!((result.speeds[result.speeds.len() - 1] - floor).abs() < 1e-4,
                "the arrival tick holds the floor for {max_speed}: {:?}", result.speeds);
            assert!(result.remaining <= floor * DT,
                "the floor hold begins only inside one floor step for {max_speed}: {remaining}", remaining = result.remaining);
        }
    }

    #[test]
    fn floor_hold_is_reachable_inside_the_final_floor_step() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            for remaining in [floor * DT * 0.9, floor * DT * 0.5, floor * DT * 0.25] {
                let held = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
                let coasted = rate_limit(floor, 0.0, A * DT);
                assert!(coasted < floor, "the coast path falls below the floor for {max_speed}");
                assert!((speed(held) - floor).abs() < 1e-4,
                    "the brake path holds the floor at {remaining} for {max_speed}: {}", speed(held));
                assert!(speed(held) * DT >= remaining, "the floor step closes {remaining} for {max_speed}");
            }
            let boundary = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(floor * DT), max_speed, A, DT);
            assert!((speed(boundary) - floor).abs() < 1e-4, "one floor step out holds the floor for {max_speed}");
            let beyond = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(floor * DT * 8.0), max_speed, A, DT);
            assert!(speed(beyond) > floor, "the floor never caps a mover beyond one floor step for {max_speed}");
        }
    }

    #[test]
    fn arrival_takes_one_tick_from_one_floor_step_out() {
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let result = approach(max_speed, floor * DT, floor);
            assert_eq!(result.speeds.len(), 1, "one floor step out arrives on the tick for {max_speed}: {:?}", result.speeds);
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
            assert!(steps.iter().all(|delta| *delta <= 20.0 + 1e-3 && *delta > 0.0),
                "coast never exceeds acceleration times dt per tick for {max_speed}: {speeds:?}");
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
    fn redirected_velocity_never_exceeds_the_speed_ceiling() {
        for max_speed in SPEEDS {
            let reversal = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: -max_speed, y: 0.0 }, None, max_speed, A, DT);
            assert!(speed(reversal) <= max_speed + 1e-3, "a full-speed reversal exceeds max speed for {max_speed}: {}", speed(reversal));
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = full_braking_distance(max_speed);
            for _ in 0..64 {
                let target = brake_target(remaining, max_speed, A, DT);
                velocity = steer(velocity, Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
                assert!(speed(velocity) <= target.speed + 1e-3,
                    "a brake-limited redirect at {max_speed} carries {} over the brake target {}", speed(velocity), target.speed);
                assert!(speed(velocity) <= max_speed + 1e-3, "a brake-limited redirect exceeds max speed for {max_speed}");
                let progress = closing_step(velocity, Vec2 { x: 0.0, y: 1.0 }, DT);
                if progress >= remaining {
                    break;
                }
                remaining -= progress;
            }
        }
    }

    #[test]
    fn overspeed_entry_decays_by_at_most_one_step() {
        for max_speed in SPEEDS {
            let start = max_speed + A * DT;
            let travel = steer(Vec2 { x: start, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
            assert!(speed(travel) <= max_speed + 1e-3, "an overspeed travel entry exceeds max {max_speed}: {}", speed(travel));
            assert!(speed(travel) >= start - A * DT - 1e-3, "an overspeed travel entry drops faster than one step: {}", speed(travel));
            let brake = steer(Vec2 { x: start, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 },
                Some(full_braking_distance(max_speed)), max_speed, A, DT);
            assert!(speed(brake) <= max_speed + 1e-3, "an overspeed brake entry exceeds max {max_speed}: {}", speed(brake));
            assert!(speed(brake) >= start - A * DT - 1e-3, "an overspeed brake entry drops faster than one step: {}", speed(brake));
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

    struct Misaligned {
        ticks: usize,
        capped: bool,
        boundary_error: f32,
        final_speed: f32,
        curve_error: f32,
    }

    fn misaligned_brake(max_speed: f32, heading_degrees: f32) -> Misaligned {
        let boundary = full_braking_distance(max_speed);
        let heading = Vec2 { x: 0.0, y: 1.0 };
        let angle = heading_degrees.to_radians();
        let mut position = Vec2 { x: 0.0, y: 0.0 };
        let mut velocity = Vec2 { x: max_speed * angle.sin(), y: max_speed * angle.cos() };
        let mut ticks = 0usize;
        let mut capped = true;
        let mut curve_error = 0.0f32;
        loop {
            let remaining = (boundary - position.y).max(0.0);
            let target = brake_target(remaining, max_speed, A, DT);
            velocity = steer(velocity, Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
            ticks += 1;
            if speed(velocity) > target.speed + 1e-3 {
                capped = false;
            }
            curve_error = curve_error.max(speed(velocity) - target.speed);
            position.x += velocity.x * DT;
            position.y += velocity.y * DT;
            if closing_step(velocity, heading, DT) >= remaining {
                let boundary_error = position.y - boundary;
                let final_speed = speed(velocity);
                assert!(boundary_error <= final_speed * DT + 1e-3,
                    "the misaligned brake at {max_speed} crossed its boundary by {boundary_error} on the arrival tick");
                assert!(ticks <= max_speed as usize + 2,
                    "the misaligned brake at {max_speed} took {ticks} ticks");
                return Misaligned { ticks, capped, boundary_error, final_speed, curve_error };
            }
            assert!(ticks < 10_000, "the misaligned brake at {max_speed} never arrived");
        }
    }

    #[test]
    fn misaligned_heading_brake_stays_within_the_brake_target() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 10.0, 30.0, 45.0, 60.0, 90.0] {
                let result = misaligned_brake(max_speed, heading);
                assert!(result.capped,
                    "a misaligned brake at {max_speed} with a {heading} degree heading exceeded the brake target by {}",
                    result.curve_error);
            }
        }
    }

    #[test]
    fn misaligned_heading_brake_arrives_on_the_boundary_tick() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 10.0, 30.0, 45.0, 60.0, 90.0] {
                let result = misaligned_brake(max_speed, heading);
                assert!((-result.final_speed * DT - 1e-3..=result.final_speed * DT + 1e-3).contains(&result.boundary_error),
                    "the misaligned brake at {max_speed} ends {} from its boundary with speed {}",
                    result.boundary_error, result.final_speed);
                assert!((result.final_speed - floor_speed(max_speed)).abs() < 1e-3,
                    "the misaligned brake at {max_speed} arrives at {} instead of the floor {}",
                    result.final_speed, floor_speed(max_speed));
            }
        }
    }

    #[test]
    fn brake_target_pairs_the_cap_with_the_derived_floor() {
        for max_speed in SPEEDS {
            let floor = floor_speed(max_speed);
            for distance in [0.0f32, floor * DT * 0.5, floor * DT, 1.0, full_braking_distance(max_speed), 1e6] {
                let target = brake_target(distance, max_speed, A, DT);
                assert_eq!(target.floor, floor, "the brake target derives the floor from max speed for {max_speed}");
                assert!(
                    target.speed >= floor - 1e-4,
                    "the brake target {} falls below the floor {floor} at {distance} for {max_speed}", target.speed
                );
                let at_target = steer(Vec2 { x: target.speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!(
                    speed(at_target) >= target.floor - 1e-4,
                    "steer holds {} below the target floor {} at {distance} for {max_speed}",
                    speed(at_target), target.floor
                );
                let at_floor = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!(
                    speed(at_floor) >= floor - 1e-4,
                    "steer holds {} below the floor {floor} at {distance} for {max_speed}", speed(at_floor)
                );
            }
        }
    }

    #[test]
    fn sim_and_engine_agree_on_the_shared_scenario() {
        for max_speed in SPEEDS {
            let distance = full_braking_distance(max_speed);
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
