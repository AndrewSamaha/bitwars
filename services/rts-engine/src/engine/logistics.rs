//! Physical depot stock, stable local associations, and atomic single-source payments.
use super::{pb, resource_amount, set_resource_amount, state::channel_inactive, EntityTypeDef};
use crate::content::ContentPack;
use std::collections::HashMap;

/// Discard physical inventory without changing orders, motion, or depot assignments.
pub(super) fn jettison_cargo(
    entities: &mut [pb::Entity], content: &ContentPack, player: &str, actor_id: u64,
) -> Result<(), pb::LifecycleReason> {
    let actor = entities.iter_mut().find(|e| e.id == actor_id && e.health > 0.0)
        .ok_or(pb::LifecycleReason::InvalidTarget)?;
    if actor.owner_player_id != player { return Err(pb::LifecycleReason::NotOwned); }
    if channel_inactive(actor) { return Err(pb::LifecycleReason::EntityBusy); }
    let def = content.get(&actor.entity_type_id).ok_or(pb::LifecycleReason::InvalidTarget)?;
    if def.depot || def.speed <= 0.0 || !def.max_capacity.values().any(|capacity| *capacity > 0.0) {
        return Err(pb::LifecycleReason::InvalidTarget);
    }
    // Preserve presence: an empty inventory must serialize as an explicit delta clear.
    actor.resources.get_or_insert_with(Default::default).resources.clear();
    Ok(())
}

fn is_hub(entity: &pb::Entity, content: &ContentPack) -> bool {
    content.get(&entity.entity_type_id)
        .is_some_and(|def| def.depot && def.shareable_with_hub.is_empty())
}

/// Entity positions, ownership, and types are stable throughout one operation pass.
/// Inventory is not: always read stock from `entities` when using these indices.
type StorageCandidates = HashMap<String, HashMap<String, Vec<usize>>>;

fn storage_candidates(entities: &[pb::Entity], content: &ContentPack) -> StorageCandidates {
    let mut candidates = StorageCandidates::new();
    for (index, entity) in entities.iter().enumerate() {
        if channel_inactive(entity) { continue; }
        let Some(def) = content.get(&entity.entity_type_id).filter(|def| def.depot) else {
            continue;
        };
        if def.shareable_with_hub.is_empty() { continue; }
        let by_resource = candidates.entry(entity.owner_player_id.clone()).or_default();
        for resource in &def.shareable_with_hub {
            by_resource.entry(resource.clone()).or_default().push(index);
        }
    }
    candidates
}

fn linked_container(
    hub: &pb::Entity, container: &pb::Entity, content: &ContentPack, resource: &str,
) -> bool {
    if !content.get(&container.entity_type_id)
        .is_some_and(|def| def.depot && def.shareable_with_hub.iter().any(|id| id.as_str() == resource))
        || channel_inactive(container) || container.health <= 0.0 || container.owner_player_id != hub.owner_player_id
    {
        return false;
    }
    let (Some(h), Some(c), Some(range)) = (hub.pos, container.pos,
        content.get(&hub.entity_type_id).map(|def| def.depot_range)) else { return false; };
    (h.x - c.x).powi(2) + (h.y - c.y).powi(2) <= range.powi(2)
}

/// Physical stock remains in containers until a hub pays a bill.
pub(super) fn available(
    entities: &[pb::Entity], content: &ContentPack, source: Option<u64>, resource: &str,
) -> f64 {
    available_indexed(entities, content, source, resource, None)
}

fn available_indexed(
    entities: &[pb::Entity], content: &ContentPack, source: Option<u64>, resource: &str,
    candidates: Option<&StorageCandidates>,
) -> f64 {
    let Some(hub) = source.and_then(|id| entities.iter().find(|e| e.id == id && e.health > 0.0)) else {
        return 0.0;
    };
    available_from_hub(entities, content, hub, resource, candidates)
}

fn available_from_hub(
    entities: &[pb::Entity], content: &ContentPack, hub: &pb::Entity, resource: &str,
    candidates: Option<&StorageCandidates>,
) -> f64 {
    if hub.supply.as_ref().is_some_and(|s| s.waiting_for == "colonize") { return 0.0; }
    let own = resource_amount(hub, resource);
    if !is_hub(hub, content) { return own; }
    let shared = if let Some(candidates) = candidates {
        candidates.get(&hub.owner_player_id).and_then(|by_resource| by_resource.get(resource))
            .into_iter().flatten()
            .filter(|&&i| linked_container(hub, &entities[i], content, resource))
            .map(|&i| resource_amount(&entities[i], resource))
            .sum::<f64>()
    } else {
        entities.iter()
            .filter(|e| linked_container(hub, e, content, resource))
            .map(|e| resource_amount(e, resource))
            .sum::<f64>()
    };
    own + shared
}

pub(super) fn eligible_depot(
    actor: &pb::Entity,
    depot: &pb::Entity,
    content: &ContentPack,
) -> bool {
    if channel_inactive(depot) || depot.health <= 0.0 || actor.owner_player_id != depot.owner_player_id {
        return false;
    }
    let Some(def) = content.get(&depot.entity_type_id).filter(|d| d.depot) else {
        return false;
    };
    let (Some(a), Some(b)) = (actor.pos, depot.pos) else {
        return false;
    };
    (a.x - b.x).powi(2) + (a.y - b.y).powi(2) <= def.depot_range.powi(2)
}

pub(super) fn depot_id(
    entities: &[pb::Entity],
    content: &ContentPack,
    actor: &pb::Entity,
) -> Option<u64> {
    if actor.supply.as_ref().is_some_and(|s| s.waiting_for == "colonize") { return None; }
    if content.get(&actor.entity_type_id).is_some_and(|d| d.depot) && actor.health > 0.0 {
        return Some(actor.id);
    }
    if let Some(id) = actor.supply.as_ref().map(|s| s.depot_id).filter(|id| *id != 0) {
        if let Some(depot) = entities.iter().find(|d| d.id == id && eligible_depot(actor, d, content)) {
            if is_hub(depot, content) || !entities.iter().any(|d| eligible_depot(actor, d, content) && is_hub(d, content)) {
                return Some(id);
            }
        }
    }
    if !crate::spawn_config::is_player_owner(&actor.owner_player_id) { return None; }
    let pos = actor.pos?;
    let hubs = entities.iter().any(|d| eligible_depot(actor, d, content) && is_hub(d, content));
    entities.iter().filter(|d| eligible_depot(actor, d, content) && (!hubs || is_hub(d, content)))
        .min_by(|a, b| {
            let distance = |e: &pb::Entity| {
                e.pos.map_or(f32::INFINITY, |p| {
                    (p.x - pos.x).powi(2) + (p.y - pos.y).powi(2)
                })
            };
            distance(a)
                .total_cmp(&distance(b))
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|d| d.id)
}

/// Keep a funded association; otherwise choose the nearest depot that can pay
/// the entire operating bill. Depots continue to fund themselves.
fn operating_depot_id(
    entities: &[pb::Entity],
    content: &ContentPack,
    actor: &pb::Entity,
    costs: &HashMap<String, f32>,
    candidates: Option<&StorageCandidates>,
) -> Option<u64> {
    let current = depot_id(entities, content, actor);
    if content.get(&actor.entity_type_id).is_some_and(|def| def.depot)
        || missing_resources_indexed(entities, content, current, costs, candidates).is_empty()
    {
        return current;
    }
    let pos = actor.pos?;
    entities.iter()
        .filter(|depot| eligible_depot(actor, depot, content)
            && missing_resources_indexed(entities, content, Some(depot.id), costs, candidates).is_empty())
        .min_by(|a, b| {
            let distance = |depot: &pb::Entity| {
                let p = depot.pos.unwrap();
                (p.x - pos.x).powi(2) + (p.y - pos.y).powi(2)
            };
            distance(a).total_cmp(&distance(b)).then_with(|| a.id.cmp(&b.id))
        })
        .map(|depot| depot.id)
        .or(current)
}

pub(super) fn refresh_associations(entities: &mut [pb::Entity], content: &ContentPack) {
    let ids: Vec<_> = entities
        .iter()
        .map(|actor| depot_id(entities, content, actor).unwrap_or(0))
        .collect();
    for (actor, id) in entities.iter_mut().zip(ids) {
        if !crate::spawn_config::is_player_owner(&actor.owner_player_id) {
            continue;
        }
        let status = actor.supply.get_or_insert_with(Default::default);
        status.depot_id = id;
    }
}

/// Read-only funding after a permitted channel replacement. Only the acting
/// entity is shadowed; live cargo remains protected from all other consumers.
pub(super) struct ActionFunding<'a> {
    entities: &'a [pb::Entity],
    content: &'a ContentPack,
    resumed_actor: Option<pb::Entity>,
    source: Option<u64>,
}

impl<'a> ActionFunding<'a> {
    pub(super) fn for_activation(
        entities: &'a [pb::Entity], content: &'a ContentPack,
        intents: &super::intent::IntentManager, actor_id: u64, player_id: &str,
        policy: pb::IntentPolicy,
    ) -> Self {
        let actor = entities.iter().find(|entity|
            entity.id == actor_id && entity.owner_player_id == player_id && entity.health > 0.0);
        let replacing_colonize = matches!(policy, pb::IntentPolicy::ReplaceActive | pb::IntentPolicy::Unspecified)
            && intents.active_intents().get(&actor_id).is_some_and(|active|
                matches!(active.action.exec.as_ref(), Some(pb::action_state::Exec::Colonize(_))));
        let resumed_actor = actor.filter(|_| replacing_colonize).map(|actor| {
            let mut resumed = actor.clone();
            super::state::set_channel(&mut resumed, None);
            resumed
        });
        let source = resumed_actor.as_ref().or(actor)
            .and_then(|actor| funding_source_for_actor(entities, content, actor));
        Self { entities, content, resumed_actor, source }
    }

