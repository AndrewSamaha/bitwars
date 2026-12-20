use super::{intent::IntentManager, Engine};
use crate::movement::{self, Approach, MotionLimits};
use crate::pb;
use anyhow::Result;

pub const MAX_ROUTE_WAYPOINTS: usize = 256;

#[derive(Debug, PartialEq)]
pub enum RouteEditError {
    Busy,
    InvalidTarget,
    Limit,
}

pub fn validate_move_destinations(
    via: &[pb::Vec2],
    target: Option<pb::Vec2>,
) -> Result<pb::Vec2, RouteEditError> {
    let target = target.ok_or(RouteEditError::InvalidTarget)?;
    if via.len() >= MAX_ROUTE_WAYPOINTS {
        return Err(RouteEditError::Limit);
    }
    if !target.x.is_finite()
        || !target.y.is_finite()
        || via.iter().any(|point| !point.x.is_finite() || !point.y.is_finite())
    {
        return Err(RouteEditError::InvalidTarget);
    }
    Ok(target)
}

impl pb::NavigationRoute {
    pub fn move_to(target: pb::Vec2) -> Self {
        Self {
            waypoints: vec![target],
            next_waypoint_index: 0,
            direction: 1,
            traversal: pb::RouteTraversal::FinishAtEnd as i32,
        }
    }

    pub fn move_via(via: &[pb::Vec2], target: pb::Vec2) -> Result<Self, RouteEditError> {
        validate_move_destinations(via, Some(target))?;
        let mut waypoints = Vec::with_capacity(via.len() + 1);
        waypoints.extend_from_slice(via);
        waypoints.push(target);
        Ok(Self {
            waypoints,
            next_waypoint_index: 0,
            direction: 1,
            traversal: pb::RouteTraversal::FinishAtEnd as i32,
        })
    }

    pub fn from_origin(origin: pb::Vec2, target: pb::Vec2, traversal: pb::RouteTraversal) -> Result<Self, RouteEditError> {
        let mut route = Self::move_via(&[origin], target)?;
        route.next_waypoint_index = 1;
        route.traversal = traversal as i32;
        Ok(route)
    }

    pub fn destination(&self) -> Option<pb::Vec2> {
        self.waypoints
            .get(self.next_waypoint_index as usize)
            .copied()
    }

    pub fn valid(&self) -> bool {
        !self.waypoints.is_empty()
            && self.waypoints.len() <= MAX_ROUTE_WAYPOINTS
            && self.destination().is_some()
            && self
                .waypoints
                .iter()
                .all(|point| point.x.is_finite() && point.y.is_finite())
            && (self.direction == 1 || self.direction == -1)
            && matches!(
                pb::RouteTraversal::try_from(self.traversal),
                Ok(pb::RouteTraversal::FinishAtEnd | pb::RouteTraversal::PingPong)
            )
    }

    pub fn advance(&mut self) -> bool {
        if !self.valid() { return false; }
        self.advance_leg()
    }

    fn next_leg(&self) -> Option<(u32, i32)> {
        let last = self.waypoints.len().checked_sub(1)? as u32;
        let index = self.next_waypoint_index;
        match pb::RouteTraversal::try_from(self.traversal).ok()? {
            pb::RouteTraversal::PingPong if last == 0 => Some((0, 1)),
            pb::RouteTraversal::PingPong => {
                let direction = if index == last { -1 } else if index == 0 { 1 } else { self.direction };
                Some((index.checked_add_signed(direction)?, direction))
            }
            pb::RouteTraversal::FinishAtEnd if index < last => Some((index + 1, self.direction)),
            _ => None,
        }
    }

    fn advance_leg(&mut self) -> bool {
        let Some((index, direction)) = self.next_leg() else { return false; };
        self.next_waypoint_index = index;
        self.direction = direction;
        true
    }

    pub fn check_edit(&self, via: &[pb::Vec2], target: pb::Vec2, clear_future: bool) -> Result<usize, RouteEditError> {
        validate_move_destinations(via, Some(target))?;
        if !self.valid() {
            return Err(RouteEditError::InvalidTarget);
        }
        let patrol_clear = clear_future && self.traversal == pb::RouteTraversal::PingPong as i32;
        let retained = if patrol_clear {
            if self.next_waypoint_index == 0 { 1 } else { 2 }
        } else if clear_future {
            self.next_waypoint_index as usize + 1
        } else {
            self.waypoints.len()
        };
        if via.len() + 1 > MAX_ROUTE_WAYPOINTS - retained {
            return Err(RouteEditError::Limit);
        }
        Ok(retained)
    }

    pub fn edit(&mut self, via: &[pb::Vec2], target: pb::Vec2, clear_future: bool) -> Result<(), RouteEditError> {
        let retained = self.check_edit(via, target, clear_future)?;
        let patrol_clear = clear_future && self.traversal == pb::RouteTraversal::PingPong as i32;
        if patrol_clear && self.next_waypoint_index != 0 {
            self.waypoints[1] = self.destination().unwrap();
            self.next_waypoint_index = 1;
        }
        self.waypoints.truncate(retained);
        self.waypoints.extend_from_slice(via);
        self.waypoints.push(target);
        Ok(())
    }
}

pub(super) struct RouteMotion {
    pub velocity: pb::Vec2,
    pub arrival: Option<(pb::Vec2, f32)>,
    pub crossed: bool,
    pub travel_fraction: f32,
}

