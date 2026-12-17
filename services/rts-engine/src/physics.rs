use crate::config::GameConfig;
use crate::content::ContentPack;
use crate::engine::state::GameState;
use crate::pb::Vec2;
use rand::Rng;

#[inline]
fn v_add(a: &Vec2, b: &Vec2) -> Vec2 {
    Vec2 {
        x: a.x + b.x,
        y: a.y + b.y,
    }
}
#[inline]
fn v_scale(a: &Vec2, s: f32) -> Vec2 {
    Vec2 {
        x: a.x * s,
        y: a.y * s,
    }
}
#[inline]
fn v_exp_damp(v: &Vec2, friction: f32, dt: f32) -> Vec2 {
    v_scale(v, (-friction * dt).exp())
}

pub fn apply_random_forces(
    cfg: &GameConfig,
    content: Option<&ContentPack>,
    state: &mut GameState,
    rng: &mut rand::rngs::StdRng,
    dt: f32,
) {
    for e in &mut state.entities {
        if e.projectile.is_some() { continue; }
        let vel = e.vel.get_or_insert(Vec2 { x: 0.0, y: 0.0 });
        let fx = rng.gen_range(cfg.force_min..=cfg.force_max);
        let fy = rng.gen_range(cfg.force_min..=cfg.force_max);
        let mass = content
            .and_then(|c| c.get(&e.entity_type_id))
            .map(|def| def.mass)
            .unwrap_or(cfg.default_mass);
        let a = Vec2 {
            x: fx / mass,
            y: fy / mass,
        };
        *vel = v_add(vel, &v_scale(&a, dt));
    }
}

pub fn integrate(cfg: &GameConfig, state: &mut GameState, dt: f32) {
    damp_entities(cfg.friction, &mut state.entities, dt);
    advance_entities(&mut state.entities, dt);
}

pub(crate) fn damp_entities(friction: f32, entities: &mut [crate::pb::Entity], dt: f32) {
    for e in entities {
        if e.projectile.is_some() { continue; }
        let vel = e.vel.get_or_insert(Vec2 { x: 0.0, y: 0.0 });
        *e.vel.as_mut().unwrap() = v_exp_damp(vel, friction, dt);
    }
}

pub(crate) fn advance_entities(entities: &mut [crate::pb::Entity], dt: f32) {
    for e in entities {
        if e.projectile.is_some() { continue; }
        let pos = e.pos.get_or_insert(Vec2 { x: 0.0, y: 0.0 });
        let vel = e.vel.get_or_insert(Vec2 { x: 0.0, y: 0.0 });
        *pos = v_add(pos, &v_scale(vel, dt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement;

    fn commanded_hull() -> GameState {
        GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            technologies: Default::default(),
            entities: vec![crate::pb::Entity {
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: None,
                id: 1,
                entity_type_id: "worker".into(),
                pos: Some(Vec2 { x: 0.0, y: 0.0 }),
                vel: Some(Vec2 { x: 0.0, y: 0.0 }),
                force: None,
                owner_player_id: "me".into(),
                health: 100.0,
            }],
        }
    }

    #[test]
    fn damping_runs_before_the_controller() {
        let dt = 1.0 / 20.0;
        for friction in [0.3f32, 100.0] {
            let mut state = commanded_hull();
            let mut advanced = 0.0f32;
            for _ in 0..60 {
                damp_entities(friction, &mut state.entities, dt);
                let entity = &mut state.entities[0];
                entity.vel = Some(movement::steer(entity.vel.unwrap(), Vec2 { x: 90.0, y: 0.0 }, None, 90.0, 400.0, dt));
                let commanded = entity.vel.unwrap();
                advance_entities(&mut state.entities, dt);
                let published = state.entities[0].vel.unwrap();
                assert_eq!(published, commanded, "the controller output is the published velocity at friction {friction}");
                advanced += published.x * dt;
                assert!((advanced - state.entities[0].pos.unwrap().x).abs() < 1e-3,
                    "integration advances by exactly the controller velocity at friction {friction}");
            }
            if friction < 1.0 {
                assert_eq!(state.entities[0].vel.unwrap(), Vec2 { x: 90.0, y: 0.0 },
                    "damping must not leave a commanded hull below its maximum speed");
            }
        }
    }

    #[test]
    fn damping_still_applies_to_uncommanded_velocity() {
        let mut state = commanded_hull();
        state.entities[0].vel = Some(Vec2 { x: 100.0, y: 0.0 });
        damp_entities(0.3, &mut state.entities, 1.0);
        let damped = state.entities[0].vel.unwrap().x;
        assert!((damped - 100.0 * (-0.3f32).exp()).abs() < 1e-4, "uncommanded velocity keeps its damping: {damped}");
        advance_entities(&mut state.entities, 1.0);
        assert_eq!(state.entities[0].vel.unwrap().x, damped, "integration must not damp a second time");
        assert!((state.entities[0].pos.unwrap().x - damped).abs() < 1e-4, "integration advances by the stored velocity");
    }
}
