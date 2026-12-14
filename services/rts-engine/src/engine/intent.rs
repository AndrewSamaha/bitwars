use std::collections::HashMap;

use tracing::{info, warn};

use crate::content::EntityTypeDef;
use crate::engine::state::GameState;
use crate::pb;

/// Pure envelope gate, shared by ingress and service-free command regressions.
/// Legacy seq=0 skips ordering only; duplicate command IDs still cannot mutate twice.
pub(super) fn envelope_identity_rejection(client_seq: u64, last_seq: Option<u64>, duplicate: bool) -> Option<pb::LifecycleReason> {
    if client_seq > 0 && last_seq.is_some_and(|last| client_seq <= last) {
        Some(pb::LifecycleReason::OutOfOrder)
    } else if duplicate {
        Some(pb::LifecycleReason::Duplicate)
    } else {
        None
    }
}

#[derive(Clone)]
pub struct IntentMetadata {
    /// Entity associated with lifecycle events (zero only for shared-command roots).
    pub entity_id: u64,
    pub intent_id: Vec<u8>,
    pub client_cmd_id: Vec<u8>,
    pub player_id: String,
    pub protocol_version: u32,
    pub server_tick: u64,
    pub policy: pb::IntentPolicy,
}

pub struct ActiveIntent {
    pub action: pb::ActionState,
    pub metadata: IntentMetadata,
}

/// Result of claiming an active action slot. Move route edits use a separate path.
pub struct ActivationOutcome {
    /// Intents that were canceled by this activation (REPLACE_ACTIVE preemption).
    pub canceled: Vec<(u64, IntentMetadata, Option<pb::ColonizeRejectionDetail>)>,
    /// The intent was started: (entity_id, metadata). None if rejected.
    pub started: Option<(u64, IntentMetadata)>,
    /// True if the intent was rejected because the entity already has an active intent
    /// and the policy does not allow preemption (APPEND / CLEAR_THEN_APPEND when busy).
    pub rejected_busy: bool,
}

/// One active action per entity, with server-owned routes for ordinary Move.
///
/// Integrate with Engine by calling `try_activate` during intent ingestion,
/// then `follow_targets` before `integrate()` each tick.
pub struct IntentManager {
    pub(super) current_action: HashMap<u64, ActiveIntent>,
    pub convoys: Vec<pb::ConvoyOrderState>,
    pub(super) dirty_convoys: std::collections::HashSet<Vec<u8>>,
    pub(super) unpublished_convoys: std::collections::HashSet<Vec<u8>>,
    pub(super) published_convoys: HashMap<Vec<u8>, String>,
    pub(super) persisted_convoys: HashMap<Vec<u8>, pb::ConvoyOrderState>,
    // Possible external presence survives lost replies and live-root retirement.
    // These contain identities only, never a second authoritative route.
    pub(super) convoy_persistence_roots: std::collections::HashSet<Vec<u8>>,
    pub(super) convoy_publication_roots: HashMap<Vec<u8>, String>,
    pub(super) escorts: Vec<pb::EscortOrderState>,
    pub(super) published_escorts: HashMap<Vec<u8>, pb::EscortOrderState>,
    pub(super) persisted_escorts: HashMap<Vec<u8>, pb::EscortOrderState>,
    pub(super) sentries: Vec<pb::SentryOrderState>,
    pub(super) published_sentries: HashMap<Vec<u8>, pb::SentryOrderState>,
    pub(super) persisted_sentries: HashMap<Vec<u8>, pb::SentryOrderState>,
    pub(super) published_move_orders: HashMap<u64, pb::MoveOrderState>,
    pub(super) move_route_last_cmd: HashMap<u64, Vec<u8>>,
    pub(super) move_routes: HashMap<u64, pb::NavigationRoute>,
    pub(super) changed_move_routes: std::collections::HashSet<u64>,
    /// Move steps clamped to their stop boundary this tick, for projectile sweeps.
    clamped_move_motions: HashMap<u64, crate::combat::ClampedMove>,
    /// M4: per-entity-type definitions for speed/stop_radius lookups.
    pub(super) entity_types: HashMap<String, EntityTypeDef>,
    default_stop_radius: f32,
    pub(super) default_speed: f32,
}

