#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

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

    fn travel(max_speed: f32, distance: f32) -> (Vec<f32>, f32) {
        let mut velocity = Vec2 { x: max_speed, y: 0.0 };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        for _ in 0..10_000 {
            velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, Some(remaining), max_speed, A, DT);
            speeds.push(velocity.x.hypot(velocity.y));
            let step = velocity.x.hypot(velocity.y) * DT;
            if step >= remaining {
                return (speeds, remaining - step);
            }
            remaining -= step;
        }
        panic!("sim mover at {max_speed} never reached its stop boundary");
    }

    #[test]
    fn first_tick_is_acceleration_times_dt() {
        let first = steer(Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, DT);
        assert!((first.x - 20.0).abs() < 1e-4, "first tick speed {}", first.x);
    }

    #[test]
    fn ramp_reaches_max_speed_in_the_derived_tick_count() {
        for (max_speed, ticks) in [(20.0f32, 1usize), (90.0, 5), (110.0, 6), (400.0, 20), (800.0, 40)] {
            let mut velocity = Vec2 { x: 0.0, y: 0.0 };
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, DT);
            }
            assert!((velocity.x - max_speed).abs() < 1e-3, "max {max_speed} after {ticks} ticks: {}", velocity.x);
        }
    }

    #[test]
    fn braking_starts_at_the_full_braking_distance() {
        for (max_speed, expected) in [(20.0f32, 0.4950f32), (90.0, 10.1200), (110.0, 15.1189), (400.0, 199.9200), (800.0, 799.6800)] {
            let distance = braking_distance(max_speed, A, floor_speed(max_speed));
            assert!((distance - expected).abs() < 1e-3, "braking distance {max_speed} = {distance}");
            let at_boundary = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(at_boundary.x < max_speed, "braking starts at the full braking distance for {max_speed}");
        }
    }

    #[test]
    fn floor_holds_until_one_tick_remains() {
        for max_speed in SPEEDS {
            let floor = floor_speed(max_speed);
            let (speeds, _) = travel(max_speed, braking_distance(max_speed, A, floor));
            let lowest = speeds.iter().copied().fold(f32::INFINITY, f32::min);
            assert!(lowest >= floor - 1e-4, "speed {lowest} below floor {floor} for {max_speed}");
            let held = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(floor * DT), max_speed, A, DT);
            assert!((held.x - floor).abs() < 1e-4, "floor hold for {max_speed}: {}", held.x);
        }
    }

    #[test]
    fn final_tick_closes_the_gap() {
        for max_speed in SPEEDS {
            let distance = braking_distance(max_speed, A, floor_speed(max_speed));
            let (speeds, residual) = travel(max_speed, distance);
            assert!(residual <= speeds.last().copied().unwrap() * DT, "final step closes the gap for {max_speed}");
            assert!(speeds.len() <= max_speed as usize + 3, "bounded approach for {max_speed}: {}", speeds.len());
            assert!(speeds[..speeds.len() - 1].windows(2).all(|pair| pair[1] <= pair[0] + 1e-3), "brake tail is monotone for {max_speed}");
        }
    }

    #[test]
    fn cancel_coast_ignores_the_floor() {
        for (max_speed, ticks) in [(20.0f32, 1usize), (90.0, 5), (110.0, 6), (400.0, 20), (800.0, 40)] {
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT);
            }
            assert_eq!(velocity.x, 0.0, "coast reaches zero without the floor for {max_speed}");
        }
    }

    #[test]
    fn dt_is_never_assumed_to_be_twenty_hertz() {
        for dt in [1.0f32 / 20.0, 1.0 / 10.0, 1.0 / 60.0] {
            let first = steer(Vec2 { x: 0.0, y: 0.0 }, Vec2 { x: 90.0, y: 0.0 }, None, 90.0, A, dt);
            assert!((first.x - (A * dt).min(90.0)).abs() < 1e-3, "first tick follows dt {dt}: {}", first.x);
        }
    }
}