pub(super) fn steer_route(
    route: Option<&mut pb::NavigationRoute>,
    target: pb::Vec2,
    position: pb::Vec2,
    velocity: pb::Vec2,
    stop_radius: f32,
    limits: MotionLimits,
    dt: f32,
) -> RouteMotion {
    let approach = Approach::new(position, target, stop_radius);
    let Some((route, next_index, next_direction, next)) = route.and_then(|route| {
        let (index, direction) = route.next_leg()?;
        let next = route.waypoints.get(index as usize).copied()?;
        Some((route, index, direction, next))
    }) else {
        let velocity = approach.steer(velocity, limits, true, dt);
        let arrival = approach.arrival_fraction(velocity, dt).map(|fraction| {
            (if fraction == 0.0 { position } else { approach.boundary() }, fraction)
        });
        return RouteMotion { velocity, arrival, crossed: false, travel_fraction: 1.0 };
    };

    let inside = approach.remaining <= 0.0;
    let following = inside.then(|| Approach::new(position, next, stop_radius));
    let steering = following.unwrap_or(approach);
    let heading = if inside && steering.direction == pb::Vec2::default() {
        movement::heading(velocity)
    } else {
        steering.direction
    };
    let final_leg = route.traversal == pb::RouteTraversal::FinishAtEnd as i32
        && next_index as usize + 1 == route.waypoints.len();
    let mut carried = limits.steer(velocity, movement::scale(heading, limits.speed),
        (inside && final_leg).then_some(steering.remaining), dt);
    if inside && carried == pb::Vec2::default() {
        carried = velocity;
    }
    let Some(crossing) = approach.arrival_fraction(carried, dt) else {
        return RouteMotion { velocity: carried, arrival: None, crossed: false, travel_fraction: 1.0 };
    };
    route.next_waypoint_index = next_index;
    route.direction = next_direction;

    let following = following.unwrap_or_else(|| Approach::new(position, next, stop_radius));
    if final_leg && !inside && following.arrival_fraction(carried, dt).is_some() {
        let braking = following.steer(velocity, limits, true, dt);
        if approach.arrival_fraction(braking, dt).is_some() {
            carried = braking;
        }
    }
    let crossing = approach.arrival_fraction(carried, dt).unwrap_or(crossing);
    let at_crossing = movement::destination(position, carried, dt * crossing);
    let continuation = Approach::new(at_crossing, next, stop_radius);
    let forward = continuation.direction.x * carried.x + continuation.direction.y * carried.y;
    let end = continuation.arrival_fraction(carried, dt * (1.0 - crossing))
        .map(|fraction| crossing + fraction * (1.0 - crossing));
    if final_leg {
        if end.is_some() && (target == next || (!inside && continuation.remaining > 0.0)) {
            return RouteMotion { velocity: carried, arrival: None, crossed: true, travel_fraction: crossing };
        }
        if let Some(fraction) = end {
            let stop = movement::destination(position, carried, dt * fraction);
            return RouteMotion { velocity: carried, arrival: Some((stop, fraction)), crossed: true, travel_fraction: fraction };
        }
    }
    let travel_fraction = if !inside && forward <= 0.0 { crossing } else { end.unwrap_or(1.0) };
    RouteMotion { velocity: carried, arrival: None, crossed: true, travel_fraction }
}

impl IntentManager {
    pub fn edit_move_route(
        &mut self,
        entity_id: u64,
        target: pb::Vec2,
        via: &[pb::Vec2],
        policy: pb::IntentPolicy,
    ) -> Option<Result<(), RouteEditError>> {
        let active = self.current_action.get(&entity_id)?;
        if !matches!(active.action.exec, Some(pb::action_state::Exec::Move(_))) {
            return Some(Err(RouteEditError::Busy));
        }
        let Some(route) = self.move_routes.get_mut(&entity_id) else {
            return Some(Err(RouteEditError::Busy));
        };
        let result = route.edit(via, target, policy == pb::IntentPolicy::ClearThenAppend);
        if result.is_ok() {
            self.changed_move_routes.insert(entity_id);
        }
        Some(result)
    }

    pub fn move_orders_for_snapshot(&self) -> Vec<pb::MoveOrderState> {
        let mut orders: Vec<_> = self
            .move_routes
            .iter()
            .filter_map(|(entity_id, route)| {
                let active = self.current_action.get(entity_id)?;
                Some(pb::MoveOrderState {
                    entity_id: *entity_id,
                    intent_id: active.metadata.intent_id.clone(),
                    client_cmd_id: active.metadata.client_cmd_id.clone(),
                    player_id: active.metadata.player_id.clone(),
                    started_tick: active.metadata.server_tick,
                    route: Some(route.clone()),
                    last_client_cmd_id: self
                        .move_route_last_cmd
                        .get(entity_id)
                        .cloned()
                        .unwrap_or_else(|| active.metadata.client_cmd_id.clone()),
                })
            })
            .collect();
        orders.sort_by_key(|order| order.entity_id);
        orders
    }

    fn restore_move_order(
        &mut self,
        mut order: pb::MoveOrderState,
        entity_type_id: &str,
    ) -> (super::intent::IntentMetadata, pb::Vec2) {
        let route = order.route.take().unwrap();
        let destination = route.destination().unwrap();
        let metadata = super::intent::IntentMetadata {
            entity_id: order.entity_id,
            intent_id: order.intent_id,
            client_cmd_id: order.client_cmd_id,
            player_id: order.player_id,
            server_tick: order.started_tick,
            protocol_version: super::ENGINE_PROTOCOL_MAJOR,
            policy: pb::IntentPolicy::ReplaceActive,
        };
        self.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: order.entity_id,
                    target: Some(destination),
                    ..Default::default()
                })),
            },
            metadata.clone(),
            entity_type_id,
        );
        self.move_route_last_cmd.insert(
            order.entity_id,
            if order.last_client_cmd_id.is_empty() {
                metadata.client_cmd_id.clone()
            } else {
                order.last_client_cmd_id
            },
        );
        self.move_routes.insert(order.entity_id, route);
        (metadata, destination)
    }
}