    pub(super) fn available(&self, resource: &str) -> f64 {
        let hub = self.resumed_actor.as_ref().filter(|actor| Some(actor.id) == self.source)
            .or_else(|| self.source.and_then(|id| self.entities.iter().find(|e| e.id == id && e.health > 0.0)));
        hub.map_or(0.0, |hub| available_from_hub(self.entities, self.content, hub, resource, None))
    }
}

pub(super) fn funding_source(
    entities: &[pb::Entity],
    content: &ContentPack,
    actor_id: u64,
    player_id: &str,
) -> Option<u64> {
    let actor = entities
        .iter()
        .find(|e| e.id == actor_id && e.owner_player_id == player_id && e.health > 0.0)?;
    funding_source_for_actor(entities, content, actor)
}

fn funding_source_for_actor(
    entities: &[pb::Entity], content: &ContentPack, actor: &pb::Entity,
) -> Option<u64> {
    // Upgrade construction retains its existing right to fund itself; inactive
    // depots cannot fund neighbors. Colonization never pays from its cargo.
    if actor.supply.as_ref().is_some_and(|s| s.waiting_for == "colonize") { return None; }
    if channel_inactive(actor) && content.get(&actor.entity_type_id).is_some_and(|d| d.depot) {
        return Some(actor.id);
    }
    depot_id(entities, content, actor).or_else(|| {
        // Only physical cargo carriers can fund remote actions from their cargo.
        content
            .get(&actor.entity_type_id)?
            .collector
            .as_ref()
            .filter(|c| c.transport_rate_per_second > 0.0)
            .map(|_| actor.id)
    })
}

pub(super) fn missing_resources(
    entities: &[pb::Entity],
    content: &ContentPack,
    source: Option<u64>,
    costs: &HashMap<String, f32>,
) -> Vec<String> {
    missing_resources_indexed(entities, content, source, costs, None)
}

fn missing_resources_indexed(
    entities: &[pb::Entity],
    content: &ContentPack,
    source: Option<u64>,
    costs: &HashMap<String, f32>,
    candidates: Option<&StorageCandidates>,
) -> Vec<String> {
    let mut missing: Vec<_> = costs
        .iter()
        .filter(|(r, n)| **n > 0.0 && available_indexed(entities, content, source, r, candidates) + 1e-9 < **n as f64)
        .map(|(r, _)| r.clone())
        .collect();
    missing.sort();
    missing
}

/// Preflight the whole bill before touching any inventory. Debits are deterministic
/// and never exceed the physical stock held by a hub or its linked containers.
pub(super) fn pay(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    source: Option<u64>,
    costs: &HashMap<String, f32>,
) -> bool {
    pay_indexed(entities, content, source, costs, None)
}

fn pay_indexed(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    source: Option<u64>,
    costs: &HashMap<String, f32>,
    candidates: Option<&StorageCandidates>,
) -> bool {
    if costs.values().any(|n| !n.is_finite() || *n < 0.0)
        || !missing_resources_indexed(entities, content, source, costs, candidates).is_empty()
    {
        return false;
    }
    let Some(index) = source.and_then(|id| entities.iter().position(|e| e.id == id && e.health > 0.0)) else {
        return costs.values().all(|n| *n == 0.0);
    };
    if entities[index].supply.as_ref().is_some_and(|s| s.waiting_for == "colonize") {
        return costs.values().all(|n| *n == 0.0);
    }
    let hub = &entities[index];
    let linked = if is_hub(hub, content) && costs.iter().any(|(r, n)|
        *n as f64 > resource_amount(hub, r))
    {
        let mut indices = Vec::new();
        if let Some(candidates) = candidates {
            if let Some(by_resource) = candidates.get(&hub.owner_player_id) {
                for (resource, cost) in costs {
                    if *cost as f64 <= resource_amount(hub, resource) { continue; }
                    if let Some(storage) = by_resource.get(resource) {
                        indices.extend(storage.iter().copied()
                            .filter(|&i| linked_container(hub, &entities[i], content, resource)));
                    }
                }
            }
        } else {
            indices.extend(entities.iter().enumerate()
                .filter(|(_, e)| costs.iter().any(|(resource, cost)|
                    *cost as f64 > resource_amount(hub, resource)
                        && linked_container(hub, e, content, resource)))
                .map(|(i, _)| i));
        }
        indices.sort_unstable_by_key(|&i| entities[i].id);
        indices.dedup();
        indices
    } else { Vec::new() };
    for (resource, cost) in costs {
        if *cost == 0.0 { continue; }
        let stock = resource_amount(&entities[index], resource);
        let mut remaining = (*cost as f64 - stock).max(0.0);
        set_resource_amount(&mut entities[index], resource, (stock - *cost as f64).max(0.0));
        for &i in &linked {
            if remaining <= 0.0 { break; }
            if !content.get(&entities[i].entity_type_id).is_some_and(|def|
                def.shareable_with_hub.iter().any(|id| id == resource)) { continue; }
            let on_hand = resource_amount(&entities[i], resource);
            let taken = remaining.min(on_hand);
            if taken > 0.0 { set_resource_amount(&mut entities[i], resource, on_hand - taken); }
            remaining -= taken;
        }
    }
    true
}

/// A manual collection destination never falls back to another depot.
pub(super) fn collection_depot_id(
    entities: &[pb::Entity], content: &ContentPack, actor: &pb::Entity,
) -> Option<u64> {
    let assigned = actor.supply.as_ref().map_or(0, |s| s.delivery_depot_id);
    if channel_inactive(actor) { return None; }
    if assigned == 0 { return depot_id(entities, content, actor); }
    entities.iter().find(|d| d.id == assigned && eligible_depot(actor, d, content)).map(|d| d.id)
}

/// Built once per collection pass. Only depot indices are searched on fallback;
/// stock is read live so collectors sharing the pass cannot overfill a depot.
pub(super) struct CollectionDepots {
    by_owner: HashMap<String, Vec<usize>>,
    #[cfg(test)]
    searches: std::cell::Cell<usize>,
}

impl CollectionDepots {
    pub(super) fn new(entities: &[pb::Entity], content: &ContentPack) -> Self {
        let mut by_owner: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, entity) in entities.iter().enumerate() {
            if !channel_inactive(entity) && content.get(&entity.entity_type_id).is_some_and(|def| def.depot) {
                by_owner.entry(entity.owner_player_id.clone()).or_default().push(index);
            }
        }
        Self { by_owner, #[cfg(test)] searches: std::cell::Cell::new(0) }
    }

    fn destination(
        &self, entities: &[pb::Entity], content: &ContentPack, actor: &pb::Entity,
        resource: &str, batch: f64, active: Option<u64>, by_id: &HashMap<u64, usize>,
        retry: Option<(&mut u64, u64, u64)>,
    ) -> Option<u64> {
        if channel_inactive(actor) { return None; }
        if !matches!(actor.entity_type_id.as_str(), "collector_solar" | "collector_solar_v2") {
            return collection_depot_id(entities, content, actor);
        }
        let capacity = |depot: &pb::Entity| content.get(&depot.entity_type_id)
            .and_then(|def| def.max_capacity.get(resource)).copied().unwrap_or(0.0) as f64;
        let eligible = |id| by_id.get(&id).map(|&i| &entities[i])
            .filter(|depot| eligible_depot(actor, depot, content) && capacity(depot) > 0.0);
        // Cooldown never grants eligibility: validate the live recipient every pass.
        // Retain no alternative during the deadline, even if the old recipient died.
        if let Some((next_search_tick, tick, delay)) = retry {
            if tick < *next_search_tick {
                return active.and_then(eligible).map(|depot| depot.id);
            }
            *next_search_tick = tick.saturating_add(delay.max(1));
        }
        let room = |depot: &pb::Entity|
            (capacity(depot) - resource_amount(depot, resource)).max(0.0);
        let has_room = |depot: &pb::Entity| room(depot) > f64::EPSILON;
        // Maintenance can open a tiny gap every tick in an otherwise full depot.
        // Keep a recipient only when it can accept this tick's available production;
        // a microscopic gap must not indefinitely throttle a collector with alternatives.
        // The active destination is distinct from the user's preferred assignment.
        // Never switch back merely because the preferred depot has emptied.
        let assigned = actor.supply.as_ref().map_or(0, |s| s.delivery_depot_id);
        let current = active.and_then(eligible)
            .or_else(|| eligible(assigned))
            .or_else(|| actor.supply.as_ref().and_then(|s| eligible(s.depot_id)));
        let current_room = current.map_or(0.0, room);
        if current_room > f64::EPSILON && current_room >= batch { return current.map(|depot| depot.id); }
        if !crate::spawn_config::is_player_owner(&actor.owner_player_id) {
            return current.map(|depot| depot.id);
        }
        let pos = actor.pos?;
        let distance = |depot: &pb::Entity| {
            let p = depot.pos.unwrap();
            (p.x - pos.x).powi(2) + (p.y - pos.y).powi(2)
        };
        let nearer = |a: &pb::Entity, b: &pb::Entity|
            distance(a).total_cmp(&distance(b)).then_with(|| a.id.cmp(&b.id)).is_lt();
        // Replacement priority is lexicographic, never blended: absolute energy,
        // fill fraction, squared distance, then ID (all ascending). An adequate
        // active recipient returned above is never rebalanced by this ranking.
        let needier = |a: &pb::Entity, b: &pb::Entity| {
            let a_stock = resource_amount(a, resource);
            let b_stock = resource_amount(b, resource);
            a_stock.total_cmp(&b_stock)
                .then_with(|| (a_stock / capacity(a)).total_cmp(&(b_stock / capacity(b))))
                .then_with(|| distance(a).total_cmp(&distance(b)))
                .then_with(|| a.id.cmp(&b.id)).is_lt()
        };
        #[cfg(test)]
        self.searches.set(self.searches.get() + 1);
        let mut best_batch: Option<&pb::Entity> = None;
        let mut best_partial: Option<&pb::Entity> = None;
        let mut nearest_eligible: Option<&pb::Entity> = None;
        for &index in self.by_owner.get(&actor.owner_player_id).into_iter().flatten() {
            let depot = &entities[index];
            if !eligible_depot(actor, depot, content) || capacity(depot) <= 0.0 { continue; }
            if nearest_eligible.is_none_or(|other| nearer(depot, other)) { nearest_eligible = Some(depot); }
            let available_room = room(depot);
            if available_room <= f64::EPSILON { continue; }
            if best_partial.is_none_or(|other| needier(depot, other)) { best_partial = Some(depot); }
            if available_room >= batch && best_batch.is_none_or(|other| needier(depot, other)) {
                best_batch = Some(depot);
            }
        }
        best_batch
            // With no full-batch alternative, keep a partial recipient instead of
            // oscillating between maintenance gaps. Still collect partial production.
            .or_else(|| current.filter(|depot| has_room(depot)))
            .or(best_partial)
            .or(current)
            .or(nearest_eligible)
            .map(|depot| depot.id)
    }
}

