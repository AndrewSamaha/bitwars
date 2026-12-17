# Entity acceleration damping-order tick cost

Offline production-path CPU evidence only. No app, engine, Redis or shared game
was started. A build is not counted as performance evidence.

The foundation commit splits `physics::integrate_entities` into
`damp_entities` and `advance_entities` so damping runs before the controller.
That is one additional linear pass over `GameState::entities` per tick, with no
allocation, no collection and no second content lookup: each pass touches the
same `Vec<Entity>` in place and only scales or adds a `Vec2`.

## Reproduction

```
node scripts/benchmark-acceleration-tick-cost.mjs <candidate SHA>
```

The runner archives the baseline `d4482855c2ce071f1f53c4bd64b9301fb14b7b89`
and the candidate into separate temporary directories, injects the same
checked-in harness `services/rts-engine/src/engine/tick_cost_bench.rs` into
both, and builds each with its own `CARGO_TARGET_DIR` so the two builds cannot
reuse one crate's generated bindings. Nothing outside the temporary directories
is checked out or modified, and the benchmark is not part of the validation
script.

## Workload

- Fixed deterministic 4,096-entity fixture: alternating commanded `hull` and
  static `wreck` entities on a regular lattice, no randomness, no network input.
- 200 warmup ticks, then 2,000 measured ticks, three repeats: 6,000 pooled
  samples per SHA. 20 TPS, 50 ms budget.
- The measured region is exactly `physics::integrate`: for the baseline that is
  the fused damp-then-advance loop, for the candidate it is
  `damp_entities` followed by `advance_entities`. Movement commands, combat,
  economy, serialization and I/O are outside the timer, so these numbers do
  not claim whole-tick latency.

## Results

| SHA | Samples | p50 ms | p95 ms | p99 ms | max ms | Missed 50 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| baseline `d448285` | 6000 | 0.01129 | 0.01342 | 0.01350 | 0.07621 | 0 |
| candidate `289abe8` | 6000 | 0.01725 | 0.01925 | 0.02067 | 0.06054 | 0 |

The split adds about 5.8 microseconds at p95 and 7.2 microseconds at p99 for
4,096 entities, roughly 1.4 nanoseconds per entity per tick, because the fused
loop is traversed twice instead of once and the `Vec2` is now written twice.
Both SHAs record zero missed 50 ms budgets, and the candidate's worst sample is
lower than the baseline's. This is offline CPU evidence; live tick scheduling,
Redis latency and browser rendering remain unverified and are deferred to human
testing.
