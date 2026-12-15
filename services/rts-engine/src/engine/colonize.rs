//! Redis-free colonization transitions. Only active channels are stepped; conversion
//! is deferred until all damage for the tick has resolved.
use std::collections::HashMap;

use super::{intent::IntentManager, state, ContentPack};
use crate::{pb, spawn_config::UNIVERSE_OWNER};
use pb::ColonizeRejectionReason as Reason;

pub(super) fn target_eligible(
    target: &pb::Entity,
    target_type: &str,
    content: &ContentPack,
) -> Result<(), Reason> {
    if target.entity_type_id != target_type {
        return Err(Reason::TargetWrongType);
    }
    if !matches!(target.owner_player_id.as_str(), UNIVERSE_OWNER | "neutral") {
        return Err(Reason::TargetNotNeutral);
    }
    if !target.health.is_finite() || target.health <= 0.0 {
        return Err(Reason::TargetDead);
    }
    if !content
        .get(&target.entity_type_id)
        .and_then(|d| d.resource_node.as_ref())
        .is_some_and(|node| node.resource_type == "food")
    {
        return Err(Reason::TargetNoDeposit);
    }
    if !target.resource_deposit.as_ref().is_some_and(|d| {
        d.amount.is_finite() && d.remaining.is_finite() && d.amount > 0.0 && d.remaining > 0.0
    }) {
        return Err(Reason::TargetNoDeposit);
    }
    Ok(())
}

pub(super) fn preflight<'a>(
    actor: Option<&pb::Entity>,
    target: Option<&pb::Entity>,
    player: &str,
    content: &'a ContentPack,
) -> Result<&'a crate::content::ColonizeOptionDef, Reason> {
    let actor = actor.ok_or(Reason::ActorMissing)?;
    if actor.owner_player_id != player {
        return Err(Reason::ActorNotOwned);
    }
    if !actor.health.is_finite() || actor.health <= 0.0 {
        return Err(Reason::ActorDead);
    }
    let option = content
        .get(&actor.entity_type_id)
        .and_then(|d| d.colonizes.as_ref())
        .ok_or(Reason::ActorUnsupported)?;
    if content.get(&option.becomes).is_none() {
        return Err(Reason::ActorUnsupported);
    }
    let target = target.ok_or(Reason::TargetMissing)?;
    target_eligible(target, &option.entity_type_id, content)?;
    let (a, b) = actor.pos.zip(target.pos).ok_or(Reason::OutOfRange)?;
    // Widen before squaring, so large coordinates cannot overflow to infinity.
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    let distance = dx * dx + dy * dy;
    if !distance.is_finite() || distance > f64::from(option.range).powi(2) {
        return Err(Reason::OutOfRange);
    }
    Ok(option)
}

#[derive(Debug, PartialEq)]
pub(super) enum Step {
    Progress(u64, f32),
    Cancel(u64, u64, Reason),
}

/// Reuse collection's index while its vector positions are still valid. Jobs
/// and effects scale with active channels, not with the number of world entities.
pub(super) fn step(
    entities: &[pb::Entity],
    content: &ContentPack,
    intents: &mut IntentManager,
    by_id: &HashMap<u64, usize>,
    dt: f32,
) -> Vec<Step> {
    let mut ids: Vec<_> = intents
        .active_intents()
        .iter()
        .filter_map(|(id, active)| {
            matches!(
                active.action.exec,
                Some(pb::action_state::Exec::Colonize(_))
            )
            .then_some(*id)
        })
        .collect();
    ids.sort_unstable();
    let mut effects = Vec::with_capacity(ids.len());
    for id in ids {
        let active = intents.active_intents_mut().get_mut(&id).unwrap();
        let Some(pb::action_state::Exec::Colonize(channel)) = active.action.exec.as_mut() else {
            unreachable!()
        };
        let actor = by_id.get(&id).map(|&i| &entities[i]);
        let target = by_id.get(&channel.planet_entity_id).map(|&i| &entities[i]);
        match preflight(actor, target, &active.metadata.player_id, content) {
            Ok(option) => {
                if dt.is_finite() && dt > 0.0 {
                    // Quantize to simulation steps rather than accumulating f32
                    // error for thousands of ticks. Checkpoints retain this fraction.
                    let steps = (f64::from(option.duration_seconds) / f64::from(dt))
                        .ceil()
                        .max(1.0);
                    let elapsed = (f64::from(channel.progress) * steps).round();
                    channel.progress = ((elapsed + 1.0) / steps).min(1.0) as f32;
                }
                effects.push(Step::Progress(id, channel.progress));
            }
            Err(reason) => effects.push(Step::Cancel(
                id,
                channel.planet_entity_id,
                if reason == Reason::ActorUnsupported {
                    Reason::ContentChanged
                } else {
                    reason
                },
            )),
        }
    }
    effects
}

/// Complete one candidate after damage resolution. Revalidate immediately, so
/// two claims on one planet cannot duplicate stock. No destruction path is used.
pub(super) fn complete(
    entities: &mut Vec<pb::Entity>,
    content: &ContentPack,
    actor_id: u64,
    planet_id: u64,
    player: &str,
) -> Result<(), Reason> {
    let actor_index = entities.iter().position(|e| e.id == actor_id);
    let planet_index = entities.iter().position(|e| e.id == planet_id);
    let option = preflight(
        actor_index.map(|i| &entities[i]),
        planet_index.map(|i| &entities[i]),
        player,
        content,
    )?;
    let product = option.becomes.as_str();
    let definition = content.get(product).ok_or(Reason::ContentChanged)?;
    let actor_index = actor_index.unwrap();
    let planet_index = planet_index.unwrap();
    let food = entities[planet_index]
        .resource_deposit
        .as_ref()
        .unwrap()
        .remaining;
    let cargo = entities[actor_index].resources.take();
    state::convert_planet_in_place(&mut entities[planet_index], product, player, content);
    let planet = &mut entities[planet_index];
    let credit = |planet: &mut pb::Entity, resource: &str, amount: f64| {
        let capacity = definition
            .max_capacity
            .get(resource)
            .copied()
            .unwrap_or(0.0) as f64;
        state::set_resource_amount(
            planet,
            resource,
            (state::resource_amount(planet, resource) + amount).clamp(0.0, capacity),
        );
    };
    credit(planet, "food", food);
    for entry in cargo.into_iter().flat_map(|inventory| inventory.resources) {
        credit(planet, &entry.resource_type, entry.amount);
    }
    entities.remove(actor_index);
    // Completion-only cleanup: converted sources are no longer collection
    // nodes, and the consumed depot must not remain a sticky assignment.
    for entity in entities {
        if let Some(supply) = entity.supply.as_mut() {
            if supply.depot_id == actor_id || supply.depot_id == planet_id {
                supply.depot_id = 0;
            }
            if supply.delivery_depot_id == actor_id || supply.delivery_depot_id == planet_id {
                supply.delivery_depot_id = 0;
            }
        }
    }
    Ok(())
}

pub(super) fn progress_update(
    entity_id: u64,
    progress: f32,
) -> crate::io::redis::ConstructionProgressUpdate {
    crate::io::redis::ConstructionProgressUpdate {
        entity_id,
        intent_kind: "colonize",
        target_entity_type_id: "planet_blue_inhabitated".into(),
        progress,
    }
}

/// Restore-time reconciliation only: a checkpoint's derived marker must never
/// keep an entity inactive when no valid active channel was reconstructed.
pub(super) fn restore_activity(entities: &mut [pb::Entity], intents: &IntentManager) {
    for entity in entities {
        let kind = intents.active_intents().get(&entity.id).and_then(|active| {
            match active.action.exec.as_ref() {
                Some(pb::action_state::Exec::Upgrade(_)) => Some("upgrade"),
                Some(pb::action_state::Exec::Colonize(_)) => Some("colonize"),
                _ => None,
            }
        });
        state::set_channel(entity, kind);
    }
}

