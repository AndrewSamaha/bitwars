use super::{
    formation::{formation_layout, FormationCommand, FormationMover, FormationProgress},
    intent::{IntentManager, IntentMetadata},
    state::GameState,
    Engine,
};
use crate::movement::MotionLimits;
use crate::pb;
use anyhow::{bail, Result};
use std::collections::{HashMap, HashSet};

pub(super) fn edit_sentry_route(
    route: &mut pb::NavigationRoute,
    destination: pb::Vec2,
    clear: bool,
) -> bool {
    route.edit(&[], destination, clear).is_ok()
}

fn new_sentry_order(
    layout: super::formation::FormationLayout,
    metadata: &IntentMetadata,
    destination: pb::Vec2,
) -> pb::SentryOrderState {
    let single = layout.slots.len() == 1;
    pb::SentryOrderState {
        intent_id: metadata.intent_id.clone(),
        client_cmd_id: metadata.client_cmd_id.clone(),
        player_id: metadata.player_id.clone(),
        started_tick: metadata.server_tick,
        route: Some(pb::NavigationRoute::from_origin(layout.anchor, destination, pb::RouteTraversal::PingPong).unwrap()),
        anchor: Some(layout.anchor),
        anchor_speed: 0.0,
        phase: if single {
            pb::SentryPhase::Patrolling
        } else {
            pb::SentryPhase::Assembling
        } as i32,
        slots: layout.slots,
        last_client_cmd_id: metadata.client_cmd_id.clone(),
    }
}

fn recover_sentry_order(
    mut order: pb::SentryOrderState,
    entities: &[pb::Entity],
    types: &HashMap<String, crate::content::EntityTypeDef>,
) -> Option<pb::SentryOrderState> {
    let finite = |point: pb::Vec2| point.x.is_finite() && point.y.is_finite();
    if !order.route.as_ref().is_some_and(|route| {
        route.valid()
            && route.waypoints.len() >= 2
            && route.traversal == pb::RouteTraversal::PingPong as i32
    }) || !order.anchor.is_some_and(finite)
        || !order.anchor_speed.is_finite() || order.anchor_speed < 0.0
        || order.intent_id.len() != 16
        || order.client_cmd_id.len() != 16
        || !super::formation::valid_slot_membership(&order.slots)
        || !matches!(
            pb::SentryPhase::try_from(order.phase),
            Ok(pb::SentryPhase::Assembling
                | pb::SentryPhase::Patrolling
                | pb::SentryPhase::Engaged
                | pb::SentryPhase::Regrouping)
        )
    {
        return None;
    }
    super::formation::retain_live_slots(&mut order.slots, entities, &order.player_id, types);
    if order.slots.is_empty() {
        return None;
    }
    if order.phase == pb::SentryPhase::Engaged as i32 {
        order.phase = pb::SentryPhase::Regrouping as i32;
        order.anchor_speed = 0.0;
    }
    Some(order)
}