impl IntentManager {
    pub fn new(
        entity_types: HashMap<String, EntityTypeDef>,
        default_stop_radius: f32,
        default_speed: f32,
    ) -> Self {
        Self {
            current_action: HashMap::new(),
            convoys: Vec::new(),
            dirty_convoys: Default::default(),
            unpublished_convoys: Default::default(),
            published_convoys: Default::default(),
            persisted_convoys: Default::default(),
            convoy_persistence_roots: Default::default(),
            convoy_publication_roots: Default::default(),
            escorts: Vec::new(),
            published_escorts: HashMap::new(),
            persisted_escorts: HashMap::new(),
            sentries: Vec::new(),
            published_sentries: HashMap::new(),
            persisted_sentries: HashMap::new(),
            move_routes: HashMap::new(),
            published_move_orders: HashMap::new(),
            move_route_last_cmd: HashMap::new(),
            changed_move_routes: std::collections::HashSet::new(),
            clamped_move_motions: HashMap::new(),
            entity_types,
            default_stop_radius,
            default_speed,
        }
    }

    /// Resolve stop_radius for a given entity type (fallback to default).
    fn resolve_stop_radius(&self, entity_type_id: &str) -> f32 {
        if entity_type_id.is_empty() {
            return self.default_stop_radius;
        }
        self.entity_types
            .get(entity_type_id)
            .map(|def| def.stop_radius)
            .unwrap_or(self.default_stop_radius)
    }

    /// Resolve speed for a given entity type (fallback to default).
    fn resolve_speed(&self, entity_type_id: &str) -> f32 {
        if entity_type_id.is_empty() {
            return self.default_speed;
        }
        self.entity_types
            .get(entity_type_id)
            .map(|def| def.speed)
            .unwrap_or(self.default_speed)
    }

    fn intent_entity_id(intent: &pb::Intent) -> Option<u64> {
        match intent.kind.as_ref()? {
            pb::intent::Kind::Move(m) => Some(m.entity_id),
            pb::intent::Kind::Attack(a) => Some(a.entity_id),
            pb::intent::Kind::Build(b) => Some(b.entity_id),
            pb::intent::Kind::Collect(c) => Some(c.entity_id),
            pb::intent::Kind::Repair(r) => Some(r.entity_id),
            pb::intent::Kind::Upgrade(u) => Some(u.entity_id),
            pb::intent::Kind::Research(r) => Some(r.entity_id),
            pb::intent::Kind::Deliver(d) => Some(d.entity_id),
            pb::intent::Kind::Resupply(r) => Some(r.entity_id),
            pb::intent::Kind::Colonize(c) => Some(c.entity_id),
        }
    }

    /// Try to activate an intent for the target entity.
    ///
    /// Activation rules (edits of an active Move route are handled separately):
    /// - `REPLACE_ACTIVE` (or unspecified): cancel current intent (if any), start new.
    /// - `APPEND` / `CLEAR_THEN_APPEND`: reject with `ENTITY_BUSY` if entity already
    ///   has an active intent. Client should not send these while entity is busy.
    /// - Any policy when entity is idle: start immediately.
    pub fn try_activate(
        &mut self,
        intent: pb::Intent,
        metadata: IntentMetadata,
        entity_type_id: &str,
    ) -> ActivationOutcome {
        self.try_activate_with_role(intent, metadata, entity_type_id, false)
    }

    /// Group members hold a Move action for lifecycle tracking, but their
    /// formation or escort order owns movement instead of an individual route.
    pub(super) fn try_activate_group_member(
        &mut self,
        intent: pb::Intent,
        metadata: IntentMetadata,
        entity_type_id: &str,
    ) -> ActivationOutcome {
        self.try_activate_with_role(intent, metadata, entity_type_id, true)
    }

