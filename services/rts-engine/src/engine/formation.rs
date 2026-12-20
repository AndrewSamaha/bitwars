use super::navigation::steer_route;
use crate::combat::ClampedMove;
use crate::movement::{self, Approach, MotionLimits};
use crate::pb;

#[derive(Clone, Copy, Debug)]
pub(super) enum FormationCommand {
    Assemble,
    Travel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FormationProgress {
    Assembling,
    Ready,
    Traveling,
    Crossed,
    Arrived,
    Unavailable,
}

pub(super) struct FormationLayout {
    pub anchor: pb::Vec2,
    pub slots: Vec<pb::ConvoySlot>,
}

pub(super) fn formation_layout(
    entities: &[pb::Entity],
    member_ids: &[u64],
    hull_radius_for: impl Fn(&pb::Entity) -> f32,
) -> Option<FormationLayout> {
    if member_ids.is_empty() {
        return None;
    }
    let mut ids = member_ids.to_vec();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    let count = ids.len() as f64;
    let mut center = (0.0_f64, 0.0_f64);
    let mut radius = 0.0_f32;
    for id in &ids {
        let entity = entities.iter().find(|entity| entity.id == *id)?;
        let position = entity.pos?;
        let hull_radius = hull_radius_for(entity);
        if !finite(position) || !hull_radius.is_finite() || hull_radius < 0.0 {
            return None;
        }
        center.0 += position.x as f64 / count;
        center.1 += position.y as f64 / count;
        radius = radius.max(hull_radius);
    }
    let spacing = radius * 2.0 + 1.0;
    if !spacing.is_finite() {
        return None;
    }
    let slots = formation_slots(ids, spacing);
    if slots.iter().any(|slot| !slot.offset.is_some_and(finite)) {
        return None;
    }
    Some(FormationLayout {
        anchor: pb::Vec2 {
            x: center.0 as f32,
            y: center.1 as f32,
        },
        slots,
    })
}

pub(super) fn valid_slot_membership(slots: &[pb::ConvoySlot]) -> bool {
    !slots.is_empty()
        && slots.len() <= 256
        && slots
            .iter()
            .map(|slot| slot.entity_id)
            .collect::<std::collections::HashSet<_>>()
            .len()
            == slots.len()
}

pub(super) fn live_mobile_member(
    entity: &pb::Entity,
    owner: &str,
    types: &std::collections::HashMap<String, crate::content::EntityTypeDef>,
) -> bool {
    entity.owner_player_id == owner
        && entity.health > 0.0
        && entity.pos.is_some_and(finite)
        && types
            .get(&entity.entity_type_id)
            .is_some_and(|def| def.speed.is_finite() && def.speed > 0.0)
}

pub(super) fn retain_live_slots(
    slots: &mut Vec<pb::ConvoySlot>,
    entities: &[pb::Entity],
    owner: &str,
    types: &std::collections::HashMap<String, crate::content::EntityTypeDef>,
) {
    slots.retain(|slot| {
        slot.offset.is_some_and(finite)
            && entities.iter().any(|entity| {
                entity.id == slot.entity_id && live_mobile_member(entity, owner, types)
            })
    });
}

pub(super) fn formation_slots(mut ids: Vec<u64>, spacing: f32) -> Vec<pb::ConvoySlot> {
    if ids.is_empty() {
        return Vec::new();
    }
    ids.sort_unstable();
    let columns = (ids.len() as f32).sqrt().ceil() as usize;
    let raw: Vec<_> = (0..ids.len())
        .map(|i| ((i % columns) as f32, (i / columns) as f32))
        .collect();
    let mean_x = raw.iter().map(|point| point.0).sum::<f32>() / ids.len() as f32;
    let mean_y = raw.iter().map(|point| point.1).sum::<f32>() / ids.len() as f32;
    ids.into_iter()
        .zip(raw)
        .map(|(entity_id, (x, y))| pb::ConvoySlot {
            entity_id,
            offset: Some(pb::Vec2 {
                x: (x - mean_x) * spacing,
                y: (y - mean_y) * spacing,
            }),
        })
        .collect()
}

pub(super) struct FormationMover<'a> {
    pub anchor: &'a mut pb::Vec2,
    pub anchor_speed: &'a mut f32,
    pub route: &'a mut pb::NavigationRoute,
    pub slots: &'a [pb::ConvoySlot],
}

