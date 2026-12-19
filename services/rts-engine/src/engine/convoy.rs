#[cfg(test)]
use super::formation::formation_slots;
use super::formation::{formation_layout, FormationCommand, FormationMover, FormationProgress};
use super::{
    intent::{IntentManager, IntentMetadata},
    state::GameState,
    Engine,
};
use crate::movement::MotionLimits;
use crate::pb;
use anyhow::{bail, Result};
use std::collections::HashSet;

fn finite_route(route: &pb::NavigationRoute) -> bool {
    route.valid()
        && route.traversal == pb::RouteTraversal::FinishAtEnd as i32
        && route.direction == 1
}

fn normalize_convoy(mut order: pb::ConvoyOrderState) -> Option<pb::ConvoyOrderState> {
    if order.intent_id.len() != 16
        || order.client_cmd_id.len() != 16
        || !order.anchor_speed.is_finite() || order.anchor_speed < 0.0
        || (!order.last_client_cmd_id.is_empty() && order.last_client_cmd_id.len() != 16)
        || !super::formation::valid_slot_membership(&order.slots)
        || order.slots.iter().any(|slot| {
            !slot
                .offset
                .is_some_and(|p| p.x.is_finite() && p.y.is_finite())
        })
        || !order
            .anchor
            .is_some_and(|p| p.x.is_finite() && p.y.is_finite())
    {
        return None;
    }
    if order.route.is_none() {
        let target = order
            .destination
            .filter(|p| p.x.is_finite() && p.y.is_finite())?;
        order.route = Some(pb::NavigationRoute::move_to(target));
    }
    let route = order.route.as_ref().filter(|route| finite_route(route))?;
    order.destination = route.destination();
    if order.last_client_cmd_id.is_empty() {
        order.last_client_cmd_id = order.client_cmd_id.clone();
    }
    Some(order)
}

pub(super) fn recover_convoy(
    order: pb::ConvoyOrderState,
    entities: &[pb::Entity],
    types: &std::collections::HashMap<String, crate::content::EntityTypeDef>,
) -> Option<pb::ConvoyOrderState> {
    let mut order = normalize_convoy(order)?;
    super::formation::retain_live_slots(&mut order.slots, entities, &order.player_id, types);
    (!order.slots.is_empty()).then_some(order)
}

impl IntentManager {
    pub(super) fn convoy_persistence_changes(
        &mut self,
    ) -> (
        Vec<pb::ConvoyOrderState>,
        Vec<Vec<u8>>,
        Vec<(u64, IntentMetadata, pb::Vec2)>,
    ) {
        let updates: Vec<_> = self
            .convoys
            .iter()
            .filter(|order| self.dirty_convoys.contains(&order.client_cmd_id))
            .cloned()
            .collect();
        for order in &updates {
            if !self.convoy_persistence_roots.contains(&order.client_cmd_id) {
                self.convoy_persistence_roots.insert(order.client_cmd_id.clone());
            }
        }
        let removed: Vec<_> = self
            .convoy_persistence_roots
            .iter()
            .filter(|root| {
                !self
                    .convoys
                    .iter()
                    .any(|order| &order.client_cmd_id == *root)
            })
            .cloned()
            .collect();
        if updates.is_empty() && removed.is_empty() {
            return (updates, removed, Vec::new());
        }
        let mut members = Vec::new();
        for order in &updates {
            let previous = self.persisted_convoys.get(&order.client_cmd_id);
            let target = order
                .route
                .as_ref()
                .and_then(|route| route.destination())
                .unwrap();
            for slot in &order.slots {
                let unchanged = previous
                    .is_some_and(|old| old.destination == Some(target) && old.slots.contains(slot));
                if unchanged {
                    continue;
                }
                if let Some(active) = self
                    .current_action
                    .get(&slot.entity_id)
                    .filter(|active| active.metadata.client_cmd_id == order.client_cmd_id)
                {
                    members.push((
                        slot.entity_id,
                        active.metadata.clone(),
                        super::formation::translated(target, slot.offset.unwrap()),
                    ));
                }
            }
        }
        (updates, removed, members)
    }
    pub(super) fn acknowledge_convoy_persistence(
        &mut self,
        updates: Vec<pb::ConvoyOrderState>,
        removed: Vec<Vec<u8>>,
    ) {
        for order in updates {
            self.dirty_convoys.remove(&order.client_cmd_id);
            self.persisted_convoys
                .insert(order.client_cmd_id.clone(), order);
        }
        for root in removed {
            self.convoy_persistence_roots.remove(&root);
            self.persisted_convoys.remove(&root);
            self.dirty_convoys.remove(&root);
        }
    }

