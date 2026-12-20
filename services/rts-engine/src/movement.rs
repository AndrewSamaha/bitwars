use crate::pb::Vec2;

pub use sim::movement::{brake_target, braking_distance, floor_speed, stopping_speed_limit, BrakeTarget};

fn vector(value: Vec2) -> sim::movement::Vec2 {
    sim::movement::Vec2 { x: value.x, y: value.y }
}

pub fn closing_step(velocity: Vec2, direction: Vec2, dt: f32) -> f32 {
    sim::movement::closing_step(vector(velocity), vector(direction), dt)
}

pub fn steer(velocity: Vec2, command: Vec2, distance: Option<f32>, max_speed: f32, acceleration: f32, dt: f32) -> Vec2 {
    let result = sim::movement::steer(vector(velocity), vector(command), distance, max_speed, acceleration, dt);
    Vec2 { x: result.x, y: result.y }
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
    if distance > 0.0 {
        divide(delta, distance)
    } else {
        Vec2::default()
    }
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
        sim::movement::arrival_fraction(vector(self.direction), self.remaining, self.radius, vector(velocity), dt)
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

    const DT: f32 = 0.05;
    const A: f32 = 400.0;
    const SPEEDS: [f32; 5] = [20.0, 90.0, 110.0, 400.0, 800.0];

    fn full_braking_distance(speed: f32) -> f32 {
        braking_distance(speed, A, floor_speed(speed))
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
                    engine_velocity =
                        steer(engine_velocity, Vec2 { x: 0.0, y: max_speed }, Some(engine_remaining), max_speed, A, DT);
                    sim_velocity = sim::movement::steer(
                        sim_velocity,
                        sim::movement::Vec2 { x: 0.0, y: max_speed },
                        Some(sim_remaining),
                        max_speed,
                        A,
                        DT,
                    );
                    assert!(
                        (engine_velocity.x - sim_velocity.x).abs() < 1e-3,
                        "sim and engine disagree on x at {max_speed}/{heading}: {} vs {}",
                        engine_velocity.x,
                        sim_velocity.x
                    );
                    assert!(
                        (engine_velocity.y - sim_velocity.y).abs() < 1e-3,
                        "sim and engine disagree on y at {max_speed}/{heading}: {} vs {}",
                        engine_velocity.y,
                        sim_velocity.y
                    );
                    engine_position.x += engine_velocity.x * DT;
                    engine_position.y += engine_velocity.y * DT;
                    sim_position.x += sim_velocity.x * DT;
                    sim_position.y += sim_velocity.y * DT;
                    assert!(
                        (engine_position.x - sim_position.x).abs() < 1e-3
                            && (engine_position.y - sim_position.y).abs() < 1e-3,
                        "sim and engine disagree on position at {max_speed}/{heading}: {:?} vs {:?}",
                        engine_position,
                        sim_position
                    );
                    let engine_closing = closing_step(engine_velocity, Vec2 { x: 0.0, y: 1.0 }, DT);
                    let sim_closing =
                        sim::movement::closing_step(sim_velocity, sim::movement::Vec2 { x: 0.0, y: 1.0 }, DT);
                    assert!((engine_closing - sim_closing).abs() < 1e-6);
                    if engine_arrival.is_none() && engine_closing >= engine_remaining {
                        engine_arrival = Some(tick);
                    }
                    if sim_arrival.is_none() && sim_closing >= sim_remaining {
                        sim_arrival = Some(tick);
                    }
                    if engine_arrival.is_some() || sim_arrival.is_some() {
                        assert_eq!(
                            engine_arrival, sim_arrival,
                            "sim and engine arrive on different ticks at {max_speed}/{heading}"
                        );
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
                published.push(velocity.x.hypot(velocity.y));
            }
            for (index, value) in published.iter().enumerate().take(ticks - 1) {
                assert!(
                    (value - 20.0 * (index + 1) as f32).abs() < 1e-4,
                    "tick {} at {max_speed} must build speed at exactly the authored acceleration: {published:?}",
                    index + 1
                );
            }
            assert!(
                (published[ticks - 1] - max_speed).abs() < 1e-4,
                "the authored maximum {max_speed} is reached on tick {ticks}: {published:?}"
            );
        }
    }
}