impl IntentManager {
    pub fn sentry_member_ids(&self) -> HashSet<u64> {
        self.sentries
            .iter()
            .flat_map(|order| order.slots.iter().map(|slot| slot.entity_id))
            .collect()
    }
    pub fn detach_sentry_member(&mut self, id: u64) {
        for order in &mut self.sentries {
            order.slots.retain(|slot| slot.entity_id != id);
        }
        self.sentries.retain(|order| !order.slots.is_empty());
    }
    pub fn prune_sentries(&mut self) {
        let actions = &self.current_action;
        for order in &mut self.sentries {
            order.slots.retain(|slot| {
                actions
                    .get(&slot.entity_id)
                    .is_some_and(|action| action.metadata.intent_id == order.intent_id)
            });
        }
        self.sentries.retain(|order| !order.slots.is_empty());
    }
    pub fn prepare_sentries(&mut self, engagements: &HashMap<u64, u64>, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        self.prune_sentries();
        for order in &mut self.sentries {
            if order
                .slots
                .iter()
                .any(|slot| engagements.contains_key(&slot.entity_id))
            {
                order.phase = pb::SentryPhase::Engaged as i32;
            } else if order.phase == pb::SentryPhase::Engaged as i32 {
                order.phase = pb::SentryPhase::Regrouping as i32;
            }
        }
    }
    pub fn tick_sentries(&mut self, state: &mut GameState, engaged: impl Fn(u64) -> bool, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        self.prune_sentries();
        let types = &self.entity_types;
        let fallback = self.default_speed;
        for order in &mut self.sentries {
            let suspended = order.phase == pb::SentryPhase::Engaged as i32;
            order.slots.retain(|slot| {
                let Some(entity) = state.entities.iter_mut().find(|entity| {
                    entity.id == slot.entity_id
                        && entity.owner_player_id == order.player_id
                        && entity.health > 0.0
                }) else { return false; };
                if suspended {
                    if !engaged(entity.id) {
                        if let Some(def) = types.get(&entity.entity_type_id) {
                            MotionLimits::from(def).coast(entity, dt);
                        }
                    }
                    crate::physics::advance_entity(entity, dt);
                }
                true
            });
            if suspended {
                order.anchor_speed = 0.0;
                continue;
            }
            let (Some(anchor), Some(route)) = (&mut order.anchor, &mut order.route) else {
                continue;
            };
            let command = if order.phase == pb::SentryPhase::Patrolling as i32 {
                FormationCommand::Travel
            } else {
                FormationCommand::Assemble
            };
            let progress = FormationMover {
                anchor,
                anchor_speed: &mut order.anchor_speed,
                route,
                slots: &order.slots,
            }
            .step_with_sweep(
                &mut state.entities,
                command,
                |entity| {
                    types
                        .get(&entity.entity_type_id)
                        .map_or_else(|| MotionLimits::fallback(fallback), MotionLimits::from)
                },
                dt,
                |id, motion| { self.clamped_move_motions.insert(id, motion); },
            );
            match progress {
                FormationProgress::Ready => order.phase = pb::SentryPhase::Patrolling as i32,
                _ => {}
            }
            if matches!(progress, FormationProgress::Crossed) {
                if let Some(target) = route.destination() {
                    super::formation::sync_member_targets(&mut self.current_action, &order.slots, target);
                }
            }
        }
        self.sentries.retain(|order| !order.slots.is_empty());
    }
    pub fn append_sentry_changes(&self, delta: &mut pb::Delta) {
        delta.sentry_order_updates = self
            .sentries
            .iter()
            .filter(|order| self.published_sentries.get(&order.client_cmd_id) != Some(order))
            .cloned()
            .collect();
        delta.sentry_order_removals = self
            .published_sentries
            .values()
            .filter(|old| {
                !self
                    .sentries
                    .iter()
                    .any(|order| order.client_cmd_id == old.client_cmd_id)
            })
            .map(|order| pb::SentryOrderRemoval {
                client_cmd_id: order.client_cmd_id.clone(),
                player_id: order.player_id.clone(),
            })
            .collect();
        delta
            .sentry_order_removals
            .sort_by(|a, b| a.client_cmd_id.cmp(&b.client_cmd_id));
    }
    pub fn acknowledge_sentry_changes(&mut self, delta: &pb::Delta) {
        for order in &delta.sentry_order_updates {
            self.published_sentries
                .insert(order.client_cmd_id.clone(), order.clone());
        }
        for order in &delta.sentry_order_removals {
            self.published_sentries.remove(&order.client_cmd_id);
        }
    }
}

impl Engine {
    pub(super) async fn persist_sentry_changes(&mut self) -> Result<()> {
        let updates: Vec<_> = self
            .intents
            .sentries
            .iter()
            .filter(|order| {
                self.intents.persisted_sentries.get(&order.client_cmd_id) != Some(order)
            })
            .cloned()
            .collect();
        let removed: Vec<_> = self
            .intents
            .persisted_sentries
            .keys()
            .filter(|id| {
                !self
                    .intents
                    .sentries
                    .iter()
                    .any(|order| &order.client_cmd_id == *id)
            })
            .cloned()
            .collect();
        if updates.is_empty() && removed.is_empty() {
            return Ok(());
        }
        self.redis
            .persist_sentry_changes(&updates, &removed)
            .await?;
        for order in updates {
            self.intents
                .persisted_sentries
                .insert(order.client_cmd_id.clone(), order);
        }
        for id in removed {
            self.intents.persisted_sentries.remove(&id);
        }
        Ok(())
    }