    pub(super) fn edit_convoy_route(
        &mut self,
        state: &GameState,
        command: &pb::ConvoyIntent,
        metadata: &IntentMetadata,
    ) -> Result<(), pb::LifecycleReason> {
        if metadata.policy != pb::IntentPolicy::Append {
            return Err(pb::LifecycleReason::EntityBusy);
        }
        let order = self
            .convoys
            .iter_mut()
            .find(|order| order.client_cmd_id == command.order_client_cmd_id)
            .ok_or(pb::LifecycleReason::StaleOrder)?;
        if order.player_id != metadata.player_id {
            return Err(pb::LifecycleReason::NotOwned);
        }
        let target = command
            .destination
            .ok_or(pb::LifecycleReason::InvalidTarget)?;
        let route = order
            .route
            .as_mut()
            .filter(|route| {
                route.traversal == pb::RouteTraversal::FinishAtEnd as i32 && route.direction == 1
            })
            .ok_or(pb::LifecycleReason::InvalidTarget)?;
        route
            .check_edit(&[], target, false)
            .map_err(|_| pb::LifecycleReason::InvalidTarget)?;
        let mut ids = command.entity_ids.clone();
        ids.sort_unstable();
        let mut members: Vec<_> = order.slots.iter().map(|slot| slot.entity_id).collect();
        members.sort_unstable();
        if ids.is_empty()
            || ids.len() > 256
            || ids.windows(2).any(|pair| pair[0] == pair[1])
            || ids != members
        {
            return Err(pb::LifecycleReason::InvalidTarget);
        }
        if ids.iter().any(|id| {
            !self.current_action.get(id).is_some_and(|active| {
                active.metadata.intent_id == order.intent_id
                    && active.metadata.client_cmd_id == order.client_cmd_id
                    && active.metadata.player_id == order.player_id
            }) || !state.entities.iter().any(|entity| {
                entity.id == *id
                    && entity.owner_player_id == metadata.player_id
                    && entity.health > 0.0
                    && entity
                        .pos
                        .is_some_and(|p| p.x.is_finite() && p.y.is_finite())
                    && self
                        .entity_types
                        .get(&entity.entity_type_id)
                        .is_some_and(|def| def.speed.is_finite() && def.speed > 0.0)
            })
        }) {
            return Err(pb::LifecycleReason::InvalidTarget);
        }
        route
            .edit(&[], target, false)
            .map_err(|_| pb::LifecycleReason::InvalidTarget)?;
        order.last_client_cmd_id = metadata.client_cmd_id.clone();
        self.dirty_convoys.insert(order.client_cmd_id.clone());
        self.unpublished_convoys.insert(order.client_cmd_id.clone());
        Ok(())
    }

    pub fn append_convoy_changes(&mut self, delta: &mut pb::Delta) {
        delta.convoy_order_updates = self
            .convoys
            .iter()
            .filter(|order| {
                self.unpublished_convoys.contains(&order.client_cmd_id)
                    || !self.published_convoys.contains_key(&order.client_cmd_id)
            })
            .cloned()
            .collect();
        for order in &delta.convoy_order_updates {
            if !self.convoy_publication_roots.contains_key(&order.client_cmd_id) {
                self.convoy_publication_roots
                    .insert(order.client_cmd_id.clone(), order.player_id.clone());
            }
        }
        delta.convoy_order_removals = self
            .convoy_publication_roots
            .iter()
            .filter(|(root, _)| {
                !self
                    .convoys
                    .iter()
                    .any(|order| &order.client_cmd_id == *root)
            })
            .map(|(root, owner)| pb::ConvoyOrderRemoval {
                client_cmd_id: root.clone(),
                player_id: owner.clone(),
            })
            .collect();
        delta
            .convoy_order_removals
            .sort_by(|a, b| a.client_cmd_id.cmp(&b.client_cmd_id));
    }
    pub fn acknowledge_convoy_changes(&mut self, delta: &pb::Delta) {
        for order in &delta.convoy_order_updates {
            self.published_convoys
                .insert(order.client_cmd_id.clone(), order.player_id.clone());
            self.unpublished_convoys.remove(&order.client_cmd_id);
        }
        for removal in &delta.convoy_order_removals {
            self.convoy_publication_roots.remove(&removal.client_cmd_id);
            self.published_convoys.remove(&removal.client_cmd_id);
            self.unpublished_convoys.remove(&removal.client_cmd_id);
        }
    }

    pub fn detach_convoy_member(&mut self, entity_id: u64) {
        for order in &mut self.convoys {
            let before = order.slots.len();
            order.slots.retain(|slot| slot.entity_id != entity_id);
            if before != order.slots.len() {
                self.dirty_convoys.insert(order.client_cmd_id.clone());
                self.unpublished_convoys.insert(order.client_cmd_id.clone());
            }
        }
        for order in self.convoys.iter().filter(|order| order.slots.is_empty()) {
            self.dirty_convoys.remove(&order.client_cmd_id);
            self.unpublished_convoys.remove(&order.client_cmd_id);
        }
        self.convoys.retain(|order| !order.slots.is_empty());
    }

    pub fn prune_convoys(&mut self) {
        let actions = &self.current_action;
        for order in &mut self.convoys {
            let before = order.slots.len();
            order.slots.retain(|slot| {
                actions
                    .get(&slot.entity_id)
                    .is_some_and(|active| active.metadata.intent_id == order.intent_id)
            });
            if before != order.slots.len() {
                self.dirty_convoys.insert(order.client_cmd_id.clone());
                self.unpublished_convoys.insert(order.client_cmd_id.clone());
            }
        }
        for order in self.convoys.iter().filter(|order| order.slots.is_empty()) {
            self.dirty_convoys.remove(&order.client_cmd_id);
            self.unpublished_convoys.remove(&order.client_cmd_id);
        }
        self.convoys.retain(|order| !order.slots.is_empty());
    }

