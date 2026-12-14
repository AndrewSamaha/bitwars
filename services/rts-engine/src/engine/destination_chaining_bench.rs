//! Service-free production-path tick composition, not a live-engine benchmark.
//! See docs/destination-chaining-performance.md for scope and reproducibility.
use super::{
    formation::formation_layout,
    intent::{IntentManager, IntentMetadata},
    state::GameState,
};
use crate::{content::ContentPack, pb};
use prost::Message;
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

fn point(x: f32, y: f32) -> pb::Vec2 {
    pb::Vec2 { x, y }
}
fn metadata(id: u64, root: u64) -> IntentMetadata {
    IntentMetadata {
        entity_id: id,
        intent_id: root.to_le_bytes().repeat(2),
        client_cmd_id: (root + 500).to_le_bytes().repeat(2),
        player_id: "bench".into(),
        protocol_version: super::ENGINE_PROTOCOL_MAJOR,
        server_tick: 0,
        policy: pb::IntentPolicy::ReplaceActive,
    }
}
fn activate(manager: &mut IntentManager, id: u64, root: u64, destination: pb::Vec2, group: bool) {
    let intent = pb::Intent {
        kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
            entity_id: id,
            target: Some(destination),
            ..Default::default()
        })),
    };
    if group {
        manager.try_activate_group_member(intent, metadata(id, root), "bench");
    } else {
        manager.try_activate(intent, metadata(id, root), "bench");
    }
}
#[cfg(destination_chaining_baseline)]
include!("destination_chaining_baseline_preflight.rs");

fn persist_to_memory(manager: &mut IntentManager) -> (usize, usize) {
    #[cfg(destination_chaining_candidate)]
    {
        let (updates, removed, members) = manager.convoy_persistence_changes();
        let bytes = if updates.is_empty() && removed.is_empty() {
            0
        } else {
            crate::io::redis::convoy_changes_pipeline(
                "convoys",
                "active_intents",
                &updates,
                &removed,
                &members,
            )
            .unwrap()
            .get_packed_pipeline()
            .len()
        };
        let rows = updates.len() + removed.len() + members.len();
        manager.acknowledge_convoy_persistence(updates, removed);
        (bytes, rows)
    }
    #[cfg(not(destination_chaining_candidate))]
    {
        let _ = manager;
        (0, 0)
    }
}

fn submit_edit(
    manager: &mut IntentManager,
    state: &GameState,
    pack: &ContentPack,
    template: &pb::ConvoyOrderState,
    serial: u64,
) -> (bool, usize, usize, usize) {
    let mut meta = metadata(
        0,
        u64::from_le_bytes(template.intent_id[..8].try_into().unwrap()),
    );
    meta.policy = pb::IntentPolicy::Append;
    meta.client_cmd_id = serial.to_le_bytes().repeat(2);
    let ids: Vec<u64> = template.slots.iter().map(|s| s.entity_id).collect();
    // Alternate coincident and distinct short legs to measure both one-advance
    // bounds and real member-target transaction writes near the route limit.
    let root = u64::from_le_bytes(template.intent_id[..8].try_into().unwrap());
    let destination = point(
        100000.0
            + if root % 2 == 0 {
                0.0
            } else {
                (serial % 4) as f32
            },
        100000.0,
    );

    #[cfg(destination_chaining_candidate)]
    let result = manager.edit_convoy_route(
        state,
        &pb::ConvoyIntent {
            entity_ids: ids,
            order_client_cmd_id: template.client_cmd_id.clone(),
            destination: Some(destination),
        },
        &meta,
    );
    #[cfg(destination_chaining_baseline)]
    let result = baseline_convoy_preflight(
        pb::ConvoyIntent {
            entity_ids: ids,
            destination: Some(destination),
        },
        &meta,
        state,
        pack,
    )
    .map_or(Ok(()), Err);
    #[cfg(not(any(destination_chaining_candidate, destination_chaining_baseline)))]
    let result: Result<(), pb::LifecycleReason> = {
        let _ = (ids, &manager, state, pack);
        Err(pb::LifecycleReason::EntityBusy)
    };
    // Serialize the same gameplay lifecycle payloads to an in-memory sink.
    // Envelope sequencing, Redis/telemetry/network and wall-clock stamps are excluded.
    let mut bytes = 0;
    let states: &[pb::LifecycleState] = if result.is_ok() {
        &[pb::LifecycleState::Accepted, pb::LifecycleState::Finished]
    } else {
        &[pb::LifecycleState::Rejected]
    };
    for status in states {
        let event = pb::EventsStreamRecord {
            record: Some(pb::events_stream_record::Record::Lifecycle(
                pb::LifecycleEvent {
                    intent_id: meta.intent_id.clone(),
                    client_cmd_id: meta.client_cmd_id.clone(),
                    player_id: meta.player_id.clone(),
                    state: *status as i32,
                    reason: result
                        .as_ref()
                        .err()
                        .copied()
                        .unwrap_or(pb::LifecycleReason::None) as i32,
                    server_tick: state.tick,
                    route_edit: cfg!(destination_chaining_candidate),
                    protocol_version: super::ENGINE_PROTOCOL_MAJOR,
                    ..Default::default()
                },
            )),
        };
        bytes += event.encode_to_vec().len();
    }
    // activate_convoy persists EACH accepted append before emitting its events;
    // do not coalesce a burst into one cheaper end-of-tick root write.
    let (transaction_bytes, rows) = if result.is_ok() {
        persist_to_memory(manager)
    } else {
        (0, 0)
    };
    (result.is_ok(), bytes, transaction_bytes, rows)
}