impl FormationMover<'_> {
    #[cfg(test)]
    pub fn step(
        &mut self,
        entities: &mut [pb::Entity],
        command: FormationCommand,
        limits_for: impl Fn(&pb::Entity) -> MotionLimits,
        dt: f32,
    ) -> FormationProgress {
        self.step_with_sweep(entities, command, limits_for, dt, |_, _| {})
    }

    pub fn step_with_sweep(
        &mut self,
        entities: &mut [pb::Entity],
        command: FormationCommand,
        limits_for: impl Fn(&pb::Entity) -> MotionLimits,
        dt: f32,
        mut on_clamp: impl FnMut(u64, ClampedMove),
    ) -> FormationProgress {
        if self.slots.is_empty() || !finite(*self.anchor) || !dt.is_finite() || dt <= 0.0 {
            return FormationProgress::Unavailable;
        }
        let mut anchor_limits = MotionLimits { speed: f32::INFINITY, acceleration: f32::INFINITY };
        let mut heading = pb::Vec2::default();
        let mut closest_to_slot = f32::INFINITY;
        for slot in self.slots {
            let Some(offset) = slot.offset.filter(|point| finite(*point)) else {
                return FormationProgress::Unavailable;
            };
            let Some(entity) = entities.iter().find(|entity| entity.id == slot.entity_id) else {
                return FormationProgress::Unavailable;
            };
            let Some(position) = entity.pos.filter(|point| finite(*point)) else {
                return FormationProgress::Unavailable;
            };
            let limits = limits_for(entity);
            if entity.health <= 0.0 || !limits.speed.is_finite() || limits.speed < 0.0 {
                return FormationProgress::Unavailable;
            }
            anchor_limits.speed = anchor_limits.speed.min(limits.speed);
            anchor_limits.acceleration = anchor_limits.acceleration.min(limits.acceleration);
            if *self.anchor_speed > 0.0 {
                if let Some(velocity) = entity.vel.filter(|v| *v != pb::Vec2::default()) {
                    let error = movement::displacement(position, translated(*self.anchor, offset));
                    let error_sq = error.x * error.x + error.y * error.y;
                    if error_sq < closest_to_slot {
                        heading = velocity;
                        closest_to_slot = error_sq;
                    }
                }
            }
        }

        let mut progress = FormationProgress::Ready;
        let mut keep_moving = false;
        let mut travel_dt = dt;
        if matches!(command, FormationCommand::Travel) {
            let Some(destination) = self.route.destination().filter(|point| finite(*point)) else {
                return FormationProgress::Unavailable;
            };
            if heading == pb::Vec2::default() {
                heading = movement::displacement(*self.anchor, destination);
            }
            let previous = movement::scale(movement::heading(heading), *self.anchor_speed);
            let motion = steer_route(Some(self.route), destination, *self.anchor, previous, 0.0, anchor_limits, dt);
            if let Some((stop, _)) = motion.arrival {
                *self.anchor = stop;
                *self.anchor_speed = 0.0;
                progress = FormationProgress::Arrived;
            } else {
                travel_dt *= motion.travel_fraction;
                *self.anchor = movement::destination(*self.anchor, motion.velocity, travel_dt);
                *self.anchor_speed = motion.velocity.x.hypot(motion.velocity.y);
                keep_moving = true;
                progress = if motion.crossed { FormationProgress::Crossed } else { FormationProgress::Traveling };
            }
        } else {
            *self.anchor_speed = 0.0;
        }

        if travel_dt == 0.0 { return progress; }
        let mut at_slots = true;
        for slot in self.slots {
            let entity = entities.iter_mut().find(|entity| entity.id == slot.entity_id).unwrap();
            let target = translated(*self.anchor, slot.offset.unwrap());
            let limits = limits_for(entity);
            let slot_step = follow_slot(entity, target, keep_moving, limits, dt, travel_dt);
            at_slots &= slot_step.is_some_and(|(arrived, _)| arrived);
            if let Some((_, Some(motion))) = slot_step { on_clamp(entity.id, motion); }
        }
        match (progress, at_slots) {
            (FormationProgress::Ready, false) => FormationProgress::Assembling,
            (FormationProgress::Arrived, false) => FormationProgress::Traveling,
            _ => progress,
        }
    }
}