    pub fn tick_convoys(&mut self, state: &mut GameState, dt: f32) -> Vec<(u64, IntentMetadata)> {
        if !dt.is_finite() || dt <= 0.0 {
            return Vec::new();
        }
        self.prune_convoys();
        let mut finished = Vec::new();
        let types = &self.entity_types;
        let default_speed = self.default_speed;
        let limits_for = |entity: &pb::Entity| {
            types.get(&entity.entity_type_id).map_or_else(|| MotionLimits::fallback(default_speed), MotionLimits::from)
        };
        for order in &mut self.convoys {
            let before = order.slots.len();
            order.slots.retain(|slot| {
                state.entities.iter().any(|entity| {
                    entity.id == slot.entity_id
                        && entity.owner_player_id == order.player_id
                        && entity.health > 0.0
                })
            });
            if before != order.slots.len() {
                self.dirty_convoys.insert(order.client_cmd_id.clone());
                self.unpublished_convoys.insert(order.client_cmd_id.clone());
            }
            let (Some(anchor), Some(route)) = (&mut order.anchor, &mut order.route) else {
                continue;
            };
            let command = if order.traveling { FormationCommand::Travel } else { FormationCommand::Assemble };
            let progress = FormationMover {
                anchor,
                anchor_speed: &mut order.anchor_speed,
                route,
                slots: &order.slots,
            }
            .step_with_sweep(&mut state.entities, command, limits_for, dt, |id, motion| {
                self.clamped_move_motions.insert(id, motion);
            });
            match progress {
                FormationProgress::Ready => {
                    order.traveling = true;
                    self.dirty_convoys.insert(order.client_cmd_id.clone());
                    self.unpublished_convoys.insert(order.client_cmd_id.clone());
                }
                FormationProgress::Crossed => {
                    order.destination = route.destination();
                    super::formation::sync_member_targets(
                        &mut self.current_action, &order.slots, order.destination.unwrap(),
                    );
                    self.dirty_convoys.insert(order.client_cmd_id.clone());
                    self.unpublished_convoys.insert(order.client_cmd_id.clone());
                }
                FormationProgress::Arrived => {
                    finished.extend(order.slots.iter().map(|slot| slot.entity_id));
                }
                _ => {}
            }
        }

        let notifications = finished
            .into_iter()
            .filter_map(|id| {
                self.current_action
                    .remove(&id)
                    .map(|active| (id, active.metadata))
            })
            .collect();
        self.prune_convoys();
        notifications
    }
}

impl Engine {
    pub(super) async fn persist_convoy_changes(&mut self) -> Result<()> {
        let (updates, removed, members) = self.intents.convoy_persistence_changes();
        if updates.is_empty() && removed.is_empty() {
            return Ok(());
        }
        self.redis
            .persist_convoy_changes(&updates, &removed, &members)
            .await?;
        self.intents
            .acknowledge_convoy_persistence(updates, removed);
        Ok(())
    }