    /// Commit derived passive-system eligibility with the action slot, before
    /// callers perform any persistence or lifecycle publication.
    pub(super) fn activate_in_world(
        &mut self,
        entities: &mut [pb::Entity],
        intent: pb::Intent,
        metadata: IntentMetadata,
        entity_type_id: &str,
        group_member: bool,
    ) -> ActivationOutcome {
        let outcome = if group_member {
            self.try_activate_group_member(intent, metadata, entity_type_id)
        } else {
            self.try_activate(intent, metadata, entity_type_id)
        };
        if let Some((id, _)) = &outcome.started {
            let kind = self.current_action.get(id).and_then(|active| match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Upgrade(_)) => Some("upgrade"),
                Some(pb::action_state::Exec::Colonize(_)) => Some("colonize"),
                _ => None,
            });
            if let Some(entity) = entities.iter_mut().find(|entity| entity.id == *id) {
                super::state::set_channel(entity, kind);
            }
        }
        outcome
    }

    fn try_activate_with_role(
        &mut self,
        intent: pb::Intent,
        metadata: IntentMetadata,
        entity_type_id: &str,
        group_member: bool,
    ) -> ActivationOutcome {
        let Some(entity_id) = Self::intent_entity_id(&intent) else {
            warn!("intent with no entity id, cannot activate");
            return ActivationOutcome {
                canceled: vec![],
                started: None,
                rejected_busy: false,
            };
        };

        if self.current_action.contains_key(&entity_id)
            && matches!(metadata.policy, pb::IntentPolicy::Append | pb::IntentPolicy::ClearThenAppend)
        {
            return ActivationOutcome {
                canceled: vec![],
                started: None,
                rejected_busy: true,
            };
        }

        // Construct and validate the entire route before replacing any active order.
        let move_route = if !group_member {
            if let Some(pb::intent::Kind::Move(mov)) = intent.kind.as_ref() {
                match mov.target.and_then(|target| pb::NavigationRoute::move_via(&mov.via, target).ok()) {
                    Some(route) => Some(route),
                    None => return ActivationOutcome {
                        canceled: vec![],
                        started: None,
                        rejected_busy: false,
                    },
                }
            } else {
                None
            }
        } else {
            None
        };

        let mut canceled = Vec::new();

        match metadata.policy {
            pb::IntentPolicy::Unspecified | pb::IntentPolicy::ReplaceActive => {
                // Cancel current if present, then start new
                if let Some(active) = self.current_action.remove(&entity_id) {
                    log_cancel(&active.metadata, entity_id, "replace_active");
                    let detail = match active.action.exec {
                        Some(pb::action_state::Exec::Colonize(channel)) => Some(
                            super::colonize::rejection_detail(
                                Some(channel.planet_entity_id), pb::ColonizeRejectionReason::Interrupted,
                            ),
                        ),
                        _ => None,
                    };
                    canceled.push((entity_id, active.metadata, detail));
                }
            }
            pb::IntentPolicy::Append | pb::IntentPolicy::ClearThenAppend => {}
        }

        // Group actions use the shared formation mover, not individual routes.
        self.move_routes.remove(&entity_id);
        self.move_route_last_cmd.remove(&entity_id);
        if let Some(route) = move_route {
            self.move_route_last_cmd.insert(entity_id, metadata.client_cmd_id.clone());
            self.move_routes.insert(entity_id, route);
            self.changed_move_routes.insert(entity_id);
        }
        // Start the intent (M4: per-entity-type stop_radius)
        let stop_radius = self.resolve_stop_radius(entity_type_id);
        let mut action = make_action_state_from_intent(intent, stop_radius);
        if let (Some(route), Some(pb::action_state::Exec::Move(mov))) =
            (self.move_routes.get(&entity_id), action.exec.as_mut())
        {
            if let Some(motion) = mov.target.as_mut() {
                motion.target = route.destination();
            }
        }
        log_start(&metadata, &action, entity_id);
        let started_meta = metadata.clone();
        self.current_action
            .insert(entity_id, ActiveIntent { action, metadata });

        ActivationOutcome {
            canceled,
            started: Some((entity_id, started_meta)),
            rejected_busy: false,
        }
    }

    /// Advances current move actions by `dt` at a given `speed`.
    ///
    /// Applies overshoot clamping: if an entity's next step would carry it
    /// past the `stop_radius` boundary, the entity is snapped to the boundary
    /// and velocity is zeroed.  This prevents the classic oscillation pattern
    /// where a fast entity ping-pongs past the target.
    ///
    /// Returns metadata for intents that transitioned to FINISHED.
    pub fn follow_targets(
        &mut self,
        state: &mut GameState,
        _default_speed: f32,
        dt: f32,
    ) -> Vec<(u64, IntentMetadata)> {
        let mut finished: Vec<u64> = Vec::new();
        self.clamped_move_motions.clear();
        let mut clamped_motions: Vec<(u64, crate::combat::ClampedMove)> = Vec::new();

        let mut members: std::collections::HashSet<u64> = self.convoys.iter()
            .flat_map(|order| order.slots.iter().map(|slot| slot.entity_id)).collect();
        members.extend(self.sentry_member_ids());
        members.extend(self.escort_member_ids());
        for (eid, active) in self.current_action.iter_mut() {
            if members.contains(eid) {
                // Convoy positions are advanced as a group after ordinary physics.
                if let Some(entity) = find_entity_mut(state, *eid) {
                    entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
                }
                continue;
            }
            match active.action.exec.as_mut() {
                Some(pb::action_state::Exec::Move(mov)) => {
                    let Some(mt) = mov.target.as_ref() else {
                        warn!("follow_targets: missing MotionTarget for entity id {}", eid);
                        finished.push(*eid);
                        continue;
                    };
                    let Some(to) = mt.target.as_ref() else {
                        warn!("follow_targets: missing target Vec2 for entity id {}", eid);
                        finished.push(*eid);
                        continue;
                    };
                    let stop_r = mt.stop_radius;
                    if let Some(entity) = find_entity_mut(state, *eid) {
                        // M4: per-entity-type speed (inlined to avoid borrow conflict)
                        let speed = if entity.entity_type_id.is_empty() {
                            self.default_speed
                        } else {
                            self.entity_types
                                .get(&entity.entity_type_id)
                                .map(|def| def.speed)
                                .unwrap_or(self.default_speed)
                        };

                        let pos = entity.pos.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                        let vel = entity.vel.get_or_insert(pb::Vec2 { x: 0.0, y: 0.0 });
                        let dx = to.x - pos.x;
                        let dy = to.y - pos.y;
                        let dist2 = dx * dx + dy * dy;
                        let sr2 = stop_r * stop_r;
                        if dist2 <= sr2 {
                            vel.x = 0.0;
                            vel.y = 0.0;
                            finished.push(*eid);
                        } else {
                            let dist = dist2.sqrt();
                            let dir_x = dx / dist;
                            let dir_y = dy / dist;
                            let effective_dist = dist - stop_r;
                            let step = speed * dt;
                            if step >= effective_dist {
                                // Overshoot prevention: snap to stop boundary
                                // and arrive immediately.  Without this clamp a
                                // fast entity would ping-pong past the target.
                                let previous = *pos;
                                pos.x = to.x - dir_x * stop_r;
                                pos.y = to.y - dir_y * stop_r;
                                let fraction = if step > 0.0 {
                                    f64::from((effective_dist / step).clamp(0.0, 1.0))
                                } else {
                                    1.0
                                };
                                clamped_motions.push((*eid, crate::combat::ClampedMove {
                                    start: previous,
                                    stop: *pos,
                                    fraction,
                                }));
                                vel.x = 0.0;
                                vel.y = 0.0;
                                finished.push(*eid);
                            } else {
                                vel.x = dir_x * speed;
                                vel.y = dir_y * speed;
                            }
                        }
                    } else {
                        warn!("follow_targets: entity id {} not found", eid);
                        finished.push(*eid);
                    }
                }
                // Colonization is a channel owned by the engine's channel
                // advance. It never moves and must never be finished here, so
                // it is deliberately absent from `finished`.
                Some(pb::action_state::Exec::Colonize(_)) => {}
                _ => {}
            }
        }

        for (entity_id, motion) in clamped_motions {
            self.clamped_move_motions.insert(entity_id, motion);
        }

        let mut notifications = Vec::with_capacity(finished.len());
        for eid in finished {
            if let Some(route) = self.move_routes.get_mut(&eid) {
                if state.entities.iter().any(|entity| entity.id == eid) && route.advance() {
                    if let Some(active) = self.current_action.get_mut(&eid) {
                        if let Some(pb::action_state::Exec::Move(mov)) = active.action.exec.as_mut() {
                            if let Some(target) = mov.target.as_mut() { target.target = route.destination(); }
                        }
                    }
                    self.changed_move_routes.insert(eid);
                    continue;
                }
            }
            self.move_routes.remove(&eid);
            self.move_route_last_cmd.remove(&eid);
            if let Some(active) = self.current_action.remove(&eid) {
                log_finish(&active.metadata, &active.action, eid);
                notifications.push((eid, active.metadata));
            }
        }
        notifications
    }

    /// Read-only view of active intents (M1: no server-side queues).
    pub fn active_intents(&self) -> &HashMap<u64, ActiveIntent> {
        &self.current_action
    }

    /// Move steps clamped during the most recent [`Self::follow_targets`].
    pub(crate) fn clamped_move_motions(&self) -> &HashMap<u64, crate::combat::ClampedMove> {
        &self.clamped_move_motions
    }

    /// Return the maintained collection assignment for an entity, if it is
    /// currently collecting. Used by the engine to apply reassignment rules
    /// before REPLACE_ACTIVE removes the old action.
    pub fn active_collect_assignment(&self, entity_id: u64) -> Option<(String, bool)> {
        let active = self.current_action.get(&entity_id)?;
        match active.action.exec.as_ref()? {
            pb::action_state::Exec::Collect(state) => {
                Some((state.resource_type_id.clone(), state.nearest_compatible))
            }
            _ => None,
        }
    }

    /// Mutable active actions for authoritative systems that advance channels
    /// such as construction.
    pub fn active_intents_mut(&mut self) -> &mut HashMap<u64, ActiveIntent> {
        &mut self.current_action
    }

    pub fn collection_orders_for_snapshot(&self) -> Vec<pb::CollectionOrderState> {
        let mut orders: Vec<_> = self.current_action.values().filter_map(|active| {
            match active.action.exec.as_ref()? {
                pb::action_state::Exec::Collect(state) if state.travel_plan.is_some() => Some(pb::CollectionOrderState {
                    client_cmd_id: active.metadata.client_cmd_id.clone(),
                    state: Some(state.clone()),
                }),
                _ => None,
            }
        }).collect();
        orders.sort_by_key(|order| order.state.as_ref().map_or(0, |state| state.entity_id));
        orders
    }

    /// Finish a non-movement action after its authoritative system completes it.
    pub fn finish(&mut self, entity_id: u64) -> Option<IntentMetadata> {
        self.move_routes.remove(&entity_id);
        self.move_route_last_cmd.remove(&entity_id);
        let active = self.current_action.remove(&entity_id)?;
        log_finish(&active.metadata, &active.action, entity_id);
        Some(active.metadata)
    }
}