/// Validate both the collector and destination before changing persistent state.
pub(super) fn assign_delivery_depot(
    entities: &mut [pb::Entity], content: &ContentPack, player: &str, actor_id: u64, target_id: u64,
) -> Result<(), pb::LifecycleReason> {
    let actor = entities.iter().find(|e| e.id == actor_id && e.health > 0.0)
        .ok_or(pb::LifecycleReason::InvalidTarget)?;
    if actor.owner_player_id != player { return Err(pb::LifecycleReason::NotOwned); }
    let def = content.get(&actor.entity_type_id).ok_or(pb::LifecycleReason::InvalidTarget)?;
    let collector = def.collector.as_ref().filter(|c| !c.collects.is_empty())
        .ok_or(pb::LifecycleReason::InvalidTarget)?;
    if target_id != 0 {
        let target = entities.iter().find(|e| e.id == target_id && e.health > 0.0 && e.owner_player_id == player)
            .ok_or(pb::LifecycleReason::InvalidTarget)?;
        if channel_inactive(target) { return Err(pb::LifecycleReason::InvalidTarget); }
        let target_def = content.get(&target.entity_type_id).filter(|d| d.depot)
            .ok_or(pb::LifecycleReason::InvalidTarget)?;
        if !collector.collects.iter().any(|r| target_def.max_capacity.get(r).is_some_and(|v| *v > 0.0))
            || (collector.transport_rate_per_second <= 0.0 && !eligible_depot(actor, target, content)) {
            return Err(pb::LifecycleReason::InvalidTarget);
        }
    }
    entities.iter_mut().find(|e| e.id == actor_id).unwrap().supply.get_or_insert_with(Default::default).delivery_depot_id = target_id;
    Ok(())
}

/// Collection credits the one associated depot; no intermediate producer balance.
#[cfg(test)]
pub(super) fn collect_to_depot_indexed(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    actor_id: u64,
    node_id: u64,
    resource: &str,
    requested: f64,
    active: Option<u64>,
    depots: &CollectionDepots,
    by_id: &HashMap<u64, usize>,
) -> (f64, Option<u64>) {
    collect_to_depot_with_retry(entities, content, actor_id, node_id, resource, requested,
        active, depots, by_id, None)
}

pub(super) fn collect_to_depot_with_retry(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    actor_id: u64,
    node_id: u64,
    resource: &str,
    requested: f64,
    active: Option<u64>,
    depots: &CollectionDepots,
    by_id: &HashMap<u64, usize>,
    retry: Option<(&mut u64, u64, u64)>,
) -> (f64, Option<u64>) {
    // Finite sources may offer less than the nominal production rate. Route by
    // what can actually be collected, so depletion does not trigger needless moves.
    let available = by_id.get(&node_id).map_or(0.0, |&i| {
        entities[i].resource_deposit.as_ref().map_or(requested.max(0.0),
            |deposit| requested.max(0.0).min(deposit.remaining.max(0.0)))
    });
    let actor = by_id.get(&actor_id).map(|&i| &entities[i]);
    let target = actor.and_then(|actor| depots.destination(entities, content, actor, resource, available, active, by_id, retry));
    let Some(index) = target.and_then(|id| by_id.get(&id).copied()) else {
        return (0.0, None);
    };
    let capacity = content
        .get(&entities[index].entity_type_id)
        .and_then(|d| d.max_capacity.get(resource))
        .copied()
        .unwrap_or(0.0) as f64;
    let stock = resource_amount(&entities[index], resource);
    let amount = available.min((capacity - stock).max(0.0));
    let gathered = by_id.get(&node_id).copied()
        .map(|i| super::take_from_deposit(&mut entities[i], amount))
        .unwrap_or(0.0);
    set_resource_amount(&mut entities[index], resource, stock + gathered);
    (gathered, target)
}

#[cfg(test)]
fn collect_to_depot(
    entities: &mut [pb::Entity], content: &ContentPack, actor: u64, node: u64,
    resource: &str, requested: f64,
) -> (f64, Option<u64>) {
    let by_id = super::collection_entity_index(entities);
    let depots = CollectionDepots::new(entities, content);
    collect_to_depot_indexed(entities, content, actor, node, resource, requested, None, &depots, &by_id)
}

/// Returns whether this tick made the upfront payment. The checkpoint travels with stock.
pub(super) fn charge_construction(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    source: Option<u64>,
    actor_id: u64,
    costs: &HashMap<String, f32>,
    intent_id: &[u8],
    progress: f32,
) -> Option<bool> {
    let index = entities.iter().position(|e| e.id == actor_id)?;
    let already_paid = entities[index]
        .supply
        .as_ref()
        .is_some_and(|s| s.paid_intent_id == intent_id);
    if !already_paid && !pay(entities, content, source, costs) {
        let missing = missing_resources(entities, content, source, costs);
        let status = entities[index].supply.get_or_insert_with(Default::default);
        status.missing_resources = missing;
        if status.waiting_for != "upgrade" { status.waiting_for = "construction".into(); }
        return None;
    }
    let status = entities[index].supply.get_or_insert_with(Default::default);
    status.paid_intent_id = intent_id.to_vec();
    status.construction_progress = progress;
    Some(!already_paid)
}

pub(super) fn operating_costs(def: &EntityTypeDef, dt: f32) -> HashMap<String, f32> {
    let mut costs = HashMap::new();
    for (r, n) in def
        .maintenance_cost_per_minute
        .iter()
        .chain(def.sensor.iter().flat_map(|s| &s.cost_per_minute))
    {
        *costs.entry(r.clone()).or_default() += n * dt / 60.0;
    }
    costs
}

/// Stable ordering makes competing operating payments deterministic.
pub(super) fn operate(
    entities: &mut [pb::Entity],
    content: &ContentPack,
    dt: f32,
    upgrading: &std::collections::HashSet<u64>,
) -> Vec<(String, String, f32)> {
    refresh_associations(entities, content);
    let candidates = storage_candidates(entities, content);
    let mut ids: Vec<_> = entities
        .iter()
        .filter(|e| e.health > 0.0 && crate::spawn_config::is_player_owner(&e.owner_player_id))
        .map(|e| e.id)
        .collect();
    ids.sort_unstable();
    let mut spends = Vec::new();
    for id in ids {
        let index = entities.iter().position(|e| e.id == id).unwrap();
        let entity = &entities[index];
        let Some(def) = content.get(&entity.entity_type_id) else {
            continue;
        };
        if upgrading.contains(&id) || channel_inactive(entity) { continue; }
        let owner = entity.owner_player_id.clone();
        let costs = operating_costs(def, dt);
        let depot = operating_depot_id(entities, content, entity, &costs, Some(&candidates));
        // Preserve expedition reserves while a depot can cover the full bill.
        // Otherwise pay atomically from onboard supplies, including outside coverage.
        let source = if missing_resources_indexed(entities, content, depot, &costs, Some(&candidates)).is_empty() {
            depot
        } else if depot.is_none() || missing_resources_indexed(entities, content, Some(entity.id), &costs, Some(&candidates)).is_empty() {
            Some(entity.id)
        } else {
            depot
        };
        let missing = missing_resources_indexed(entities, content, source, &costs, Some(&candidates));
        let paid = pay_indexed(entities, content, source, &costs, Some(&candidates));
        let status = entities[index].supply.get_or_insert_with(Default::default);
        status.depot_id = depot.unwrap_or(0);
        status.operational = paid;
        status.missing_resources = missing;
        status.waiting_for = if paid {
            String::new()
        } else {
            "operation".into()
        };
        if paid {
            spends.extend(costs.into_iter().map(|(r, n)| (owner.clone(), r, n)));
        }
    }
    spends
}