pub(super) fn follow_slot(
    entity: &mut pb::Entity,
    target: pb::Vec2,
    moving_slot: bool,
    limits: MotionLimits,
    dt: f32,
    travel_dt: f32,
) -> Option<(bool, Option<ClampedMove>)> {
    let from = entity.pos?;
    let approach = Approach::new(from, target, 0.0);
    let current = entity.vel.unwrap_or_default();
    let command = if moving_slot {
        movement::scale(approach.direction, limits.speed.min(approach.remaining / travel_dt))
    } else {
        movement::scale(approach.direction, limits.speed)
    };
    let velocity = limits.steer(current, command, (!moving_slot).then_some(approach.remaining), dt);
    let arrival = approach.arrival_fraction(velocity, travel_dt);
    entity.vel = Some(velocity);
    let active_dt = if let Some(fraction) = arrival {
        travel_dt * fraction
    } else {
        let gap = movement::displacement(from, target);
        let projection = gap.x * velocity.x + gap.y * velocity.y;
        let speed_sq = velocity.x * velocity.x + velocity.y * velocity.y;
        if speed_sq > 0.0 { (projection / speed_sq).clamp(0.0, travel_dt) } else { travel_dt }
    };
    crate::physics::advance_entity(entity, active_dt);
    if arrival.is_some() && !moving_slot { super::hold_position(entity); }
    let stop = entity.pos.unwrap();
    let motion = (active_dt < dt && from != stop).then(|| ClampedMove {
        start: from, stop, fraction: f64::from(active_dt / dt),
    });
    Some((arrival.is_some(), motion))
}

pub(super) fn sync_member_targets(
    actions: &mut std::collections::HashMap<u64, super::intent::ActiveIntent>,
    slots: &[pb::ConvoySlot],
    destination: pb::Vec2,
) {
    for slot in slots {
        if let (Some(active), Some(offset)) = (actions.get_mut(&slot.entity_id), slot.offset) {
            if let Some(pb::action_state::Exec::Move(mov)) = active.action.exec.as_mut() {
                if let Some(motion) = &mut mov.target {
                    motion.target = Some(translated(destination, offset));
                }
            }
        }
    }
}