fn fixture(chains: bool) -> (IntentManager, GameState, ContentPack) {
    let pack = ContentPack::from_definitions(serde_json::json!({"entity_types":{"bench":{
        "fog_memory":"forget_when_hidden","speed":80.0,"stop_radius":1.0,"mass":1.0,"health":100.0,"max_capacity":{},"hull_radius":1.0
    }}})).unwrap();
    let mut manager = IntentManager::new(pack.entity_types.clone(), 1.0, 80.0);
    let mut state = GameState {
        discovered_entities: Default::default(),
        generation: Default::default(),
        tick: 0,
        entities: Vec::new(),
        technologies: HashMap::new(),
    };
    let mut id = 0;
    for group in 0..20 {
        let count = if group < 4 { 256 } else { 2 };
        let mut ids = Vec::new();
        for i in 0..count {
            id += 1;
            ids.push(id);
            state.entities.push(pb::Entity {
                id,
                entity_type_id: "bench".into(),
                owner_player_id: "bench".into(),
                health: 100.0,
                pos: Some(point(
                    group as f32 * 1000.0 + (i % 16) as f32 * 3.0,
                    (i / 16) as f32 * 3.0,
                )),
                ..Default::default()
            });
            activate(&mut manager, id, group + 1, point(100000.0, 100000.0), true);
        }
        let layout = formation_layout(&state.entities, &ids, |_| 1.0).unwrap();
        let mut order = pb::ConvoyOrderState {
            intent_id: metadata(0, group + 1).intent_id,
            client_cmd_id: metadata(0, group + 1).client_cmd_id,
            player_id: "bench".into(),
            anchor: Some(layout.anchor),
            destination: Some(point(100000.0, 100000.0)),
            slots: layout.slots,
            traveling: group % 2 == 0,
            ..Default::default()
        };
        #[cfg(destination_chaining_candidate)]
        {
            order.route = Some(pb::NavigationRoute {
                waypoints: vec![layout.anchor, order.destination.unwrap()],
                next_waypoint_index: 1,
                direction: 1,
                traversal: pb::RouteTraversal::FinishAtEnd as i32,
            });
            order.last_client_cmd_id = order.client_cmd_id.clone();
        }
        manager.convoys.push(order);
    }
    // Same 256-point finite Move and ping-pong Sentry controls on both versions.
    for i in 0..64 {
        id += 1;
        state.entities.push(pb::Entity {
            id,
            entity_type_id: "bench".into(),
            owner_player_id: "bench".into(),
            health: 100.0,
            pos: Some(point(0.0, 5000.0 + i as f32 * 3.0)),
            ..Default::default()
        });
        activate(&mut manager, id, 1000 + i, point(50000.0, 50000.0), false);
        if chains {
            manager
                .move_routes
                .get_mut(&id)
                .unwrap()
                .waypoints
                .resize(256, point(50000.0, 50000.0));
        }
    }
    for group in 0..2 {
        let mut ids = Vec::new();
        for _ in 0..16 {
            id += 1;
            ids.push(id);
            state.entities.push(pb::Entity {
                id,
                entity_type_id: "bench".into(),
                owner_player_id: "bench".into(),
                health: 100.0,
                pos: Some(point(0.0, 8000.0 + id as f32 * 3.0)),
                ..Default::default()
            });
            activate(
                &mut manager,
                id,
                2000 + group,
                point(60000.0, 60000.0),
                true,
            );
        }
        let layout = formation_layout(&state.entities, &ids, |_| 1.0).unwrap();
        manager.sentries.push(pb::SentryOrderState {
            intent_id: metadata(0, 2000 + group).intent_id,
            client_cmd_id: metadata(0, 2000 + group).client_cmd_id,
            last_client_cmd_id: metadata(0, 2000 + group).client_cmd_id,
            player_id: "bench".into(),
            slots: layout.slots,
            anchor: Some(layout.anchor),
            phase: pb::SentryPhase::Patrolling as i32,
            route: Some(pb::NavigationRoute {
                waypoints: vec![point(60000.0, 60000.0); if chains { 256 } else { 2 }],
                next_waypoint_index: 1,
                direction: 1,
                traversal: pb::RouteTraversal::PingPong as i32,
            }),
            ..Default::default()
        });
    }
    (manager, state, pack)
}