#[cfg(test)]
mod tests {
    use super::*;
    fn content() -> ContentPack {
        ContentPack::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap()
    }
    fn entity(id: u64, kind: &str, x: f32) -> pb::Entity {
        pb::Entity {
            id,
            entity_type_id: kind.into(),
            owner_player_id: "player".into(),
            health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }),
            ..Default::default()
        }
    }

    #[test]
    fn jettison_validates_ownership_alive_mobility_capacity_and_non_depot() {
        let mut c = content();
        let mut es = vec![entity(1, "worker", 0.0)];
        set_resource_amount(&mut es[0], "food", 25.0);
        let original = es.clone();
        assert_eq!(jettison_cargo(&mut es, &c, "enemy", 1), Err(pb::LifecycleReason::NotOwned));
        assert_eq!(jettison_cargo(&mut es, &c, "player", 99), Err(pb::LifecycleReason::InvalidTarget));
        assert_eq!(es, original);
        es[0].health = 0.0;
        assert_eq!(jettison_cargo(&mut es, &c, "player", 1), Err(pb::LifecycleReason::InvalidTarget));
        assert_eq!(resource_amount(&es[0], "food"), 25.0);
        es[0].health = 100.0;
        for (speed, depot, capacity) in [(0.0, false, 50.0), (10.0, true, 50.0), (10.0, false, 0.0)] {
            let def = c.entity_types.get_mut("worker").unwrap();
            def.speed = speed;
            def.depot = depot;
            def.max_capacity = HashMap::from([("food".into(), capacity)]);
            assert_eq!(jettison_cargo(&mut es, &c, "player", 1), Err(pb::LifecycleReason::InvalidTarget));
            assert_eq!(resource_amount(&es[0], "food"), 25.0);
        }
        es[0].entity_type_id = "unknown".into();
        assert_eq!(jettison_cargo(&mut es, &c, "player", 1), Err(pb::LifecycleReason::InvalidTarget));
    }

    #[test]
    fn jettison_clears_every_resource_without_refund_or_other_state_changes() {
        let c = content();
        let mut es = vec![entity(1, "worker", 0.0), entity(2, "habitat", 100.0)];
        es[0].vel = Some(pb::Vec2 { x: 2.0, y: 3.0 });
        es[0].supply = Some(pb::DepotSupply {
            depot_id: 2, delivery_depot_id: 2, paid_intent_id: vec![1; 16],
            construction_progress: 0.5, ..Default::default()
        });
        for resource in ["food", "energy", "minerals", "unknown_cargo"] {
            set_resource_amount(&mut es[0], resource, 20.0);
            set_resource_amount(&mut es[1], resource, 30.0);
        }
        let mut expected = es.clone();
        expected[0].resources.as_mut().unwrap().resources.clear();
        assert_eq!(jettison_cargo(&mut es, &c, "player", 1), Ok(()));
        assert_eq!(es, expected);
        assert!(es[0].resources.as_ref().unwrap().resources.is_empty());
        assert_eq!(jettison_cargo(&mut es, &c, "player", 1), Ok(()));
        assert_eq!(es, expected);
    }
    #[test]
    fn association_sticks_until_invalid_and_never_hops_for_stock() {
        let c = content();
        let mut es = vec![
            entity(1, "worker", 0.0),
            entity(2, "habitat", 100.0),
            entity(3, "habitat", 200.0),
        ];
        refresh_associations(&mut es, &c);
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 2);
        es[2].pos.as_mut().unwrap().x = 1.0;
        refresh_associations(&mut es, &c);
        assert_eq!(funding_source(&es, &c, 1, "player"), Some(2));
        es[1].owner_player_id = "enemy".into();
        refresh_associations(&mut es, &c);
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 3);
        es[2].pos.as_mut().unwrap().x = 5000.0;
        refresh_associations(&mut es, &c);
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 0);
        assert_eq!(funding_source(&es, &c, 1, "player"), Some(1));
    }
    #[test]
    fn payment_cannot_combine_depots_or_cargo_and_is_atomic() {
        let c = content();
        let mut es = vec![
            entity(1, "worker", 0.0),
            entity(2, "habitat", 100.0),
            entity(3, "habitat", 200.0),
        ];
        set_resource_amount(&mut es[0], "minerals", 50.0);
        set_resource_amount(&mut es[1], "energy", 100.0);
        set_resource_amount(&mut es[2], "minerals", 1000.0);
        let costs = HashMap::from([("minerals".into(), 60.0), ("energy".into(), 10.0)]);
        let before = es.clone();
        let source = funding_source(&es, &c, 1, "player");
        assert!(!pay(&mut es, &c, source, &costs));
        assert_eq!(es, before);
        set_resource_amount(&mut es[1], "minerals", 60.0);
        assert!(pay(&mut es, &c, source, &costs));
        assert!(!pay(&mut es, &c, source, &costs));
        assert_eq!(resource_amount(&es[0], "minerals"), 50.0);
    }
    #[test]
    fn every_hub_draws_specialized_stock_without_moving_or_double_spending_it() {
        let c = content();
        for kind in ["habitat", "processor", "planet_blue_inhabitated"] {
            let mut es = vec![
                entity(1, kind, 0.0),
                entity(2, "food_storage_container", 100.0),
                entity(3, "mineral_storage_container", 100.0),
                entity(4, "worker", 200.0),
            ];
            set_resource_amount(&mut es[0], "food", 3.0);
            set_resource_amount(&mut es[1], "food", 8.0);
            set_resource_amount(&mut es[2], "minerals", 9.0);
            set_resource_amount(&mut es[1], "energy", 100.0);
            assert_eq!(funding_source(&es, &c, 4, "player"), Some(1));
            let costs = HashMap::from([
                ("food".into(), 10.0), ("minerals".into(), 7.0), ("energy".into(), 1.0),
            ]);
            let before = es.clone();
            assert!(!pay(&mut es, &c, Some(1), &costs));
            assert_eq!(es, before);
            set_resource_amount(&mut es[0], "energy", 1.0);
            assert!(pay(&mut es, &c, Some(1), &costs));
            assert_eq!(resource_amount(&es[0], "food"), 0.0);
            assert_eq!(resource_amount(&es[1], "food"), 1.0);
            assert_eq!(resource_amount(&es[2], "minerals"), 2.0);
            assert_eq!(resource_amount(&es[1], "energy"), 100.0);
            let after = es.clone();
            assert!(!pay(&mut es, &c, Some(1), &costs));
            assert_eq!(es, after);
        }
    }

    #[test]
    fn hub_draw_obeys_range_owner_health_and_has_no_container_chain() {
        let c = content();
        let range = c.get("processor").unwrap().depot_range;
        let mut es = vec![
            entity(1, "processor", 0.0),
            entity(2, "food_storage_container", range),
            entity(3, "food_storage_container", range + 1.0),
        ];
        set_resource_amount(&mut es[1], "food", 5.0);
        set_resource_amount(&mut es[2], "food", 50.0);
        let costs = HashMap::from([("food".into(), 6.0)]);
        assert!(!pay(&mut es, &c, Some(1), &costs));
        set_resource_amount(&mut es[0], "food", 1.0);
        assert!(pay(&mut es, &c, Some(1), &costs));
        assert_eq!(resource_amount(&es[2], "food"), 50.0);
        for change in [0, 1, 2] {
            set_resource_amount(&mut es[1], "food", 5.0);
            match change {
                0 => es[1].owner_player_id = "enemy".into(),
                1 => { es[1].owner_player_id = "player".into(); es[1].health = 0.0; },
                _ => { es[1].health = 100.0; es[1].pos.as_mut().unwrap().x = range + 1.0; },
            }
            assert_eq!(available(&es, &c, Some(1), "food"), 0.0);
            assert_eq!(available(&es, &c, Some(2), "food"), if change == 1 { 0.0 } else { 5.0 });
        }
    }

    #[test]
    fn competing_hubs_debit_shared_container_once_in_entity_order() {
        let c = content();
        let mut es = vec![
            entity(1, "processor", -100.0),
            entity(2, "habitat", 100.0),
            entity(3, "mineral_storage_container", 0.0),
        ];
        set_resource_amount(&mut es[2], "minerals", 10.0);
        let bill = HashMap::from([("minerals".into(), 7.0)]);
        assert!(pay(&mut es, &c, Some(1), &bill));
        assert!(!pay(&mut es, &c, Some(2), &bill));
        assert_eq!(resource_amount(&es[2], "minerals"), 3.0);
    }

    #[test]
    fn configurable_multi_resource_storage_shares_only_declared_stock_with_hubs() {
        let mut c = content();
        for (order, id) in ["quartz", "water"].into_iter().enumerate() {
            c.resource_types.insert(id.into(), crate::content::ResourceTypeDef {
                display_name: id.into(), order: order as i32,
            });
        }
        let mut vault = c.get("food_storage_container").unwrap().clone();
        vault.shareable_with_hub = vec!["quartz".into(), "water".into()];
        vault.max_capacity.insert("quartz".into(), 100.0);
        vault.max_capacity.insert("water".into(), 100.0);
        c.entity_types.insert("vault".into(), vault);
        let mut es = vec![
            entity(4, "worker", 20.0),
            entity(20, "vault", 300.0),
            entity(1, "processor", 0.0),
            entity(10, "vault", 150.0),
        ];
        es[0].supply = Some(pb::DepotSupply { depot_id: 20, ..Default::default() });
        assert_eq!(depot_id(&es, &c, &es[0]), Some(1));
        refresh_associations(&mut es, &c);
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 1);
        set_resource_amount(&mut es[2], "quartz", 2.0);
        set_resource_amount(&mut es[3], "quartz", 8.0);
        set_resource_amount(&mut es[3], "water", 3.0);
        set_resource_amount(&mut es[1], "quartz", 4.0);
        set_resource_amount(&mut es[1], "water", 2.0);
        set_resource_amount(&mut es[1], "energy", 90.0);
        let bill = HashMap::from([
            ("quartz".into(), 10.0), ("water".into(), 6.0),
        ]);
        assert_eq!(available(&es, &c, Some(1), "quartz"), 14.0);
        assert_eq!(available(&es, &c, Some(1), "water"), 5.0);
        assert_eq!(available(&es, &c, Some(1), "energy"), 0.0);
        let mut indexed = es.clone();
        let candidates = storage_candidates(&indexed, &c);
        assert_eq!(available_indexed(&indexed, &c, Some(1), "quartz", Some(&candidates)), 14.0);
        assert!(!pay_indexed(&mut indexed, &c, Some(1), &bill, Some(&candidates)));
        let before = es.clone();
        assert!(!pay(&mut es, &c, Some(1), &bill));
        assert_eq!(es, before);
        set_resource_amount(&mut es[1], "water", 3.0);
        set_resource_amount(&mut indexed[1], "water", 3.0);
        assert!(pay(&mut es, &c, Some(1), &bill));
        assert!(pay_indexed(&mut indexed, &c, Some(1), &bill, Some(&candidates)));
        assert_eq!(indexed, es);
        assert_eq!(resource_amount(&es[2], "quartz"), 0.0);
        assert_eq!(resource_amount(&es[3], "quartz"), 0.0);
        assert_eq!(resource_amount(&es[1], "quartz"), 4.0);
        assert_eq!(resource_amount(&es[3], "water"), 0.0);
        assert_eq!(resource_amount(&es[1], "water"), 0.0);
        assert_eq!(resource_amount(&es[1], "energy"), 90.0);
        assert!(!pay(&mut es, &c, Some(1), &HashMap::from([("energy".into(), 1.0)])));
        assert_eq!(available(&es, &c, Some(20), "quartz"), 4.0);
        assert!(pay(&mut es, &c, Some(20), &HashMap::from([
            ("quartz".into(), 4.0), ("energy".into(), 5.0),
        ])));
        assert_eq!(resource_amount(&es[1], "energy"), 85.0);
        assert_eq!(resource_amount(&es[1], "quartz"), 0.0);
        assert_eq!(available(&es, &c, Some(20), "quartz"), 0.0);
    }

    #[test]
    fn association_survives_protobuf_restore_and_depot_does_not_borrow() {
        use prost::Message;
        let c = content();
        let mut es = vec![entity(1, "factory", 0.0), entity(2, "habitat", 100.0)];
        refresh_associations(&mut es, &c);
        let restored = pb::Entity::decode(es[0].encode_to_vec().as_slice()).unwrap();
        assert_eq!(restored, es[0]);
        assert_eq!(depot_id(&es, &c, &es[1]), Some(2));
        es[1].health = 0.0;
        refresh_associations(&mut es, &c);
        assert_eq!(funding_source(&es, &c, 1, "player"), None);
    }
}