fn finite(point: pb::Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}
pub(super) fn translated(anchor: pb::Vec2, offset: pb::Vec2) -> pb::Vec2 {
    pb::Vec2 {
        x: anchor.x + offset.x,
        y: anchor.y + offset.y,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32) -> pb::Vec2 {
        pb::Vec2 { x, y: 0.0 }
    }
    fn members() -> Vec<pb::Entity> {
        vec![
            pb::Entity {
                id: 1,
                pos: Some(point(-1.0)),
                health: 10.0,
                ..Default::default()
            },
            pb::Entity {
                id: 2,
                pos: Some(point(1.0)),
                health: 10.0,
                ..Default::default()
            },
        ]
    }
    fn limits_for(entity: &pb::Entity) -> MotionLimits {
        MotionLimits { speed: if entity.id == 1 { 2.0 } else { 8.0 }, acceleration: 400.0 }
    }

    #[test]
    fn off_axis_slot_stops_at_closest_point_and_preserves_velocity_for_the_sweep() {
        let mut entity = pb::Entity { pos: Some(point(0.0)), vel: Some(point(90.0)), ..Default::default() };
        let target = pb::Vec2 { x: 1.5, y: 0.1 };
        let limits = MotionLimits::fallback(90.0);
        let (arrived, motion) = follow_slot(&mut entity, target, true, limits, 0.05, 0.05).unwrap();
        assert!(!arrived);
        let motion = motion.unwrap();
        let v = entity.vel.unwrap();
        assert!((v.x - 90.0).hypot(v.y) <= 20.001);
        assert!(motion.fraction > 0.0 && motion.fraction < 1.0);
        assert_eq!(entity.pos, Some(motion.stop));
        let error = movement::displacement(motion.stop, target);
        assert!(error.x.hypot(error.y) < 0.1);
        assert!((error.x * v.x + error.y * v.y).abs() < 0.001);
        for _ in 0..20 {
            if follow_slot(&mut entity, target, false, limits, 0.05, 0.05).unwrap().0 { return; }
        }
        panic!("guard failed to settle");
    }

    #[test]
    fn layout_uses_centroid_largest_hull_and_stable_member_order() {
        let mut entities = members();
        entities[0].pos = Some(point(-30.0));
        entities[1].pos = Some(point(10.0));
        let radius = |entity: &pb::Entity| if entity.id == 1 { 10.0 } else { 50.0 };
        let a = formation_layout(&entities, &[2, 1], radius).unwrap();
        let b = formation_layout(&entities, &[1, 2], radius).unwrap();
        assert_eq!(a.anchor, point(-10.0));
        assert_eq!(a.anchor, b.anchor);
        assert_eq!(a.slots, b.slots);
        assert_eq!(a.slots[0].entity_id, 1);
        assert_eq!(
            a.slots[1].offset.unwrap().x - a.slots[0].offset.unwrap().x,
            101.0
        );
    }

    #[test]
    fn regrouping_reuses_offsets_and_waits_for_the_slowest_returning_member() {
        let mut anchor = point(0.0);
        let mut anchor_speed = 0.0;
        let mut route = pb::NavigationRoute::move_to(point(10.0));
        let slots = formation_slots(vec![1, 2], 2.0);
        let original_slots = slots.clone();
        let mut entities = members();
        entities[0].pos = Some(point(-7.0));
        entities[0].vel = Some(point(100.0));
        entities[1].pos = Some(point(9.0));
        let mut mover = FormationMover {
            anchor: &mut anchor,
            anchor_speed: &mut anchor_speed,
            route: &mut route,
            slots: &slots,
        };
        assert_eq!(
            mover.step(&mut entities, FormationCommand::Assemble, limits_for, 1.0),
            FormationProgress::Assembling
        );
        assert_eq!(entities[1].pos, Some(point(1.0)));
        assert_eq!(entities[1].vel, Some(point(0.0)));
        assert_eq!(
            mover.step(&mut entities, FormationCommand::Assemble, limits_for, 1.0),
            FormationProgress::Assembling
        );
        assert_eq!(
            mover.step(&mut entities, FormationCommand::Assemble, limits_for, 1.0),
            FormationProgress::Ready
        );
        assert_eq!(*mover.anchor, point(0.0));
        assert_eq!(slots, original_slots);
        assert_eq!(
            mover.step(
                &mut entities,
                FormationCommand::Travel,
                limits_for,
                1.0
            ),
            FormationProgress::Traveling
        );
        assert_eq!(*mover.anchor, point(2.0));
        assert_eq!(entities[0].pos, Some(point(1.0)));
        assert_eq!(entities[1].pos, Some(point(3.0)));
        assert_eq!(entities[0].vel, entities[1].vel);
    }

    #[test]
    fn arrivals_can_advance_a_ping_pong_route_without_releasing_members() {
        let mut route = pb::NavigationRoute {
            waypoints: vec![point(0.0), point(10.0), point(20.0)],
            next_waypoint_index: 1,
            direction: 1,
            traversal: pb::RouteTraversal::PingPong as i32,
        };
        let mut anchor = point(0.0);
        let mut anchor_speed = 0.0;
        let slots = formation_slots(vec![1, 2], 2.0);
        let mut entities = members();
        let mut reached = Vec::new();
        for _ in 0..5 {
            let distance = (route.destination().unwrap().x - anchor.x).abs();
            let progress = FormationMover {
                anchor: &mut anchor,
                anchor_speed: &mut anchor_speed,
                route: &mut route,
                slots: &slots,
            }
            .step(
                &mut entities,
                FormationCommand::Travel,
                limits_for,
                distance / 2.0,
            );
            assert_eq!(progress, FormationProgress::Crossed);
            reached.push(anchor.x);
            assert_eq!(entities.len(), 2);
            assert_eq!(entities[0].pos.unwrap().x, anchor.x - 1.0);
            assert_eq!(entities[1].pos.unwrap().x, anchor.x + 1.0);
            assert_eq!(entities[0].vel.unwrap().x.abs(), 2.0);
            assert_eq!(anchor_speed, 2.0);
        }
        assert_eq!(reached, vec![10.0, 20.0, 10.0, 0.0, 10.0]);
    }

    #[test]
    fn one_member_uses_zero_offset_and_its_own_speed() {
        let mut entities = vec![members().remove(0)];
        let mut layout = formation_layout(&entities, &[1], |_| 50.0).unwrap();
        assert_eq!(layout.slots[0].offset, Some(point(0.0)));
        let mut route = pb::NavigationRoute::move_to(point(10.0));
        let mut anchor_speed = 0.0;
        let mut mover = FormationMover {
            anchor: &mut layout.anchor,
            anchor_speed: &mut anchor_speed,
            route: &mut route,
            slots: &layout.slots,
        };
        assert_eq!(
            mover.step(&mut entities, FormationCommand::Assemble, limits_for, 1.0),
            FormationProgress::Ready
        );
        assert_eq!(
            mover.step(
                &mut entities,
                FormationCommand::Travel,
                limits_for,
                1.0
            ),
            FormationProgress::Traveling
        );
        assert_eq!(entities[0].pos, Some(point(1.0)));
    }

    #[test]
    fn missing_members_and_invalid_steps_cannot_partially_move_the_formation() {
        let mut anchor = point(0.0);
        let mut anchor_speed = 0.0;
        let mut route = pb::NavigationRoute::move_to(point(10.0));
        let slots = formation_slots(vec![1, 2, 3], 2.0);
        let mut entities = members();
        let before = entities.clone();
        let mut mover = FormationMover {
            anchor: &mut anchor,
            anchor_speed: &mut anchor_speed,
            route: &mut route,
            slots: &slots,
        };
        assert_eq!(
            mover.step(&mut entities, FormationCommand::Assemble, limits_for, 1.0),
            FormationProgress::Unavailable
        );
        assert_eq!(entities, before);
        assert_eq!(*mover.anchor, point(0.0));
        let slots = formation_slots(vec![1, 2], 2.0);
        let mut mover = FormationMover {
            anchor: &mut anchor,
            anchor_speed: &mut anchor_speed,
            route: &mut route,
            slots: &slots,
        };
        for dt in [-1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                mover.step(
                    &mut entities,
                    FormationCommand::Travel,
                    limits_for,
                    dt
                ),
                FormationProgress::Unavailable
            );
        }
        assert_eq!(entities, before);
        assert_eq!(*mover.anchor, point(0.0));
        assert!(formation_layout(&entities, &[], |_| 50.0).is_none());
        assert!(formation_layout(&entities, &[1, 1], |_| 50.0).is_none());
    }
    #[test]
    fn checkpoint_membership_filters_without_relayout_or_resurrection() {
        let mut entities = members();
        for entity in &mut entities { entity.owner_player_id = "me".into(); entity.entity_type_id = "mobile".into(); }
        let def: crate::content::EntityTypeDef = serde_json::from_value(serde_json::json!({
            "fog_memory":"forget_when_hidden","speed":2.0,"stop_radius":1.0,"mass":1.0,"health":10.0,"max_capacity":{}
        })).unwrap();
        let types = std::collections::HashMap::from([("mobile".into(),def)]);
        let mut slots = formation_slots(vec![1,2],2.0); let survivor=slots[1].clone();
        assert!(valid_slot_membership(&slots));
        let mut duplicate=slots.clone();duplicate.push(slots[0].clone());assert!(!valid_slot_membership(&duplicate));
        entities[0].health=0.0;
        retain_live_slots(&mut slots,&entities,"me",&types);
        assert_eq!(slots,vec![survivor]);
        retain_live_slots(&mut slots,&entities,"enemy",&types);assert!(slots.is_empty());
    }

}