    pub(super) async fn activate_convoy(
        &mut self,
        command: pb::ConvoyIntent,
        metadata: IntentMetadata,
    ) -> Result<()> {
        if metadata.policy == pb::IntentPolicy::Append || !command.order_client_cmd_id.is_empty() {
            if let Err(reason) = self
                .intents
                .edit_convoy_route(&self.state, &command, &metadata)
            {
                self.emit_route_edit_event(&metadata, pb::LifecycleState::Rejected, reason)
                    .await?;
                bail!("invalid Convoy edit: {reason:?}");
            }
            self.persist_convoy_changes().await?;
            self.emit_route_edit_event(
                &metadata,
                pb::LifecycleState::Accepted,
                pb::LifecycleReason::None,
            )
            .await?;
            self.emit_route_edit_event(
                &metadata,
                pb::LifecycleState::Finished,
                pb::LifecycleReason::None,
            )
            .await?;
            return Ok(());
        }
        let mut ids = command.entity_ids;
        ids.sort_unstable();
        let unique: HashSet<_> = ids.iter().copied().collect();
        let destination = command.destination;
        let reason = if ids.len() < 2
            || ids.len() > 256
            || unique.len() != ids.len()
            || !destination
                .as_ref()
                .is_some_and(|point| point.x.is_finite() && point.y.is_finite())
        {
            Some(pb::LifecycleReason::InvalidTarget)
        } else if ids.iter().any(|id| {
            self.state
                .entities
                .iter()
                .any(|entity| entity.id == *id && entity.owner_player_id != metadata.player_id)
        }) {
            Some(pb::LifecycleReason::NotOwned)
        } else if ids.iter().any(|id| {
            !self.state.entities.iter().any(|entity| {
                entity.id == *id
                    && entity
                        .pos
                        .is_some_and(|point| point.x.is_finite() && point.y.is_finite())
                    && entity.health > 0.0
                    && self
                        .content
                        .as_ref()
                        .and_then(|pack| pack.get(&entity.entity_type_id))
                        .is_some_and(|def| def.speed.is_finite() && def.speed > 0.0)
            })
        }) {
            Some(pb::LifecycleReason::InvalidTarget)
        } else if metadata.policy != pb::IntentPolicy::ReplaceActive
            && metadata.policy != pb::IntentPolicy::Unspecified
        {
            Some(pb::LifecycleReason::EntityBusy)
        } else {
            None
        };
        if let Some(reason) = reason {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                reason,
                self.state.tick,
            )
            .await?;
            bail!("invalid convoy order: {reason:?}");
        }
        let destination = destination.unwrap();
        let Some(layout) = formation_layout(&self.state.entities, &ids, |entity| {
            self.content
                .as_ref()
                .unwrap()
                .get(&entity.entity_type_id)
                .unwrap()
                .hull_radius
        }) else {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::InvalidTarget,
                self.state.tick,
            )
            .await?;
            bail!("invalid convoy formation geometry");
        };
        let anchor = layout.anchor;
        let slots = layout.slots;
        let mut canceled = Vec::new();
        let mut members = Vec::new();
        for slot in &slots {
            let id = slot.entity_id;
            let mut member_metadata = metadata.clone();
            member_metadata.entity_id = id;
            let entity_type = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == id)
                .unwrap()
                .entity_type_id
                .clone();
            let offset = slot.offset.unwrap();
            let target = super::formation::translated(destination, offset);
            let outcome = self.intents.activate_in_world(
                &mut self.state.entities,
                pb::Intent {
                    kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                        entity_id: id,
                        target: Some(target),
                        ..Default::default()
                    })),
                },
                member_metadata.clone(),
                &entity_type,
                true,
            );
            self.intents.detach_convoy_member(id);
            self.intents.detach_sentry_member(id);
            self.intents.detach_escort_member(id);
            self.combat.cancel_return(id);
            canceled.extend(outcome.canceled);
            self.collection_retry_tick_by_entity.remove(&id);
            self.transport_wait_since_tick_by_entity.remove(&id);
            members.push((id, member_metadata, target));
        }
        self.intents.convoy_publication_roots.insert(
            metadata.client_cmd_id.clone(),
            metadata.player_id.clone(),
        );
        self.intents.convoys.push(pb::ConvoyOrderState {
            intent_id: metadata.intent_id.clone(),
            client_cmd_id: metadata.client_cmd_id.clone(),
            last_client_cmd_id: metadata.client_cmd_id.clone(),
            route: Some(
                pb::NavigationRoute::from_origin(
                    anchor,
                    destination,
                    pb::RouteTraversal::FinishAtEnd,
                )
                .unwrap(),
            ),
            player_id: metadata.player_id.clone(),
            started_tick: metadata.server_tick,
            anchor: Some(anchor),
            destination: Some(destination),
            slots,
            traveling: false,
            anchor_speed: 0.0,
        });
        self.intents
            .dirty_convoys
            .insert(metadata.client_cmd_id.clone());
        self.intents
            .unpublished_convoys
            .insert(metadata.client_cmd_id.clone());
        self.persist_convoy_changes().await?;
        for (_, old_metadata, detail) in canceled {
            self.emit_activation_interruption(&old_metadata, detail.as_ref())
                .await?;
        }
        for (_, member_metadata, _) in members {
            self.emit_lifecycle_event(
                &member_metadata,
                pb::LifecycleState::Accepted,
                pb::LifecycleReason::None,
                self.state.tick,
            )
            .await?;
            self.emit_lifecycle_event(
                &member_metadata,
                pb::LifecycleState::InProgress,
                pb::LifecycleReason::None,
                self.state.tick,
            )
            .await?;
        }
        Ok(())
    }

    pub(super) async fn advance_convoys(&mut self, dt: f32) -> Result<()> {
        for (id, metadata) in self.intents.tick_convoys(&mut self.state, dt) {
            self.redis.clear_active_intent(id).await?;
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Finished,
                pb::LifecycleReason::None,
                self.state.tick,
            )
            .await?;
        }
        Ok(())
    }
}

