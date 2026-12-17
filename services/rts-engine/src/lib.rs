pub mod battle;
pub mod combat;
pub mod config;
pub mod content;
pub mod content_revision;
pub mod delta;
pub mod engine;
pub mod io;
pub mod npc_scripting;
pub mod movement;
pub mod physics;
pub mod spawn_config;
pub mod script_debug;
mod spatial;

pub mod pb {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/pb/bitwars.rs"));
}

#[cfg(test)]
mod tests {
    use super::pb;
    use prost::Message;

    #[test]
    fn proto_sanity() {
        let v = pb::Vec2 { x: 1.0, y: 2.0 };
        let _e = pb::Entity {
            supply: None,
            projectile: None,
            resource_deposit: None,
            resources: None,
            id: 1,
            entity_type_id: String::new(),
            pos: Some(v),
            vel: None,
            force: None,
            owner_player_id: String::new(),
            health: 100.0,
        };
    }

    #[test]
    fn colonize_intent_round_trips_in_both_oneofs() {
        let colonize = pb::ColonizeIntent { entity_id: 7, planet_entity_id: 11 };
        let envelope = pb::IntentEnvelope {
            payload: Some(pb::intent_envelope::Payload::Colonize(colonize.clone())),
            ..Default::default()
        };
        let decoded = pb::IntentEnvelope::decode(envelope.encode_to_vec().as_slice()).unwrap();
        assert_eq!(
            decoded.payload,
            Some(pb::intent_envelope::Payload::Colonize(colonize.clone()))
        );

        let intent = pb::Intent {
            kind: Some(pb::intent::Kind::Colonize(colonize.clone())),
        };
        let decoded = pb::Intent::decode(intent.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.kind, Some(pb::intent::Kind::Colonize(colonize)));
    }

    #[test]
    fn colonize_action_state_carries_target_and_progress() {
        let exec = pb::action_state::Exec::Colonize(pb::ColonizeState {
            planet_entity_id: 11,
            progress: 0.25,
        });
        let action = pb::ActionState { exec: Some(exec.clone()), ..Default::default() };
        let decoded = pb::ActionState::decode(action.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.exec, Some(exec));
    }

    #[test]
    fn colonize_rejection_detail_is_typed_and_optional_on_target() {
        let detail = pb::ColonizeRejectionDetail {
            reason: pb::ColonizeRejectionReason::OutOfRange as i32,
            planet_entity_id: None,
        };
        let decoded =
            pb::ColonizeRejectionDetail::decode(detail.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.reason, pb::ColonizeRejectionReason::OutOfRange as i32);
        assert!(decoded.planet_entity_id.is_none());

        let lifecycle = pb::LifecycleEvent {
            colonize_rejection: Some(pb::ColonizeRejectionDetail {
                reason: pb::ColonizeRejectionReason::TargetNotNeutral as i32,
                planet_entity_id: Some(11),
            }),
            ..Default::default()
        };
        let decoded = pb::LifecycleEvent::decode(lifecycle.encode_to_vec().as_slice()).unwrap();
        let rejection = decoded.colonize_rejection.expect("colonize rejection survives");
        assert_eq!(rejection.reason, pb::ColonizeRejectionReason::TargetNotNeutral as i32);
        assert_eq!(rejection.planet_entity_id, Some(11));
        assert!(decoded.build_rejection.is_none());
        assert!(decoded.collection_rejection.is_none());
    }

    #[test]
    fn colonize_rejection_reasons_are_all_typed_and_stable() {
        let reasons = [
            pb::ColonizeRejectionReason::ActorUnsupported,
            pb::ColonizeRejectionReason::ActorMissing,
            pb::ColonizeRejectionReason::ActorNotOwned,
            pb::ColonizeRejectionReason::ActorDead,
            pb::ColonizeRejectionReason::TargetMissing,
            pb::ColonizeRejectionReason::TargetWrongType,
            pb::ColonizeRejectionReason::TargetNotNeutral,
            pb::ColonizeRejectionReason::TargetDead,
            pb::ColonizeRejectionReason::TargetNoDeposit,
            pb::ColonizeRejectionReason::OutOfRange,
            pb::ColonizeRejectionReason::ContentChanged,
            pb::ColonizeRejectionReason::Interrupted,
        ];
        for reason in reasons {
            assert_ne!(reason, pb::ColonizeRejectionReason::Unspecified);
            let detail = pb::ColonizeRejectionDetail { reason: reason as i32, planet_entity_id: Some(3) };
            let decoded = pb::ColonizeRejectionDetail::decode(detail.encode_to_vec().as_slice()).unwrap();
            assert_eq!(decoded.reason, reason as i32);
            assert_eq!(decoded.planet_entity_id, Some(3));
        }

        let envelope = pb::IntentEnvelope {
            payload: Some(pb::intent_envelope::Payload::Colonize(pb::ColonizeIntent {
                entity_id: 1,
                planet_entity_id: 2,
            })),
            ..Default::default()
        };
        let decoded = pb::IntentEnvelope::decode(envelope.encode_to_vec().as_slice()).unwrap();
        assert!(matches!(decoded.payload, Some(pb::intent_envelope::Payload::Colonize(_))));
        let action = pb::ActionState {
            exec: Some(pb::action_state::Exec::Colonize(pb::ColonizeState {
                planet_entity_id: 2,
                progress: 0.5,
            })),
            ..Default::default()
        };
        let decoded = pb::ActionState::decode(action.encode_to_vec().as_slice()).unwrap();
        assert!(matches!(decoded.exec, Some(pb::action_state::Exec::Colonize(_))));
    }
}