fn make_action_state_from_intent(intent: pb::Intent, default_stop_radius: f32) -> pb::ActionState {
    let mut exec: Option<pb::action_state::Exec> = None;
    if let Some(kind) = intent.kind.as_ref() {
        match kind {
            pb::intent::Kind::Move(m) => {
                let move_state = pb::MoveState {
                    target: Some(pb::MotionTarget {
                        target: m.target.clone(),
                        stop_radius: default_stop_radius,
                    }),
                };
                exec = Some(pb::action_state::Exec::Move(move_state));
            }
            pb::intent::Kind::Attack(a) => {
                let attack_state = pb::AttackState {
                    target_id: a.target_id,
                    last_known_pos: None,
                };
                exec = Some(pb::action_state::Exec::Attack(attack_state));
            }
            pb::intent::Kind::Build(b) => {
                let build_state = pb::BuildState {
                    blueprint_id: b.blueprint_id.clone(),
                    location: b.location.clone(),
                    progress: 0.0,
                };
                exec = Some(pb::action_state::Exec::Build(build_state));
            }
            pb::intent::Kind::Upgrade(u) => {
                exec = Some(pb::action_state::Exec::Upgrade(pb::UpgradeState {
                    target_entity_type_id: u.target_entity_type_id.clone(),
                    progress: 0.0,
                }));
            }
            pb::intent::Kind::Research(r) => {
                exec = Some(pb::action_state::Exec::Research(pb::ResearchState {
                    technology_id: r.technology_id.clone(),
                    progress: 0.0,
                }));
            }
            pb::intent::Kind::Collect(c) => {
                let collect_state = pb::CollectState {
                    entity_id: c.entity_id,
                    resource_type_id: c.resource_type_id.clone(),
                    nearest_compatible: c.nearest_compatible,
                    travel_plan: c.travel_plan.clone(),
                    returning_to_depot: c.travel_plan.as_ref().is_some_and(|plan| plan.initial_to_depot),
                    ..Default::default()
                };
                exec = Some(pb::action_state::Exec::Collect(collect_state));
            }
            pb::intent::Kind::Resupply(r) => {
                exec = Some(pb::action_state::Exec::Resupply(r.clone()));
            }
            pb::intent::Kind::Deliver(d) => {
                exec = Some(pb::action_state::Exec::Deliver(pb::DeliverState {
                    target_id: d.target_id,
                    resource_type_ids: d.resource_type_ids.clone(),
                    donor_id: d.donor_id,
                    returning_to_donor: d.donor_id != 0,
                    retry_tick: 0,
                }));
            }
            pb::intent::Kind::Repair(r) => {
                exec = Some(pb::action_state::Exec::Repair(pb::RepairState {
                    target_id: r.target_id,
                }));
            }
            pb::intent::Kind::Colonize(c) => {
                exec = Some(pb::action_state::Exec::Colonize(pb::ColonizeState {
                    planet_entity_id: c.planet_entity_id,
                    progress: 0.0,
                }));
            }
        }
    } else {
        warn!("intent had no kind; ignoring");
    }
    pb::ActionState {
        intent: Some(intent),
        exec,
    }
}