#[cfg(test)]
mod operation_tests {
    use super::*;
    #[test]
    fn scout_uses_onboard_supplies_outside_coverage_and_resumes_at_hub() {
        let mut content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let hub = content.entity_types.get_mut("habitat").unwrap();
        hub.maintenance_cost_per_minute.clear();
        hub.sensor.as_mut().unwrap().cost_per_minute.clear();
        // Include a separate sensor cost in the same atomic operating payment.
        content.entity_types.get_mut("scout").unwrap().sensor.as_mut().unwrap()
            .cost_per_minute = HashMap::from([("energy".into(), 1.0)]);
        let entity = |id, kind: &str| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: "me".into(), health: 60.0,
            pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }), ..Default::default()
        };
        let mut es = vec![entity(1, "habitat"), entity(2, "scout")];
        for resource in ["energy", "food", "minerals"] {
            set_resource_amount(&mut es[0], resource, 100.0);
            set_resource_amount(&mut es[1], resource, 50.0);
        }
        operate(&mut es, &content, 60.0, &Default::default());
        assert_eq!(resource_amount(&es[1], "energy"), 50.0);
        assert_eq!(resource_amount(&es[0], "energy"), 98.0);
        es[1].pos.as_mut().unwrap().x = 10000.0;
        operate(&mut es, &content, 60.0, &Default::default());
        let status = es[1].supply.as_ref().unwrap();
        assert!(status.operational);
        assert_eq!(status.depot_id, 0);
        assert!(status.missing_resources.is_empty());
        assert_eq!(status.waiting_for, "");
        assert_eq!(resource_amount(&es[1], "energy"), 48.0);
        assert_eq!(resource_amount(&es[1], "food"), 49.0);
        assert_eq!(resource_amount(&es[1], "minerals"), 50.0);
        assert_eq!(resource_amount(&es[0], "energy"), 98.0);
        set_resource_amount(&mut es[1], "food", 0.0);
        operate(&mut es, &content, 60.0, &Default::default());
        assert!(!es[1].supply.as_ref().unwrap().operational);
        assert_eq!(es[1].supply.as_ref().unwrap().missing_resources, vec!["food"]);
        assert_eq!(resource_amount(&es[1], "energy"), 48.0);
        es[1].pos.as_mut().unwrap().x = 0.0;
        operate(&mut es, &content, 60.0, &Default::default());
        assert!(es[1].supply.as_ref().unwrap().operational);
        assert!(es[1].supply.as_ref().unwrap().missing_resources.is_empty());
        assert_eq!(resource_amount(&es[1], "energy"), 48.0);
    }

    #[test]
    fn shortage_is_atomic_does_not_damage_and_resumes_after_delivery() {
        let mut content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let habitat = content.entity_types.get_mut("habitat").unwrap();
        habitat.maintenance_cost_per_minute.clear();
        habitat.sensor.as_mut().unwrap().cost_per_minute.clear();
        let factory = content.entity_types.get_mut("factory").unwrap();
        factory.maintenance_cost_per_minute =
            HashMap::from([("energy".into(), 60.0), ("food".into(), 60.0)]);
        factory.sensor.as_mut().unwrap().cost_per_minute.clear();
        let entity = |id, kind: &str| pb::Entity {
            id,
            entity_type_id: kind.into(),
            owner_player_id: "me".into(),
            health: 100.0,
            pos: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
            ..Default::default()
        };
        let mut es = vec![entity(1, "habitat"), entity(2, "factory")];
        set_resource_amount(&mut es[0], "energy", 5.0);
        operate(&mut es, &content, 1.0, &Default::default());
        assert!(!es[1].supply.as_ref().unwrap().operational);
        assert_eq!(es[1].health, 100.0);
        assert_eq!(resource_amount(&es[0], "energy"), 5.0);
        assert_eq!(
            es[1].supply.as_ref().unwrap().missing_resources,
            vec!["food"]
        );
        set_resource_amount(&mut es[0], "food", 5.0);
        operate(&mut es, &content, 1.0, &Default::default());
        assert!(es[1].supply.as_ref().unwrap().operational);
        assert_eq!(resource_amount(&es[0], "food"), 4.0);
        assert_eq!(resource_amount(&es[0], "energy"), 4.0);
        assert_eq!(resource_amount(&es[1], "energy"), 0.0);
    }
    #[test]
    fn processor_operates_and_funds_neighbor_from_linked_storage() {
        let mut c = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        for kind in ["processor", "food_storage_container", "mineral_storage_container"] {
            let def = c.entity_types.get_mut(kind).unwrap();
            def.maintenance_cost_per_minute.clear();
            def.sensor.as_mut().unwrap().cost_per_minute.clear();
        }
        let def = c.entity_types.get_mut("processor").unwrap();
        def.maintenance_cost_per_minute = HashMap::from([
            ("food".into(), 60.0), ("minerals".into(), 60.0),
        ]);
        let factory = c.entity_types.get_mut("factory").unwrap();
        factory.maintenance_cost_per_minute = HashMap::from([("food".into(), 60.0)]);
        factory.sensor.as_mut().unwrap().cost_per_minute.clear();
        let entity = |id, kind: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: "player".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut es = vec![
            entity(1, "processor", 0.0), entity(2, "food_storage_container", 100.0),
            entity(3, "mineral_storage_container", 100.0), entity(4, "factory", 200.0),
        ];
        set_resource_amount(&mut es[1], "food", 3.0);
        set_resource_amount(&mut es[2], "minerals", 2.0);
        operate(&mut es, &c, 1.0, &Default::default());
        assert!(es[0].supply.as_ref().unwrap().operational);
        assert!(es[3].supply.as_ref().unwrap().operational);
        assert_eq!(es[3].supply.as_ref().unwrap().depot_id, 1);
        assert_eq!(resource_amount(&es[1], "food"), 1.0);
        assert_eq!(resource_amount(&es[2], "minerals"), 1.0);
        assert_eq!(resource_amount(&es[0], "food"), 0.0);
        let bill = HashMap::from([("food".into(), 1.0)]);
        assert_eq!(charge_construction(&mut es, &c, Some(1), 4, &bill, b"build", 0.1), Some(true));
        assert_eq!(resource_amount(&es[1], "food"), 0.0);
    }

    #[test]
    fn operation_reuses_owner_resource_candidates_but_reads_depleted_stock() {
        let mut content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        for kind in ["processor", "food_storage_container", "power_storage_pod"] {
            let def = content.entity_types.get_mut(kind).unwrap();
            def.maintenance_cost_per_minute.clear();
            def.sensor.as_mut().unwrap().cost_per_minute.clear();
        }
        let factory = content.entity_types.get_mut("factory").unwrap();
        factory.maintenance_cost_per_minute = HashMap::from([
            ("food".into(), 60.0), ("energy".into(), 60.0),
        ]);
        factory.sensor.as_mut().unwrap().cost_per_minute.clear();
        let entity = |id, kind: &str, owner: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: owner.into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut es = vec![
            entity(12, "factory", "player", 100.0),
            entity(30, "food_storage_container", "player", 100.0),
            entity(1, "processor", "player", 0.0),
            entity(25, "food_storage_container", "enemy", 100.0),
            entity(10, "factory", "player", 100.0),
            entity(40, "power_storage_pod", "player", 100.0),
            entity(50, "food_storage_container", "player", 5000.0),
            entity(11, "factory", "player", 100.0),
        ];
        set_resource_amount(&mut es[1], "food", 2.0);
        set_resource_amount(&mut es[3], "food", 50.0);
        set_resource_amount(&mut es[5], "energy", 2.0);
        set_resource_amount(&mut es[6], "food", 50.0);
        operate(&mut es, &content, 1.0, &Default::default());
        for id in [10, 11] {
            let factory = es.iter().find(|e| e.id == id).unwrap();
            assert!(factory.supply.as_ref().unwrap().operational);
            assert_eq!(factory.supply.as_ref().unwrap().depot_id, 1);
        }
        let last = es.iter().find(|e| e.id == 12).unwrap();
        assert!(!last.supply.as_ref().unwrap().operational);
        assert_eq!(last.supply.as_ref().unwrap().missing_resources, vec!["energy", "food"]);
        assert_eq!(resource_amount(&es[1], "food"), 0.0);
        assert_eq!(resource_amount(&es[5], "energy"), 0.0);
        assert_eq!(resource_amount(&es[3], "food"), 50.0);
        assert_eq!(resource_amount(&es[6], "food"), 50.0);
    }

    #[test]
    fn operating_prefers_hub_over_nearer_storage_depot() {
        let mut content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        for kind in ["habitat", "food_storage_container"] {
            let def = content.entity_types.get_mut(kind).unwrap();
            def.maintenance_cost_per_minute.clear();
            def.sensor.as_mut().unwrap().cost_per_minute.clear();
        }
        let factory = content.entity_types.get_mut("military_factory").unwrap();
        factory.maintenance_cost_per_minute.clear();
        factory.sensor.as_mut().unwrap().cost_per_minute = HashMap::from([("energy".into(), 60.0)]);
        let entity = |id, kind: &str, x| pb::Entity {
            id, entity_type_id: kind.into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut es = vec![entity(896, "military_factory", 0.0),
            entity(893, "food_storage_container", 392.0), entity(716, "habitat", 626.0)];
        refresh_associations(&mut es, &content);
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 716);
        set_resource_amount(&mut es[2], "energy", 10.0);
        operate(&mut es, &content, 1.0, &Default::default());
        let status = es[0].supply.as_ref().unwrap();
        assert_eq!(status.depot_id, 716);
        assert!(status.operational);
        assert!(status.missing_resources.is_empty());
        assert_eq!(status.waiting_for, "");
        assert_eq!(resource_amount(&es[2], "energy"), 9.0);
        set_resource_amount(&mut es[1], "energy", 5.0);
        operate(&mut es, &content, 1.0, &Default::default());
        assert_eq!(es[0].supply.as_ref().unwrap().depot_id, 716);
        assert_eq!(resource_amount(&es[1], "energy"), 5.0);
    }

    #[test]
    fn operating_fallback_requires_one_eligible_depot_to_cover_all_costs() {
        let content = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap();
        let entity = |id, x| pb::Entity {
            id, entity_type_id: "habitat".into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default()
        };
        let mut es = vec![entity(1, 0.0), entity(2, 100.0), entity(3, 200.0),
            entity(4, 300.0), entity(5, 5000.0), entity(6, 250.0)];
        es[0].entity_type_id = "military_factory".into();
        es[0].supply = Some(pb::DepotSupply { depot_id: 2, ..Default::default() });
        let costs = HashMap::from([("energy".into(), 1.0), ("food".into(), 1.0)]);
        set_resource_amount(&mut es[1], "food", 10.0);
        for depot in &mut es[2..] { set_resource_amount(depot, "energy", 10.0); }
        for index in [3, 4, 5] { set_resource_amount(&mut es[index], "food", 10.0); }
        es[3].owner_player_id = "enemy".into();
        es[5].health = 0.0;
        // Partial stocks, hostile, distant, and destroyed depots cannot supply the bill.
        assert_eq!(operating_depot_id(&es, &content, &es[0], &costs, None), Some(2));
        set_resource_amount(&mut es[2], "food", 10.0);
        assert_eq!(operating_depot_id(&es, &content, &es[0], &costs, None), Some(3));
        // Storage depots still pay from their own stock.
        assert_eq!(operating_depot_id(&es, &content, &es[1], &costs, None), Some(2));
    }

    #[test]
    fn mobile_fleet_pauses_without_depots_or_cargo() {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let mut es: Vec<_> = [
            "worker",
            "marine_worker",
            "resource_transport",
            "fighter_v1",
            "heavy_fighter",
            "battleship",
            "scout",
            "scout_long_range",
        ]
        .iter()
        .enumerate()
        .map(|(i, kind)| pb::Entity {
            id: i as u64 + 1,
            entity_type_id: (*kind).into(),
            owner_player_id: "me".into(),
            health: 100.0,
            ..Default::default()
        })
        .collect();
        operate(&mut es, &content, 60.0, &Default::default());
        for e in es {
            assert!(!e.supply.unwrap().operational, "{}", e.entity_type_id);
            assert!(e.resources.is_none());
        }
    }
}

