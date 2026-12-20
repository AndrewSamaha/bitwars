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
    integrate_commanded(cfg, state, |_| false, dt);
}

pub fn integrate_commanded(
    cfg: &GameConfig,
    state: &mut GameState,
    is_commanded: impl Fn(&crate::pb::Entity) -> bool,
    dt: f32,
) {
    damp_entities(cfg.friction, &mut state.entities, is_commanded, dt);
    advance_entities(&mut state.entities, dt);
}

pub(crate) fn damp_entities(
    friction: f32,
    entities: &mut [crate::pb::Entity],
    is_commanded: impl Fn(&crate::pb::Entity) -> bool,
    dt: f32,
) {
    for e in entities {
        if e.projectile.is_some() || is_commanded(e) { continue; }
        let vel = e.vel.get_or_insert(Vec2 { x: 0.0, y: 0.0 });
        *e.vel.as_mut().unwrap() = v_exp_damp(vel, friction, dt);
    }
}

pub(crate) fn prepare_velocities(
    friction: f32,
    entities: &mut [crate::pb::Entity],
    content: Option<&ContentPack>,
    is_commanded: impl Fn(&mut crate::pb::Entity) -> bool,
    dt: f32,
) {
    let damping = (-friction * dt).exp();
    for entity in entities {
        if entity.projectile.is_some() || is_commanded(entity) { continue; }
        if entity.vel.is_none_or(|velocity| velocity == Vec2::default()) { continue; }
        let definition = content.and_then(|pack| pack.get(&entity.entity_type_id));
        prepare_velocity(entity, definition, damping, dt);
    }
}

pub(crate) fn prepare_velocity(
    entity: &mut crate::pb::Entity, definition: Option<&crate::content::EntityTypeDef>, damping: f32, dt: f32,
) {
    let Some(velocity) = entity.vel.filter(|velocity| *velocity != Vec2::default()) else { return; };
    let def = definition.filter(|def| !entity.owner_player_id.is_empty() && entity.health > 0.0 && def.speed > 0.0);
    if let Some(def) = def {
        let combat_can_steer = entity.pos.is_some()
            && entity.supply.as_ref().is_none_or(|supply| supply.operational)
            && def.combat.as_ref().is_some_and(|profile| !profile.attacks.is_empty());
        if !combat_can_steer {
            crate::movement::MotionLimits::from(def).coast(entity, dt);
        }
    } else {
        entity.vel = Some(v_scale(&velocity, damping));
    }
}

pub(crate) fn advance_entities(entities: &mut [crate::pb::Entity], dt: f32) {
    advance_entities_with(entities, |_| Some(dt));
}

pub(crate) fn advance_entities_with(
    entities: &mut [crate::pb::Entity], tick_time: impl Fn(&crate::pb::Entity) -> Option<f32>,
) {
    for entity in entities {
        if entity.projectile.is_none() {
            if let Some(dt) = tick_time(entity) { advance_entity(entity, dt); }
        }
    }
}

pub(crate) fn advance_entity(entity: &mut crate::pb::Entity, dt: f32) {
    let pos = entity.pos.get_or_insert_default();
    let vel = entity.vel.get_or_insert_default();
    *pos = crate::movement::destination(*pos, *vel, dt);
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
                damp_entities(friction, &mut state.entities, |_| false, dt);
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

    fn commanded_ramp(max_speed: f32, friction: f32) -> Vec<f32> {
        let dt = 1.0 / 20.0;
        let mut state = commanded_hull();
        let mut published = Vec::new();
        for _ in 0..(max_speed / 20.0) as usize {
            damp_entities(friction, &mut state.entities, |_| true, dt);
            let entity = &mut state.entities[0];
            entity.vel = Some(movement::steer(entity.vel.unwrap(), Vec2 { x: max_speed, y: 0.0 }, None, max_speed, 400.0, dt));
            advance_entities(&mut state.entities, dt);
            published.push(state.entities[0].vel.unwrap().x);
        }
        published
    }

    #[test]
    fn default_friction_does_not_slow_the_authored_ramp() {
        for max_speed in [400.0f32, 800.0] {
            let published = commanded_ramp(max_speed, 0.3);
            let ticks = (max_speed / 20.0) as usize;
            assert_eq!(published.len(), ticks);
            for (index, value) in published.iter().enumerate().take(ticks - 1) {
                assert!((value - 20.0 * (index + 1) as f32).abs() < 1e-4,
                    "tick {} at {max_speed} must build speed at exactly the authored acceleration: {published:?}", index + 1);
            }
            assert!((published[ticks - 1] - max_speed).abs() < 1e-4,
                "the authored maximum {max_speed} must be reached on tick {ticks}: {published:?}");
        }
    }

    #[test]
    fn the_commanded_ramp_matches_the_sim_crate_tick_for_tick() {
        for max_speed in [400.0f32, 800.0] {
            let published = commanded_ramp(max_speed, 0.3);
            let dt = 1.0 / 20.0;
            let mut sim_velocity = sim::movement::Vec2 { x: 0.0, y: 0.0 };
            let mut sim = Vec::new();
            for _ in 0..published.len() {
                sim_velocity = sim::movement::steer(sim_velocity, sim::movement::Vec2 { x: max_speed, y: 0.0 },
                    None, max_speed, 400.0, dt);
                sim.push(sim_velocity.x);
            }
            for (engine_speed, sim_speed) in published.iter().zip(&sim) {
                assert!((engine_speed - sim_speed).abs() < 1e-4,
                    "the damped engine ramp diverges from the sim crate at {max_speed}: {engine_speed} vs {sim_speed}");
            }
            assert!((published[published.len() - 1] - sim[sim.len() - 1]).abs() < 1e-4);
        }
    }

    #[test]
    fn uncommanded_fragments_keep_their_damping_while_commanded_hulls_do_not() {
        let dt = 1.0 / 20.0;
        let mut state = commanded_hull();
        state.entities.push(crate::pb::Entity {
            id: 2,
            entity_type_id: "wreck".into(),
            pos: Some(Vec2 { x: 0.0, y: 0.0 }),
            vel: Some(Vec2 { x: 100.0, y: 0.0 }),
            ..state.entities[0].clone()
        });
        damp_entities(0.3, &mut state.entities, |entity| entity.id == 1, dt);
        assert_eq!(state.entities[0].vel.unwrap(), Vec2 { x: 0.0, y: 0.0 },
            "a commanded hull is not damped before its controller runs");
        let fragment = state.entities[1].vel.unwrap().x;
        assert!((fragment - 100.0 * (-0.3f32 * dt).exp()).abs() < 1e-4,
            "an uncommanded fragment keeps its damping: {fragment}");
    }

    #[test]
    fn damping_still_applies_to_uncommanded_velocity() {
        let mut state = commanded_hull();
        state.entities[0].vel = Some(Vec2 { x: 100.0, y: 0.0 });
        damp_entities(0.3, &mut state.entities, |_| false, 1.0);
        let damped = state.entities[0].vel.unwrap().x;
        assert!((damped - 100.0 * (-0.3f32).exp()).abs() < 1e-4, "uncommanded velocity keeps its damping: {damped}");
        advance_entities(&mut state.entities, 1.0);
        assert_eq!(state.entities[0].vel.unwrap().x, damped, "integration must not damp a second time");
        assert!((state.entities[0].pos.unwrap().x - damped).abs() < 1e-4, "integration advances by the stored velocity");
    }
}
