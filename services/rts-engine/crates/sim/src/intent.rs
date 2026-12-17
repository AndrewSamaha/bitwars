use std::collections::HashMap;

use crate::pb::IntentEnvelope;
use crate::state::WorldState;
use crate::{MotionTarget, Reject};

pub fn apply_intent(
    state: &mut WorldState,
    targets: &mut HashMap<u64, MotionTarget>,
    stop_radius: f32,
    env: &IntentEnvelope,
) -> Result<(), Reject> {
    match &env.payload {
        Some(crate::pb::intent_envelope::Payload::Move(move_intent)) => {
            if let Some(entity) = state.find_entity_mut(move_intent.entity_id) {
                if let Some(target) = &move_intent.target {
                    if let Some(vel) = &mut entity.vel {
                        vel.x = 0.0;
                        vel.y = 0.0;
                    }
                    targets.insert(
                        move_intent.entity_id,
                        MotionTarget {
                            x: target.x,
                            y: target.y,
                            stop_radius,
                        },
                    );
                }
            } else {
                return Err(Reject::InvalidTarget);
            }
            Ok(())
        }
        Some(crate::pb::intent_envelope::Payload::Attack(_)) => {
            Ok(())
        }
        Some(crate::pb::intent_envelope::Payload::Build(_)) => {
            Ok(())
        }
        None => Err(Reject::InvalidTarget),
    }
}

