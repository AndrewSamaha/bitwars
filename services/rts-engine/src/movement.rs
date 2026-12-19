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

pub fn stopping_speed_limit(distance: f32, max_speed: f32, acceleration: f32, dt: f32) -> f32 {
    let floor = floor_speed(max_speed);
    let reserve = floor * dt;
    let curve = (floor * floor + 2.0 * acceleration * (distance - reserve).max(0.0)).sqrt();
    curve.min(max_speed).max(floor)
}

pub fn brake_target(distance: f32, max_speed: f32, acceleration: f32, dt: f32) -> BrakeTarget {
    BrakeTarget {
        speed: stopping_speed_limit(distance, max_speed, acceleration, dt),
        floor: floor_speed(max_speed),
    }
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
    let floor = floor_speed(max_speed);
    let (speed, ceiling) = match distance {
        None => {
            let speed = rate_limit(current, commanded, step);
            (speed, speed.max(current).min(max_speed))
        }
        Some(remaining) => {
            let cap = stopping_speed_limit(remaining, max_speed, acceleration, dt);
            let brake_limited = cap < commanded;
            let rate = rate_limit(current, commanded.min(cap), step);
            let speed = if brake_limited && remaining > 0.0 && commanded >= floor && rate < floor {
                floor
            } else {
                rate
            };
            let ceiling = if brake_limited { cap } else { speed.max(current).min(max_speed) };
            (speed, ceiling)
        }
    };
    let desired = if requested > 0.0 {
        Vec2 { x: command.x / requested * speed, y: command.y / requested * speed }
    } else if current > 0.0 {
        Vec2 { x: velocity.x / current * speed, y: velocity.y / current * speed }
    } else {
        Vec2 { x: 0.0, y: 0.0 }
    };
    clamp_speed(redirect(velocity, desired, step), ceiling)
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

#[derive(Clone, Copy)]
pub(crate) struct MotionLimits {
    pub speed: f32,
    pub acceleration: f32,
}

impl MotionLimits {
    pub fn fallback(speed: f32) -> Self {
        Self { speed, acceleration: if speed > 0.0 { 400.0 } else { 0.0 } }
    }

    pub fn steer(self, velocity: Vec2, command: Vec2, remaining: Option<f32>, dt: f32) -> Vec2 {
        steer(velocity, command, remaining, self.speed, self.acceleration, dt)
    }

    pub fn coast(self, entity: &mut crate::pb::Entity, dt: f32) {
        entity.vel = Some(self.steer(entity.vel.unwrap_or_default(), Vec2::default(), None, dt));
    }
}

impl From<&crate::content::EntityTypeDef> for MotionLimits {
    fn from(def: &crate::content::EntityTypeDef) -> Self {
        Self { speed: def.speed, acceleration: def.acceleration }
    }
}

pub(crate) fn scale(vector: Vec2, factor: f32) -> Vec2 {
    Vec2 { x: vector.x * factor, y: vector.y * factor }
}

pub(crate) fn divide(vector: Vec2, divisor: f32) -> Vec2 {
    Vec2 { x: vector.x / divisor, y: vector.y / divisor }
}

pub(crate) fn displacement(from: Vec2, to: Vec2) -> Vec2 {
    Vec2 { x: to.x - from.x, y: to.y - from.y }
}

pub(crate) fn destination(from: Vec2, velocity: Vec2, dt: f32) -> Vec2 {
    Vec2 { x: from.x + velocity.x * dt, y: from.y + velocity.y * dt }
}

pub(crate) fn heading(delta: Vec2) -> Vec2 {
    let distance = delta.x.hypot(delta.y);
    if distance > 0.0 { divide(delta, distance) } else { Vec2::default() }
}

#[derive(Clone, Copy)]
pub(crate) struct Approach {
    pub target: Vec2,
    pub direction: Vec2,
    pub remaining: f32,
    radius: f32,
}

impl Approach {
    pub fn new(from: Vec2, target: Vec2, radius: f32) -> Self {
        let delta = displacement(from, target);
        let distance = delta.x.hypot(delta.y);
        let direction = if distance > 0.0 { divide(delta, distance) } else { Vec2::default() };
        Self { target, direction, remaining: distance - radius, radius }
    }

    pub fn steer(self, velocity: Vec2, limits: MotionLimits, stop: bool, dt: f32) -> Vec2 {
        limits.steer(velocity, scale(self.direction, limits.speed), stop.then_some(self.remaining), dt)
    }

    pub fn boundary(self) -> Vec2 {
        destination(self.target, self.direction, -self.radius)
    }

    pub fn arrival_fraction(self, velocity: Vec2, dt: f32) -> Option<f32> {
        if self.remaining <= 0.0 { return Some(0.0); }
        let forward = (velocity.x * self.direction.x + velocity.y * self.direction.y) * dt;
        if forward < self.remaining { return None; }
        let lateral = (velocity.x * self.direction.y - velocity.y * self.direction.x) * dt;
        let gap = self.remaining + self.radius;
        let cross = gap * lateral;
        let discriminant = (forward * self.radius).powi(2) - (cross - lateral * self.radius) * (cross + lateral * self.radius);
        if discriminant < 0.0 {
            return (lateral.abs() <= 4.0 * f32::EPSILON * forward).then_some(self.remaining / forward);
        }
        let fraction = self.remaining * (gap + self.radius) / (gap * forward + discriminant.sqrt());
        (fraction <= 1.0).then_some(fraction)
    }

    pub fn land(self, from: Vec2, velocity: Vec2, dt: f32) -> Vec2 {
        if self.arrival_fraction(velocity, dt).is_some() {
            divide(displacement(from, self.boundary()), dt)
        } else {
            velocity
        }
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
    const FULL_SPEED_APPROACH: [(f32, &[f32], usize); 5] = [
        (20.0, &[17.8885], 1),
        (90.0, &[89.5545, 66.6170, 42.1087, 9.4231], 4),
        (110.0, &[109.5993, 87.3386, 64.3000, 39.5283, 2.2000], 5),
        (400.0, &[
            399.5998, 379.0726, 358.5151, 337.9238, 317.2941, 296.6206, 275.8966, 255.1139,
            234.2617, 213.3262, 192.2889, 171.1241, 149.7949, 128.2447, 106.3810, 84.0338,
            60.8303, 35.5965, 8.0000,
        ], 19),
        (800.0, &[
            799.5999, 779.3433, 759.0799, 738.8092, 718.5309, 698.2446, 677.9496, 657.6456,
            637.3318, 617.0078, 596.6727, 576.3258, 555.9661, 535.5929, 515.2048, 494.8008,
            474.3794, 453.9390, 433.4778, 412.9939, 392.4846, 371.9473, 351.3786, 330.7745,
            310.1303, 289.4401, 268.6968, 247.8913, 227.0120, 206.0436, 184.9654, 163.7486,
            142.3505, 120.7047, 98.6988, 76.1150, 52.4299, 25.5284, 16.0000,
        ], 39),
    ];
    const REST_APPROACH: [(f32, &[f32], usize, f32); 5] = [
        (20.0, &[17.8885], 1, 17.8885),
        (90.0, &[20.0, 40.0, 60.0, 56.7450, 30.8253], 5, 60.0),
        (110.0, &[20.0, 40.0, 60.0, 80.0, 63.3404, 38.4498, 2.2000], 7, 80.0),
        (400.0, &[
            20.0, 40.0, 60.0, 80.0, 100.0, 120.0, 140.0, 160.0, 180.0, 200.0, 220.0, 240.0,
            260.0, 280.0, 275.1000, 254.3148, 233.4597, 212.5206, 191.4790, 170.3087, 148.9721,
            127.4120, 105.5335, 83.1624, 59.9124, 34.5398, 8.0000,
        ], 27, 280.0),
        (800.0, &[
            20.0, 40.0, 60.0, 80.0, 100.0, 120.0, 140.0, 160.0, 180.0, 200.0, 220.0, 240.0,
            260.0, 280.0, 300.0, 320.0, 340.0, 360.0, 380.0, 400.0, 420.0, 440.0, 460.0, 480.0,
            500.0, 520.0, 540.0, 560.0, 560.8565, 540.4866, 520.1022, 499.7021, 479.2850,
            458.8493, 438.3934, 417.9151, 397.4121, 376.8818, 356.3210, 335.7258, 315.0917,
            294.4131, 273.6833, 252.8937, 232.0334, 211.0880, 190.0385, 168.8582, 147.5085,
            125.9302, 104.0251, 81.6101, 58.2736, 32.6323, 16.0000,
        ], 55, 560.8565),
    ];

    fn speed(v: Vec2) -> f32 {
        v.x.hypot(v.y)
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
        assert!((stopping_speed_limit(199.92, 400.0, A, DT) - 399.5998).abs() < 5e-4,
            "the cap at the full braking distance is 399.6, not the rate-limited 380.5");
        for (max_speed, floor) in SPEEDS.into_iter().zip(FLOORS) {
            let distance = full_braking_distance(max_speed);
            let discrete = (max_speed * max_speed - 2.0 * A * floor * DT).sqrt();
            let cap = stopping_speed_limit(distance, max_speed, A, DT);
            assert!((cap - discrete).abs() < 1e-2,
                "the cap at the full braking distance is sqrt(v^2 - 2*a*floor*dt) for {max_speed}: {cap} vs {discrete}");
            assert_eq!(stopping_speed_limit(0.0, max_speed, A, DT), floor,
                "a zero-distance cap is the floor for {max_speed}");
            assert_eq!(stopping_speed_limit(floor * DT, max_speed, A, DT), floor,
                "the cap reserves one floor step for {max_speed}");
            assert_eq!(stopping_speed_limit(floor * DT * 0.25, max_speed, A, DT), floor,
                "inside the reserve the cap never falls below the floor for {max_speed}");
            let reserved = stopping_speed_limit(distance + floor * DT, max_speed, A, DT);
            assert!((reserved - max_speed).abs() < 1e-3,
                "the cap at the full braking distance plus one floor step is max speed for {max_speed}: {reserved}");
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
                assert!(cap >= floor - 1e-6,
                    "a caller cannot obtain a cap {cap} below the floor {floor} at {distance} for {max_speed}");
                let held = steer(Vec2 { x: floor, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
                assert!(speed(held) >= cap.min(floor) - 1e-4,
                    "steer holds {} below the derived cap {cap} at {distance} for {max_speed}", speed(held));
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
            let before = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 },
                Some(distance + floor_speed(max_speed) * DT + 1e-3), max_speed, A, DT);
            assert!((speed(before) - max_speed).abs() < 1e-3,
                "no braking beyond the discrete brake start for {max_speed}: {}", speed(before));
            let at = steer(Vec2 { x: max_speed, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 },
                Some(distance), max_speed, A, DT);
            assert!(speed(at) < max_speed,
                "a destination at the full braking distance brakes on the first tick for {max_speed}: {}", speed(at));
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
    fn full_speed_approach_matches_the_contract_tick_table() {
        for (max_speed, expected, arrival) in FULL_SPEED_APPROACH {
            let result = approach(max_speed, full_braking_distance(max_speed), max_speed);
            assert_eq!(result.speeds.len(), arrival, "arrival tick for {max_speed}: {:?}", result.speeds);
            assert_eq!(result.speeds.len(), expected.len());
            for (tick, (actual, expected)) in result.speeds.iter().zip(expected).enumerate() {
                assert!((actual - expected).abs() < 5e-3,
                    "tick {} for {max_speed} is {actual}, expected {expected}: {:?}", tick + 1, result.speeds);
            }
            assert!(result.closing >= result.remaining, "the final step closes the gap for {max_speed}");
            assert!(result.closing - result.remaining <= floor_speed(max_speed) * DT + 0.8,
                "the final step stays inside one bounded tick for {max_speed}");
        }
    }

    #[test]
    fn rest_approach_matches_the_contract_tick_table() {
        for (max_speed, expected, arrival, peak_expected) in REST_APPROACH {
            let result = approach(max_speed, full_braking_distance(max_speed), 0.0);
            assert_eq!(result.speeds.len(), arrival, "arrival tick from rest for {max_speed}: {:?}", result.speeds);
            for (tick, (actual, expected)) in result.speeds.iter().zip(expected).enumerate() {
                assert!((actual - expected).abs() < 5e-3,
                    "tick {} from rest for {max_speed} is {actual}, expected {expected}: {:?}", tick + 1, result.speeds);
            }
            let peak = result.speeds.iter().copied().fold(0.0f32, f32::max);
            assert!((peak - peak_expected).abs() < 1e-2, "peak {peak} from rest for {max_speed}");
            assert!(peak <= max_speed + 1e-3, "peak {peak} exceeds max {max_speed}");
            let peak_index = result.speeds.iter().position(|value| *value == peak).unwrap();
            assert!(result.speeds[peak_index..].windows(2).all(|pair| pair[1] <= pair[0] + 1e-3),
                "the brake tail never re-accelerates for {max_speed}: {:?}", result.speeds);
            assert!(result.speeds[peak_index..].iter().all(|value| *value >= floor_speed(max_speed) - 1e-4),
                "no brake-limited tick falls below the floor for {max_speed}: {:?}", result.speeds);
            assert!(result.speeds.len() <= max_speed as usize + 3, "the approach is bounded for {max_speed}");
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
                assert!(speed(velocity) <= cap + 1e-3,
                    "tick speed {} exceeds the cap {cap} at {remaining} for {max_speed}", speed(velocity));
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
            assert_eq!(speed(steer(velocity, Vec2 { x: 0.0, y: 0.0 }, None, max_speed, A, DT)), 0.0,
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
    fn brake_limited_redirect_never_exceeds_the_brake_target() {
        for max_speed in SPEEDS {
            let mut velocity = Vec2 { x: max_speed, y: 0.0 };
            let mut remaining = full_braking_distance(max_speed);
            for _ in 0..64 {
                let cap = stopping_speed_limit(remaining, max_speed, A, DT);
                velocity = steer(velocity, Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
                assert!(speed(velocity) <= cap + 1e-3,
                    "a brake-limited redirect at {max_speed} carries {} over the cap {cap}", speed(velocity));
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
            let distance = full_braking_distance(max_speed);
            let cap = stopping_speed_limit(distance, max_speed, A, DT);
            let brake = steer(Vec2 { x: start, y: 0.0 }, Vec2 { x: max_speed, y: 0.0 }, Some(distance), max_speed, A, DT);
            assert!(speed(brake) <= max_speed + 1e-3, "an overspeed brake entry exceeds max {max_speed}: {}", speed(brake));
            assert!(speed(brake) >= start - A * DT - (max_speed - cap) - 1e-3,
                "an overspeed brake entry drops below the brake target for {max_speed}: {}", speed(brake));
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
        speeds: Vec<f32>,
        final_velocity: Vec2,
        remaining: f32,
        closing: f32,
        cap_excess: f32,
    }

    fn misaligned_brake(max_speed: f32, heading_degrees: f32, distance: f32) -> Misaligned {
        let heading = Vec2 { x: 0.0, y: 1.0 };
        let angle = heading_degrees.to_radians();
        let mut position = Vec2 { x: 0.0, y: 0.0 };
        let mut velocity = Vec2 { x: max_speed * angle.sin(), y: max_speed * angle.cos() };
        let mut remaining = distance;
        let mut speeds = Vec::new();
        let mut cap_excess = 0.0f32;
        for _ in 0..10_000 {
            let target = brake_target(remaining, max_speed, A, DT);
            velocity = steer(velocity, Vec2 { x: 0.0, y: max_speed }, Some(remaining), max_speed, A, DT);
            speeds.push(speed(velocity));
            cap_excess = cap_excess.max(speed(velocity) - target.speed);
            assert!(speed(velocity) <= target.speed + 1e-3,
                "a {heading_degrees} degree heading at {max_speed} carries {} over the brake target {}",
                speed(velocity), target.speed);
            position.x += velocity.x * DT;
            position.y += velocity.y * DT;
            let closing = closing_step(velocity, heading, DT);
            if closing >= remaining {
                let snap = Vec2 { x: position.x - velocity.x * DT, y: position.y - velocity.y * DT };
                let boundary = distance;
                let snap_error = snap.y - boundary;
                assert!(snap_error < -1e-4,
                    "the final tick approached the boundary from above: {snap_error}");
                assert!(snap_error >= -maximum_step(max_speed) - 1e-3,
                    "the final tick skipped the boundary by {snap_error}");
                return Misaligned {
                    ticks: speeds.len(),
                    speeds,
                    final_velocity: velocity,
                    remaining,
                    closing,
                    cap_excess,
                };
            }
            remaining -= closing;
        }
        panic!("misaligned mover at {max_speed} never reached its stop boundary");
    }

    fn maximum_step(max_speed: f32) -> f32 {
        max_speed * DT
    }

    #[test]
    fn perpendicular_redirect_at_five_units_is_capped_at_the_brake_target() {
        let result = misaligned_brake(400.0, 90.0, 5.0);
        assert!(speed(result.final_velocity) <= 61.1882 + 1e-2,
            "the redirected speed {} must not carry the pre-turn 380 u/s", speed(result.final_velocity));
        assert!((result.speeds[0] - 61.1882).abs() < 1e-2,
            "the first redirect tick is the brake target 61.19, not 380: {:?}", result.speeds);
        assert!(result.speeds[0] <= stopping_speed_limit(5.0, 400.0, A, DT) + 1e-3);
    }

    #[test]
    fn misaligned_heading_brake_arrives_exactly_on_the_boundary_tick() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 10.0, 30.0, 45.0, 60.0, 90.0] {
                for distance in [full_braking_distance(max_speed), max_speed * DT * 0.25, 1.0] {
                    let result = misaligned_brake(max_speed, heading, distance.max(1e-3));
                    assert!(result.closing >= result.remaining,
                        "the arrival tick closes the remaining distance at {max_speed}/{heading}");
                    assert!(result.ticks <= max_speed as usize + 4,
                        "the misaligned brake at {max_speed}/{heading} took {} ticks", result.ticks);
                    assert!(result.speeds.iter().all(|value| value.is_finite()));
                    assert!(result.cap_excess <= 1e-3,
                        "a {heading} degree heading at {max_speed} exceeded the brake target by {}",
                        result.cap_excess);
                    assert!(result.final_velocity.x.hypot(result.final_velocity.y) > 0.0,
                        "the arrival tick carries the approach speed at {max_speed}/{heading}");
                }
            }
        }
    }


    #[test]
    fn engine_and_sim_agree_on_a_misaligned_brake() {
        for max_speed in SPEEDS {
            for heading in [0.0f32, 30.0, 90.0] {
                let distance = full_braking_distance(max_speed);
                let angle = heading.to_radians();
                let mut engine_velocity = Vec2 { x: max_speed * angle.sin(), y: max_speed * angle.cos() };
                let mut sim_velocity = sim::movement::Vec2 { x: engine_velocity.x, y: engine_velocity.y };
                let mut engine_position = Vec2 { x: 0.0, y: 0.0 };
                let mut sim_position = sim::movement::Vec2 { x: 0.0, y: 0.0 };
                let mut engine_remaining = distance;
                let mut sim_remaining = distance;
                let mut engine_arrival = None;
                let mut sim_arrival = None;
                for tick in 0..10_000 {
                    engine_velocity = steer(engine_velocity, Vec2 { x: 0.0, y: max_speed },
                        Some(engine_remaining), max_speed, A, DT);
                    sim_velocity = sim::movement::steer(sim_velocity, sim::movement::Vec2 { x: 0.0, y: max_speed },
                        Some(sim_remaining), max_speed, A, DT);
                    assert!((engine_velocity.x - sim_velocity.x).abs() < 1e-3,
                        "sim and engine disagree on x at {max_speed}/{heading}: {} vs {}", engine_velocity.x, sim_velocity.x);
                    assert!((engine_velocity.y - sim_velocity.y).abs() < 1e-3,
                        "sim and engine disagree on y at {max_speed}/{heading}: {} vs {}", engine_velocity.y, sim_velocity.y);
                    engine_position.x += engine_velocity.x * DT;
                    engine_position.y += engine_velocity.y * DT;
                    sim_position.x += sim_velocity.x * DT;
                    sim_position.y += sim_velocity.y * DT;
                    assert!((engine_position.x - sim_position.x).abs() < 1e-3
                        && (engine_position.y - sim_position.y).abs() < 1e-3,
                        "sim and engine disagree on position at {max_speed}/{heading}: {:?} vs {:?}",
                        engine_position, sim_position);
                    let engine_closing = closing_step(engine_velocity, Vec2 { x: 0.0, y: 1.0 }, DT);
                    let sim_closing = sim::movement::closing_step(sim_velocity, sim::movement::Vec2 { x: 0.0, y: 1.0 }, DT);
                    assert!((engine_closing - sim_closing).abs() < 1e-6);
                    if engine_arrival.is_none() && engine_closing >= engine_remaining {
                        engine_arrival = Some(tick);
                    }
                    if sim_arrival.is_none() && sim_closing >= sim_remaining {
                        sim_arrival = Some(tick);
                    }
                    if engine_arrival.is_some() || sim_arrival.is_some() {
                        assert_eq!(engine_arrival, sim_arrival,
                            "sim and engine arrive on different ticks at {max_speed}/{heading}");
                        break;
                    }
                    engine_remaining -= engine_closing;
                    sim_remaining -= sim_closing;
                }
                assert!(engine_arrival.is_some(), "the misaligned brake at {max_speed}/{heading} never arrived");
            }
        }
    }

    #[test]
    fn commanded_acceleration_is_not_damped_by_the_physics_ordering() {
        let dt = DT;
        for max_speed in [400.0f32, 800.0] {
            let mut velocity = Vec2 { x: 0.0, y: 0.0 };
            let ticks = (max_speed / (A * dt)) as usize;
            let mut published = Vec::new();
            for _ in 0..ticks {
                velocity = steer(velocity, Vec2 { x: max_speed, y: 0.0 }, None, max_speed, A, dt);
                published.push(speed(velocity));
            }
            for (index, value) in published.iter().enumerate().take(ticks - 1) {
                assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
                    "tick {} at {max_speed} must build speed at exactly the authored acceleration: {published:?}", index + 1);
            }
            assert!((published[ticks - 1] - max_speed).abs() < 1e-4,
                "the authored maximum {max_speed} is reached on tick {ticks}: {published:?}");
        }
    }
}
