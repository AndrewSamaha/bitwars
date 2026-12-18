use super::state::GameState;
use crate::config::GameConfig;
use crate::pb;
use std::collections::HashSet;
use std::time::Instant;

const ENTITIES: usize = 4_096;
const WARMUP: usize = 200;
const SAMPLES: usize = 2_000;
const REPEATS: usize = 3;

fn fixture() -> (GameState, HashSet<u64>) {
    let mut entities = Vec::with_capacity(ENTITIES);
    let mut commanded = HashSet::with_capacity(ENTITIES / 2);
    for index in 0..ENTITIES {
        let column = index % 128;
        let row = index / 128;
        let angle = (index % 64) as f32 * 0.098;
        if index % 2 == 0 {
            commanded.insert(index as u64 + 1);
        }
        entities.push(pb::Entity {
            id: index as u64 + 1,
            entity_type_id: if index % 2 == 0 { "hull".into() } else { "wreck".into() },
            owner_player_id: "bench".into(),
            health: 100.0,
            pos: Some(pb::Vec2 { x: column as f32 * 40.0, y: row as f32 * 40.0 }),
            vel: Some(pb::Vec2 { x: angle.cos() * 80.0, y: angle.sin() * 80.0 }),
            ..Default::default()
        });
    }
    (
        GameState {
            discovered_entities: Default::default(),
            generation: Default::default(),
            tick: 0,
            technologies: Default::default(),
            entities,
        },
        commanded,
    )
}

fn bench_tick(cfg: &GameConfig, state: &mut GameState, commanded: &HashSet<u64>, dt: f32) {
    crate::physics::integrate_commanded(cfg, state, |entity| commanded.contains(&entity.id), dt);
}

fn percentile(sorted: &[f64], percent: f64) -> f64 {
    let rank = ((percent / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

#[test]
#[ignore]
fn offline_tick_cost() {
    let cfg = GameConfig { friction: 0.3, tps: 20, ..Default::default() };
    let dt = 1.0 / cfg.tps as f32;
    let label = std::env::var("TICK_COST_LABEL").unwrap_or_else(|_| "unlabeled".into());
    let mut pooled = Vec::with_capacity(SAMPLES * REPEATS);
    for _ in 0..REPEATS {
        let (mut state, commanded) = fixture();
        for tick in 0..(WARMUP + SAMPLES) {
            let started = Instant::now();
            bench_tick(&cfg, &mut state, &commanded, dt);
            let elapsed = started.elapsed().as_secs_f64() * 1_000.0;
            if tick >= WARMUP {
                pooled.push(elapsed);
            }
            state.tick += 1;
        }
    }
    pooled.sort_by(f64::total_cmp);
    let budget_ms = 1_000.0 / cfg.tps as f64;
    let missed = pooled.iter().filter(|value| **value > budget_ms).count();
    println!(
        "TICKCOST label={label} entities={ENTITIES} samples={} p50={:.5} p95={:.5} p99={:.5} max={:.5} budget_ms={budget_ms:.1} missed={missed}",
        pooled.len(),
        percentile(&pooled, 50.0),
        percentile(&pooled, 95.0),
        percentile(&pooled, 99.0),
        pooled[pooled.len() - 1],
    );
}