impl IntentManager {
    pub fn append_move_order_changes(&self, delta: &mut pb::Delta) {
        let current = self.move_orders_for_snapshot();
        delta.move_order_updates = current
            .iter()
            .filter(|order| self.published_move_orders.get(&order.entity_id) != Some(order))
            .cloned()
            .collect();
        let present: std::collections::HashMap<_, _> = current
            .iter()
            .map(|order| (order.entity_id, order))
            .collect();
        delta.move_order_removals = self
            .published_move_orders
            .values()
            .filter(|order| {
                present.get(&order.entity_id).is_none_or(|next| {
                    next.client_cmd_id != order.client_cmd_id || next.player_id != order.player_id
                })
            })
            .map(|order| pb::MoveOrderRemoval {
                entity_id: order.entity_id,
                player_id: order.player_id.clone(),
                client_cmd_id: order.client_cmd_id.clone(),
            })
            .collect();
        delta
            .move_order_removals
            .sort_by_key(|order| order.entity_id);
    }

    pub fn acknowledge_move_order_changes(&mut self, delta: &pb::Delta) {
        for removal in &delta.move_order_removals {
            self.published_move_orders.remove(&removal.entity_id);
        }
        for order in &delta.move_order_updates {
            self.published_move_orders
                .insert(order.entity_id, order.clone());
        }
    }
}

impl Engine {
    pub(super) async fn persist_changed_move_routes(&mut self) -> Result<()> {
        let mut changed: Vec<_> = self.intents.changed_move_routes.iter().copied().collect();
        changed.sort_unstable();
        for id in changed {
            if let Some(route) = self.intents.move_routes.get(&id) {
                self.redis
                    .persist_move_route(
                        id,
                        route,
                        self.intents.move_route_last_cmd.get(&id).map(Vec::as_slice),
                    )
                    .await?;
            }
            self.intents.changed_move_routes.remove(&id);
        }
        Ok(())
    }

    pub(super) async fn restore_move_orders(
        &mut self,
        orders: Vec<pb::MoveOrderState>,
    ) -> Result<()> {
        for order in orders {
            let Some(route) = order.route.as_ref().filter(|route| {
                route.valid()
                    && route.traversal == pb::RouteTraversal::FinishAtEnd as i32
                    && route.direction == 1
            }) else {
                self.redis.clear_active_intent(order.entity_id).await?;
                continue;
            };
            let Some(entity) = self.state.entities.iter().find(|entity| {
                entity.id == order.entity_id
                    && entity.owner_player_id == order.player_id
                    && entity.health > 0.0
            }) else {
                self.redis.clear_active_intent(order.entity_id).await?;
                continue;
            };
            if order.intent_id.len() != 16 || order.client_cmd_id.len() != 16 {
                self.redis.clear_active_intent(order.entity_id).await?;
                continue;
            }
            let entity_id = order.entity_id;
            let (metadata, destination) = self.intents.restore_move_order(order, &entity.entity_type_id);
            self.redis
                .persist_active_intent(
                    entity_id,
                    &metadata,
                    "move",
                    Some(crate::io::redis::IntentPoint {
                        x: destination.x,
                        y: destination.y,
                    }),
                    None,
                    None,
                    None,
                )
                .await?;
        }
        self.persist_changed_move_routes().await
    }
}

#[cfg(test)]
mod tests {
    use super::super::{intent::IntentMetadata, state::GameState};
    use super::*;
    use std::collections::HashMap;

    fn point(x: f32) -> pb::Vec2 {
        pb::Vec2 { x, y: 0.0 }
    }