fn find_entity_mut<'a>(state: &'a mut GameState, id: u64) -> Option<&'a mut pb::Entity> {
    state.entities.iter_mut().find(|e| e.id == id)
}

fn trace_start(metadata: &IntentMetadata, kind: &str, entity_id: u64) {
    info!(
        entity_id,
        intent_id = %format_uuid(&metadata.intent_id),
        client_cmd_id = %format_uuid(&metadata.client_cmd_id),
        player_id = %metadata.player_id,
        "start intent={kind}"
    );
}

fn log_start(metadata: &IntentMetadata, action: &pb::ActionState, entity_id: u64) {
    let kind = match action.exec.as_ref() {
        Some(pb::action_state::Exec::Move(_)) => "Move",
        Some(pb::action_state::Exec::Attack(_)) => "Attack",
        Some(pb::action_state::Exec::Build(_)) => "Build",
        Some(pb::action_state::Exec::Collect(_)) => "Collect",
        Some(pb::action_state::Exec::Repair(_)) => "Repair",
        Some(pb::action_state::Exec::Upgrade(_)) => "Upgrade",
        Some(pb::action_state::Exec::Research(_)) => "Research",
        Some(pb::action_state::Exec::Deliver(d)) => if d.donor_id == 0 { "Deliver" } else { "Transport" },
        Some(pb::action_state::Exec::Resupply(_)) => "Resupply",
        Some(pb::action_state::Exec::Colonize(_)) => "Colonize",
        None => "Unknown",
    };
    trace_start(metadata, kind, entity_id);
}