#[cfg(test)]
mod collection_tests {
    use super::*;
    #[test]
    fn generation_requires_local_depot_and_conserves_finite_source() {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let entity = |id, kind: &str, x| pb::Entity {
            id,
            entity_type_id: kind.into(),
            owner_player_id: "me".into(),
            health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }),
            ..Default::default()
        };
        let mut es = vec![
            entity(1, "collector_solar", 0.0),
            entity(2, "habitat", 5000.0),
            entity(3, "theta", 0.0),
        ];
        es[2].resource_deposit = Some(pb::ResourceDeposit {
            amount: 10.0,
            remaining: 10.0,
        });
        assert_eq!(
            collect_to_depot(&mut es, &content, 1, 3, "energy", 8.0),
            (0.0, None)
        );
        assert_eq!(es[2].resource_deposit.unwrap().remaining, 10.0);
        es[1].pos.as_mut().unwrap().x = 1000.0;
        let capacity = content.get("habitat").unwrap().max_capacity["energy"] as f64;
        set_resource_amount(&mut es[1], "energy", capacity - 1.0);
        assert_eq!(
            collect_to_depot(&mut es, &content, 1, 3, "energy", 8.0),
            (1.0, Some(2))
        );
        assert_eq!(resource_amount(&es[0], "energy"), 0.0);
        assert_eq!(es[2].resource_deposit.unwrap().remaining, 9.0);
        assert_eq!(
            collect_to_depot(&mut es, &content, 1, 3, "energy", 8.0).0,
            0.0
        );
        set_resource_amount(&mut es[1], "energy", 0.0);
        assert_eq!(
            collect_to_depot(&mut es, &content, 1, 3, "energy", 50.0).0,
            9.0
        );
        assert_eq!(es[2].resource_deposit.unwrap().remaining, 0.0);
        assert_eq!(resource_amount(&es[1], "energy"), 9.0);
    }
}

#[cfg(test)]
mod construction_tests {
    use super::*;
    use prost::Message;
    #[test]
    fn upfront_payment_and_progress_restore_together_without_double_charging() {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let mut es = vec![pb::Entity {
            id: 1,
            entity_type_id: "habitat".into(),
            owner_player_id: "me".into(),
            health: 100.0,
            ..Default::default()
        }];
        set_resource_amount(&mut es[0], "minerals", 100.0);
        let costs = HashMap::from([("minerals".into(), 60.0)]);
        assert_eq!(
            charge_construction(&mut es, &content, Some(1), 1, &costs, b"first", 0.1),
            Some(true)
        );
        let saved = pb::Snapshot {
            entities: es,
            economy_version: 1,
            ..Default::default()
        };
        let mut restored = pb::Snapshot::decode(saved.encode_to_vec().as_slice())
            .unwrap()
            .entities;
        assert_eq!(
            restored[0].supply.as_ref().unwrap().construction_progress,
            0.1
        );
        operate(&mut restored, &content, 0.01, &Default::default());
        assert_eq!(
            charge_construction(&mut restored, &content, Some(1), 1, &costs, b"first", 0.2),
            Some(false)
        );
        assert!(resource_amount(&restored[0], "minerals") < 40.00001);
        assert_eq!(
            charge_construction(&mut restored, &content, Some(1), 1, &costs, b"replacement", 0.1),
            None
        );
        assert_eq!(
            restored[0].supply.as_ref().unwrap().paid_intent_id,
            b"first"
        );
    }
}

#[cfg(test)]
mod assignment_tests {
    use super::*;
    use prost::Message;

    fn content() -> ContentPack {
        ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/content/entities.yaml")).unwrap()
    }
    fn entity(id: u64, kind: &str, x: f32) -> pb::Entity {
        pb::Entity { id, entity_type_id: kind.into(), owner_player_id: "me".into(), health: 100.0,
            pos: Some(pb::Vec2 { x, y: 0.0 }), ..Default::default() }
    }