pub(super) fn finish_channel(
    entities: &mut [pb::Entity],
    intents: &mut IntentManager,
    actor_id: u64,
) -> Option<super::intent::IntentMetadata> {
    if let Some(entity) = entities.iter_mut().find(|e| e.id == actor_id) {
        state::set_channel(entity, None);
        entity.vel = Some(pb::Vec2 { x: 0.0, y: 0.0 });
        entity.force = Some(pb::Vec2 { x: 0.0, y: 0.0 });
    }
    intents.finish(actor_id)
}

pub(super) struct Completion {
    pub actor_id: u64,
    pub planet_id: u64,
    pub metadata: super::intent::IntentMetadata,
    pub rejection: Option<Reason>,
}

/// Call only after the tick's death resolution. Effects describe lifecycle and
/// non-destructive removal, never a combat/despawn effect.
pub(super) fn complete_ready(
    entities: &mut Vec<pb::Entity>,
    content: &ContentPack,
    intents: &mut IntentManager,
) -> Vec<Completion> {
    let mut candidates: Vec<_> = intents
        .active_intents()
        .iter()
        .filter_map(|(id, active)| match active.action.exec.as_ref() {
            Some(pb::action_state::Exec::Colonize(channel)) if channel.progress >= 1.0 => Some((
                *id,
                channel.planet_entity_id,
                active.metadata.player_id.clone(),
            )),
            _ => None,
        })
        .collect();
    candidates.sort_unstable_by_key(|candidate| candidate.0);
    let mut effects = Vec::with_capacity(candidates.len());
    for (actor_id, planet_id, player) in candidates {
        let rejection = complete(entities, content, actor_id, planet_id, &player)
            .err()
            .map(|reason| {
                if reason == Reason::ActorUnsupported {
                    Reason::ContentChanged
                } else {
                    reason
                }
            });
        let metadata = finish_channel(entities, intents, actor_id).unwrap();
        intents.detach_convoy_member(actor_id);
        intents.detach_sentry_member(actor_id);
        intents.detach_escort_member(actor_id);
        effects.push(Completion {
            actor_id,
            planet_id,
            metadata,
            rejection,
        });
    }
    effects
}

/// Consumption is metadata on an actual removal, never a new source of entity IDs.
pub(super) fn append_consumption(delta: &mut pb::Delta, consumed: &[u64]) {
    delta.non_destructive_removed_entity_ids.extend(
        consumed
            .iter()
            .copied()
            .filter(|id| delta.removed_entity_ids.binary_search(id).is_ok()),
    );
    delta.non_destructive_removed_entity_ids.sort_unstable();
    delta.non_destructive_removed_entity_ids.dedup();
}

pub(super) fn rejection_detail(
    planet_id: Option<u64>,
    reason: Reason,
) -> pb::ColonizeRejectionDetail {
    pb::ColonizeRejectionDetail {
        reason: reason as i32,
        planet_entity_id: planet_id,
    }
}

pub(super) fn interruption_event(
    emitted: &mut std::collections::HashSet<(Vec<u8>, pb::LifecycleState)>,
    metadata: &super::intent::IntentMetadata,
    detail: Option<&pb::ColonizeRejectionDetail>,
    tick: u64,
) -> Option<pb::LifecycleEvent> {
    let mut event = lifecycle_event(
        emitted, metadata, None, None, pb::LifecycleState::Canceled,
        pb::LifecycleReason::Interrupted, tick,
    )?;
    event.colonize_rejection = detail.cloned();
    Some(event)
}