#[test]
#[ignore = "offline performance evidence; run scripts/benchmark-destination-chaining.mjs"]
fn offline_destination_cost() {
    let output = std::env::var("CHAINING_BENCH_OUTPUT").expect("raw timing output");
    let label = std::env::var("CHAINING_BENCH_LABEL").unwrap();
    let mut rows = Vec::new();
    for chains in [false, true] {
        for repeat in 0..3 {
            let (mut manager, mut state, pack) = fixture(chains);
            let original = manager.convoys.clone();
            if chains {
                // identical prefill trace; candidate retains origin + 255 endpoints.
                for (group, template) in original.iter().enumerate() {
                    for leg in 0..(if group < 4 {
                        238
                    } else if group >= 16 {
                        0
                    } else {
                        254
                    }) {
                        submit_edit(
                            &mut manager,
                            &state,
                            &pack,
                            template,
                            (group * 1000 + leg) as u64 + 10000,
                        );
                    }
                }
            }
            let templates = manager.convoys.clone();
            let cfg = crate::config::GameConfig::default();
            let mut combat = crate::combat::CombatSystem::default();
            let mut previous = state.clone_for_delta();
            for tick in 0..650 {
                // Replenish roots baseline finished, outside the measured interval.
                // Both versions always enter each sample with identical entity/group counts.
                for template in &templates {
                    if !manager
                        .convoys
                        .iter()
                        .any(|o| o.client_cmd_id == template.client_cmd_id)
                    {
                        let mut restored = template.clone();
                        restored.slots.retain(|s| {
                            (tick < 200 || s.entity_id != 1)
                                && state
                                    .entities
                                    .iter()
                                    .any(|e| e.id == s.entity_id && e.health > 0.0)
                        });
                        for slot in &restored.slots {
                            activate(
                                &mut manager,
                                slot.entity_id,
                                u64::from_le_bytes(template.intent_id[..8].try_into().unwrap()),
                                template.destination.unwrap(),
                                true,
                            );
                        }
                        manager.convoys.push(restored);
                    }
                }
                let arrival = tick % 100 == 99;
                let burst = chains && tick % 100 == 0;
                // Instrumentation outside the timer identifies real transitions,
                // including natural/duplicate arrivals, not just injected arrivals.
                let markers = |manager: &IntentManager| {
                    manager
                        .convoys
                        .iter()
                        .map(|order| {
                            #[cfg(destination_chaining_candidate)]
                            let cursor = order
                                .route
                                .as_ref()
                                .map(|r| r.next_waypoint_index)
                                .unwrap_or_default();
                            #[cfg(not(destination_chaining_candidate))]
                            let cursor = 0;
                            (order.client_cmd_id.clone(), order.traveling, cursor)
                        })
                        .collect::<Vec<_>>()
                };
                let before = markers(&manager);
                let started = Instant::now();
                let mut accepted = 0;
                let mut rejected = 0;
                let mut lifecycle_bytes = 0;
                let mut tx_bytes = 0;
                let mut tx_rows = 0;
                if burst {
                    for command in 0..cfg.max_cmds_per_tick {
                        let group = (command as usize + tick as usize / 100) % templates.len();
                        let (ok, bytes, transaction_bytes, transaction_rows) = submit_edit(
                            &mut manager,
                            &state,
                            &pack,
                            &templates[group],
                            tick * 10000 + command as u64 + 100000,
                        );
                        lifecycle_bytes += bytes;
                        tx_bytes += transaction_bytes;
                        tx_rows += transaction_rows;
                        if ok {
                            accepted += 1;
                        } else {
                            rejected += 1;
                        }
                    }
                }
                if tick == 200 {
                    // Detach a member without moving survivor slots.
                    manager.finish(1);
                    manager.detach_convoy_member(1);
                }
                if tick == 300 {
                    state
                        .entities
                        .iter_mut()
                        .find(|e| e.id == 2)
                        .unwrap()
                        .health = 0.0;
                    manager.finish(2);
                }
                if arrival {
                    for order in &mut manager.convoys {
                        order.anchor = order.destination;
                        order.traveling = true;
                    }
                }
                let maintained = manager.sentry_member_ids();
                let commanded: HashSet<_> = manager
                    .active_intents()
                    .keys()
                    .filter(|id| !maintained.contains(id))
                    .copied()
                    .collect();
                let moving: HashSet<_> = commanded.iter().copied().collect();
                let outcome = combat.tick_with_ordered_movement(
                    &mut state.entities,
                    &pack,
                    tick,
                    0.05,
                    &commanded,
                    &HashMap::new(),
                    &HashSet::new(),
                    &HashMap::new(),
                    &moving,
                    &maintained,
                );
                manager.prepare_sentries(&outcome.engagements, 0.05);
                manager.follow_targets(&mut state, 80.0, 0.05);
                crate::physics::integrate(&cfg, &mut state, 0.05);
                manager.tick_convoys(&mut state, 0.05);
                manager.tick_sentries(&mut state, 0.05);
                let mut delta = crate::delta::compute_delta(
                    &previous,
                    &state,
                    &HashMap::new(),
                    &HashMap::new(),
                    &HashMap::new(),
                    &HashMap::new(),
                    0.01,
                    0.01,
                    &HashMap::new(),
                    &HashSet::new(),
                );
                manager.append_move_order_changes(&mut delta);
                manager.append_sentry_changes(&mut delta);
                #[cfg(destination_chaining_candidate)]
                {
                    manager.append_convoy_changes(&mut delta);
                    let (bytes, rows) = persist_to_memory(&mut manager);
                    tx_bytes += bytes;
                    tx_rows += rows;
                    manager.acknowledge_convoy_changes(&delta);
                }
                let delta_bytes = delta.encode_to_vec().len();
                manager.acknowledge_move_order_changes(&delta);
                manager.acknowledge_sentry_changes(&delta);
                let snapshot_bytes = if tick % 40 == 0 {
                    pb::Snapshot {
                        tick: tick as i64,
                        entities: state.entities.clone(),
                        convoys: manager.convoys.clone(),
                        move_orders: manager.move_orders_for_snapshot(),
                        sentry_orders: manager.sentries.clone(),
                        ..Default::default()
                    }
                    .encode_to_vec()
                    .len()
                } else {
                    0
                };
                previous = state.clone_for_delta();
                state.tick += 1;
                let ns = started.elapsed().as_nanos();
                if tick >= 50 {
                    rows.push(format!("{label},{chains},{repeat},{tick},{},{ns},{delta_bytes},{snapshot_bytes},{tx_bytes},{tx_rows},{accepted},{rejected},{lifecycle_bytes}",if burst{"edit"}else if tick%40==0{"snapshot"}else if before != markers(&manager){"transition"}else{"steady"}));
                }
            }
        }
    }
    std::fs::write(output,format!("label,chains,repeat,tick,kind,ns,delta_bytes,snapshot_bytes,convoy_transaction_bytes,convoy_rows,accepted,rejected,lifecycle_bytes\n{}\n",rows.join("\n"))).unwrap();
}