    pub(super) async fn activate_sentry(
        &mut self,
        command: pb::SentryIntent,
        metadata: IntentMetadata,
    ) -> Result<()> {
        let destination = command.destination;
        if !destination.is_some_and(|point| point.x.is_finite() && point.y.is_finite()) {
            self.emit_lifecycle_event(
                &metadata,
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::InvalidTarget,
                self.state.tick,
            )
            .await?;
            bail!("invalid Sentry destination");
        }
        let destination = destination.unwrap();
        if matches!(
            metadata.policy,
            pb::IntentPolicy::Append | pb::IntentPolicy::ClearThenAppend
        ) {
            let Some(index) = self
                .intents
                .sentries
                .iter()
                .position(|order| order.client_cmd_id == command.order_client_cmd_id)
            else {
                self.emit_route_edit_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::StaleOrder,
                )
                .await?;
                bail!("Sentry order no longer exists");
            };
            if self.intents.sentries[index].player_id != metadata.player_id {
                self.emit_route_edit_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::NotOwned,
                )
                .await?;
                bail!("Sentry order not owned");
            }
            let order = &mut self.intents.sentries[index];
            if !order.route.as_mut().is_some_and(|route| {
                edit_sentry_route(
                    route,
                    destination,
                    metadata.policy == pb::IntentPolicy::ClearThenAppend,
                )
            }) {
                self.emit_route_edit_event(
                    &metadata,
                    pb::LifecycleState::Rejected,
                    pb::LifecycleReason::InvalidTarget,
                )
                .await?;
                bail!("invalid Sentry route edit");
            }
            order.last_client_cmd_id = metadata.client_cmd_id.clone();
            self.persist_sentry_changes().await?;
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
        let reason =
            if ids.is_empty() || ids.len() > 256 || ids.windows(2).any(|pair| pair[0] == pair[1]) {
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
                        && entity.owner_player_id == metadata.player_id
                        && entity.health > 0.0
                        && entity
                            .pos
                            .is_some_and(|point| point.x.is_finite() && point.y.is_finite())
                        && self
                            .content
                            .as_ref()
                            .and_then(|pack| pack.get(&entity.entity_type_id))
                            .is_some_and(|def| def.speed.is_finite() && def.speed > 0.0)
                })
            }) {
                Some(pb::LifecycleReason::InvalidTarget)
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
            bail!("invalid Sentry membership");
        }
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
            bail!("invalid Sentry formation");
        };
        let order = new_sentry_order(layout, &metadata, destination);
        let mut canceled = Vec::new();
        let mut members = Vec::new();
        for slot in &order.slots {
            let mut member_metadata = metadata.clone();
            member_metadata.entity_id = slot.entity_id;
            let offset = slot.offset.unwrap();
            let target = pb::Vec2 {
                x: destination.x + offset.x,
                y: destination.y + offset.y,
            };
            let entity_type = self
                .state
                .entities
                .iter()
                .find(|entity| entity.id == slot.entity_id)
                .unwrap()
                .entity_type_id
                .clone();
            let outcome = self.intents.activate_in_world(
                &mut self.state.entities,
                pb::Intent {
                    kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                        entity_id: slot.entity_id,
                        target: Some(target),
                        ..Default::default()
                    })),
                },
                member_metadata.clone(),
                &entity_type,
                true,
            );
            canceled.extend(outcome.canceled);
            self.intents.detach_convoy_member(slot.entity_id);
            self.intents.detach_escort_member(slot.entity_id);
            self.intents.detach_sentry_member(slot.entity_id);
            self.combat.cancel_return(slot.entity_id);
            self.collection_retry_tick_by_entity.remove(&slot.entity_id);
            self.transport_wait_since_tick_by_entity
                .remove(&slot.entity_id);
            members.push((slot.entity_id, member_metadata, target));
        }
        self.intents.sentries.push(order.clone());
        self.redis
            .persist_formation_members(&members, "sentry", Some(&order))
            .await?;
        self.intents
            .persisted_sentries
            .insert(order.client_cmd_id.clone(), order);
        for (_, previous, detail) in canceled {
            self.emit_activation_interruption(&previous, detail.as_ref()).await?;
        }
        for (_, member, _) in members {
            self.emit_lifecycle_event(
                &member,
                pb::LifecycleState::Accepted,
                pb::LifecycleReason::None,
                self.state.tick,
            )
            .await?;
            self.emit_lifecycle_event(
                &member,
                pb::LifecycleState::InProgress,
                pb::LifecycleReason::None,
                self.state.tick,
            )
            .await?;
        }
        Ok(())
    }

    pub(super) async fn restore_sentries(
        &mut self,
        orders: Vec<pb::SentryOrderState>,
    ) -> Result<()> {
        self.redis.clear_sentry_orders().await?;
        for saved in orders {
            let saved_ids: Vec<_> = saved.slots.iter().map(|slot| slot.entity_id).collect();
            let Some(order) =
                recover_sentry_order(saved, &self.state.entities, &self.intents.entity_types)
            else {
                for id in saved_ids {
                    self.redis.clear_active_intent(id).await?;
                }
                continue;
            };
            for id in saved_ids {
                if !order.slots.iter().any(|slot| slot.entity_id == id) {
                    self.redis.clear_active_intent(id).await?;
                }
            }
            for slot in &order.slots {
                let entity_type = self
                    .state
                    .entities
                    .iter()
                    .find(|entity| entity.id == slot.entity_id)
                    .unwrap()
                    .entity_type_id
                    .clone();
                let target = order.route.as_ref().unwrap().destination().unwrap();
                let offset = slot.offset.unwrap();
                self.intents.try_activate_group_member(
                    pb::Intent {
                        kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                            entity_id: slot.entity_id,
                            target: Some(pb::Vec2 {
                                x: target.x + offset.x,
                                y: target.y + offset.y,
                            }),
                            ..Default::default()
                        })),
                    },
                    IntentMetadata {
                        entity_id: slot.entity_id,
                        intent_id: order.intent_id.clone(),
                        client_cmd_id: order.client_cmd_id.clone(),
                        player_id: order.player_id.clone(),
                        server_tick: order.started_tick,
                        policy: pb::IntentPolicy::ReplaceActive,
                        protocol_version: super::ENGINE_PROTOCOL_MAJOR,
                    },
                    &entity_type,
                );
            }
            if !order.slots.is_empty() {
                self.intents.sentries.push(order);
            }
        }
        self.persist_sentry_changes().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sentry_fixture() -> (IntentManager, GameState) {
        let origin = pb::Vec2 { x: 0.0, y: 0.0 };
        let destination = pb::Vec2 { x: 10.0, y: 0.0 };
        let mut manager = IntentManager::new(HashMap::new(), 0.0, 10.0);
        let state = GameState {
            tick: 0,
            entities: vec![pb::Entity {
                id: 1, entity_type_id: "scout".into(), owner_player_id: "me".into(),
                health: 10.0, pos: Some(origin), ..Default::default()
            }],
            technologies: HashMap::new(),
            discovered_entities: Default::default(),
            generation: Default::default(),
        };
        let metadata = IntentMetadata {
            entity_id: 1, intent_id: vec![1; 16], client_cmd_id: vec![2; 16],
            player_id: "me".into(), protocol_version: super::super::ENGINE_PROTOCOL_MAJOR,
            server_tick: 0, policy: pb::IntentPolicy::ReplaceActive,
        };
        let outcome = manager.try_activate_group_member(
            pb::Intent { kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                entity_id: 1, target: Some(destination), ..Default::default()
            })) },
            metadata.clone(), "scout",
        );
        assert!(outcome.started.is_some());
        manager.sentries.push(pb::SentryOrderState {
            intent_id: metadata.intent_id, client_cmd_id: metadata.client_cmd_id,
            player_id: metadata.player_id, anchor: Some(origin),
            slots: vec![pb::ConvoySlot { entity_id: 1, offset: Some(origin) }],
            route: Some(pb::NavigationRoute {
                waypoints: vec![origin, destination], next_waypoint_index: 1, direction: 1,
                traversal: pb::RouteTraversal::PingPong as i32,
            }),
            phase: pb::SentryPhase::Patrolling as i32, ..Default::default()
        });
        (manager, state)
    }

    #[test]
    fn sentry_member_uses_ping_pong_route_without_an_individual_move_order() {
        let (mut manager, mut state) = sentry_fixture();
        let origin = pb::Vec2 { x: 0.0, y: 0.0 };
        let destination = pb::Vec2 { x: 10.0, y: 0.0 };
        assert!(manager.move_orders_for_snapshot().is_empty());
        assert!(manager.follow_targets(&mut state, 10.0, 1.0).is_empty());
        assert_eq!(state.entities[0].pos, Some(origin));
        manager.tick_sentries(&mut state, |_| false, 1.0);
        assert_eq!(state.entities[0].pos, Some(destination));
        assert_eq!(manager.sentries[0].route.as_ref().unwrap().destination(), Some(origin));
    }

    #[test]
    fn sentry_crosses_and_publishes_without_regrouping_or_clearing_speed() {
        let (mut manager, mut state) = sentry_fixture();
        manager.default_speed = 90.0;
        let slots = manager.sentries[0].slots.clone();
        for (tick, expected_speed) in [20.0, 40.0, 60.0, 80.0].into_iter().enumerate() {
            manager.tick_sentries(&mut state, |_| false, 0.05);
            let order = &manager.sentries[0];
            assert_eq!(order.phase, pb::SentryPhase::Patrolling as i32);
            assert_eq!(order.anchor_speed, expected_speed);
            assert_eq!(order.slots, slots);
            assert_eq!(order.route.as_ref().unwrap().next_waypoint_index, u32::from(tick < 3));
            assert_eq!(state.entities[0].vel.unwrap().x, expected_speed);
        }
        assert_eq!(state.entities[0].pos.unwrap().x, 10.0);
        let mut delta = pb::Delta::default();
        manager.append_sentry_changes(&mut delta);
        assert_eq!(delta.sentry_order_updates[0].route.as_ref().unwrap().direction, -1);
    }

    #[test]
    fn sentry_anchor_checkpoint_missing_speed_ramps_from_rest() {
        use prost::Message;
        let (mut manager, mut state) = sentry_fixture();
        let pack = crate::content::ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        manager.entity_types = pack.entity_types;
        manager.sentries[0].route.as_mut().unwrap().waypoints[1].x = 200.0;
        for _ in 0..3 { manager.tick_sentries(&mut state, |_| false, 0.05); }
        let checkpoint = pb::Snapshot { sentry_orders: manager.sentries.clone(), entities: state.entities.clone(), ..Default::default() };
        let mut decoded = pb::Snapshot::decode(checkpoint.encode_to_vec().as_slice()).unwrap();
        let saved = decoded.sentry_orders.remove(0);
        assert_eq!(saved.anchor_speed, 60.0);
        let (mut restored, mut restored_state) = sentry_fixture();
        restored.entity_types = manager.entity_types.clone();
        restored_state.entities = decoded.entities;
        restored.sentries = vec![recover_sentry_order(saved, &restored_state.entities, &restored.entity_types).unwrap()];
        manager.tick_sentries(&mut state, |_| false, 0.05);
        restored.tick_sentries(&mut restored_state, |_| false, 0.05);
        assert_eq!(restored_state.entities, state.entities);
        assert_eq!(restored.sentries, manager.sentries);
        assert_eq!(restored.sentries[0].anchor_speed, 80.0);
        let mut old = checkpoint.sentry_orders[0].clone();
        old.anchor_speed = 0.0;
        let old = pb::SentryOrderState::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(old.anchor_speed, 0.0);
        restored_state.entities = checkpoint.entities;
        restored.sentries = vec![recover_sentry_order(old, &restored_state.entities, &restored.entity_types).unwrap()];
        restored.tick_sentries(&mut restored_state, |_| false, 0.05);
        assert_eq!(restored.sentries[0].anchor_speed, 20.0);
        assert_eq!(restored.sentries[0].anchor.unwrap().x, 7.0);
    }

    #[test]
    fn suspension_preserves_combat_motion_and_navigation_anchor() {
        let (mut manager, mut state) = sentry_fixture();
        manager.sentries[0].anchor_speed = 10.0;
        let anchor = manager.sentries[0].anchor;
        let route = manager.sentries[0].route.clone();
        manager.prepare_sentries(&HashMap::from([(1, 99)]), 0.05);
        state.entities[0].vel = Some(pb::Vec2 { x: 8.0, y: 0.0 });
        manager.follow_targets(&mut state, 10.0, 0.05);
        manager.advance_ordinary_entities(&mut state, 0.05);
        assert_eq!(state.entities[0].pos.unwrap().x, 0.0);
        manager.tick_sentries(&mut state, |id| id == 1, 0.05);
        assert_eq!(state.entities[0].pos.unwrap().x, 0.4);
        assert_eq!(state.entities[0].vel.unwrap().x, 8.0);
        assert_eq!(manager.sentries[0].phase, pb::SentryPhase::Engaged as i32);
        assert_eq!(manager.sentries[0].anchor, anchor);
        assert_eq!(manager.sentries[0].route, route);
        assert_eq!(manager.sentries[0].anchor_speed, 0.0);
    }
}