/// Prepare the shipped lifecycle payload and dedupe before any publication I/O.
pub(super) fn lifecycle_event(
    emitted: &mut std::collections::HashSet<(Vec<u8>, pb::LifecycleState)>,
    metadata: &super::intent::IntentMetadata,
    planet_id: Option<u64>,
    rejection: Option<Reason>,
    lifecycle: pb::LifecycleState,
    reason: pb::LifecycleReason,
    tick: u64,
) -> Option<pb::LifecycleEvent> {
    let key = [
        metadata.intent_id.as_slice(),
        &metadata.entity_id.to_le_bytes(),
    ]
    .concat();
    if !emitted.insert((key, lifecycle)) {
        return None;
    }
    Some(pb::LifecycleEvent {
        entity_id: metadata.entity_id,
        intent_id: metadata.intent_id.clone(),
        client_cmd_id: metadata.client_cmd_id.clone(),
        player_id: metadata.player_id.clone(),
        protocol_version: metadata.protocol_version,
        server_tick: tick,
        state: lifecycle as i32,
        reason: reason as i32,
        colonize_rejection: rejection.map(|reason| rejection_detail(planet_id, reason)),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        collection_entity_index, discovery, intent::IntentMetadata, logistics, Engine,
    };
    use super::*;
    use prost::Message;

    fn habitat_colonize_range(pack: &ContentPack) -> f32 {
        pack.entity_types["habitat"].colonizes.as_ref().unwrap().range
    }

    fn fixture() -> (ContentPack, state::GameState, IntentManager) {
        let content = ContentPack::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/content/entities.yaml"),
        )
        .unwrap();
        let mut actor = state::neutral_entity(4, "habitat", 0.0, 0.0, &content);
        actor.owner_player_id = "alice".into();
        for (resource, amount) in [("food", 10.0), ("energy", 20.0), ("minerals", 30.0)] {
            state::set_resource_amount(&mut actor, resource, amount);
        }
        let planet_x = habitat_colonize_range(&content) / 2.0;
        let mut planet = state::neutral_entity(9, "planet_blue", planet_x, 0.0, &content);
        planet.resource_deposit = Some(pb::ResourceDeposit {
            amount: 100.0,
            remaining: 50.0,
        });
        let world = state::GameState {
            entities: vec![actor, planet],
            tick: 0,
            generation: Default::default(),
            discovered_entities: Default::default(),
            technologies: Default::default(),
        };
        let intents = IntentManager::new(content.entity_types.clone(), 0.5, 100.0);
        (content, world, intents)
    }

    fn metadata(id: u64, policy: pb::IntentPolicy) -> IntentMetadata {
        IntentMetadata {
            entity_id: id,
            intent_id: vec![id as u8; 16],
            client_cmd_id: vec![id as u8 + 1; 16],
            player_id: "alice".into(),
            protocol_version: super::super::ENGINE_PROTOCOL_MAJOR,
            server_tick: 0,
            policy,
        }
    }

    fn activate(world: &mut state::GameState, intents: &mut IntentManager, id: u64) {
        let outcome = intents.try_activate(
            pb::Intent {
                kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
                    entity_id: id,
                    planet_entity_id: 9,
                })),
            },
            metadata(id, pb::IntentPolicy::ReplaceActive),
            "habitat",
        );
        assert!(outcome.started.is_some());
        state::set_channel(
            world.entities.iter_mut().find(|e| e.id == id).unwrap(),
            Some("colonize"),
        );
    }

    fn progress(intents: &IntentManager, id: u64) -> f32 {
        let Some(pb::action_state::Exec::Colonize(channel)) =
            intents.active_intents()[&id].action.exec.as_ref()
        else {
            panic!("expected colonization")
        };
        channel.progress
    }

    fn ready(intents: &mut IntentManager, id: u64) {
        let Some(pb::action_state::Exec::Colonize(channel)) = intents
            .active_intents_mut()
            .get_mut(&id)
            .unwrap()
            .action
            .exec
            .as_mut()
        else {
            panic!("expected colonization")
        };
        channel.progress = 1.0;
    }

    #[test]
    fn second_colonization_result_is_defined_entirely_by_content() {
        let (pack, mut world, _) = fixture();
        let mut definitions = pack.entity_types.clone();
        let mut actor = definitions["habitat"].clone();
        let option = actor.colonizes.as_mut().unwrap();
        option.entity_type_id = "fixture_target".into();
        option.becomes = "fixture_result".into();
        definitions.insert("fixture_actor".into(), actor);
        definitions.insert("fixture_target".into(), definitions["planet_blue"].clone());
        definitions.insert("fixture_result".into(), definitions["planet_blue_inhabitated"].clone());
        let pack = ContentPack::from_definitions(serde_json::json!({
            "entity_types": definitions, "resource_types": pack.resource_types, "technologies": pack.technologies,
        })).unwrap();
        world.entities[0].entity_type_id = "fixture_actor".into();
        world.entities[1].entity_type_id = "fixture_target".into();
        assert_eq!(preflight(Some(&world.entities[0]), Some(&world.entities[1]), "alice", &pack).unwrap().becomes, "fixture_result");
        complete(&mut world.entities, &pack, 4, 9, "alice").unwrap();
        assert_eq!(world.entities.len(), 1);
        assert_eq!(world.entities[0].id, 9);
        assert_eq!(world.entities[0].entity_type_id, "fixture_result");
    }

    #[test]
    fn acceptance_reports_each_typed_reason() {
        let (pack, world, _) = fixture();
        let actor = &world.entities[0];
        let planet = &world.entities[1];
        // A helper item (not a closure) keeps each call's borrow independent, so
        // the cloned fixtures can be mutated between checks.
        fn check(
            pack: &ContentPack,
            actor: Option<&pb::Entity>,
            target: Option<&pb::Entity>,
        ) -> Result<(), Reason> {
            preflight(actor, target, "alice", pack).map(|_| ())
        }
        assert_eq!(check(&pack, Some(actor), Some(planet)), Ok(()));
        assert_eq!(check(&pack, None, Some(planet)), Err(Reason::ActorMissing));
        assert_eq!(check(&pack, Some(actor), None), Err(Reason::TargetMissing));
        let mut foreign = actor.clone();
        foreign.owner_player_id = "bob".into();
        assert_eq!(
            check(&pack, Some(&foreign), Some(planet)),
            Err(Reason::ActorNotOwned)
        );
        let mut dead = actor.clone();
        dead.health = 0.0;
        assert_eq!(check(&pack, Some(&dead), Some(planet)), Err(Reason::ActorDead));
        let mut unsupported = actor.clone();
        unsupported.entity_type_id = "worker".into();
        assert_eq!(
            check(&pack, Some(&unsupported), Some(planet)),
            Err(Reason::ActorUnsupported)
        );
        let mut wrong = planet.clone();
        wrong.entity_type_id = "planet_ice".into();
        assert_eq!(
            check(&pack, Some(actor), Some(&wrong)),
            Err(Reason::TargetWrongType)
        );
        let mut owned = planet.clone();
        owned.owner_player_id = "bob".into();
        assert_eq!(
            check(&pack, Some(actor), Some(&owned)),
            Err(Reason::TargetNotNeutral)
        );
        owned.owner_player_id.clear();
        assert_eq!(
            check(&pack, Some(actor), Some(&owned)),
            Err(Reason::TargetNotNeutral)
        );
        let mut dead = planet.clone();
        dead.health = 0.0;
        assert_eq!(check(&pack, Some(actor), Some(&dead)), Err(Reason::TargetDead));
        let mut empty = planet.clone();
        empty.resource_deposit = None;
        assert_eq!(
            check(&pack, Some(actor), Some(&empty)),
            Err(Reason::TargetNoDeposit)
        );
        for (amount, remaining) in [(0.0, 1.0), (1.0, 0.0), (1.0, -1.0)] {
            empty.resource_deposit = Some(pb::ResourceDeposit { amount, remaining });
            assert_eq!(
                check(&pack, Some(actor), Some(&empty)),
                Err(Reason::TargetNoDeposit)
            );
        }
        for reason in [
            Reason::ActorMissing,
            Reason::ActorNotOwned,
            Reason::ActorDead,
            Reason::ActorUnsupported,
            Reason::TargetMissing,
            Reason::TargetWrongType,
            Reason::TargetNotNeutral,
            Reason::TargetDead,
            Reason::TargetNoDeposit,
            Reason::OutOfRange,
            Reason::ContentChanged,
            Reason::Interrupted,
        ] {
            let detail = rejection_detail(Some(9), reason);
            let decoded =
                pb::ColonizeRejectionDetail::decode(detail.encode_to_vec().as_slice()).unwrap();
            assert_eq!(decoded.reason, reason as i32);
            assert_eq!(decoded.planet_entity_id, Some(9));
        }
    }

    #[test]
    fn missing_and_foreign_actors_emit_one_typed_lifecycle_rejection() {
        let (pack, world, _) = fixture();
        let mut foreign = world.entities[0].clone();
        foreign.owner_player_id = "bob".into();
        for (actor, expected) in [
            (None, Reason::ActorMissing),
            (Some(&foreign), Reason::ActorNotOwned),
        ] {
            let reason = preflight(actor, Some(&world.entities[1]), "alice", &pack).unwrap_err();
            assert_eq!(reason, expected);
            let mut emitted = Default::default();
            let metadata = metadata(4, pb::IntentPolicy::ReplaceActive);
            let event = lifecycle_event(
                &mut emitted,
                &metadata,
                Some(9),
                Some(reason),
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::InvalidTarget,
                7,
            )
            .unwrap();
            let event = pb::LifecycleEvent::decode(event.encode_to_vec().as_slice()).unwrap();
            assert_eq!(event.player_id, "alice");
            assert_eq!(event.entity_id, 4);
            assert_eq!(event.server_tick, 7);
            assert_eq!(
                event.colonize_rejection.unwrap(),
                rejection_detail(Some(9), expected)
            );
            assert!(lifecycle_event(
                &mut emitted,
                &metadata,
                Some(9),
                Some(reason),
                pb::LifecycleState::Rejected,
                pb::LifecycleReason::InvalidTarget,
                7
            )
            .is_none());
        }
    }

    #[test]
    fn separated_pair_cannot_complete_even_after_progress_reaches_one() {
        let (pack, mut world, mut intents) = fixture();
        activate(&mut world, &mut intents, 4);
        ready(&mut intents, 4);
        let deposit = world.entities[1].resource_deposit;
        world.entities[1].pos.as_mut().unwrap().x = habitat_colonize_range(&pack) + 1.0;
        let effects = complete_ready(&mut world.entities, &pack, &mut intents);
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0].rejection, Some(Reason::OutOfRange));
        assert_eq!(world.entities[1].resource_deposit, deposit);
        assert_eq!(world.entities[1].owner_player_id, UNIVERSE_OWNER);
        assert_eq!(
            world.entities[0].health,
            pack.entity_types["habitat"].health
        );
        assert_eq!(world.entities.len(), 2);
    }

    #[test]
    fn identical_tick_sequences_produce_identical_worlds_and_completion_events() {
        let run = || {
            let (pack, mut world, mut intents) = fixture();
            activate(&mut world, &mut intents, 4);
            let by_id = collection_entity_index(&world.entities);
            for _ in 0..2400 {
                step(&world.entities, &pack, &mut intents, &by_id, 0.05);
            }
            let completed = complete_ready(&mut world.entities, &pack, &mut intents);
            let effect = &completed[0];
            let event = lifecycle_event(
                &mut Default::default(),
                &effect.metadata,
                Some(effect.planet_id),
                effect.rejection,
                pb::LifecycleState::Finished,
                pb::LifecycleReason::None,
                2400,
            )
            .unwrap();
            assert_eq!(event.state, pb::LifecycleState::Finished as i32);
            assert!(event.colonize_rejection.is_none());
            (world.entities, event.encode_to_vec())
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn range_is_inclusive_and_euclidean() {
        let (pack, mut world, _) = fixture();
        let range = habitat_colonize_range(&pack);
        for (x, y, expected) in [
            (range, 0.0, Ok(())),
            (range + 0.01, 0.0, Err(Reason::OutOfRange)),
            (range, range, Err(Reason::OutOfRange)),
        ] {
            world.entities[1].pos = Some(pb::Vec2 { x, y });
            assert_eq!(
                preflight(
                    Some(&world.entities[0]),
                    Some(&world.entities[1]),
                    "alice",
                    &pack
                )
                .map(|_| ()),
                expected
            );
        }
    }

    #[test]
    fn channel_progress_is_tick_driven() {
        let (pack, mut world, mut intents) = fixture();
        let before = world.entities.clone();
        activate(&mut world, &mut intents, 4);
        let index = collection_entity_index(&world.entities);
        step(&world.entities, &pack, &mut intents, &index, 0.0);
        assert_eq!(progress(&intents, 4), 0.0);
        for tick in 1..2400 {
            assert_eq!(
                step(&world.entities, &pack, &mut intents, &index, 0.05).len(),
                1
            );
            assert!(
                progress(&intents, 4) < 1.0,
                "completed early at tick {tick}"
            );
        }
        assert_eq!(
            step(&world.entities, &pack, &mut intents, &index, 0.05),
            vec![Step::Progress(4, 1.0)]
        );
        assert_eq!(
            world.entities[0].resources, before[0].resources,
            "no channel resource charge"
        );
        assert_eq!(world.entities[1], before[1]);
        let effects = complete_ready(&mut world.entities, &pack, &mut intents);
        assert_eq!(effects.len(), 1);
        assert!(effects[0].rejection.is_none());
        assert!(intents.active_intents().is_empty());
    }

    #[test]
    fn removed_colonization_result_cancels_with_content_changed() {
        let (mut pack, mut world, mut intents) = fixture();
        activate(&mut world, &mut intents, 4);
        pack.entity_types.remove("planet_blue_inhabitated");
        let index = collection_entity_index(&world.entities);
        assert_eq!(step(&world.entities, &pack, &mut intents, &index, 0.05),
            vec![Step::Cancel(4, 9, Reason::ContentChanged)]);
        finish_channel(&mut world.entities, &mut intents, 4).unwrap();
        assert!(!intents.active_intents().contains_key(&4));
        assert_eq!(world.entities[1].entity_type_id, "planet_blue");
    }

    #[test]
    fn channel_cancellation_preserves_inventory_and_deposit() {
        for reason in [
            Reason::OutOfRange,
            Reason::ActorNotOwned,
            Reason::TargetNotNeutral,
            Reason::TargetNoDeposit,
            Reason::ActorDead,
            Reason::TargetDead,
            Reason::TargetMissing,
            Reason::ContentChanged,
        ] {
            let (mut pack, mut world, mut intents) = fixture();
            activate(&mut world, &mut intents, 4);
            let index = collection_entity_index(&world.entities);
            for _ in 0..10 {
                step(&world.entities, &pack, &mut intents, &index, 0.05);
            }
            let stock = world.entities[0].resources.clone();
            let deposit = world.entities[1].resource_deposit;
            match reason {
                Reason::OutOfRange => world.entities[1].pos.as_mut().unwrap().x = habitat_colonize_range(&pack) + 1.0,
                Reason::ActorNotOwned => world.entities[0].owner_player_id = "bob".into(),
                Reason::TargetNotNeutral => world.entities[1].owner_player_id = "bob".into(),
                Reason::TargetNoDeposit => {
                    world.entities[1]
                        .resource_deposit
                        .as_mut()
                        .unwrap()
                        .remaining = 0.0
                }
                Reason::ActorDead => world.entities[0].health = 0.0,
                Reason::TargetDead => world.entities[1].health = 0.0,
                Reason::TargetMissing => {
                    world.entities.pop();
                }
                Reason::ContentChanged => {
                    pack.entity_types.get_mut("habitat").unwrap().colonizes = None
                }
                _ => unreachable!(),
            }
            let index = collection_entity_index(&world.entities);
            assert_eq!(
                step(&world.entities, &pack, &mut intents, &index, 0.05),
                vec![Step::Cancel(4, 9, reason)]
            );
            let metadata = finish_channel(&mut world.entities, &mut intents, 4).unwrap();
            assert_eq!(metadata.entity_id, 4);
            assert_eq!(world.entities[0].resources, stock);
            assert!(!state::channel_inactive(&world.entities[0]));
            if let Some(planet) = world.entities.get(1) {
                assert_eq!(planet.entity_type_id, "planet_blue");
                if reason != Reason::TargetNoDeposit {
                    assert_eq!(planet.resource_deposit, deposit);
                }
            }
        }
    }

    #[test]
    fn channel_cancels_when_a_worker_depletes_the_target_deposit() {
        let (pack, mut world, mut intents) = fixture();
        activate(&mut world, &mut intents, 4);
        assert_eq!(
            state::take_from_deposit(&mut world.entities[1], 100.0),
            50.0
        );
        assert_eq!(
            state::transform_depleted_resource_nodes(&mut world.entities, &pack, None),
            vec![9]
        );
        let index = collection_entity_index(&world.entities);
        assert_eq!(
            step(&world.entities, &pack, &mut intents, &index, 0.05),
            vec![Step::Cancel(4, 9, Reason::TargetWrongType)]
        );
    }

    #[test]
    fn completion_preserves_identity_and_transfers_stock_once() {
        for overflow in [false, true] {
            let (mut pack, mut world, mut intents) = fixture();
            pack.entity_types
                .get_mut("planet_blue_inhabitated")
                .unwrap()
                .initial_resources = [
                ("food".into(), 100.0),
                ("energy".into(), 50.0),
                ("minerals".into(), 25.0),
            ]
            .into();
            let actor = &mut world.entities[0];
            if overflow {
                for r in ["food", "energy", "minerals"] {
                    state::set_resource_amount(actor, r, 10000.0);
                }
            }
            world.entities[1].health = 1.0;
            world.entities[1].vel = Some(pb::Vec2 { x: 2.0, y: -3.0 });
            world.entities[1].supply = Some(pb::DepotSupply::default());
            let position = world.entities[1].pos;
            activate(&mut world, &mut intents, 4);
            ready(&mut intents, 4);
            let effects = complete_ready(&mut world.entities, &pack, &mut intents);
            assert_eq!(effects.len(), 1);
            assert!(effects[0].rejection.is_none());
            assert_eq!(effects[0].metadata.intent_id, vec![4; 16]);
            assert_eq!(effects[0].actor_id, 4);
            assert_eq!(effects[0].planet_id, 9);
            assert_eq!(world.entities.len(), 1);
            let planet = &world.entities[0];
            assert_eq!(planet.id, 9);
            assert_eq!(planet.pos, position);
            assert_eq!(planet.owner_player_id, "alice");
            assert_eq!(planet.entity_type_id, "planet_blue_inhabitated");
            assert_eq!(
                planet.health,
                pack.entity_types["planet_blue_inhabitated"].health
            );
            assert_eq!(planet.vel, Some(pb::Vec2 { x: 0.0, y: 0.0 }));
            assert_eq!(planet.force, Some(pb::Vec2 { x: 0.0, y: 0.0 }));
            assert!(planet.resource_deposit.is_none());
            assert!(planet.supply.is_none());
            assert!(planet.projectile.is_none());
            for (r, exact) in [("food", 160.0), ("energy", 70.0), ("minerals", 55.0)] {
                assert_eq!(
                    state::resource_amount(planet, r),
                    if overflow {
                        pack.entity_types["planet_blue_inhabitated"].max_capacity[r] as f64
                    } else {
                        exact
                    }
                );
            }
            let saved = world.entities.clone();
            assert!(complete_ready(&mut world.entities, &pack, &mut intents).is_empty());
            assert_eq!(world.entities, saved, "stock must not be credited twice");
            assert_eq!(
                complete(&mut world.entities, &pack, 4, 9, "alice"),
                Err(Reason::ActorMissing)
            );
        }
    }

    #[test]
    fn competing_claims_resolve_in_habitat_id_order() {
        for reverse in [false, true] {
            let (pack, mut world, mut intents) = fixture();
            let mut second = world.entities[0].clone();
            second.id = 5;
            world.entities.push(second);
            if reverse {
                world.entities.reverse();
            }
            for id in if reverse { [5, 4] } else { [4, 5] } {
                activate(&mut world, &mut intents, id);
                ready(&mut intents, id);
            }
            let effects = complete_ready(&mut world.entities, &pack, &mut intents);
            assert_eq!(
                effects
                    .iter()
                    .map(|e| (e.actor_id, e.rejection))
                    .collect::<Vec<_>>(),
                vec![(4, None), (5, Some(Reason::TargetWrongType))]
            );
            let planet = world.entities.iter().find(|e| e.id == 9).unwrap();
            let survivor = world.entities.iter().find(|e| e.id == 5).unwrap();
            assert_eq!(state::resource_amount(planet, "food"), 60.0);
            assert_eq!(state::resource_amount(survivor, "food"), 10.0);
            assert!(!state::channel_inactive(survivor));
            assert_eq!(
                preflight(Some(survivor), Some(planet), "alice", &pack).map(|_| ()),
                Err(Reason::TargetWrongType)
            );
        }
    }

    #[test]
    fn endpoint_death_on_completion_tick_prevents_conversion() {
        for victim in [4, 9] {
            let (pack, mut world, mut intents) = fixture();
            activate(&mut world, &mut intents, 4);
            ready(&mut intents, 4);
            world
                .entities
                .iter_mut()
                .find(|e| e.id == victim)
                .unwrap()
                .health = 0.0;
            let deposit = world.entities[1].resource_deposit;
            let effects = complete_ready(&mut world.entities, &pack, &mut intents);
            assert_eq!(effects.len(), 1);
            assert_eq!(
                effects[0].rejection,
                Some(if victim == 4 {
                    Reason::ActorDead
                } else {
                    Reason::TargetDead
                })
            );
            assert_eq!(world.entities.len(), 2);
            assert_eq!(world.entities[1].entity_type_id, "planet_blue");
            assert_eq!(world.entities[1].resource_deposit, deposit);
            assert!(intents.active_intents().is_empty());
        }
    }

    #[test]
    fn completion_delta_is_atomic_and_non_destructive() {
        let (pack, mut world, mut intents) = fixture();
        let mut worker = state::neutral_entity(10, "worker", 1000.0, 100.0, &pack);
        worker.owner_player_id = "alice".into();
        worker.supply = Some(pb::DepotSupply {
            depot_id: 4,
            delivery_depot_id: 4,
            ..Default::default()
        });
        world.entities.push(worker);
        world.entities[1].supply = Some(pb::DepotSupply::default());
        activate(&mut world, &mut intents, 4);
        ready(&mut intents, 4);
        let previous = world.clone_for_delta();
        let effects = complete_ready(&mut world.entities, &pack, &mut intents);
        world.tick += 1;
        let mut delta = crate::delta::compute_delta(
            &previous,
            &world,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            0.01,
            0.01,
            &Default::default(),
            &Default::default(),
        );
        let consumed: Vec<_> = effects
            .iter()
            .filter(|e| e.rejection.is_none())
            .map(|e| e.actor_id)
            .collect();
        append_consumption(&mut delta, &consumed);
        append_consumption(&mut delta, &[777]); // Never reveal an ID absent from actual removals.
        let delta = pb::Delta::decode(delta.encode_to_vec().as_slice()).unwrap();
        assert_eq!(delta.removed_entity_ids, vec![4]);
        assert_eq!(delta.non_destructive_removed_entity_ids, vec![4]);
        assert!(delta.kinetic_removals.is_empty());
        let planet = delta.updates.iter().find(|e| e.id == 9).unwrap();
        assert_eq!(planet.owner_player_id.as_deref(), Some("alice"));
        assert_eq!(
            planet.entity_type_id.as_deref(),
            Some("planet_blue_inhabitated")
        );
        assert!(planet.clear_resource_deposit);
        assert!(planet.clear_supply);
        let worker = world
            .entities
            .iter()
            .find(|e| e.id == 10)
            .unwrap()
            .supply
            .as_ref()
            .unwrap();
        assert_eq!(worker.depot_id, 0);
        assert_eq!(worker.delivery_depot_id, 0);
    }

    #[test]
    fn colonize_preserves_replace_and_busy_policy() {
        let (pack, mut world, mut intents) = fixture();
        let upgrade = pb::Intent {
            kind: Some(pb::intent::Kind::Upgrade(pb::UpgradeIntent {
                entity_id: 4,
                target_entity_type_id: "processor".into(),
            })),
        };
        intents.try_activate(
            upgrade,
            metadata(4, pb::IntentPolicy::ReplaceActive),
            "habitat",
        );
        let stock = world.entities[0].resources.clone();
        assert!(preflight(
            Some(&world.entities[0]),
            Some(&world.entities[1]),
            "alice",
            &pack
        )
        .is_ok());
        let order = || pb::Intent {
            kind: Some(pb::intent::Kind::Colonize(pb::ColonizeIntent {
                entity_id: 4,
                planet_entity_id: 9,
            })),
        };
        for policy in [pb::IntentPolicy::Append, pb::IntentPolicy::ClearThenAppend] {
            assert!(
                intents
                    .try_activate(order(), metadata(4, policy), "habitat")
                    .rejected_busy
            );
            assert!(matches!(
                intents.active_intents()[&4].action.exec,
                Some(pb::action_state::Exec::Upgrade(_))
            ));
        }
        let outcome = intents.try_activate(
            order(),
            metadata(4, pb::IntentPolicy::ReplaceActive),
            "habitat",
        );
        assert_eq!(outcome.canceled.len(), 1);
        assert!(outcome.started.is_some());
        state::set_channel(&mut world.entities[0], Some("colonize"));
        assert_eq!(world.entities[0].resources, stock);
    }

    #[test]
    fn channeling_habitat_is_inactive() {
        let (pack, mut world, mut intents) = fixture();
        activate(&mut world, &mut intents, 4);
        let stock = world.entities[0].resources.clone();
        let disabled = [4].into();
        assert!(logistics::operate(&mut world.entities, &pack, 60.0, &disabled).is_empty());
        state::regenerate_inventory(&mut world.entities, &pack, 60.0);
        assert_eq!(world.entities[0].resources, stock);
        assert!(!world.entities[0].supply.as_ref().unwrap().operational);
        let mut enemy = state::neutral_entity(11, "scout", 300.0, 0.0, &pack);
        enemy.owner_player_id = "bob".into();
        world.entities.push(enemy);
        let combat = crate::combat::CombatSystem::default().tick_with_player_orders(
            &mut world.entities,
            &pack,
            1,
            0.05,
            &intents.active_intents().keys().copied().collect(),
        );
        assert!(combat.laser_shots.iter().all(|shot| shot.attacker_id != 4));
        let index = collection_entity_index(&world.entities);
        let depots = logistics::CollectionDepots::new(&world.entities, &pack);
        assert_eq!(
            logistics::collect_to_depot_indexed(
                &mut world.entities,
                &pack,
                4,
                9,
                "energy",
                10.0,
                None,
                &depots,
                &index
            ),
            (0.0, None)
        );
        assert!(matches!(
            intents.active_intents()[&4].action.exec,
            Some(pb::action_state::Exec::Colonize(_))
        ));
        assert_eq!(world.entities[0].resources, stock);
    }

    #[test]
    fn channeling_habitat_cannot_fund_or_receive_for_other_units() {
        let (pack, mut world, mut intents) = fixture();
        let mut worker = state::neutral_entity(10, "worker", 0.0, 100.0, &pack);
        worker.owner_player_id = "alice".into();
        worker.supply = Some(pb::DepotSupply {
            depot_id: 4,
            delivery_depot_id: 4,
            ..Default::default()
        });
        world.entities.push(worker);
        activate(&mut world, &mut intents, 4);
        let stock = world.entities[0].resources.clone();
        assert!(!logistics::eligible_depot(
            &world.entities[2],
            &world.entities[0],
            &pack
        ));
        assert_eq!(
            logistics::depot_id(&world.entities, &pack, &world.entities[2]),
            None
        );
        assert_eq!(
            logistics::collection_depot_id(&world.entities, &pack, &world.entities[2]),
            None
        );
        assert!(
            logistics::assign_delivery_depot(&mut world.entities, &pack, "alice", 10, 4).is_err()
        );
        assert!(!logistics::pay(
            &mut world.entities,
            &pack,
            Some(4),
            &[("energy".into(), 1.0)].into()
        ));
        let costs = [("minerals".into(), 1.0)].into();
        assert_eq!(
            logistics::charge_construction(
                &mut world.entities,
                &pack,
                Some(4),
                10,
                &costs,
                &[1; 16],
                0.1
            ),
            None
        );
        logistics::operate(&mut world.entities, &pack, 60.0, &[4].into());
        assert_eq!(world.entities[0].resources, stock);
        finish_channel(&mut world.entities, &mut intents, 4);
        assert!(logistics::eligible_depot(
            &world.entities[2],
            &world.entities[0],
            &pack
        ));
        assert!(logistics::pay(
            &mut world.entities,
            &pack,
            Some(4),
            &[("energy".into(), 1.0)].into()
        ));
    }

    #[test]
    fn replace_colonize_with_funded_build_preflights_without_mutation_and_pays_once() {
        for blueprint in ["worker", "scout"] {
            for policy in [pb::IntentPolicy::ReplaceActive, pb::IntentPolicy::Unspecified] {
                let (pack, mut world, mut intents) = fixture();
                for resource in ["energy", "minerals"] {
                    state::set_resource_amount(&mut world.entities[0], resource, 300.0);
                }
                activate(&mut world, &mut intents, 4);
                let entities_before = world.entities.clone();
                let action_before = intents.active_intents()[&4].action.clone();
                let build = pb::BuildIntent { entity_id: 4, blueprint_id: blueprint.into(), ..Default::default() };
                super::super::check_build_preflight(
                    &world, Some(&pack), &intents, &build, "alice", policy,
                ).unwrap();
                assert_eq!(world.entities, entities_before);
                assert_eq!(intents.active_intents()[&4].action, action_before);
                assert_eq!(logistics::funding_source(&world.entities, &pack, 4, "alice"), None);
                assert_eq!(logistics::available(&world.entities, &pack, Some(4), "energy"), 0.0);

                let mut replacement = metadata(4, policy);
                replacement.intent_id = vec![50; 16];
                let outcome = intents.activate_in_world(
                    &mut world.entities, pb::Intent { kind: Some(pb::intent::Kind::Build(build)) },
                    replacement.clone(), "habitat", false,
                );
                assert!(outcome.started.is_some());
                assert_eq!(outcome.canceled.len(), 1);
                assert_eq!(outcome.canceled[0].2, Some(rejection_detail(Some(9), Reason::Interrupted)));
                assert!(!state::channel_inactive(&world.entities[0]));
                assert!(world.entities[0].supply.as_ref().unwrap().operational);
                assert!(matches!(intents.active_intents()[&4].action.exec,
                    Some(pb::action_state::Exec::Build(_))));
                // Acceptance does not pay; the unchanged construction payment
                // path charges the new action, once, on its first tick.
                assert_eq!(world.entities[0].resources, entities_before[0].resources);
                let source = logistics::funding_source(&world.entities, &pack, 4, "alice");
                let costs = &pack.get(blueprint).unwrap().build_cost;
                assert_eq!(logistics::charge_construction(
                    &mut world.entities, &pack, source, 4, costs, &replacement.intent_id, 0.0,
                ), Some(true));
                for (resource, cost) in costs {
                    assert_eq!(state::resource_amount(&world.entities[0], resource), 300.0 - *cost as f64);
                }
                let paid_stock = world.entities[0].resources.clone();
                assert_eq!(logistics::charge_construction(
                    &mut world.entities, &pack, source, 4, costs, &replacement.intent_id, 0.5,
                ), Some(false));
                assert_eq!(world.entities[0].resources, paid_stock);
                assert_eq!(world.entities[1], entities_before[1]);
            }
        }
    }

    #[test]
    fn invalid_and_busy_build_replacements_preserve_colonization_and_cargo() {
        let (pack, mut world, mut intents) = fixture();
        state::set_resource_amount(&mut world.entities[0], "energy", 300.0);
        state::set_resource_amount(&mut world.entities[0], "minerals", 300.0);
        activate(&mut world, &mut intents, 4);
        let index = collection_entity_index(&world.entities);
        step(&world.entities, &pack, &mut intents, &index, 1.0);
        let entities_before = world.entities.clone();
        let action_before = intents.active_intents()[&4].action.clone();
        let mut build = pb::BuildIntent { entity_id: 4, blueprint_id: "waypoint".into(), ..Default::default() };
        let invalid = super::super::check_build_preflight(
            &world, Some(&pack), &intents, &build, "alice", pb::IntentPolicy::ReplaceActive,
        ).unwrap_err();
        assert_eq!(invalid.reason, pb::LifecycleReason::InvalidTarget);
        assert_eq!(world.entities, entities_before);
        assert_eq!(intents.active_intents()[&4].action, action_before);

        build.blueprint_id = "worker".into();
        for policy in [pb::IntentPolicy::Append, pb::IntentPolicy::ClearThenAppend] {
            assert!(super::super::check_build_preflight(
                &world, Some(&pack), &intents, &build, "alice", policy,
            ).is_err());
            // A busy-policy request never gets access to protected channel cargo.
            let funding = logistics::ActionFunding::for_activation(
                &world.entities, &pack, &intents, 4, "alice", policy,
            );
            assert_eq!(funding.available("energy"), 0.0);
            let outcome = intents.activate_in_world(
                &mut world.entities, pb::Intent { kind: Some(pb::intent::Kind::Build(build.clone())) },
                metadata(4, policy), "habitat", false,
            );
            assert!(outcome.rejected_busy);
            assert!(outcome.started.is_none());
            assert!(outcome.canceled.is_empty());
            assert_eq!(world.entities, entities_before);
            assert_eq!(intents.active_intents()[&4].action, action_before);
        }
        state::set_resource_amount(&mut world.entities[0], "energy", 0.0);
        let unfunded_before = world.entities.clone();
        let invalid = super::super::check_build_preflight(
            &world, Some(&pack), &intents, &build, "alice", pb::IntentPolicy::ReplaceActive,
        ).unwrap_err();
        assert_eq!(invalid.reason, pb::LifecycleReason::InsufficientResources);
        assert_eq!(world.entities, unfunded_before);
        assert_eq!(intents.active_intents()[&4].action, action_before);
    }

    #[test]
    fn research_replacement_can_preflight_own_stock_without_unlocking_live_cargo() {
        let (pack, mut world, mut intents) = fixture();
        state::set_resource_amount(&mut world.entities[0], "energy", 300.0);
        state::set_resource_amount(&mut world.entities[0], "minerals", 300.0);
        world.technologies.insert("alice".into(), ["space_age".into()].into());
        let mut worker = state::neutral_entity(10, "worker", 0.0, 100.0, &pack);
        worker.owner_player_id = "alice".into();
        state::set_resource_amount(&mut worker, "energy", 0.0);
        state::set_resource_amount(&mut worker, "minerals", 0.0);
        world.entities.push(worker);
        activate(&mut world, &mut intents, 4);
        let entities_before = world.entities.clone();
        let technology = pack.technology("neutrino_sensors").unwrap();
        let funding = logistics::ActionFunding::for_activation(
            &world.entities, &pack, &intents, 4, "alice", pb::IntentPolicy::ReplaceActive,
        );
        for (resource, cost) in &technology.research_cost {
            assert!(funding.available(resource) >= *cost as f64);
        }
        let neighbor = logistics::ActionFunding::for_activation(
            &world.entities, &pack, &intents, 10, "alice", pb::IntentPolicy::ReplaceActive,
        );
        assert_eq!(neighbor.available("energy"), 0.0);
        let foreign = logistics::ActionFunding::for_activation(
            &world.entities, &pack, &intents, 4, "bob", pb::IntentPolicy::ReplaceActive,
        );
        assert_eq!(foreign.available("energy"), 0.0);
        assert!(!logistics::pay(&mut world.entities, &pack, Some(4),
            &[("energy".into(), 1.0)].into()));
        assert_eq!(world.entities, entities_before);

        let outcome = intents.activate_in_world(
            &mut world.entities, pb::Intent { kind: Some(pb::intent::Kind::Research(pb::ResearchIntent {
                entity_id: 4, technology_id: "neutrino_sensors".into(),
            })) }, metadata(4, pb::IntentPolicy::ReplaceActive), "habitat", false,
        );
        assert!(outcome.started.is_some());
        assert_eq!(outcome.canceled[0].2, Some(rejection_detail(Some(9), Reason::Interrupted)));
        assert!(matches!(intents.active_intents()[&4].action.exec,
            Some(pb::action_state::Exec::Research(_))));
        let source = logistics::funding_source(&world.entities, &pack, 4, "alice");
        assert_eq!(source, Some(4));
        assert!(logistics::pay(&mut world.entities, &pack, source, &[("energy".into(), 1.0)].into()));
        assert_eq!(state::resource_amount(&world.entities[0], "energy"), 299.0);
        assert_eq!(world.entities[1], entities_before[1]);
    }

    fn assert_normal_habitat_operation(pack: &ContentPack, world: &mut state::GameState) {
        let habitat = world.entities.iter().find(|e| e.id == 4).unwrap();
        let worker = world.entities.iter().find(|e| e.id == 10).unwrap();
        assert!(!state::channel_inactive(habitat));
        assert!(habitat.supply.as_ref().unwrap().operational);
        assert!(logistics::eligible_depot(worker, habitat, pack));
        assert_eq!(logistics::funding_source(&world.entities, pack, 4, "alice"), Some(4));
        assert_eq!(logistics::funding_source(&world.entities, pack, 10, "alice"), Some(4));
        assert_eq!(logistics::collection_depot_id(&world.entities, pack, worker), Some(4));

        let energy = state::resource_amount(habitat, "energy");
        let spends = logistics::operate(&mut world.entities, pack, 1.0, &Default::default());
        assert!(spends.iter().any(|(owner, resource, amount)|
            owner == "alice" && resource == "energy" && *amount > 0.0));
        assert!(state::resource_amount(&world.entities[0], "energy") < energy);
        let food = state::resource_amount(&world.entities[0], "food");
        state::regenerate_inventory(&mut world.entities, pack, 1.0);
        assert!(state::resource_amount(&world.entities[0], "food") > food);

        let index = collection_entity_index(&world.entities);
        let depots = logistics::CollectionDepots::new(&world.entities, pack);
        let energy = state::resource_amount(&world.entities[0], "energy");
        assert_eq!(logistics::collect_to_depot_indexed(
            &mut world.entities, pack, 4, 11, "energy", 1.0, None, &depots, &index,
        ), (1.0, Some(4)));
        assert_eq!(state::resource_amount(&world.entities[0], "energy"), energy + 1.0);

        world.tick += 1;
        discovery::observe(world, pack);
        assert!(discovery::prior_visibility_witnesses(world, 9).contains("alice"));
        let starts = world.entities.iter().map(|e| (e.id, e.pos.unwrap())).collect();
        let sensors = discovery::ImpactSensors::new(world, pack, &starts, &Default::default());
        assert!(sensors.witnesses(crate::combat::Impact {
            fraction: 1.0, position: (1000.0, 0.0),
        }, 0.0).contains("alice"));
    }

    #[test]
    fn colonize_to_convoy_restores_operation_before_io_and_after_arrival() {
        let (pack, mut world, mut intents) = fixture();
        let mut worker = state::neutral_entity(10, "worker", 0.0, 200.0, &pack);
        worker.owner_player_id = "alice".into();
        world.entities.push(worker);
        world.entities.push(state::neutral_entity(11, "star_yellow", 2000.0, 0.0, &pack));
        activate(&mut world, &mut intents, 4);
        let habitat_before = world.entities[0].clone();
        let planet_before = world.entities[1].clone();
        let layout = super::super::formation::formation_layout(&world.entities, &[4, 10], |e|
            pack.get(&e.entity_type_id).unwrap().hull_radius).unwrap();
        let destination = pb::Vec2 { x: 100.0, y: 100.0 };
        let mut canceled = Vec::new();
        for slot in &layout.slots {
            let mut member = metadata(slot.entity_id, pb::IntentPolicy::ReplaceActive);
            member.intent_id = vec![40; 16];
            member.client_cmd_id = vec![41; 16];
            let offset = slot.offset.unwrap();
            let entity_type = world.entities.iter().find(|e| e.id == slot.entity_id)
                .unwrap().entity_type_id.clone();
            // This is the production transition used by Convoy, Sentry and Escort.
            let outcome = intents.activate_in_world(
                &mut world.entities,
                pb::Intent { kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                    entity_id: slot.entity_id,
                    target: Some(pb::Vec2 { x: destination.x + offset.x, y: destination.y + offset.y }),
                    ..Default::default()
                })) }, member, &entity_type, true,
            );
            assert!(outcome.started.is_some());
            canceled.extend(outcome.canceled);
        }
        intents.convoys.push(pb::ConvoyOrderState {
            intent_id: vec![40; 16], client_cmd_id: vec![41; 16], player_id: "alice".into(),
            anchor: Some(layout.anchor), destination: Some(destination), slots: layout.slots,
            route: Some(pb::NavigationRoute::from_origin(layout.anchor, destination, pb::RouteTraversal::FinishAtEnd).unwrap()),
            ..Default::default()
        });
        assert_eq!(canceled.len(), 1);
        let (id, previous, detail) = &canceled[0];
        assert_eq!(*id, 4);
        assert_eq!(*detail, Some(rejection_detail(Some(9), Reason::Interrupted)));
        let mut emitted = Default::default();
        let event = interruption_event(&mut emitted, previous, detail.as_ref(), world.tick).unwrap();
        assert_eq!(event.state, pb::LifecycleState::Canceled as i32);
        assert_eq!(event.reason, pb::LifecycleReason::Interrupted as i32);
        assert_eq!(event.entity_id, 4);
        assert_eq!(event.intent_id, metadata(4, pb::IntentPolicy::ReplaceActive).intent_id);
        assert_eq!(event.colonize_rejection, *detail);
        assert!(interruption_event(&mut emitted, previous, detail.as_ref(), world.tick).is_none());
        assert!(matches!(intents.active_intents()[&4].action.exec, Some(pb::action_state::Exec::Move(_))));
        assert_eq!(world.entities[0].resources, habitat_before.resources);
        assert_eq!(world.entities[1], planet_before);
        assert_normal_habitat_operation(&pack, &mut world);

        let mut finished = Vec::new();
        for _ in 0..100 {
            finished.extend(intents.tick_convoys(&mut world, 1.0));
            if intents.convoys.is_empty() { break; }
        }
        assert!(intents.convoys.is_empty());
        finished.sort_unstable_by_key(|(id, _)| *id);
        assert_eq!(finished.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![4, 10]);
        assert!(!intents.active_intents().contains_key(&4));
        assert_normal_habitat_operation(&pack, &mut world);
        assert_eq!(world.entities[1], planet_before);
        assert_eq!(world.entities[0].health, habitat_before.health);
    }

    #[test]
    fn channeling_cargo_is_unavailable_through_linked_storage() {
        let (mut pack, mut world, mut intents) = fixture();
        pack.entity_types
            .get_mut("habitat")
            .unwrap()
            .shareable_with_hub = vec!["energy".into()];
        let mut hub = state::neutral_entity(20, "planet_blue_inhabitated", 100.0, 0.0, &pack);
        hub.owner_player_id = "alice".into();
        world.entities.push(hub);
        assert_eq!(
            logistics::available(&world.entities, &pack, Some(20), "energy"),
            20.0
        );
        activate(&mut world, &mut intents, 4);
        assert_eq!(
            logistics::available(&world.entities, &pack, Some(20), "energy"),
            0.0
        );
        assert!(!logistics::pay(
            &mut world.entities,
            &pack,
            Some(20),
            &[("energy".into(), 1.0)].into()
        ));
        assert_eq!(state::resource_amount(&world.entities[0], "energy"), 20.0);
        finish_channel(&mut world.entities, &mut intents, 4);
        assert_eq!(
            logistics::available(&world.entities, &pack, Some(20), "energy"),
            20.0
        );
    }

    #[test]
    fn converted_collection_source_blocks_existing_routes_without_losing_worker_cargo() {
        let (pack, mut world, mut intents) = fixture();
        let mut worker = state::neutral_entity(10, "worker", 1000.0, 100.0, &pack);
        worker.owner_player_id = "alice".into();
        state::set_resource_amount(&mut worker, "food", 5.0);
        let mut depot = state::neutral_entity(20, "planet_blue_inhabitated", 100.0, 0.0, &pack);
        depot.owner_player_id = "alice".into();
        world.entities.extend([worker, depot]);
        let plan = pb::CollectionTravelPlan {
            source_entity_id: 9,
            depot_entity_id: 20,
            ..Default::default()
        };
        let known = [9].into();
        let before = collection_entity_index(&world.entities);
        assert!(super::super::collection_routes::diagnose(
            &world.entities,
            &before,
            &pack,
            &known,
            &Default::default(),
            10,
            "food",
            false,
            &plan
        )
        .is_ok());
        activate(&mut world, &mut intents, 4);
        ready(&mut intents, 4);
        assert!(complete_ready(&mut world.entities, &pack, &mut intents)[0]
            .rejection
            .is_none());
        let after = collection_entity_index(&world.entities);
        let blocker = super::super::collection_routes::diagnose(
            &world.entities,
            &after,
            &pack,
            &known,
            &Default::default(),
            10,
            "food",
            false,
            &plan,
        )
        .unwrap_err();
        assert_eq!(blocker.code, "source_incompatible");
        assert_eq!(
            state::resource_amount(world.entities.iter().find(|e| e.id == 10).unwrap(), "food"),
            5.0
        );
    }

    #[test]
    fn channeling_habitat_provides_no_sensor() {
        let (pack, mut world, mut intents) = fixture();
        discovery::observe(&mut world, &pack);
        assert!(discovery::prior_visibility_witnesses(&world, 9).contains("alice"));
        activate(&mut world, &mut intents, 4);
        world.tick += 1;
        discovery::observe(&mut world, &pack);
        let knowledge = world.discovered_entities.knowledge_for_snapshot();
        let alice = knowledge.iter().find(|p| p.player_id == "alice").unwrap();
        assert!(alice
            .observations
            .iter()
            .any(|o| o.entity_id == 4 && o.last_seen_tick == world.tick));
        assert!(alice
            .observations
            .iter()
            .any(|o| o.entity_id == 9 && o.last_seen_tick < world.tick));
        assert!(!discovery::prior_visibility_witnesses(&world, 9).contains("alice"));
        let starts = world
            .entities
            .iter()
            .map(|e| (e.id, e.pos.unwrap()))
            .collect();
        let sensors = discovery::ImpactSensors::new(&world, &pack, &starts, &Default::default());
        // No other source belongs to Alice; impact-time sensor coverage is empty.
        let impact = crate::combat::Impact {
            fraction: 1.0,
            position: (1000.0, 0.0),
        };
        assert!(!sensors.witnesses(impact, 0.0).contains("alice"));
    }

    #[test]
    fn colonization_respects_fog_memory() {
        let (mut pack, mut world, mut intents) = fixture();
        // Make the observer fixture's sensor just large enough for the initial sighting.
        pack.entity_types
            .get_mut("scout")
            .unwrap()
            .sensor
            .as_mut()
            .unwrap()
            .range = 100.0;
        let planet_x = world.entities[1].pos.unwrap().x;
        let mut observer = state::neutral_entity(20, "scout", planet_x, 0.0, &pack);
        observer.owner_player_id = "bob".into();
        world.entities.push(observer);
        discovery::observe(&mut world, &pack);
        world.tick += 1;
        world.entities[2].pos.as_mut().unwrap().x = 100000.0;
        activate(&mut world, &mut intents, 4);
        ready(&mut intents, 4);
        complete_ready(&mut world.entities, &pack, &mut intents);
        discovery::observe(&mut world, &pack);
        let knowledge = world.discovered_entities.knowledge_for_snapshot();
        let remembered = knowledge
            .iter()
            .find(|p| p.player_id == "bob")
            .unwrap()
            .observations
            .iter()
            .find(|o| o.entity_id == 9)
            .unwrap();
        assert_eq!(remembered.entity_type_id, "planet_blue");
        assert_eq!(remembered.owner_player_id, UNIVERSE_OWNER);
        let owned = knowledge
            .iter()
            .find(|p| p.player_id == "alice")
            .unwrap()
            .observations
            .iter()
            .find(|o| o.entity_id == 9)
            .unwrap();
        assert_eq!(owned.entity_type_id, "planet_blue_inhabitated");
        world
            .entities
            .iter_mut()
            .find(|e| e.id == 20)
            .unwrap()
            .pos
            .as_mut()
            .unwrap()
            .x = planet_x;
        world.tick += 1;
        discovery::observe(&mut world, &pack);
        let knowledge = world.discovered_entities.knowledge_for_snapshot();
        let observed = knowledge
            .iter()
            .find(|p| p.player_id == "bob")
            .unwrap()
            .observations
            .iter()
            .find(|o| o.entity_id == 9)
            .unwrap();
        assert_eq!(observed.entity_type_id, "planet_blue_inhabitated");
        assert_eq!(observed.owner_player_id, "alice");
    }

    #[test]
    fn restore_reconciles_activity_from_valid_actions_not_saved_supply_markers() {
        let (_, mut world, mut intents) = fixture();
        state::set_channel(&mut world.entities[0], Some("colonize"));
        restore_activity(&mut world.entities, &intents);
        assert!(!state::channel_inactive(&world.entities[0]));
        activate(&mut world, &mut intents, 4);
        state::set_channel(&mut world.entities[0], None);
        restore_activity(&mut world.entities, &intents);
        assert!(state::channel_inactive(&world.entities[0]));
    }

    #[test]
    fn colonize_progress_uses_existing_transport() {
        let update = progress_update(4, 0.5);
        assert_eq!(update.entity_id, 4);
        assert_eq!(update.intent_kind, "colonize");
        assert_eq!(update.target_entity_type_id, "planet_blue_inhabitated");
        assert_eq!(update.progress, 0.5);
    }

    #[test]
    fn channeling_radiation_source_is_disabled() {
        let (mut pack, mut world, mut intents) = fixture();
        let sources = pack.entity_types["star_yellow"].radiation_sources.clone();
        assert!(!sources.is_empty());
        pack.entity_types
            .get_mut("habitat")
            .unwrap()
            .radiation_sources = sources;
        activate(&mut world, &mut intents, 4);
        let disabled = intents.active_intents().keys().copied().collect();
        assert!(
            Engine::compute_radiation_damage_excluding_sources(&world, &pack, &disabled).is_empty()
        );
    }
}