    #[test]
    fn solar_assignment_redirects_generation_preserves_spending_and_survives_restore() {
        let c = content();
        let mut es = vec![entity(1, "collector_solar", 0.0), entity(2, "habitat", 1000.0),
            entity(3, "habitat", 2000.0), entity(4, "theta", 0.0)];
        es[3].resource_deposit = Some(pb::ResourceDeposit { amount: 100.0, remaining: 100.0 });
        refresh_associations(&mut es, &c);
        assign_delivery_depot(&mut es, &c, "me", 1, 3).unwrap();
        refresh_associations(&mut es, &c);
        assert_eq!(depot_id(&es, &c, &es[0]), Some(2));
        assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 10.0), (10.0, Some(3)));
        assert_eq!(resource_amount(&es[1], "energy"), 0.0);
        es[0] = pb::Entity::decode(es[0].encode_to_vec().as_slice()).unwrap();
        assert_eq!(collection_depot_id(&es, &c, &es[0]), Some(3));
        set_resource_amount(&mut es[1], "energy", 600.0);
        set_resource_amount(&mut es[2], "energy", 600.0);
        assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 10.0), (0.0, Some(3)));
        es[2].pos.as_mut().unwrap().x = 5000.0;
        assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 10.0), (0.0, Some(2)));
        assign_delivery_depot(&mut es, &c, "me", 1, 0).unwrap();
        assert_eq!(collection_depot_id(&es, &c, &es[0]), Some(2));
    }

    #[test]
    fn solar_automatically_uses_nearest_in_range_depot_with_capacity() {
        let c = content();
        let mut es = vec![entity(1, "collector_solar", 0.0), entity(2, "habitat", 100.0),
            entity(3, "habitat", 200.0), entity(4, "habitat", 300.0), entity(5, "habitat", 4001.0),
            entity(6, "theta", 0.0)];
        es[5].resource_deposit = Some(pb::ResourceDeposit { amount: 100.0, remaining: 100.0 });
        set_resource_amount(&mut es[1], "energy", 600.0);
        es[0].supply = Some(pb::DepotSupply { delivery_depot_id: 2, ..Default::default() });

        assert_eq!(collect_to_depot(&mut es, &c, 1, 6, "energy", 10.0), (10.0, Some(3)));
        assert_eq!(resource_amount(&es[2], "energy"), 10.0);

        set_resource_amount(&mut es[2], "energy", 600.0);
        assert_eq!(collect_to_depot(&mut es, &c, 1, 6, "energy", 10.0), (10.0, Some(4)));

        set_resource_amount(&mut es[3], "energy", 600.0);
        set_resource_amount(&mut es[2], "energy", 600.0);
        assert_eq!(collect_to_depot(&mut es, &c, 1, 6, "energy", 10.0), (0.0, Some(2)));

        set_resource_amount(&mut es[2], "energy", 599.0);
        assert_eq!(collect_to_depot(&mut es, &c, 1, 6, "energy", 10.0), (1.0, Some(3)));
    }

    #[test]
    fn solar_replacement_need_is_lexicographic_for_both_versions() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            // Deliberately list the losing candidate first, except the distance
            // case, so neither iteration order nor distance can mask priority.
            for (a_kind, a_stock, a_x, b_kind, b_stock, b_x, expected) in [
                ("power_storage_pod", 10.0, 100.0, "mineral_storage_container", 5.0, 900.0, 3),
                ("mineral_storage_container", 10.0, 100.0, "power_storage_pod", 10.0, 900.0, 3),
                ("power_storage_pod", 10.0, 100.0, "power_storage_pod", 10.0, 900.0, 2),
                ("power_storage_pod", 10.0, -100.0, "power_storage_pod", 10.0, 100.0, 2),
            ] {
                let mut es = vec![entity(1, kind, 0.0), entity(3, b_kind, b_x),
                    entity(2, a_kind, a_x), entity(4, "theta", 0.0),
                    entity(5, "power_storage_pod", 1.0), entity(6, "power_storage_pod", 2.0),
                    entity(7, "power_storage_pod", 10000.0), entity(8, "factory", 1.0)];
                set_resource_amount(&mut es[1], "energy", b_stock);
                set_resource_amount(&mut es[2], "energy", a_stock);
                es[4].owner_player_id = "enemy".into();
                es[5].health = 0.0;
                // Operating status and missing minerals must not exclude a pod.
                es[1].supply = Some(pb::DepotSupply { operational: false,
                    missing_resources: vec!["minerals".into()], ..Default::default() });
                assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 1.0), (1.0, Some(expected)));
                // Same ranking applies to partial recipients when no full batch fits.
                set_resource_amount(&mut es[1], "energy", b_stock);
                set_resource_amount(&mut es[2], "energy", a_stock);
                let result = collect_to_depot(&mut es, &c, 1, 4, "energy", 1000.0);
                assert_eq!(result.1, Some(expected));
                assert!(result.0 > 0.0 && result.0 < 1000.0);
            }
        }
    }

    #[test]
    fn solar_full_batch_precedes_need_and_uses_finite_available_production() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let mut es = vec![entity(1, kind, 0.0), entity(2, "mineral_storage_container", 100.0),
                entity(3, "power_storage_pod", 900.0), entity(4, "theta", 0.0)];
            set_resource_amount(&mut es[1], "energy", 5.0);
            set_resource_amount(&mut es[2], "energy", 10.0);
            // Lower absolute energy cannot outweigh accepting the full batch.
            assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 100.0), (100.0, Some(3)));
            set_resource_amount(&mut es[2], "energy", 10.0);
            es[3].resource_deposit = Some(pb::ResourceDeposit { amount: 50.0, remaining: 50.0 });
            // With only 50 available, the container qualifies for the entire
            // production batch and its lower absolute energy wins.
            assert_eq!(collect_to_depot(&mut es, &c, 1, 4, "energy", 100.0), (50.0, Some(2)));
            assert_eq!(es[3].resource_deposit.as_ref().unwrap().remaining, 0.0);
        }
    }

    #[test]
    fn solar_need_priority_preserves_cooldown_active_throughput_and_partial_fallback() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let mut es = vec![entity(1, kind, 0.0), entity(2, "mineral_storage_container", 100.0),
                entity(3, "power_storage_pod", 900.0), entity(4, "theta", 0.0)];
            set_resource_amount(&mut es[1], "energy", 99.9991);
            set_resource_amount(&mut es[2], "energy", 10.0);
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            let mut next = 0;
            let mut active = Some(2);
            for tick in 0..60 {
                // The lower-energy container reopens, but never steals an
                // adequate active pod, including at permitted search boundaries.
                if tick == 1 { set_resource_amount(&mut es[1], "energy", 0.0); }
                let (amount, recipient) = collect_to_depot_with_retry(&mut es, &c, 1, 4,
                    "energy", 1.0, active, &depots, &by_id, Some((&mut next, tick, 20)));
                assert_eq!((amount, recipient), (1.0, Some(3)));
                active = recipient;
            }
            // A partial active recipient wins over a needier partial option.
            set_resource_amount(&mut es[1], "energy", 99.5);
            set_resource_amount(&mut es[2], "energy", 499.5);
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 4, "energy", 1.0,
                active, &depots, &by_id, Some((&mut next, 60, 20))), (0.5, Some(3)));
            // Opening a full batch elsewhere cannot switch before the deadline.
            set_resource_amount(&mut es[1], "energy", 0.0);
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 4, "energy", 1.0,
                active, &depots, &by_id, Some((&mut next, 79, 20))), (0.0, Some(3)));
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 4, "energy", 1.0,
                active, &depots, &by_id, Some((&mut next, 80, 20))), (1.0, Some(2)));
        }
    }

    #[test]
    fn solar_retry_bounds_searches_and_switches_and_recovers_for_both_versions() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let mut es = vec![entity(1, kind, 0.0), entity(2, "habitat", 100.0),
                entity(3, "habitat", 200.0), entity(4, "theta", 0.0)];
            es[0].supply = Some(pb::DepotSupply { delivery_depot_id: 2, ..Default::default() });
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            let mut next = 0;
            let mut active = None;
            for tick in 0..61 {
                // Maintenance-sized gaps cannot cause per-tick searches or flips.
                set_resource_amount(&mut es[1], "energy", 599.9991);
                set_resource_amount(&mut es[2], "energy", if tick < 40 { 600.0 } else { 10.0 });
                let (amount, recipient) = collect_to_depot_with_retry(&mut es, &c, 1, 4,
                    "energy", 1.0, active, &depots, &by_id, Some((&mut next, tick, 20)));
                if tick < 40 { assert_eq!(recipient, Some(2)); assert!(amount < 0.001); }
                else { assert_eq!(recipient, Some(3)); assert_eq!(amount, 1.0); }
                active = recipient;
                assert_eq!(next, (tick / 20 + 1) * 20);
            }
            assert_eq!(depots.searches.get(), 3);
            // Invalid recipients are never used, even before the retry boundary.
            for invalidation in 0..3 {
                es[2].health = 100.0;
                es[2].owner_player_id = es[0].owner_player_id.clone();
                es[2].pos.as_mut().unwrap().x = 200.0;
                match invalidation {
                    0 => es[2].health = 0.0,
                    1 => es[2].owner_player_id = "enemy".into(),
                    _ => es[2].pos.as_mut().unwrap().x = 10000.0,
                }
                assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 4, "energy", 1.0,
                    Some(3), &depots, &by_id, Some((&mut next, 61, 20))), (0.0, None));
            }
            // A manual reassignment resets the deadline, even to the same ID.
            assign_delivery_depot(&mut es, &c, "me", 1, 2).unwrap();
            next = 0;
            set_resource_amount(&mut es[1], "energy", 10.0);
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 4, "energy", 1.0,
                None, &depots, &by_id, Some((&mut next, 62, 20))), (1.0, Some(2)));
        }
    }

    #[test]
    fn solar_unsuccessful_search_waits_until_boundary_then_finds_new_depot() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let mut es = vec![entity(1, kind, 0.0), entity(2, "theta", 0.0)];
            let mut next = 0;
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 2, "energy", 1.0,
                None, &depots, &by_id, Some((&mut next, 0, 20))), (0.0, None));
            assert_eq!(depots.searches.get(), 1);
            es.push(entity(3, "habitat", 100.0));
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            for tick in 1..20 {
                assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 2, "energy", 1.0,
                    None, &depots, &by_id, Some((&mut next, tick, 20))), (0.0, None));
            }
            assert_eq!(depots.searches.get(), 0);
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, 1, 2, "energy", 1.0,
                None, &depots, &by_id, Some((&mut next, 20, 20))), (1.0, Some(3)));
            assert_eq!(depots.searches.get(), 1);
        }
    }

    #[test]
    fn many_blocked_solar_collectors_search_only_once_per_interval() {
        let c = content();
        let mut es: Vec<_> = (1..=100).map(|id| entity(id, "collector_solar", 0.0)).collect();
        es.push(entity(101, "habitat", 100.0));
        es.push(entity(102, "theta", 0.0));
        set_resource_amount(&mut es[100], "energy", 600.0);
        let by_id = super::super::collection_entity_index(&es);
        let depots = CollectionDepots::new(&es, &c);
        let mut deadlines = [0; 100];
        let mut active = [None; 100];
        for tick in 0..40 {
            for i in 0..100 {
                let result = collect_to_depot_with_retry(&mut es, &c, i as u64 + 1, 102,
                    "energy", 1.0, active[i], &depots, &by_id,
                    Some((&mut deadlines[i], tick, 20)));
                assert_eq!(result.0, 0.0);
                active[i] = result.1;
            }
        }
        assert_eq!(depots.searches.get(), 200);
        // Capacity returning just after a deadline waits at most one interval.
        set_resource_amount(&mut es[100], "energy", 0.0);
        for i in 0..100 {
            assert_eq!(collect_to_depot_with_retry(&mut es, &c, i as u64 + 1, 102,
                "energy", 1.0, active[i], &depots, &by_id,
                Some((&mut deadlines[i], 40, 20))).0, 1.0);
        }
    }

    #[test]
    fn solar_retains_active_destination_and_rechecks_live_stock_for_both_versions() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let mut es = vec![entity(1, kind, 0.0), entity(2, "habitat", 100.0),
                entity(3, "habitat", 200.0), entity(4, "theta", 0.0),
                entity(5, "habitat", 1.0), entity(6, "habitat", 2.0),
                entity(7, "habitat", 4001.0), entity(8, "habitat", -200.0)];
            es[0].supply = Some(pb::DepotSupply { depot_id: 2, delivery_depot_id: 2, ..Default::default() });
            es[3].resource_deposit = Some(pb::ResourceDeposit { amount: 100.0, remaining: 100.0 });
            es[4].owner_player_id = "enemy".into();
            es[5].health = 0.0;
            set_resource_amount(&mut es[1], "energy", 600.0);
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            let collect = |es: &mut [pb::Entity], active| collect_to_depot_indexed(
                es, &c, 1, 4, "energy", 10.0, active, &depots, &by_id);
            // Equal distances break by ID. Hostile, dead and distant depots are excluded.
            assert_eq!(collect(&mut es, None), (10.0, Some(3)));
            set_resource_amount(&mut es[1], "energy", 0.0);
            // The preferred depot reopening must not interrupt the active recipient.
            assert_eq!(collect(&mut es, Some(3)), (10.0, Some(3)));
            assert_eq!(es[0].supply.as_ref().unwrap().delivery_depot_id, 2);
            set_resource_amount(&mut es[2], "energy", 599.0);
            assert_eq!(collect(&mut es, Some(3)), (10.0, Some(2)));
            set_resource_amount(&mut es[2], "energy", 600.0);
            assert_eq!(collect(&mut es, Some(2)), (10.0, Some(2)));
            set_resource_amount(&mut es[1], "energy", 600.0);
            set_resource_amount(&mut es[7], "energy", 600.0);
            let remaining = es[3].resource_deposit.as_ref().unwrap().remaining;
            assert_eq!(collect(&mut es, Some(2)), (0.0, Some(2)));
            assert_eq!(es[3].resource_deposit.as_ref().unwrap().remaining, remaining);
            set_resource_amount(&mut es[2], "energy", 590.0);
            assert_eq!(collect(&mut es, Some(2)), (10.0, Some(3)));
            // Active recipients are revalidated on every transfer.
            es[2].owner_player_id = "enemy".into();
            set_resource_amount(&mut es[1], "energy", 590.0);
            assert_eq!(collect(&mut es, Some(3)), (10.0, Some(2)));
        }
    }

    #[test]
    fn solar_escapes_maintenance_gaps_and_retains_full_throughput_across_ticks() {
        for kind in ["collector_solar", "collector_solar_v2"] {
            let c = content();
            let dt = 0.05;
            let batch = (c.get(kind).unwrap().collector.as_ref().unwrap().proximity_rate_per_second * dt) as f64;
            let mut es = vec![entity(1393, kind, 0.0),
                entity(1426, "mineral_storage_container", 604.36),
                entity(1453, "power_storage_pod", 965.72),
                entity(1452, "power_storage_pod", 1201.53), entity(4, "theta", 0.0)];
            es[0].supply = Some(pb::DepotSupply { depot_id: 1426, delivery_depot_id: 1426, ..Default::default() });
            set_resource_amount(&mut es[1], "energy", 100.0);
            set_resource_amount(&mut es[1], "minerals", 1000.0);
            set_resource_amount(&mut es[2], "energy", 10.0);
            set_resource_amount(&mut es[3], "energy", 10.0);
            let by_id = super::super::collection_entity_index(&es);
            let depots = CollectionDepots::new(&es, &c);
            let mut active = Some(1426);
            for tick in 0..240 {
                // Use actual operating payments, including sensor costs, before collection.
                operate(&mut es, &c, dt, &Default::default());
                if tick == 0 {
                    let gap = 100.0 - resource_amount(&es[1], "energy");
                    assert!(gap > 0.0 && gap < batch);
                    assert!(!es[2].supply.as_ref().unwrap().operational);
                    assert!(eligible_depot(&es[0], &es[2], &c));
                    assert_eq!(es[2].supply.as_ref().unwrap().missing_resources, ["minerals"]);
                }
                if tick == 120 {
                    // A separate consumer opens substantial room in the preferred
                    // depot; full-throughput transmission must remain stable.
                    set_resource_amount(&mut es[1], "energy", 90.0);
                }
                let (amount, recipient) = collect_to_depot_indexed(
                    &mut es, &c, 1393, 4, "energy", batch, active, &depots, &by_id);
                assert_eq!(recipient, Some(1453), "{kind} at tick {tick}");
                assert!((amount - batch).abs() < 1e-10);
                active = recipient;
            }
            // The nearer preferred depot has more than a full batch of room,
            // but must not steal the active recipient back.
            assert!(100.0 - resource_amount(&es[1], "energy") > batch);
            assert!((resource_amount(&es[2], "energy") - (10.0 + 240.0 * batch)).abs() < 1e-8);
            assert_eq!(resource_amount(&es[3], "energy"), 10.0);
            assert_eq!(es[0].supply.as_ref().unwrap().delivery_depot_id, 1426);
        }
    }

    #[test]
    fn solar_keeps_partial_recipient_without_full_batch_alternative_and_routes_finite_output() {
        let c = content();
        let mut es = vec![entity(1, "collector_solar", 0.0), entity(2, "habitat", 100.0),
            entity(3, "habitat", 200.0), entity(4, "theta", 0.0)];
        let by_id = super::super::collection_entity_index(&es);
        let depots = CollectionDepots::new(&es, &c);
        set_resource_amount(&mut es[1], "energy", 600.0);
        set_resource_amount(&mut es[2], "energy", 600.0);
        let mut active = Some(3);
        for _ in 0..100 {
            // Both depots have maintenance-sized gaps; the nearer depot cannot
            // accept a full 0.15 batch either. Do not ping-pong between them.
            for depot in &mut es[1..3] {
                let stock = resource_amount(depot, "energy");
                set_resource_amount(depot, "energy", stock - 0.0009);
            }
            let (amount, recipient) = collect_to_depot_indexed(
                &mut es, &c, 1, 4, "energy", 0.15, active, &depots, &by_id);
            assert_eq!(recipient, Some(3));
            assert!((amount - 0.0009).abs() < 1e-10);
            active = recipient;
        }
        set_resource_amount(&mut es[1], "energy", 600.0);
        assert_eq!(collect_to_depot_indexed(&mut es, &c, 1, 4, "energy", 0.15, active, &depots, &by_id), (0.0, Some(3)));
        set_resource_amount(&mut es[1], "energy", 590.0);
        assert_eq!(collect_to_depot_indexed(&mut es, &c, 1, 4, "energy", 0.15, active, &depots, &by_id), (0.15, Some(2)));

        // Near depletion, a nominal full batch is unavailable: retain a depot
        // that can hold all remaining source energy and debit exactly that amount.
        es[3].resource_deposit = Some(pb::ResourceDeposit { amount: 1.0, remaining: 0.01 });
        set_resource_amount(&mut es[2], "energy", 599.98);
        let result = collect_to_depot_indexed(&mut es, &c, 1, 4, "energy", 0.15, Some(3), &depots, &by_id);
        assert_eq!(result, (0.01, Some(3)));
        assert_eq!(es[3].resource_deposit.as_ref().unwrap().remaining, 0.0);
    }

    #[test]
    fn validates_ownership_capability_and_solar_range_but_allows_remote_worker_delivery() {
        let c = content();
        let mut es = vec![entity(1, "collector_solar", 0.0), entity(2, "habitat", 5000.0),
            entity(3, "worker", 0.0), entity(4, "factory", 0.0)];
        assert_eq!(assign_delivery_depot(&mut es, &c, "other", 1, 2), Err(pb::LifecycleReason::NotOwned));
        assert!(assign_delivery_depot(&mut es, &c, "me", 1, 2).is_err());
        assert!(assign_delivery_depot(&mut es, &c, "me", 3, 4).is_err());
        assert!(assign_delivery_depot(&mut es, &c, "me", 4, 0).is_err());
        assign_delivery_depot(&mut es, &c, "me", 3, 2).unwrap();
        es[1].owner_player_id = "enemy".into();
        assert!(assign_delivery_depot(&mut es, &c, "me", 3, 2).is_err());
        assert_eq!(es[2].supply.as_ref().unwrap().delivery_depot_id, 2);
    }
}