impl Engine {
    pub(super) async fn restore_convoys(
        &mut self,
        orders: Vec<pb::ConvoyOrderState>,
    ) -> Result<()> {
        self.redis.clear_convoy_orders().await?;
        for saved in orders {
            let Some(order) =
                recover_convoy(saved, &self.state.entities, &self.intents.entity_types)
            else {
                continue;
            };
            for slot in &order.slots {
                let entity = self
                    .state
                    .entities
                    .iter()
                    .find(|entity| entity.id == slot.entity_id)
                    .unwrap();
                let offset = slot.offset.unwrap();
                let destination = order.destination.unwrap();
                let target = super::formation::translated(destination, offset);
                let metadata = IntentMetadata {
                    entity_id: slot.entity_id,
                    intent_id: order.intent_id.clone(),
                    client_cmd_id: order.client_cmd_id.clone(),
                    player_id: order.player_id.clone(),
                    server_tick: order.started_tick,
                    protocol_version: super::ENGINE_PROTOCOL_MAJOR,
                    policy: pb::IntentPolicy::ReplaceActive,
                };
                self.intents.try_activate_group_member(
                    pb::Intent {
                        kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                            entity_id: slot.entity_id,
                            target: Some(target),
                            ..Default::default()
                        })),
                    },
                    metadata.clone(),
                    &entity.entity_type_id,
                );
            }
            if !order.slots.is_empty() {
                self.intents
                    .dirty_convoys
                    .insert(order.client_cmd_id.clone());
                self.intents
                    .unpublished_convoys
                    .insert(order.client_cmd_id.clone());
                self.intents.convoy_publication_roots.insert(
                    order.client_cmd_id.clone(),
                    order.player_id.clone(),
                );
                self.intents.convoys.push(order);
            }
        }
        self.persist_convoy_changes().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::EntityTypeDef;
    use std::collections::HashMap;

    fn fixture() -> (IntentManager, GameState) {
        let mut types = HashMap::new();
        for (name, speed) in [("slow", 2.0), ("fast", 8.0)] {
            let def: EntityTypeDef = serde_json::from_value(serde_json::json!({
                "fog_memory": "forget_when_hidden", "speed": speed, "acceleration": 400.0, "stop_radius": 5.0,
                "mass": 1.0, "health": 10.0, "max_capacity": {}
            }))
            .unwrap();
            types.insert(name.to_string(), def);
        }
        let mut manager = IntentManager::new(types, 5.0, 1.0);
        let mut state = GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            entities: Vec::new(),
            technologies: HashMap::new(),
        };
        for (id, name, x) in [(1, "slow", -1.0), (2, "fast", 1.0)] {
            state.entities.push(pb::Entity {
                id,
                entity_type_id: name.into(),
                owner_player_id: "me".into(),
                health: 10.0,
                pos: Some(pb::Vec2 { x, y: 0.0 }),
                ..Default::default()
            });
            manager.try_activate_group_member(
                pb::Intent {
                    kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                        entity_id: id,
                        target: Some(pb::Vec2 { x: 20.0, y: 0.0 }),
                        ..Default::default()
                    })),
                },
                IntentMetadata {
                    entity_id: id,
                    intent_id: vec![1; 16],
                    client_cmd_id: vec![2; 16],
                    player_id: "me".into(),
                    protocol_version: super::super::ENGINE_PROTOCOL_MAJOR,
                    server_tick: 0,
                    policy: pb::IntentPolicy::ReplaceActive,
                },
                name,
            );
        }
        manager.convoys.push(pb::ConvoyOrderState {
            intent_id: vec![1; 16],
            client_cmd_id: vec![2; 16],
            player_id: "me".into(),
            anchor: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
            destination: Some(pb::Vec2 { x: 20.0, y: 0.0 }),
            route: Some(pb::NavigationRoute::move_to(pb::Vec2 { x: 20.0, y: 0.0 })),
            slots: formation_slots(vec![2, 1], 2.0),
            ..Default::default()
        });
        assert!(manager.move_orders_for_snapshot().is_empty());
        (manager, state)
    }

    #[test]
    fn convoy_carries_member_speed_through_the_crossing_tick() {
        let (mut manager, mut state) = fixture();
        let order = &mut manager.convoys[0];
        order.traveling = true;
        order.route.as_mut().unwrap().edit(&[], pb::Vec2 { x: 40.0, y: 0.0 }, false).unwrap();
        for tick in 1..=10 {
            assert!(manager.tick_convoys(&mut state, 1.0).is_empty());
            assert_eq!(manager.convoys[0].route.as_ref().unwrap().next_waypoint_index,
                u32::from(tick == 10));
            assert_eq!(state.entities[0].vel.unwrap().x, 2.0);
            assert_eq!(state.entities[1].vel.unwrap().x, 2.0);
            assert!(manager.convoys[0].traveling);
        }
    }

    #[test]
    fn convoy_formation_is_centered_spaced_and_independent_of_selection_order() {
        let a = formation_slots(vec![7, 2, 9, 1, 6], 21.0);
        assert_eq!(a, formation_slots(vec![1, 2, 6, 7, 9], 21.0));
        assert!(a.iter().map(|s| s.offset.unwrap().x).sum::<f32>().abs() < 0.001);
        assert!(a.iter().map(|s| s.offset.unwrap().y).sum::<f32>().abs() < 0.001);
        for (i, left) in a.iter().enumerate() {
            for right in &a[i + 1..] {
                let (l, r) = (left.offset.unwrap(), right.offset.unwrap());
                assert!((l.x - r.x).hypot(l.y - r.y) >= 21.0);
            }
        }
    }

    #[test]
    fn convoy_waits_for_every_member_then_moves_at_the_slowest_speed() {
        let (mut manager, mut state) = fixture();
        state.entities[0].pos.as_mut().unwrap().x = -7.0;
        manager.tick_convoys(&mut state, 1.0);
        assert!(!manager.convoys[0].traveling);
        assert_eq!(manager.convoys[0].anchor.unwrap().x, 0.0);
        assert_eq!(state.entities[1].pos.unwrap().x, 1.0);
        manager.tick_convoys(&mut state, 1.0);
        manager.tick_convoys(&mut state, 1.0);
        assert!(manager.convoys[0].traveling);
        assert_eq!(manager.convoys[0].anchor.unwrap().x, 0.0);
        manager.tick_convoys(&mut state, 1.0);
        assert_eq!(manager.convoys[0].anchor.unwrap().x, 2.0);
        assert_eq!(state.entities[0].pos.unwrap().x, 1.0);
        assert_eq!(state.entities[1].pos.unwrap().x, 3.0);
        assert_eq!(state.entities[0].vel, state.entities[1].vel);
    }

    #[test]
    fn convoy_replacement_detaches_one_member_and_preserves_remaining_slots() {
        let (mut manager, mut state) = fixture();
        manager.tick_convoys(&mut state, 1.0);
        let offset = manager.convoys[0].slots[1].offset;
        let mut replacement = manager.current_action[&1].metadata.clone();
        replacement.intent_id = vec![3; 16];
        manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: 1,
                    target: Some(pb::Vec2 { x: -20.0, y: 0.0 }),
                    ..Default::default()
                })),
            },
            replacement,
            "slow",
        );
        manager.prune_convoys();
        assert_eq!(manager.convoys[0].slots.len(), 1);
        assert_eq!(manager.convoys[0].slots[0].offset, offset);
        manager.tick_convoys(&mut state, 1.0);
        assert_eq!(manager.convoys[0].anchor.unwrap().x, 8.0);
        assert_eq!(state.entities[0].pos.unwrap().x, -1.0);
    }

    #[test]
    fn convoy_death_removes_a_member_and_recalculates_speed() {
        let (mut manager, mut state) = fixture();
        manager.tick_convoys(&mut state, 1.0);
        state.entities.retain(|entity| entity.id != 1);
        manager.finish(1);
        manager.tick_convoys(&mut state, 1.0);
        assert_eq!(manager.convoys[0].slots.len(), 1);
        assert_eq!(manager.convoys[0].anchor.unwrap().x, 8.0);
        manager.finish(2);
        manager.prune_convoys();
        assert!(manager.convoys.is_empty());
    }

    #[test]
    fn convoy_checkpoint_preserves_travel_phase_and_offsets() {
        use prost::Message;
        let (mut original, mut state) = fixture();
        original.tick_convoys(&mut state, 1.0);
        original.tick_convoys(&mut state, 1.0);
        let snapshot = pb::Snapshot {
            tick: 2,
            entities: state.entities.clone(),
            convoys: original.convoys.clone(),
            ..Default::default()
        };
        let decoded = pb::Snapshot::decode(snapshot.encode_to_vec().as_slice()).unwrap();
        let (mut recovered, mut recovered_state) = fixture();
        recovered.convoys = decoded.convoys;
        recovered_state.entities = decoded.entities;
        original.tick_convoys(&mut state, 0.5);
        recovered.tick_convoys(&mut recovered_state, 0.5);
        assert_eq!(state.entities, recovered_state.entities);
        assert_eq!(original.convoys, recovered.convoys);
    }

    #[test]
    fn convoy_anchor_speed_is_recovered_mid_ramp_and_defaults_to_rest() {
        use prost::Message;
        let (mut manager, mut state) = fixture();
        manager.entity_types.get_mut("slow").unwrap().speed = 90.0;
        manager.entity_types.get_mut("fast").unwrap().speed = 110.0;
        let order = &mut manager.convoys[0];
        let target = pb::Vec2 { x: 100.0, y: 0.0 };
        order.last_client_cmd_id = order.client_cmd_id.clone();
        order.route = Some(pb::NavigationRoute::move_to(target));
        order.destination = Some(target);
        order.traveling = true;
        for speed in [20.0, 40.0, 60.0] {
            assert!(manager.tick_convoys(&mut state, 0.05).is_empty());
            assert_eq!(manager.convoys[0].anchor_speed, speed);
            assert_eq!(state.entities[0].vel.unwrap().x, speed);
            assert_eq!(state.entities[1].vel.unwrap().x, speed);
        }
        let mut old = manager.convoys[0].clone();
        old.anchor_speed = 0.0;
        let old = pb::ConvoyOrderState::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(old.anchor_speed, 0.0);
        let saved = pb::Snapshot { entities: state.entities.clone(), convoys: manager.convoys.clone(), ..Default::default() };
        let mut decoded = pb::Snapshot::decode(saved.encode_to_vec().as_slice()).unwrap();
        let restored = recover_convoy(decoded.convoys.remove(0), &decoded.entities, &manager.entity_types).unwrap();
        assert_eq!(restored.anchor_speed, 60.0);
        let (mut recovered, mut recovered_state) = fixture();
        recovered.convoys = vec![restored];
        recovered.entity_types = manager.entity_types.clone();
        recovered_state.entities = decoded.entities;
        let mut old_state = recovered_state.clone();
        assert!(manager.tick_convoys(&mut state, 0.05).is_empty());
        assert!(recovered.tick_convoys(&mut recovered_state, 0.05).is_empty());
        assert_eq!(recovered.convoys, manager.convoys);
        assert_eq!(recovered_state.entities, state.entities);
        assert_eq!(recovered.convoys[0].anchor_speed, 80.0);
        recovered.convoys = vec![recover_convoy(old, &old_state.entities, &recovered.entity_types).unwrap()];
        assert!(recovered.tick_convoys(&mut old_state, 0.05).is_empty());
        assert_eq!(recovered.convoys[0].anchor_speed, 20.0);
        assert_eq!(recovered.convoys[0].anchor.unwrap().x, 7.0);
    }

    #[test]
    fn convoy_shared_motion_is_not_distorted_by_ordinary_physics_damping() {
        let (mut manager, mut state) = fixture();
        manager.tick_convoys(&mut state, 1.0);
        let cfg = crate::config::GameConfig {
            friction: 100.0,
            ..Default::default()
        };
        for step in 1..=3 {
            assert!(manager.follow_targets(&mut state, 1.0, 1.0).is_empty());
            crate::physics::prepare_velocities(cfg.friction, &mut state.entities, None,
                |entity| manager.is_commanded(entity.id), 1.0);
            manager.advance_ordinary_entities(&mut state, 1.0);
            assert!(manager.tick_convoys(&mut state, 1.0).is_empty());
            let anchor_x = step as f32 * 2.0;
            assert_eq!(manager.convoys[0].anchor.unwrap().x, anchor_x);
            assert_eq!(state.entities[0].pos.unwrap().x, anchor_x - 1.0);
            assert_eq!(state.entities[1].pos.unwrap().x, anchor_x + 1.0);
            assert_eq!(state.entities[0].vel.unwrap().x, 2.0);
            assert_eq!(state.entities[0].vel, state.entities[1].vel);
        }
    }

    #[test]
    fn convoy_arrives_exactly_and_finishes_all_members() {
        let (mut manager, mut state) = fixture();
        manager.tick_convoys(&mut state, 1.0);
        assert!(manager.follow_targets(&mut state, 1.0, 50.0).is_empty());
        let finished = manager.tick_convoys(&mut state, 50.0);
        assert_eq!(finished.len(), 2);
        assert!(manager.convoys.is_empty());
        assert!(manager.active_intents().is_empty());
        assert_eq!(state.entities[0].pos.unwrap().x, 19.0);
        assert_eq!(state.entities[1].pos.unwrap().x, 21.0);
        assert_eq!(state.entities[0].vel.unwrap().x, 0.0);
    }
    fn edit(
        manager: &mut IntentManager,
        state: &GameState,
        ids: Vec<u64>,
        root: Vec<u8>,
        target: f32,
    ) -> Result<(), pb::LifecycleReason> {
        let mut metadata = manager.current_action[&2].metadata.clone();
        metadata.client_cmd_id = vec![9; 16];
        metadata.policy = pb::IntentPolicy::Append;
        manager.edit_convoy_route(
            state,
            &pb::ConvoyIntent {
                entity_ids: ids,
                order_client_cmd_id: root,
                destination: Some(pb::Vec2 { x: target, y: 0.0 }),
            },
            &metadata,
        )
    }

    #[test]
    fn convoy_append_preserves_identity_phase_positions_and_slots_then_finishes_only_at_final_leg()
    {
        for traveling in [false, true] {
            let (mut manager, mut state) = fixture();
            manager.convoys[0].traveling = traveling;
            let old = manager.convoys[0].clone();
            let positions = state.entities.clone();
            assert_eq!(
                edit(&mut manager, &state, vec![2, 1], vec![2; 16], 30.0),
                Ok(())
            );
            let mut expected = old.clone();
            expected
                .route
                .as_mut()
                .unwrap()
                .edit(&[], pb::Vec2 { x: 30.0, y: 0.0 }, false)
                .unwrap();
            expected.last_client_cmd_id = vec![9; 16];
            assert_eq!(manager.convoys[0], expected);
            assert_eq!(state.entities, positions);
            if !traveling {
                assert!(manager.tick_convoys(&mut state, 1.0).is_empty());
            }
            assert!(manager.tick_convoys(&mut state, 50.0).is_empty());
            assert_eq!(
                manager.convoys[0]
                    .route
                    .as_ref()
                    .unwrap()
                    .next_waypoint_index,
                1
            );
            assert_eq!(manager.convoys[0].client_cmd_id, old.client_cmd_id);
            assert_eq!(manager.active_intents().len(), 2);
            assert_eq!(manager.tick_convoys(&mut state, 50.0).len(), 2);
            assert!(manager.convoys.is_empty());
        }
    }

    #[test]
    fn convoy_edits_reject_stale_members_roots_full_routes_and_invalid_targets_atomically() {
        for (ids, root, target) in [
            (vec![1], vec![2; 16], 30.0),
            (vec![1, 1], vec![2; 16], 30.0),
            (vec![1, 2], vec![8; 16], 30.0),
            (vec![1, 2], vec![2; 16], f32::NAN),
        ] {
            let (mut manager, state) = fixture();
            let before = manager.convoys.clone();
            assert!(edit(&mut manager, &state, ids, root, target).is_err());
            assert_eq!(manager.convoys, before);
        }
        let (mut manager, mut state) = fixture();
        manager.convoys[0]
            .route
            .as_mut()
            .unwrap()
            .waypoints
            .resize(256, pb::Vec2 { x: 20.0, y: 0.0 });
        let before = manager.convoys.clone();
        assert!(edit(&mut manager, &state, vec![1, 2], vec![2; 16], 30.0).is_err());
        assert_eq!(manager.convoys, before);
        state.entities[0].health = 0.0;
        assert!(edit(&mut manager, &state, vec![1, 2], vec![2; 16], 30.0).is_err());
        assert_eq!(manager.convoys, before);
    }

    #[test]
    fn convoy_one_survivor_keeps_slots_and_can_append_but_foreign_owner_and_clear_policy_cannot() {
        let (mut manager, mut state) = fixture();
        let slot = manager.convoys[0].slots[1].clone();
        manager.finish(1);
        state.entities.retain(|entity| entity.id != 1);
        manager.prune_convoys();
        assert_eq!(
            edit(&mut manager, &state, vec![2], vec![2; 16], 30.0),
            Ok(())
        );
        assert_eq!(manager.convoys[0].slots, vec![slot]);
        let before = manager.convoys.clone();
        let mut metadata = manager.current_action[&2].metadata.clone();
        metadata.player_id = "other".into();
        metadata.policy = pb::IntentPolicy::Append;
        let command = pb::ConvoyIntent {
            entity_ids: vec![2],
            order_client_cmd_id: vec![2; 16],
            destination: Some(pb::Vec2 { x: 40.0, y: 0.0 }),
        };
        assert_eq!(
            manager.edit_convoy_route(&state, &command, &metadata),
            Err(pb::LifecycleReason::NotOwned)
        );
        metadata.player_id = "me".into();
        metadata.policy = pb::IntentPolicy::ClearThenAppend;
        assert_eq!(
            manager.edit_convoy_route(&state, &command, &metadata),
            Err(pb::LifecycleReason::EntityBusy)
        );
        assert_eq!(manager.convoys, before);
    }

    #[test]
    fn convoy_duplicate_endpoints_advance_only_once_per_tick() {
        let (mut manager, mut state) = fixture();
        edit(&mut manager, &state, vec![1, 2], vec![2; 16], 20.0).unwrap();
        edit(&mut manager, &state, vec![1, 2], vec![2; 16], 20.0).unwrap();
        manager.convoys[0].traveling = true;
        assert!(manager.tick_convoys(&mut state, 50.0).is_empty());
        assert_eq!(
            manager.convoys[0]
                .route
                .as_ref()
                .unwrap()
                .next_waypoint_index,
            1
        );
        assert!(manager.tick_convoys(&mut state, 50.0).is_empty());
        assert_eq!(
            manager.convoys[0]
                .route
                .as_ref()
                .unwrap()
                .next_waypoint_index,
            2
        );
        assert_eq!(manager.tick_convoys(&mut state, 50.0).len(), 2);
    }

    #[test]
    fn convoy_legacy_restore_and_malformed_present_route_are_distinct() {
        use prost::Message;
        let (manager, _) = fixture();
        let mut old = manager.convoys[0].clone();
        old.route = None;
        let restored = normalize_convoy(old).unwrap();
        assert_eq!(restored.route.as_ref().unwrap().waypoints.len(), 1);
        assert_eq!(restored.last_client_cmd_id, restored.client_cmd_id);
        let mut chained = restored.clone();
        chained
            .route
            .as_mut()
            .unwrap()
            .edit(&[], pb::Vec2 { x: 30.0, y: 0.0 }, false)
            .unwrap();
        chained.route.as_mut().unwrap().advance();
        chained.destination = chained.route.as_ref().unwrap().destination();
        let decoded = pb::ConvoyOrderState::decode(chained.encode_to_vec().as_slice()).unwrap();
        assert_eq!(normalize_convoy(decoded), Some(chained.clone()));
        chained.route.as_mut().unwrap().direction = -1;
        assert!(normalize_convoy(chained).is_none());
        let mut duplicate = restored;
        duplicate.slots.push(duplicate.slots[0].clone());
        assert!(normalize_convoy(duplicate).is_none());
    }

    #[test]
    fn convoy_publication_and_persistence_retry_without_anchor_only_route_copies_or_member_rewrites(
    ) {
        let (mut manager, mut state) = fixture();
        manager.dirty_convoys.insert(vec![2; 16]);
        let (updates, removed, members) = manager.convoy_persistence_changes();
        assert_eq!(members.len(), 2);
        assert_eq!(manager.convoy_persistence_changes().0, updates);
        manager.acknowledge_convoy_persistence(updates, removed);
        let mut first = pb::Delta::default();
        manager.append_convoy_changes(&mut first);
        assert!(super::super::should_publish_delta(&first));
        assert_eq!(first.convoy_order_updates.len(), 1);
        manager.acknowledge_convoy_changes(&first);
        manager.convoys[0].traveling = true;
        manager.tick_convoys(&mut state, 1.0);
        let mut delta = pb::Delta::default();
        manager.append_convoy_changes(&mut delta);
        assert!(delta.convoy_order_updates.is_empty());
        edit(&mut manager, &state, vec![1, 2], vec![2; 16], 30.0).unwrap();
        let (updates, removed, members) = manager.convoy_persistence_changes();
        assert_eq!(updates.len(), 1);
        assert!(members.is_empty());
        manager.acknowledge_convoy_persistence(updates, removed);
        manager.finish(1);
        manager.prune_convoys();
        let (_, _, members) = manager.convoy_persistence_changes();
        assert!(members.is_empty());
        manager.finish(2);
        manager.prune_convoys();
        let mut removal = pb::Delta::default();
        manager.append_convoy_changes(&mut removal);
        assert_eq!(removal.convoy_order_removals[0].client_cmd_id, vec![2; 16]);
        let (_, removed, members) = manager.convoy_persistence_changes();
        assert_eq!(removed, vec![vec![2; 16]]);
        assert!(members.is_empty());
    }
    #[test]
    fn envelope_ordering_and_both_dedup_paths_never_apply_a_convoy_edit_twice() {
        let (mut manager, state) = fixture();
        let mut last_seq = Some(1);
        let mut command_ids = HashSet::new();
        let mut dispatch = |seq, command_id| {
            if let Some(reason) =
                super::super::intent::envelope_identity_rejection(seq, last_seq, false)
            {
                return Err(reason);
            }
            if let Some(reason) = super::super::intent::envelope_identity_rejection(
                seq,
                last_seq,
                command_ids.contains(&command_id),
            ) {
                return Err(reason);
            }
            if seq > 0 {
                last_seq = Some(seq);
            }
            command_ids.insert(command_id);
            edit(&mut manager, &state, vec![1, 2], vec![2; 16], 30.0)
        };
        assert_eq!(dispatch(2, 9), Ok(()));
        assert_eq!(dispatch(2, 9), Err(pb::LifecycleReason::OutOfOrder));
        assert_eq!(dispatch(3, 9), Err(pb::LifecycleReason::Duplicate));
        assert_eq!(dispatch(1, 10), Err(pb::LifecycleReason::OutOfOrder));
        assert_eq!(dispatch(0, 9), Err(pb::LifecycleReason::Duplicate));
        assert_eq!(dispatch(4, 10), Ok(()));
        assert_eq!(
            manager.convoys[0].route.as_ref().unwrap().waypoints.len(),
            3
        );
    }
}

#[cfg(test)]
#[path = "convoy_retirement_tests.rs"]
mod retirement_tests;

