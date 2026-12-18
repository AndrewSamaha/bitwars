use std::collections::HashMap;

use crate::movement::{closing_step, steer, Vec2};
use crate::state::{SerializableVec2, WorldState};
use crate::{MotionTarget, SimEntityTypeDef};

pub fn tick_movement(
    state: &mut WorldState,
    targets: &mut HashMap<u64, MotionTarget>,
    default_speed: f32,
    dt: f32,
    entity_types: &HashMap<String, SimEntityTypeDef>,
    default_acceleration: f32,
) -> Vec<u64> {
    let mut finished = Vec::new();

    for entity in &mut state.entities {
        let Some(target) = targets.get(&entity.id) else {
            continue;
        };

        let pos = match &mut entity.pos {
            Some(p) => p,
            None => continue,
        };
        let vel = entity.vel.get_or_insert(SerializableVec2 { x: 0.0, y: 0.0 });

        let resolved = entity_types.get(&entity.entity_type_id);
        let speed = resolved.map(|def| def.speed).unwrap_or(default_speed);
        let acceleration = resolved.map(|def| def.acceleration).unwrap_or(default_acceleration);

        let dx = target.x - pos.x;
        let dy = target.y - pos.y;
        let dist_sq = dx * dx + dy * dy;
        let stop_r = target.stop_radius;
        let sr_sq = stop_r * stop_r;

        if dist_sq <= sr_sq {
            vel.x = 0.0;
            vel.y = 0.0;
            finished.push(entity.id);
            continue;
        }

        let dist = dist_sq.sqrt();
        let dir_x = dx / dist;
        let dir_y = dy / dist;
        let effective_dist = dist - stop_r;

        let steered = steer(
            Vec2 { x: vel.x, y: vel.y },
            Vec2 { x: dir_x * speed, y: dir_y * speed },
            Some(effective_dist),
            speed,
            acceleration,
            dt,
        );
        vel.x = steered.x;
        vel.y = steered.y;

        let closing = closing_step(Vec2 { x: vel.x, y: vel.y }, Vec2 { x: dir_x, y: dir_y }, dt);
        if closing >= effective_dist {
            pos.x = target.x - dir_x * stop_r;
            pos.y = target.y - dir_y * stop_r;
            vel.x = 0.0;
            vel.y = 0.0;
            finished.push(entity.id);
        } else {
            pos.x += vel.x * dt;
            pos.y += vel.y * dt;
        }
    }

    for id in &finished {
        targets.remove(id);
    }

    finished
}

