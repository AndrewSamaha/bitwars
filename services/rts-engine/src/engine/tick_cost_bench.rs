use super::*;
use prost::Message;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

const WARMUP: usize = 12;
const SAMPLES: usize = 60;
const REPEATS: usize = 20;
const DT: f32 = 0.05;
const ORDERS: u64 = 256;

thread_local! {
    static ALLOCATIONS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

struct Meter;

#[global_allocator]
static ALLOCATOR: Meter = Meter;

impl Meter {
    fn record(size: usize) {
        let _ = ALLOCATIONS.try_with(|counter| {
            if let Some((calls, bytes)) = counter.get() {
                counter.set(Some((calls + 1, bytes + size)));
            }
        });
    }
}

unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::record(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::record(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        Self::record(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn point(x: f32, y: f32) -> pb::Vec2 {
    pb::Vec2 { x, y }
}

fn member(id: u64, kind: &str, owner: &str, pos: pb::Vec2) -> pb::Entity {
    pb::Entity {
        id, entity_type_id: kind.into(), owner_player_id: owner.into(), health: 100_000.0,
        pos: Some(pos), vel: Some(point(0.0, 0.0)), ..Default::default()
    }
}

fn metadata(entity_id: u64, root: u64) -> IntentMetadata {
    IntentMetadata {
        entity_id, intent_id: root.to_le_bytes().repeat(2), client_cmd_id: root.to_be_bytes().repeat(2),
        player_id: "blue".into(), protocol_version: ENGINE_PROTOCOL_MAJOR, server_tick: 0,
        policy: pb::IntentPolicy::ReplaceActive,
    }
}

fn activate(intents: &mut IntentManager, id: u64, root: u64, route: &pb::NavigationRoute, kind: &str, group: bool) {
    let intent = pb::Intent { kind: Some(pb::intent::Kind::Move(pb::MoveToLocationIntent {
        entity_id: id, target: Some(*route.waypoints.last().unwrap()), via: route.waypoints[..route.waypoints.len() - 1].to_vec(),
        ..Default::default()
    })) };
    if group {
        intents.try_activate_group_member(intent, metadata(id, root), kind);
    } else {
        intents.try_activate(intent, metadata(id, root), kind);
    }
}

fn fixture(pack: &ContentPack) -> (GameState, IntentManager) {
    let mut state = GameState { tick: 1, entities: Vec::new(), technologies: Default::default(),
        discovered_entities: Default::default(), generation: Default::default() };
    let mut intents = IntentManager::new(pack.entity_types.clone(), 0.75, 90.0);
    for i in 0..ORDERS {
        let id = i + 1;
        let x = (i % 32) as f32 * 120.0;
        let y = (i / 32) as f32 * 200.0;
        let route = pb::NavigationRoute::move_via(
            &[point(x + 20.0 + (i % 16) as f32 * 8.0, y), point(x + 154.0, y + 20.0)],
            point(x + 1_200.0, y + 50.0),
        ).unwrap();
        state.entities.push(member(id, "worker", "blue", point(x, y)));
        activate(&mut intents, id, id, &route, "worker", false);
    }
    for group in 0..24 {
        let root = 5_000 + group;
        let anchor = point(group as f32 * 270.0, -2_000.0);
        let mut route = pb::NavigationRoute::move_via(
            &[point(anchor.x + 60.0, anchor.y), point(anchor.x + 130.0, anchor.y - 10.0)],
            point(anchor.x + 2_000.0, anchor.y),
        ).unwrap();
        let destination = route.destination();
        let mut slots = Vec::new();
        for i in 0..8 {
            let id = state.entities.len() as u64 + 1;
            let kind = if group < 16 { "worker" } else { "fighter_v1" };
            let offset = point((i as f32 - 3.5) * 8.0, 0.0);
            state.entities.push(member(id, kind, "blue", point(anchor.x + offset.x, anchor.y)));
            activate(&mut intents, id, root, &route, kind, true);
            slots.push(pb::ConvoySlot { entity_id: id, offset: Some(offset) });
        }
        let meta = metadata(0, root);
        if group < 16 {
            intents.convoys.push(pb::ConvoyOrderState {
                intent_id: meta.intent_id, client_cmd_id: meta.client_cmd_id, player_id: meta.player_id,
                anchor: Some(anchor), destination, route: Some(route), slots, traveling: true,
                ..Default::default()
            });
        } else {
            route.traversal = pb::RouteTraversal::PingPong as i32;
            intents.sentries.push(pb::SentryOrderState {
                intent_id: meta.intent_id, client_cmd_id: meta.client_cmd_id, player_id: meta.player_id,
                anchor: Some(anchor), route: Some(route), slots, phase: pb::SentryPhase::Patrolling as i32,
                ..Default::default()
            });
        }
    }
    for group in 0..16 {
        let root = 6_000 + group;
        let mut slots = Vec::new();
        for index in 0..2 {
            let id = state.entities.len() as u64 + 1;
            let offset = point(-20.0, 20.0 + index as f32 * 12.0);
            let leader_pos = state.entities[group as usize].pos.unwrap();
            let pos = point(leader_pos.x + offset.x, leader_pos.y + offset.y);
            state.entities.push(member(id, "fighter_v1", "blue", pos));
            activate(&mut intents, id, root, &pb::NavigationRoute::move_to(pos), "fighter_v1", true);
            slots.push(pb::EscortSlot { entity_id: id, offset: Some(offset), slot_index: index, status: "in_formation".into() });
        }
        let meta = metadata(0, root);
        intents.escorts.push(pb::EscortOrderState { intent_id: meta.intent_id, client_cmd_id: meta.client_cmd_id,
            player_id: meta.player_id, target_entity_id: group + 1, slots, ..Default::default() });
    }
    for i in 0..144 {
        let id = state.entities.len() as u64 + 1;
        let x = i as f32 * 185.0;
        state.entities.push(member(id, "kinetic_fighter", "blue", point(x, 6_000.0)));
        state.entities.push(member(id + 1, "fighter_v1", "red", point(x, 6_350.0)));
    }
    for i in 0..24 {
        let id = state.entities.len() as u64 + 1;
        state.entities.push(member(id, "raider", crate::spawn_config::RAIDERS_OWNER, point(i as f32 * 380.0, 3_000.0)));
    }
    for i in 0..232 {
        let id = state.entities.len() as u64 + 1;
        let mut drifter = member(id, "theta", "", point(i as f32 * 330.0, -6_000.0));
        drifter.vel = Some(point(1.0, 0.0));
        state.entities.push(drifter);
    }
    assert_eq!(state.entities.len(), 1_024);
    assert_eq!(intents.active_intents().len(), 480);
    (state, intents)
}

fn measure_tick(
    cfg: &GameConfig, pack: &ContentPack, state: &mut GameState, intents: &mut IntentManager,
    combat: &mut CombatSystem, raiders: &RaiderScript,
    #[cfg(accel_bench_prior)] scripted: &mut HashSet<u64>,
) -> (usize, usize, usize, usize, usize) {
    #[cfg(accel_bench_prior)]
    {
        intents.refresh_formation_members(state.tick);
        prepare_velocities(cfg.friction, &mut state.entities, Some(pack),
            |entity| super::is_velocity_commanded(intents, scripted, combat, entity.id), DT);
    }
    let previous = state.clone_for_delta();
    intents.prune_convoys();
    intents.prune_sentries();
    intents.prune_escorts();
    black_box(intents.follow_targets(state, cfg.default_entity_speed, DT));
    let commands = raiders.tick(&mut state.entities, pack, state.tick, cfg.tps, 24).unwrap();
    #[cfg(not(any(accel_bench_original, accel_bench_prior)))]
    let mut result = {
        super::prepare_tick_velocities(cfg, state, intents, Some(pack), &commands, DT);
        super::tick_combat_with_orders(combat, intents, state, pack, DT, &commands)
    };
    #[cfg(any(accel_bench_original, accel_bench_prior))]
    let mut result = {
        #[cfg(accel_bench_prior)]
        {
            scripted.clear();
            scripted.extend(commands.scripted_entity_ids.iter().copied());
        }
        let mut maintained = intents.sentry_member_ids();
        maintained.extend(intents.escort_member_ids());
        let commanded = intents.active_intents().keys().filter(|id| !maintained.contains(id)).copied().collect();
        let moving = intents.active_intents().iter().filter(|(id, active)| !maintained.contains(id)
            && matches!(active.action.exec, Some(pb::action_state::Exec::Move(_))))
            .map(|(id, _)| *id).collect();
        let leashes = intents.escort_combat_leashes(state);
        combat.tick_with_ordered_movement(&mut state.entities, pack, state.tick, DT, &commanded,
            &commands.target_by_entity, &commands.scripted_entity_ids, &leashes, &moving, &maintained)
    };
    if !result.dead_entity_ids.is_empty() {
        let dead: HashSet<_> = result.dead_entity_ids.iter().copied().collect();
        state.entities.retain(|entity| !dead.contains(&entity.id));
    }
    intents.prepare_sentries(&result.engagements, DT);
    intents.prepare_escorts(&result.engagements);
    let motion = super::begin_combat_motion(state, Some(pack), DT, intents.clamped_move_motions());
    #[cfg(accel_bench_original)]
    crate::physics::integrate(cfg, state, DT);
    #[cfg(not(accel_bench_original))]
    intents.advance_ordinary_entities(state, DT);
    black_box(intents.tick_convoys(state, DT));
    #[cfg(accel_bench_original)]
    intents.tick_sentries(state, DT);
    #[cfg(accel_bench_prior)]
    intents.tick_sentries(state, combat.engaged_entity_ids(), DT);
    #[cfg(not(any(accel_bench_original, accel_bench_prior)))]
    intents.tick_sentries(state, |id| result.engagements.contains_key(&id), DT);
    intents.tick_escorts(state, DT);
    let sweep = super::finish_combat_motion(state, Some(pack), combat, &motion,
        #[cfg(not(any(accel_bench_original, accel_bench_prior)))] intents.clamped_move_motions(),
        DT, &mut result.projectile_spawns, &mut HashMap::new());
    state.tick += 1;
    #[cfg(not(any(accel_bench_original, accel_bench_prior)))]
    let mut delta = crate::delta::compute_delta(&previous, state, &HashMap::new(), &HashMap::new(),
        &HashMap::new(), &HashMap::new(), cfg.eps_pos, &HashMap::new(), &HashSet::new());
    #[cfg(any(accel_bench_original, accel_bench_prior))]
    let mut delta = crate::delta::compute_delta(&previous, state, &HashMap::new(), &HashMap::new(),
        &HashMap::new(), &HashMap::new(), cfg.eps_pos, cfg.eps_vel, &HashMap::new(), &HashSet::new());
    super::apply_kinetic_sweep(&mut delta, sweep);
    intents.append_move_order_changes(&mut delta);
    intents.append_convoy_changes(&mut delta);
    intents.append_sentry_changes(&mut delta);
    intents.append_escort_changes(&mut delta);
    let bytes = black_box(delta.encode_to_vec()).len();
    intents.acknowledge_move_order_changes(&delta);
    intents.acknowledge_convoy_changes(&delta);
    intents.acknowledge_sentry_changes(&delta);
    intents.acknowledge_escort_changes(&delta);
    (bytes, result.engagements.len(), commands.scripted_entity_ids.len(),
        delta.move_order_updates.len(), delta.convoy_order_updates.len() + delta.sentry_order_updates.len())
}

fn percentile(sorted: &[f64], percent: f64) -> f64 {
    sorted[((percent / 100.0) * sorted.len() as f64).ceil() as usize - 1]
}

#[test]
#[ignore]
fn offline_tick_cost() {
    let pack = ContentPack::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/content/entities.yaml")).unwrap();
    let cfg = GameConfig { friction: 0.3, tps: 20, ..Default::default() };
    let label = std::env::var("TICK_COST_LABEL").unwrap_or_else(|_| "corrected".into());
    let count = SAMPLES * REPEATS;
    let mut pooled = Vec::with_capacity(count);
    let (mut calls, mut bytes, mut wire, mut engagements, mut scripted, mut move_updates, mut group_updates) = (0, 0, 0, 0, 0, 0, 0);
    for _ in 0..REPEATS {
        let (mut state, mut intents) = fixture(&pack);
        let (mut combat, raiders) = (CombatSystem::default(), RaiderScript::new().unwrap());
        #[cfg(accel_bench_prior)]
        let mut scripted_ids = HashSet::new();
        for tick in 0..(WARMUP + SAMPLES) {
            ALLOCATIONS.set(Some((0, 0)));
            let started = Instant::now();
            let (payload, combatants, raider_ids, moves, groups) =
                measure_tick(&cfg, &pack, &mut state, &mut intents, &mut combat, &raiders,
                    #[cfg(accel_bench_prior)] &mut scripted_ids);
            let elapsed = started.elapsed().as_secs_f64() * 1_000.0;
            let (n_calls, n_bytes) = ALLOCATIONS.replace(None).unwrap();
            if tick >= WARMUP {
                pooled.push(elapsed);
                calls += n_calls;
                bytes += n_bytes;
                wire += payload;
                engagements += combatants;
                scripted += raider_ids;
                move_updates += moves;
                group_updates += groups;
            }
        }
    }
    assert!(engagements > 0 && scripted == 24 * count && move_updates > 0 && group_updates > 0);
    pooled.sort_by(f64::total_cmp);
    let missed = pooled.iter().filter(|value| **value > 50.0).count();
    println!("TICKCOST label={label} entities=1024 samples={count} p50={:.4} p95={:.4} p99={:.4} max={:.4} budget_ms=50 missed={missed} mean_allocs={} mean_alloc_bytes={} mean_delta_bytes={} mean_engagements={} mean_scripted_ids={} move_updates={move_updates} group_updates={group_updates}",
        percentile(&pooled, 50.0), percentile(&pooled, 95.0), percentile(&pooled, 99.0), pooled[count - 1],
        calls / count, bytes / count, wire / count, engagements / count, scripted / count);
}
