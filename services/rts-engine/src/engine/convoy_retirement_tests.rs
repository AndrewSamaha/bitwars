//! Offline response-loss injection at the real transaction/publication planning seam.
use super::*;
use std::collections::HashMap;

fn metadata(id: u64, root: u8) -> IntentMetadata {
    IntentMetadata {
        entity_id: id,
        intent_id: vec![root + 1; 16],
        client_cmd_id: vec![root; 16],
        player_id: "me".into(),
        protocol_version: 24,
        server_tick: 7,
        policy: pb::IntentPolicy::ReplaceActive,
    }
}
fn activate(manager: &mut IntentManager, id: u64, root: u8) {
    manager.try_activate_group_member(
        pb::Intent {
            kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
                entity_id: id,
                target: Some(pb::Vec2 { x: 20.0, y: 0.0 }),
                ..Default::default()
            })),
        },
        metadata(id, root),
        "ship",
    );
}
fn fixture() -> (IntentManager, GameState) {
    let def = serde_json::from_value(serde_json::json!({
        "fog_memory": "forget_when_hidden", "speed": 2.0, "stop_radius": 1.0,
        "mass": 1.0, "health": 10.0, "max_capacity": {}
    }))
    .unwrap();
    let mut manager = IntentManager::new(HashMap::from([("ship".into(), def)]), 1.0, 2.0);
    let state = GameState {
        entities: (1..=3)
            .map(|id| pb::Entity {
                id,
                entity_type_id: "ship".into(),
                owner_player_id: "me".into(),
                health: 10.0,
                pos: Some(pb::Vec2 {
                    x: id as f32,
                    y: 0.0,
                }),
                ..Default::default()
            })
            .collect(),
        tick: 0,
        discovered_entities: Default::default(),
        generation: Default::default(),
        technologies: HashMap::new(),
    };
    for id in [1, 2] {
        activate(&mut manager, id, 2);
    }
    manager.convoys.push(pb::ConvoyOrderState {
        intent_id: vec![3; 16],
        client_cmd_id: vec![2; 16],
        last_client_cmd_id: vec![2; 16],
        player_id: "me".into(),
        started_tick: 7,
        traveling: true,
        anchor: Some(pb::Vec2 { x: 0.0, y: 0.0 }),
        destination: Some(pb::Vec2 { x: 20.0, y: 0.0 }),
        route: Some(pb::NavigationRoute::move_to(pb::Vec2 { x: 20.0, y: 0.0 })),
        slots: formation_slots(vec![1, 2], 2.0),
    });
    manager.dirty_convoys.insert(vec![2; 16]);
    (manager, state)
}

#[derive(Default)]
struct Sink {
    hashes: HashMap<String, HashMap<String, String>>,
    published: HashMap<Vec<u8>, pb::ConvoyOrderState>,
}
impl Sink {
    // Execute the production RESP transaction in memory, then optionally lose
    // its response. No Redis connection, duplicate editor or recovery model.
    fn persist(
        &mut self,
        updates: &[pb::ConvoyOrderState],
        removed: &[Vec<u8>],
        members: &[(u64, IntentMetadata, pb::Vec2)],
        lose_response: bool,
    ) -> Result<(), &'static str> {
        let wire = crate::io::redis::convoy_changes_pipeline(
            "roots", "members", updates, removed, members,
        )
        .unwrap()
        .get_packed_pipeline();
        let mut reader = std::io::Cursor::new(&wire);
        let mut parser = redis::Parser::new();
        let mut commands = Vec::new();
        while let Ok(value) = parser.parse_value(&mut reader) {
            commands.push(redis::from_redis_value::<Vec<String>>(value).unwrap());
        }
        assert_eq!(commands.first().unwrap(), &["MULTI"]);
        assert_eq!(commands.last().unwrap(), &["EXEC"]);
        for args in commands {
            match args[0].as_str() {
                "HSET" => {
                    self.hashes
                        .entry(args[1].clone())
                        .or_default()
                        .insert(args[2].clone(), args[3].clone());
                }
                "HDEL" => {
                    self.hashes
                        .entry(args[1].clone())
                        .or_default()
                        .remove(&args[2]);
                }
                "MULTI" | "EXEC" | "PERSIST" => {}
                other => panic!("unexpected command {other}"),
            }
        }
        if lose_response {
            Err("transaction committed; reply lost")
        } else {
            Ok(())
        }
    }
    fn publish(&mut self, delta: &pb::Delta, lose_response: bool) -> Result<(), &'static str> {
        for order in &delta.convoy_order_updates {
            self.published
                .insert(order.client_cmd_id.clone(), order.clone());
        }
        for removal in &delta.convoy_order_removals {
            assert_eq!(removal.player_id, "me", "removals must retain their owner");
            self.published.remove(&removal.client_cmd_id);
        }
        if lose_response {
            Err("delta delivered; reply lost")
        } else {
            Ok(())
        }
    }
}