    fn fixture() -> (IntentManager, GameState) {
        let mut manager = IntentManager::new(HashMap::new(), 0.0, 10.0);
        manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1,
                    target: Some(point(10.0)),
                    ..Default::default()
                })),
            },
            IntentMetadata {
                entity_id: 1,
                intent_id: vec![1; 16],
                client_cmd_id: vec![2; 16],
                player_id: "me".into(),
                server_tick: 5,
                protocol_version: super::super::ENGINE_PROTOCOL_MAJOR,
                policy: pb::IntentPolicy::ReplaceActive,
            },
            "",
        );
        (
            manager,
            GameState { discovered_entities: Default::default(), generation: Default::default(),
                tick: 5,
                entities: vec![pb::Entity {
                    id: 1,
                    health: 10.0,
                    owner_player_id: "me".into(),
                    pos: Some(point(0.0)),
                    ..Default::default()
                }],
                technologies: HashMap::new(),
            },
        )
    }

    #[test]
    fn route_changes_retry_until_publication_is_acknowledged() {
        let (mut manager, _) = fixture();
        let mut first = pb::Delta::default();
        manager.append_move_order_changes(&mut first);
        assert_eq!(first.move_order_updates.len(), 1);
        assert!(super::super::should_publish_delta(&first));
        let mut retry = pb::Delta::default();
        manager.append_move_order_changes(&mut retry);
        assert_eq!(retry, first);
        manager.acknowledge_move_order_changes(&first);
        let mut unchanged = pb::Delta::default();
        manager.append_move_order_changes(&mut unchanged);
        assert!(!super::super::should_publish_delta(&unchanged));
        manager.finish(1);
        let mut removed = pb::Delta::default();
        manager.append_move_order_changes(&mut removed);
        assert_eq!(removed.move_order_removals.len(), 1);
        assert_eq!(removed.move_order_removals[0].player_id, "me");
        assert!(super::super::should_publish_delta(&removed));
        manager.acknowledge_move_order_changes(&removed);
        let mut done = pb::Delta::default();
        manager.append_move_order_changes(&mut done);
        assert!(!super::super::should_publish_delta(&done));
    }

    #[test]
    fn replacement_publishes_old_owner_removal_and_new_root() {
        let (mut manager, _) = fixture();
        let mut first = pb::Delta::default();
        manager.append_move_order_changes(&mut first);
        manager.acknowledge_move_order_changes(&first);
        let mut metadata = manager.active_intents()[&1].metadata.clone();
        metadata.player_id = "new-owner".into();
        metadata.client_cmd_id = vec![9; 16];
        manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1,
                    target: Some(point(20.0)),
                    ..Default::default()
                })),
            },
            metadata,
            "",
        );
        let mut replaced = pb::Delta::default();
        manager.append_move_order_changes(&mut replaced);
        assert_eq!(replaced.move_order_removals[0].player_id, "me");
        assert_eq!(replaced.move_order_updates[0].player_id, "new-owner");
        assert_eq!(
            replaced.move_order_updates[0].last_client_cmd_id,
            vec![9; 16]
        );
    }

    #[test]
    fn finite_route_finishes_after_the_last_destination() {
        let mut route = pb::NavigationRoute::move_to(point(1.0));
        route.edit(&[], point(2.0), false).unwrap();
        assert!(route.advance());
        assert_eq!(route.destination(), Some(point(2.0)));
        assert!(!route.advance());
    }

    #[test]
    fn ping_pong_reverses_without_duplicate_endpoints() {
        let mut route = pb::NavigationRoute {
            waypoints: vec![point(0.0), point(1.0), point(2.0)],
            traversal: pb::RouteTraversal::PingPong as i32,
            direction: 1,
            next_waypoint_index: 0,
        };
        let mut visited = Vec::new();
        for _ in 0..9 {
            visited.push(route.destination().unwrap().x);
            assert!(route.advance());
        }
        assert_eq!(visited, vec![0.0, 1.0, 2.0, 1.0, 0.0, 1.0, 2.0, 1.0, 0.0]);
    }

    #[test]
    fn invalid_and_over_limit_edits_leave_the_route_unchanged() {
        let mut route = pb::NavigationRoute::move_to(point(1.0));
        let before = route.clone();
        assert_eq!(
            route.edit(&[], point(f32::NAN), true),
            Err(RouteEditError::InvalidTarget)
        );
        assert_eq!(route, before);
        route.waypoints = vec![point(1.0); MAX_ROUTE_WAYPOINTS];
        let full = route.clone();
        assert_eq!(route.edit(&[], point(2.0), false), Err(RouteEditError::Limit));
        assert_eq!(route, full);
        route.edit(&[], point(3.0), true).unwrap();
        assert_eq!(route.waypoints, vec![point(1.0), point(3.0)]);
    }

    #[test]
    fn intermediate_waypoint_carries_velocity_on_its_crossing_tick() {
        let (mut manager, mut state) = fixture();
        manager.edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append).unwrap().unwrap();
        for _ in 0..20 {
            let finished = manager.follow_targets(&mut state, 10.0, 0.05);
            assert!(finished.is_empty());
            if manager.move_routes[&1].next_waypoint_index == 1 {
                assert_eq!(state.entities[0].vel, Some(point(10.0)));
                assert!(manager.clamped_move_motions().is_empty());
                manager.advance_ordinary_entities(&mut state, 0.05);
                assert_eq!(state.entities[0].pos, Some(point(10.0)));
                return;
            }
            super::super::advance_entities(&mut state.entities, 0.05);
        }
        panic!("the intermediate waypoint was not crossed on tick 20");
    }

    #[test]
    fn shipped_move_trajectory_matches_sim_through_checkpoint_and_arrival() {
        use prost::Message;
        let pack = crate::content::ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let worker = pack.get("worker").unwrap();
        let (mut manager, mut state) = fixture();
        manager.entity_types = pack.entity_types.clone();
        state.entities[0].entity_type_id = "worker".into();
        let target = point(40.0 + worker.stop_radius);
        let metadata = manager.active_intents()[&1].metadata.clone();
        manager.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
            entity_id: 1, target: Some(target), ..Default::default()
        })) }, metadata, "worker");
        let snapshot = pb::Snapshot { entities: state.entities.clone(), ..Default::default() };
        let mut model = sim::codec::from_snapshot_proto(&snapshot.encode_to_vec()).unwrap();
        let types = HashMap::from([("worker".to_owned(), sim::SimEntityTypeDef {
            speed: worker.speed, acceleration: worker.acceleration, stop_radius: worker.stop_radius,
        })]);
        let mut model_targets = HashMap::from([(1, sim::MotionTarget {
            x: target.x, y: target.y, stop_radius: worker.stop_radius,
        })]);
        let mut restored: Option<(IntentManager, GameState)> = None;
        let mut arrived = None;
        for tick in 1..=30 {
            let expected = sim::systems::tick_movement(&mut model, &mut model_targets, 0.0, 0.05, &types, 0.0);
            let finished = manager.follow_targets(&mut state, 0.0, 0.05);
            manager.advance_ordinary_entities(&mut state, 0.05);
            assert_eq!(finished.iter().map(|(id, _)| *id).collect::<Vec<_>>(), expected, "tick {tick}");
            let pos = model.entities[0].pos.unwrap();
            let vel = model.entities[0].vel.unwrap();
            assert_eq!(state.entities[0].pos, Some(pb::Vec2 { x: pos.x, y: pos.y }), "tick {tick}");
            assert_eq!(state.entities[0].vel, Some(pb::Vec2 { x: vel.x, y: vel.y }), "tick {tick}");
            assert!(pos.x <= 40.0);
            if tick <= 5 { assert_eq!(vel.x, (20.0 * tick as f32).min(90.0)); }
            if let Some((recovered, restored_state)) = restored.as_mut() {
                let after_restore = recovered.follow_targets(restored_state, 0.0, 0.05);
                recovered.advance_ordinary_entities(restored_state, 0.05);
                assert_eq!(after_restore, finished);
                assert_eq!(restored_state.entities, state.entities);
                assert_eq!(recovered.move_orders_for_snapshot(), manager.move_orders_for_snapshot());
            }
            if tick == 3 {
                let checkpoint = pb::Snapshot { entities: state.entities.clone(),
                    move_orders: manager.move_orders_for_snapshot(), ..Default::default() };
                let mut checkpoint = pb::Snapshot::decode(checkpoint.encode_to_vec().as_slice()).unwrap();
                let mut manager = IntentManager::new(pack.entity_types.clone(), 0.0, 0.0);
                manager.restore_move_order(checkpoint.move_orders.remove(0), "worker");
                let mut state = state.clone();
                state.entities = checkpoint.entities;
                restored = Some((manager, state));
            }
            if !finished.is_empty() {
                assert!(arrived.replace(tick).is_none());
                assert_eq!(pos.x, 40.0);
                assert_eq!(vel.x, 0.0);
            }
        }
        assert_eq!(arrived, Some(14));
    }

    #[test]
    fn short_legs_bound_travel_without_cutting_speed_or_finishing_early() {
        let (mut manager, mut state) = fixture();
        let metadata = manager.active_intents()[&1].metadata.clone();
        manager.default_speed = 90.0;
        manager.try_activate(pb::Intent {
            kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                entity_id: 1, via: vec![point(1.0), point(2.0), point(2.0)],
                target: Some(point(3.0)), ..Default::default()
            })),
        }, metadata.clone(), "");
        state.entities[0].vel = Some(point(40.0));
        for (cursor, x, speed) in [(1, 2.0, 60.0), (2, 2.0, 80.0)] {
            assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
            assert_eq!(manager.move_routes[&1].next_waypoint_index, cursor);
            let sweep = manager.clamped_move_motions()[&1];
            assert_eq!(sweep.stop, point(x));
            let mut delta = pb::Delta::default();
            manager.append_move_order_changes(&mut delta);
            assert_eq!(delta.move_order_updates[0].route.as_ref().unwrap().next_waypoint_index, cursor);
            manager.advance_ordinary_entities(&mut state, 0.05);
            assert_eq!(state.entities[0].pos.unwrap().x, x);
            assert_eq!(state.entities[0].vel, Some(point(speed)));
        }
        let finished = manager.follow_targets(&mut state, 90.0, 0.05);
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].1.intent_id, metadata.intent_id);
        assert_eq!(state.entities[0].pos, Some(point(3.0)));
        assert_eq!(state.entities[0].vel, Some(point(0.0)));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
    }

    #[test]
    fn enters_the_floor_before_the_last_step_and_finishes_only_on_arrival() {
        let (mut manager, mut state) = fixture();
        manager.default_speed = 90.0;
        state.entities[0].pos = Some(point(9.875));
        state.entities[0].vel = Some(point(22.0));
        let root = manager.active_intents()[&1].metadata.clone();
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(state.entities[0].vel, Some(point(2.0)));
        assert_eq!(state.entities[0].pos, Some(point(9.975)));
        assert_eq!(manager.follow_targets(&mut state, 90.0, 0.05), [(1, root)]);
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(state.entities[0].pos, Some(point(10.0)));
        assert_eq!(state.entities[0].vel, Some(point(0.0)));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
    }

    #[test]
    fn checkpoint_after_turn_keeps_cursor_velocity_and_exact_finish() {
        use prost::Message;
        let (mut manager, mut state) = fixture();
        manager.default_speed = 90.0;
        let root = manager.active_intents()[&1].metadata.clone();
        manager.edit_move_route(1, pb::Vec2 { x: 10.0, y: 30.0 }, &[], pb::IntentPolicy::Append)
            .unwrap().unwrap();
        state.entities[0].pos = Some(point(9.0));
        state.entities[0].vel = Some(point(40.0));
        for _ in 0..2 {
            assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
            manager.advance_ordinary_entities(&mut state, 0.05);
        }
        let snapshot = pb::Snapshot { entities: state.entities.clone(),
            move_orders: manager.move_orders_for_snapshot(), ..Default::default() };
        let mut decoded = pb::Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        let mut recovered = IntentManager::new(HashMap::new(), 0.0, 90.0);
        recovered.restore_move_order(decoded.move_orders.remove(0), "");
        let mut restored = state.clone();
        restored.entities = decoded.entities;
        assert_eq!(recovered.move_routes[&1].next_waypoint_index, 1);
        assert!(restored.entities[0].vel.unwrap().y > 0.0);
        let mut events = Vec::new();
        for _ in 0..80 {
            assert_eq!(recovered.move_orders_for_snapshot(), manager.move_orders_for_snapshot());
            let finished = manager.follow_targets(&mut state, 90.0, 0.05);
            assert_eq!(recovered.follow_targets(&mut restored, 90.0, 0.05), finished);
            events.extend(finished);
            manager.advance_ordinary_entities(&mut state, 0.05);
            recovered.advance_ordinary_entities(&mut restored, 0.05);
            assert_eq!(restored.entities, state.entities);
        }
        assert_eq!(events, [(1, root)]);
        assert_eq!(state.entities[0].pos, Some(pb::Vec2 { x: 10.0, y: 30.0 }));
    }

    #[test]
    fn exact_reversal_carries_velocity_and_overlapping_final_stops_on_entry() {
        for (x, speed, destination) in [(10.5, 20.0, -100.0), (8.5, 90.0, 9.5)] {
            let mut route = pb::NavigationRoute::move_to(point(10.0));
            route.edit(&[], point(destination), false).unwrap();
            let motion = steer_route(Some(&mut route), point(10.0), point(x), point(speed),
                1.0, MotionLimits::fallback(90.0), 0.05);
            assert_eq!(route.next_waypoint_index, 1);
            if destination < 0.0 {
                assert_eq!(motion.velocity, point(20.0));
                assert_eq!(motion.arrival, None);
            } else {
                assert_eq!(motion.arrival.unwrap().0, point(9.0));
            }
        }
    }

    #[test]
    fn redirected_move_matches_sim_when_forward_progress_misses_the_circle() {
        use prost::Message;
        let (mut manager, mut state) = fixture();
        manager.default_speed = 90.0;
        let metadata = manager.active_intents()[&1].metadata.clone();
        manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        manager.try_activate(pb::Intent { kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
            entity_id: 1, target: Some(point(1.15)), ..Default::default()
        })) }, metadata, "");
        state.entities[0].vel = Some(pb::Vec2 { x: 50.0, y: 75.0 });
        let snapshot = pb::Snapshot { entities: state.entities.clone(), ..Default::default() };
        let mut model = sim::codec::from_snapshot_proto(&snapshot.encode_to_vec()).unwrap();
        let mut targets = HashMap::from([(1, sim::MotionTarget { x: 1.15, y: 0.0, stop_radius: 0.75 })]);
        for tick in 1..=50 {
            let expected = sim::systems::tick_movement(&mut model, &mut targets, 90.0, 0.05, &HashMap::new(), 400.0);
            let finished = manager.follow_targets(&mut state, 90.0, 0.05);
            manager.advance_ordinary_entities(&mut state, 0.05);
            assert_eq!(finished.iter().map(|entry| entry.0).collect::<Vec<_>>(), expected);
            let pos = model.entities[0].pos.unwrap();
            let vel = model.entities[0].vel.unwrap();
            assert_eq!(state.entities[0].pos, Some(pb::Vec2 { x: pos.x, y: pos.y }));
            assert_eq!(state.entities[0].vel, Some(pb::Vec2 { x: vel.x, y: vel.y }));
            if !finished.is_empty() { assert!(tick > 1); return; }
        }
        panic!("redirect did not converge");
    }

    #[test]
    fn a_corner_carries_entry_velocity_and_turns_on_the_next_tick() {
        let (mut manager, mut state) = fixture();
        manager.default_speed = 90.0;
        manager.edit_move_route(1, pb::Vec2 { x: 10.0, y: 30.0 }, &[], pb::IntentPolicy::Append)
            .unwrap().unwrap();
        state.entities[0].pos = Some(point(9.0));
        state.entities[0].vel = Some(point(40.0));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
        assert_eq!(state.entities[0].pos, Some(point(10.0)));
        assert_eq!(state.entities[0].vel, Some(point(60.0)));
        assert!(manager.follow_targets(&mut state, 90.0, 0.05).is_empty());
        let next = state.entities[0].vel.unwrap();
        assert!(next.x > 40.0 && next.y > 0.0);
        assert!((next.x - 60.0).hypot(next.y) <= 20.0001);
    }

    #[test]
    fn server_advances_legs_without_finishing_or_replacing_root_order() {
        let (mut manager, mut state) = fixture();
        let root = manager.active_intents()[&1].metadata.intent_id.clone();
        assert_eq!(
            manager.edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append),
            Some(Ok(()))
        );
        assert!(manager.follow_targets(&mut state, 10.0, 1.0).is_empty());
        super::super::advance_entities(&mut state.entities, 1.0);
        assert_eq!(state.entities[0].pos, Some(point(10.0)));
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
        assert_eq!(manager.active_intents()[&1].metadata.intent_id, root);
        let finished = manager.follow_targets(&mut state, 10.0, 1.0);
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].1.intent_id, root);
        assert!(manager.move_routes.is_empty());
    }

    #[test]
    fn clear_future_keeps_the_current_leg_and_replaces_later_destinations() {
        let (mut manager, _) = fixture();
        manager
            .edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        manager
            .edit_move_route(1, point(30.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        manager
            .edit_move_route(1, point(40.0), &[], pb::IntentPolicy::ClearThenAppend)
            .unwrap()
            .unwrap();
        assert_eq!(
            manager.move_routes[&1].waypoints,
            vec![point(10.0), point(40.0)]
        );
        assert_eq!(manager.move_routes[&1].destination(), Some(point(10.0)));
    }

    #[test]
    fn replacement_and_death_remove_the_entire_route() {
        let (mut manager, _) = fixture();
        manager
            .edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        let metadata = manager.active_intents()[&1].metadata.clone();
        manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Collect(pb::CollectIntent {
                    entity_id: 1,
                    nearest_compatible: true,
                    ..Default::default()
                })),
            },
            metadata,
            "",
        );
        assert!(manager.move_routes.is_empty());
        assert_eq!(
            manager.edit_move_route(1, point(30.0), &[], pb::IntentPolicy::Append),
            Some(Err(RouteEditError::Busy))
        );
        let (mut manager, _) = fixture();
        manager.finish(1);
        assert!(manager.move_orders_for_snapshot().is_empty());
    }

    #[test]
    fn group_member_move_does_not_publish_or_accept_individual_route_edits() {
        let (mut manager, _) = fixture();
        let metadata = manager.active_intents()[&1].metadata.clone();
        let outcome = manager.try_activate_group_member(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1,
                    target: Some(point(30.0)),
                    ..Default::default()
                })),
            },
            metadata,
            "",
        );
        assert_eq!(outcome.canceled.len(), 1);
        assert!(manager.move_orders_for_snapshot().is_empty());
        assert_eq!(
            manager.edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append),
            Some(Err(RouteEditError::Busy))
        );
        assert_eq!(manager.active_intents()[&1].metadata.entity_id, 1);
    }

    #[test]
    fn duplicate_waypoints_advance_only_once_per_tick() {
        let (mut manager, mut state) = fixture();
        manager
            .edit_move_route(1, point(10.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        manager
            .edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        assert!(manager.follow_targets(&mut state, 10.0, 1.0).is_empty());
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
        assert!(manager.follow_targets(&mut state, 10.0, 1.0).is_empty());
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 2);
    }

    #[test]
    fn checkpoint_preserves_route_identity_and_cursor() {
        use prost::Message;
        let (mut manager, mut state) = fixture();
        manager
            .edit_move_route(1, point(20.0), &[], pb::IntentPolicy::Append)
            .unwrap()
            .unwrap();
        manager.follow_targets(&mut state, 10.0, 1.0);
        super::super::advance_entities(&mut state.entities, 1.0);
        let orders = manager.move_orders_for_snapshot();
        let snapshot = pb::Snapshot {
            entities: state.entities,
            move_orders: orders.clone(),
            ..Default::default()
        };
        let decoded = pb::Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.move_orders, orders);
        assert_eq!(
            decoded.move_orders[0]
                .route
                .as_ref()
                .unwrap()
                .next_waypoint_index,
            1
        );
        assert_eq!(decoded.move_orders[0].intent_id, vec![1; 16]);
        let mut restored = IntentManager::new(HashMap::new(), 0.0, 10.0);
        let mut restored_state = GameState {
            tick: 0, entities: decoded.entities, technologies: HashMap::new(),
            discovered_entities: Default::default(), generation: Default::default(),
        };
        let (metadata, destination) = restored.restore_move_order(decoded.move_orders.into_iter().next().unwrap(), "");
        assert_eq!(metadata.entity_id, 1);
        assert_eq!(destination, point(20.0));
        assert_eq!(restored.move_routes[&1].next_waypoint_index, 1);
        let finished = restored.follow_targets(&mut restored_state, 10.0, 1.0);
        assert_eq!(finished[0].1.entity_id, 1);
        assert_eq!(finished[0].1.intent_id, vec![1; 16]);
        assert!(restored.move_routes.is_empty());
    }

    #[test]
    fn multi_leg_move_starts_at_first_via_and_keeps_one_root_order() {
        let (mut manager, mut state) = fixture();
        let metadata = manager.active_intents()[&1].metadata.clone();
        let outcome = manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1,
                    via: vec![point(10.0), point(20.0)],
                    target: Some(point(30.0)),
                    ..Default::default()
                })),
            },
            metadata.clone(),
            "",
        );
        assert_eq!(outcome.canceled.len(), 1);
        assert_eq!(manager.move_routes[&1].waypoints, vec![point(10.0), point(20.0), point(30.0)]);
        let pb::action_state::Exec::Move(mov) = manager.active_intents()[&1].action.exec.as_ref().unwrap() else {
            panic!("expected Move action");
        };
        assert_eq!(manager.active_intents()[&1].metadata.entity_id, 1);
        assert_eq!(mov.target.as_ref().unwrap().target, Some(point(10.0)));
        for (index, next) in [(1, point(20.0)), (2, point(30.0))] {
            assert!(manager.follow_targets(&mut state, 10.0, 1.0).is_empty());
            assert_eq!(manager.move_routes[&1].next_waypoint_index, index);
            assert_eq!(manager.move_routes[&1].destination(), Some(next));
            assert_eq!(manager.active_intents()[&1].metadata.intent_id, metadata.intent_id);
            super::super::advance_entities(&mut state.entities, 1.0);
        }
        assert_eq!(manager.follow_targets(&mut state, 10.0, 1.0)[0].1.entity_id, 1);
        assert!(manager.move_routes.is_empty());
    }

    #[test]
    fn multi_leg_edits_keep_active_destination_and_root_identity() {
        let (mut manager, mut state) = fixture();
        let original = manager.move_orders_for_snapshot()[0].clone();
        assert_eq!(manager.edit_move_route(1, point(40.0), &[point(20.0), point(30.0)],
            pb::IntentPolicy::Append), Some(Ok(())));
        manager.follow_targets(&mut state, 10.0, 1.0);
        assert_eq!(manager.move_routes[&1].next_waypoint_index, 1);
        assert_eq!(manager.edit_move_route(1, point(70.0), &[point(50.0), point(60.0)],
            pb::IntentPolicy::ClearThenAppend), Some(Ok(())));
        let updated = &manager.move_orders_for_snapshot()[0];
        assert_eq!(updated.route.as_ref().unwrap().waypoints,
            vec![point(10.0), point(20.0), point(50.0), point(60.0), point(70.0)]);
        assert_eq!(updated.route.as_ref().unwrap().next_waypoint_index, 1);
        assert_eq!(updated.intent_id, original.intent_id);
        assert_eq!(updated.client_cmd_id, original.client_cmd_id);
        assert_eq!(manager.move_routes[&1].destination(), Some(point(20.0)));
    }

    #[test]
    fn malformed_or_oversized_multi_leg_routes_do_not_partially_replace_or_edit() {
        let (mut manager, _) = fixture();
        let original = manager.move_orders_for_snapshot()[0].clone();
        let metadata = manager.active_intents()[&1].metadata.clone();
        for via in [vec![point(2.0), point(f32::INFINITY)], vec![point(2.0); MAX_ROUTE_WAYPOINTS]] {
            let outcome = manager.try_activate(pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1, via: via.clone(), target: Some(point(3.0)), ..Default::default()
                })),
            }, metadata.clone(), "");
            assert!(outcome.started.is_none());
            assert!(outcome.canceled.is_empty());
            assert_eq!(manager.move_orders_for_snapshot()[0], original);
            assert_eq!(manager.edit_move_route(1, point(3.0), &via, pb::IntentPolicy::ClearThenAppend),
                Some(Err(if via.len() == MAX_ROUTE_WAYPOINTS { RouteEditError::Limit } else {
                    RouteEditError::InvalidTarget
                })));
            assert_eq!(manager.move_orders_for_snapshot()[0], original);
        }
        let max_via = vec![point(2.0); MAX_ROUTE_WAYPOINTS - 1];
        assert!(pb::NavigationRoute::move_via(&max_via, point(3.0)).is_ok());
        assert_eq!(manager.edit_move_route(1, point(3.0), &max_via,
            pb::IntentPolicy::ClearThenAppend), Some(Err(RouteEditError::Limit)));
        assert_eq!(manager.move_orders_for_snapshot()[0], original);
        assert_eq!(manager.edit_move_route(1, point(f32::INFINITY), &[],
            pb::IntentPolicy::Append), Some(Err(RouteEditError::InvalidTarget)));
        assert_eq!(manager.move_orders_for_snapshot()[0], original);
        assert_eq!(manager.edit_move_route(1, point(3.0), &[point(f32::NAN)],
            pb::IntentPolicy::Append), Some(Err(RouteEditError::InvalidTarget)));
        assert_eq!(manager.move_orders_for_snapshot()[0], original);
        let valid_via = vec![point(2.0); MAX_ROUTE_WAYPOINTS - 2];
        assert_eq!(manager.edit_move_route(1, point(3.0), &valid_via,
            pb::IntentPolicy::Append), Some(Ok(())));
        let full = manager.move_orders_for_snapshot()[0].clone();
        assert_eq!(manager.edit_move_route(1, point(4.0), &[point(3.0)],
            pb::IntentPolicy::Append), Some(Err(RouteEditError::Limit)));
        assert_eq!(manager.move_orders_for_snapshot()[0], full);
        assert_eq!(manager.edit_move_route(1, point(4.0), &[],
            pb::IntentPolicy::ClearThenAppend), Some(Ok(())));
        assert_eq!(manager.move_routes[&1].waypoints, vec![point(10.0), point(4.0)]);
    }    #[test]
    fn shared_clear_policies_preserve_the_active_leg_and_patrol_direction() {
        for (traversal, cursor, direction, expected, expected_cursor) in [
            (pb::RouteTraversal::FinishAtEnd, 2, 1, vec![point(0.0),point(1.0),point(2.0),point(9.0)], 2),
            (pb::RouteTraversal::PingPong, 2, -1, vec![point(0.0),point(2.0),point(9.0)], 1),
            (pb::RouteTraversal::PingPong, 0, -1, vec![point(0.0),point(9.0)], 0),
        ] {
            let mut route = pb::NavigationRoute {waypoints:vec![point(0.0),point(1.0),point(2.0),point(3.0)],
                next_waypoint_index:cursor,direction,traversal:traversal as i32};
            let destination = route.destination();
            route.edit(&[],point(9.0),true).unwrap();
            assert_eq!(route.waypoints,expected);assert_eq!(route.next_waypoint_index,expected_cursor);
            assert_eq!(route.direction,direction);assert_eq!(route.destination(),destination);
        }
    }
    #[test]
    fn retained_authoritative_origin_counts_toward_the_same_limit_for_both_traversals() {
        for traversal in [pb::RouteTraversal::FinishAtEnd,pb::RouteTraversal::PingPong] {
            let mut route=pb::NavigationRoute::from_origin(point(0.0),point(1.0),traversal).unwrap();
            for _ in 2..MAX_ROUTE_WAYPOINTS { route.edit(&[],point(2.0),false).unwrap(); }
            let full=route.clone();
            assert_eq!(route.edit(&[],point(3.0),false),Err(RouteEditError::Limit));
            assert_eq!(route,full);
        }
    }

}