fn log_finish(metadata: &IntentMetadata, action: &pb::ActionState, entity_id: u64) {
    let kind = match action.exec.as_ref() {
        Some(pb::action_state::Exec::Move(_)) => "Move",
        Some(pb::action_state::Exec::Attack(_)) => "Attack",
        Some(pb::action_state::Exec::Build(_)) => "Build",
        Some(pb::action_state::Exec::Collect(_)) => "Collect",
        Some(pb::action_state::Exec::Repair(_)) => "Repair",
        Some(pb::action_state::Exec::Upgrade(_)) => "Upgrade",
        Some(pb::action_state::Exec::Research(_)) => "Research",
        Some(pb::action_state::Exec::Deliver(d)) => if d.donor_id == 0 { "Deliver" } else { "Transport" },
        Some(pb::action_state::Exec::Resupply(_)) => "Resupply",
        Some(pb::action_state::Exec::Colonize(_)) => "Colonize",
        None => "Unknown",
    };
    info!(
        entity_id,
        intent_id = %format_uuid(&metadata.intent_id),
        client_cmd_id = %format_uuid(&metadata.client_cmd_id),
        player_id = %metadata.player_id,
        "finish intent={kind}"
    );
}

fn log_cancel(metadata: &IntentMetadata, entity_id: u64, ctx: &str) {
    info!(
        entity_id,
        intent_id = %format_uuid(&metadata.intent_id),
        client_cmd_id = %format_uuid(&metadata.client_cmd_id),
        player_id = %metadata.player_id,
        context = %ctx,
        "cancel intent"
    );
}