fn lost_response_then_retire(replace: bool, lose_persistence: bool) {
    let (mut manager, mut state) = fixture();
    let mut sink = Sink::default();
    let (updates, removed, members) = manager.convoy_persistence_changes();
    let result = sink.persist(&updates, &removed, &members, lose_persistence);
    assert_eq!(result.is_err(), lose_persistence);
    if result.is_ok() {
        manager.acknowledge_convoy_persistence(updates, removed);
    }
    let mut initial = pb::Delta::default();
    manager.append_convoy_changes(&mut initial);
    let result = sink.publish(&initial, !lose_persistence);
    assert_eq!(result.is_err(), !lose_persistence);
    if result.is_ok() {
        manager.acknowledge_convoy_changes(&initial);
    }
    assert_eq!(sink.published.len(), 1);
    assert_eq!(sink.hashes["roots"].len(), 1);
    // Only the successful channel is acknowledged. Detach member 2 to newer work.
    manager.finish(2);
    manager.detach_convoy_member(2);
    activate(&mut manager, 2, 9);
    sink.hashes
        .get_mut("members")
        .unwrap()
        .insert("2".into(), "newer-detached-member-row".into());
    if replace {
        let mut newer = manager.convoys[0].clone();
        manager.finish(1);
        manager.detach_convoy_member(1);
        for id in [1, 3] {
            activate(&mut manager, id, 10);
        }
        newer.client_cmd_id = vec![10; 16];
        newer.last_client_cmd_id = vec![10; 16];
        newer.intent_id = vec![11; 16];
        newer.slots = formation_slots(vec![1, 3], 2.0);
        manager.dirty_convoys.insert(newer.client_cmd_id.clone());
        manager.convoys.push(newer);
    } else {
        assert_eq!(manager.tick_convoys(&mut state, 100.0).len(), 1);
        assert!(manager.convoys.is_empty());
    }
    let (updates, removed, members) = manager.convoy_persistence_changes();
    assert_eq!(
        removed,
        vec![vec![2; 16]],
        "an unacknowledged creation may already be persisted"
    );
    assert!(members.iter().all(|(id, _, _)| *id != 2));
    let mut removal = pb::Delta::default();
    manager.append_convoy_changes(&mut removal);
    assert_eq!(
        removal.convoy_order_removals,
        vec![pb::ConvoyOrderRemoval {
            client_cmd_id: vec![2; 16],
            player_id: "me".into()
        }],
        "an unacknowledged creation may already have reached its owner"
    );
    // Deletions/removals can also commit with a lost response. Both retry.
    assert!(sink.persist(&updates, &removed, &members, true).is_err());
    assert!(sink.publish(&removal, true).is_err());
    let (updates2, removed2, members2) = manager.convoy_persistence_changes();
    assert_eq!(removed2, removed);
    let mut removal2 = pb::Delta::default();
    manager.append_convoy_changes(&mut removal2);
    assert_eq!(
        removal2.convoy_order_removals,
        removal.convoy_order_removals
    );
    // Exercise the two acknowledgement orders; one channel must not clear the other.
    if replace {
        sink.publish(&removal2, false).unwrap();
        manager.acknowledge_convoy_changes(&removal2);
        assert_eq!(manager.convoy_persistence_changes().1, removed);
    }
    sink.persist(&updates2, &removed2, &members2, false)
        .unwrap();
    manager.acknowledge_convoy_persistence(updates2, removed2);
    assert!(manager.convoy_persistence_changes().1.is_empty());
    if !replace {
        let mut still_pending = pb::Delta::default();
        manager.append_convoy_changes(&mut still_pending);
        assert_eq!(
            still_pending.convoy_order_removals,
            removal.convoy_order_removals
        );
        sink.publish(&still_pending, false).unwrap();
        manager.acknowledge_convoy_changes(&still_pending);
    }
    let mut done = pb::Delta::default();
    manager.append_convoy_changes(&mut done);
    assert!(done.convoy_order_removals.is_empty());
    assert!(done.convoy_order_updates.is_empty());
    assert!(!sink.hashes["roots"].contains_key(&super::super::intent::format_uuid(&vec![2; 16])));
    assert!(!sink.published.contains_key(&vec![2; 16]));
    assert_eq!(sink.hashes["members"]["2"], "newer-detached-member-row");
    assert_eq!(sink.published.len(), usize::from(replace));
    assert_eq!(sink.hashes["roots"].len(), usize::from(replace));
    if replace {
        let row: serde_json::Value = serde_json::from_str(&sink.hashes["members"]["1"]).unwrap();
        assert_eq!(
            row["client_cmd_id"],
            super::super::intent::format_uuid(&vec![10; 16])
        );
    }
}

#[test]
fn committed_persistence_with_lost_response_remains_retirable_after_completion() {
    lost_response_then_retire(false, true);
}
#[test]
fn committed_persistence_with_lost_response_remains_retirable_after_replacement() {
    lost_response_then_retire(true, true);
}
#[test]
fn committed_publication_with_lost_response_remains_retirable_after_completion() {
    lost_response_then_retire(false, false);
}
#[test]
fn committed_publication_with_lost_response_remains_retirable_after_replacement() {
    lost_response_then_retire(true, false);
}
