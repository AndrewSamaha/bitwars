pub mod state;
pub mod intent;
pub mod systems;
pub mod codec;
pub mod movement;
pub mod pb;

use std::collections::{HashMap, HashSet};
use crate::state::WorldState;

pub const DEFAULT_SPEED: f32 = 90.0;
pub const DEFAULT_DT: f32 = 1.0 / 20.0;
pub const DEFAULT_STOP_RADIUS: f32 = 0.75;
pub const DEFAULT_ACCELERATION: f32 = 400.0;

#[derive(Clone, Debug)]
pub struct MotionTarget {
    pub x: f32,
    pub y: f32,
    pub stop_radius: f32,
}

#[derive(Clone, Debug)]
pub struct SimEntityTypeDef {
    pub speed: f32,
    pub stop_radius: f32,
    pub acceleration: f32,
}

pub struct Engine {
    pub state: WorldState,
    seen_cmds: HashSet<Vec<u8>>,
    motion_targets: HashMap<u64, MotionTarget>,
    entity_types: HashMap<String, SimEntityTypeDef>,
    speed: f32,
    dt: f32,
    stop_radius: f32,
}

impl Engine {
    pub fn from_snapshot(state: WorldState) -> Self {
        Self {
            state,
            seen_cmds: HashSet::new(),
            motion_targets: HashMap::new(),
            entity_types: HashMap::new(),
            speed: DEFAULT_SPEED,
            dt: DEFAULT_DT,
            stop_radius: DEFAULT_STOP_RADIUS,
        }
    }

    pub fn with_speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    pub fn with_dt(mut self, dt: f32) -> Self {
        self.dt = dt;
        self
    }

    pub fn with_stop_radius(mut self, stop_radius: f32) -> Self {
        self.stop_radius = stop_radius;
        self
    }

    pub fn with_entity_types(mut self, types: HashMap<String, SimEntityTypeDef>) -> Self {
        self.entity_types = types;
        self
    }

    fn resolve_stop_radius(&self, entity_type_id: &str) -> f32 {
        if entity_type_id.is_empty() {
            return self.stop_radius;
        }
        self.entity_types
            .get(entity_type_id)
            .map(|def| def.stop_radius)
            .unwrap_or(self.stop_radius)
    }

    fn resolve_acceleration(&self, entity_type_id: &str) -> f32 {
        if entity_type_id.is_empty() {
            return DEFAULT_ACCELERATION;
        }
        self.entity_types
            .get(entity_type_id)
            .map(|def| def.acceleration)
            .unwrap_or(DEFAULT_ACCELERATION)
    }

    fn resolve_speed(&self, entity_type_id: &str) -> f32 {
        if entity_type_id.is_empty() {
            return self.speed;
        }
        self.entity_types
            .get(entity_type_id)
            .map(|def| def.speed)
            .unwrap_or(self.speed)
    }

    pub fn accept(&mut self, env: &IntentEnvelope) -> Result<(), Reject> {
        if !env.client_cmd_id.is_empty() {
            if !self.seen_cmds.insert(env.client_cmd_id.clone()) {
                return Err(Reject::Duplicate);
            }
        }
        let entity_type_id = self.resolve_entity_type_id(env);
        let stop_radius = self.resolve_stop_radius(&entity_type_id);
        crate::intent::apply_intent(
            &mut self.state,
            &mut self.motion_targets,
            stop_radius,
            env,
        )
    }

    pub fn tick(&mut self) -> Vec<u64> {
        crate::systems::tick_movement(
            &mut self.state,
            &mut self.motion_targets,
            self.speed,
            self.dt,
            &self.entity_types,
            DEFAULT_ACCELERATION,
        )
    }

    pub fn motion_targets(&self) -> &HashMap<u64, MotionTarget> {
        &self.motion_targets
    }

    fn resolve_entity_type_id(&self, env: &IntentEnvelope) -> String {
        let entity_id = match &env.payload {
            Some(crate::pb::intent_envelope::Payload::Move(m)) => m.entity_id,
            Some(crate::pb::intent_envelope::Payload::Attack(a)) => a.entity_id,
            Some(crate::pb::intent_envelope::Payload::Build(b)) => b.entity_id,
            None => return String::new(),
        };
        self.state
            .entities
            .iter()
            .find(|e| e.id == entity_id)
            .map(|e| e.entity_type_id.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Reject {
    #[error("Invalid target")]
    InvalidTarget,
    #[error("Protocol mismatch")]
    ProtocolMismatch,
    #[error("Out of order")]
    OutOfOrder,
    #[error("Duplicate")]
    Duplicate,
}

pub use crate::pb::IntentEnvelope;