pub(crate) fn format_uuid(bytes: &[u8]) -> String {
    if bytes.len() == 16 {
        if let Ok(uuid) = uuid::Uuid::from_slice(bytes) {
            return uuid.to_string();
        }
    }
    hex::encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::state::GameState;
    use crate::pb;

    fn make_move_intent(entity_id: u64, target: (f32, f32)) -> pb::Intent {
        pb::Intent {
            kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                entity_id,
                target: Some(pb::Vec2 {
                    x: target.0,
                    y: target.1,
                }),
                via: Vec::new(),
                client_cmd_id: String::new(),
                player_id: String::new(),
            })),
        }
    }

    fn make_collect_intent(entity_id: u64) -> pb::Intent {
        pb::Intent {
            kind: Some(pb::intent::Kind::Collect(pb::CollectIntent {
                entity_id,
                client_cmd_id: String::new(),
                player_id: String::new(),
                resource_type_id: String::new(),
                nearest_compatible: true,
                travel_plan: None,
            })),
        }
    }

    fn make_metadata(intent_id_byte: u8, policy: pb::IntentPolicy) -> IntentMetadata {
        make_metadata_for(0, intent_id_byte, policy)
    }

    /// Production fills `entity_id` from the envelope target before activation, so
    /// tests that assert on finished metadata must supply the acting entity.
    fn make_metadata_for(entity_id: u64, intent_id_byte: u8, policy: pb::IntentPolicy) -> IntentMetadata {
        IntentMetadata {
            entity_id,
            intent_id: vec![intent_id_byte; 16],
            client_cmd_id: vec![intent_id_byte + 1; 16],
            player_id: "tester".into(),
            protocol_version: 1,
            server_tick: 0,
            policy,
        }
    }

    #[test]
    fn replace_active_cancels_current_and_starts_new() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 7_u64;

        // First, activate an intent
        let first_intent = make_move_intent(entity_id, (10.0, 5.0));
        let first_meta = make_metadata(1, pb::IntentPolicy::ReplaceActive);
        let outcome = manager.try_activate(first_intent, first_meta.clone(), "");
        assert!(outcome.started.is_some());
        assert!(outcome.canceled.is_empty());
        assert!(!outcome.rejected_busy);

        // Now replace it
        let second_intent = make_move_intent(entity_id, (20.0, -4.0));
        let second_meta = make_metadata(2, pb::IntentPolicy::ReplaceActive);
        let outcome = manager.try_activate(second_intent, second_meta, "");
        assert!(outcome.started.is_some());
        assert_eq!(outcome.canceled.len(), 1, "first intent should be canceled");
        assert_eq!(outcome.canceled[0].0, entity_id);
        assert_eq!(outcome.canceled[0].1.intent_id, first_meta.intent_id);
        assert!(!outcome.rejected_busy);
    }

    #[test]
    fn append_rejects_when_entity_busy() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 3_u64;

        // Activate first intent
        let first = make_move_intent(entity_id, (1.0, 1.0));
        let first_meta = make_metadata(1, pb::IntentPolicy::ReplaceActive);
        let outcome = manager.try_activate(first, first_meta, "");
        assert!(outcome.started.is_some());

        // Try APPEND while busy -> should be rejected
        let second = make_move_intent(entity_id, (2.0, 2.0));
        let second_meta = make_metadata(2, pb::IntentPolicy::Append);
        let outcome = manager.try_activate(second, second_meta, "");
        assert!(outcome.started.is_none());
        assert!(
            outcome.rejected_busy,
            "APPEND should be rejected when entity is busy"
        );
        assert!(outcome.canceled.is_empty());
    }

    #[test]
    fn clear_then_append_rejects_when_entity_busy() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 3_u64;

        // Activate first intent
        let first = make_move_intent(entity_id, (1.0, 1.0));
        let first_meta = make_metadata(1, pb::IntentPolicy::ReplaceActive);
        manager.try_activate(first, first_meta, "");

        // Try CLEAR_THEN_APPEND while busy -> should be rejected
        let second = make_move_intent(entity_id, (5.0, 5.0));
        let second_meta = make_metadata(2, pb::IntentPolicy::ClearThenAppend);
        let outcome = manager.try_activate(second, second_meta, "");
        assert!(outcome.started.is_none());
        assert!(outcome.rejected_busy);
    }

    #[test]
    fn append_starts_when_entity_idle() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 5_u64;

        // Entity has no active intent; APPEND should start immediately
        let intent = make_move_intent(entity_id, (10.0, 10.0));
        let meta = make_metadata(1, pb::IntentPolicy::Append);
        let outcome = manager.try_activate(intent, meta, "");
        assert!(outcome.started.is_some());
        assert!(!outcome.rejected_busy);
        assert!(outcome.canceled.is_empty());
    }

    #[test]
    fn lifecycle_immediate_finish_at_target() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 11_u64;
        let metadata = make_metadata(3, pb::IntentPolicy::ReplaceActive);
        let move_intent = make_move_intent(entity_id, (0.0, 0.0));

        // Activate immediately (no queue)
        let outcome = manager.try_activate(move_intent, metadata.clone(), "");
        assert!(outcome.started.is_some());
        assert_eq!(outcome.started.as_ref().unwrap().0, entity_id);

        // Entity is already at (0,0), target is (0,0) -> should finish immediately
        let mut state = GameState { discovered_entities: Default::default(), generation: Default::default(),
            tick: 0,
            entities: vec![pb::Entity {
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: None,
                id: entity_id,
                entity_type_id: String::new(),
                pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                force: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                owner_player_id: String::new(),
                health: 100.0,
            }],
            technologies: Default::default(),
        };

        let finished = manager.follow_targets(&mut state, 5.0, 0.016);
        assert_eq!(
            finished.len(),
            1,
            "intent should complete immediately at target"
        );
        assert_eq!(finished[0].0, entity_id);
        assert_eq!(finished[0].1.intent_id, metadata.intent_id);
    }

    #[test]
    fn clamped_move_records_pre_snap_path_for_projectile_sweeps() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 21_u64;
        let outcome = manager.try_activate(
            make_move_intent(entity_id, (0.0, 0.0)),
            make_metadata(4, pb::IntentPolicy::ReplaceActive),
            "",
        );
        assert!(outcome.started.is_some());
        let mut state = GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            entities: vec![pb::Entity {
                id: entity_id,
                pos: Some(pb::Vec2 { x: 0.0, y: 10.0 }),
                vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                owner_player_id: "p1".into(),
                health: 100.0,
                ..Default::default()
            }],
            technologies: Default::default(),
        };

        manager.follow_targets(&mut state, 90.0, 0.2);
        assert_eq!(state.entities[0].pos.unwrap().y, 0.75);
        let motion = manager.clamped_move_motions()[&entity_id];
        assert_eq!(motion.start.y, 10.0);
        assert_eq!(motion.stop.y, 0.75);
        assert!((motion.fraction - 9.25 / 18.0).abs() < 1e-6);
    }

    #[test]
    fn collect_intent_stays_active_until_replaced() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let entity_id = 17_u64;
        let metadata = make_metadata(9, pb::IntentPolicy::ReplaceActive);
        let collect_intent = make_collect_intent(entity_id);

        let outcome = manager.try_activate(collect_intent, metadata.clone(), "");
        assert!(outcome.started.is_some());
        assert!(!outcome.rejected_busy);

        let mut state = GameState { discovered_entities: Default::default(), generation: Default::default(),
            tick: 0,
            entities: vec![pb::Entity {
                supply: None,
                projectile: None,
                resource_deposit: None,
                resources: None,
                id: entity_id,
                entity_type_id: "worker".into(),
                pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                vel: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                force: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                owner_player_id: "p1".into(),
                health: 100.0,
            }],
            technologies: Default::default(),
        };

        let finished = manager.follow_targets(&mut state, 5.0, 0.016);
        assert!(
            finished.is_empty(),
            "collect should remain active (maintained intent)"
        );
        assert!(
            manager.active_intents().contains_key(&entity_id),
            "collect intent should stay active until replaced/canceled"
        );
    }

    #[test]
    fn repair_intent_preserves_its_target() {
        let action = make_action_state_from_intent(
            pb::Intent {
                kind: Some(pb::intent::Kind::Repair(pb::RepairIntent {
                    entity_id: 17,
                    target_id: 42,
                    client_cmd_id: String::new(),
                    player_id: String::new(),
                })),
            },
            0.75,
        );
        assert!(matches!(
            action.exec,
            Some(pb::action_state::Exec::Repair(pb::RepairState {
                target_id: 42
            }))
        ));
    }

    #[test]
    fn colonize_intent_starts_a_targeted_channel_without_advancing_it() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        let intent = pb::Intent {
            kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
                entity_id: 4,
                planet_entity_id: 9,
            })),
        };

        let outcome = manager.try_activate(
            intent,
            make_metadata(4, pb::IntentPolicy::ReplaceActive),
            "habitat",
        );
        assert!(outcome.started.is_some(), "protocol seam accepts the intent structurally");
        assert!(!outcome.rejected_busy);

        let active = manager
            .active_intents()
            .get(&4)
            .expect("colonize action is active");
        let Some(pb::action_state::Exec::Colonize(state)) = active.action.exec.as_ref() else {
            panic!("colonize action state missing");
        };
        assert_eq!(state.planet_entity_id, 9);
        assert_eq!(state.progress, 0.0);

        // The seam owns no channel timing: eligibility, range revalidation, and
        // completion land with the engine integration task. Advancing ticks must
        // not finish or panic on the placeholder action.
        let mut state = GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            entities: vec![pb::Entity {
                id: 4,
                entity_type_id: "habitat".into(),
                owner_player_id: "tester".into(),
                health: 400.0,
                pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                ..Default::default()
            }],
            technologies: Default::default(),
        };
        let finished = manager.follow_targets(&mut state, 90.0, 1.0);
        assert!(finished.is_empty());
        assert!(manager.active_intents().contains_key(&4));
    }

    /// The channel owns no move route, so `follow_targets` must never treat it
    /// as an arrived Move: it survives every tick and only the conversion path
    /// (engine integration) may finish it with a lifecycle completion.
    #[test]
    fn colonize_channel_survives_many_ticks_without_finishing() {
        let mut manager = IntentManager::new(HashMap::new(), 0.75, 90.0);
        manager.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
                    entity_id: 4,
                    planet_entity_id: 9,
                })),
            },
            make_metadata_for(4, 4, pb::IntentPolicy::ReplaceActive),
            "habitat",
        );
        let mut state = GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            entities: vec![pb::Entity {
                id: 4,
                entity_type_id: "habitat".into(),
                owner_player_id: "tester".into(),
                health: 400.0,
                pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
                ..Default::default()
            }],
            technologies: Default::default(),
        };
        for tick in 0..600 {
            state.tick = tick;
            let finished = manager.follow_targets(&mut state, 90.0, 0.25);
            assert!(
                finished.is_empty(),
                "colonize must not finish through follow_targets on tick {tick}"
            );
            assert!(manager.active_intents().contains_key(&4));
            // The placeholder channel does not move its actor either.
            assert_eq!(state.entities[0].pos, Some(pb::Vec2 { x: 0.0, y: 0.0 }));
        }
        assert_eq!(
            manager.active_intents()[&4].action.exec,
            Some(pb::action_state::Exec::Colonize(pb::ColonizeState {
                planet_entity_id: 9,
                progress: 0.0,
            }))
        );
        // Only the engine's explicit completion path finishes the channel, and
        // the intent it reports is the colonize one.
        let metadata = manager.finish(4).expect("explicit completion removes the channel");
        assert_eq!(metadata.entity_id, 4, "finished channel reports its acting habitat");
        assert_eq!(metadata.intent_id, vec![4_u8; 16]);
        assert!(manager.active_intents().is_empty());
    }
}
