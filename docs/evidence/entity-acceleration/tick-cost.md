# Entity acceleration damping-order tick cost

Offline production-path CPU evidence only. No app, engine, Redis or shared game
was started. A build is not counted as performance evidence.

The foundation commit splits `physics::integrate_entities` into
`damp_entities` and `advance_entities` so damping runs before the controller,
and passes a commanded predicate into the damping pass so a hull under a travel
or stop command is not damped out of its authored acceleration. That is one
additional linear pass over `GameState::entities` per tick plus one membership
test per entity against the existing active-intent map, with no allocation, no
new collection and no second content lookup: each pass touches the same
`Vec<Entity>` in place and only scales or adds a `Vec2`. Uncommanded fragments,
knockback and debris keep the damping they had.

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
  `damp_entities` with the commanded predicate followed by
  `advance_entities`, entered through `physics::integrate_commanded`.
  Movement commands, combat, economy, serialization and I/O are outside the
  timer, so these numbers do not claim whole-tick latency. The fixture marks
  every other entity commanded, so the predicate path is exercised at the
  density a crowded fight reaches.

## Results

| SHA | Samples | p50 ms | p95 ms | p99 ms | max ms | Missed 50 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| baseline `d448285` | 6000 | 0.01129 | 0.01592 | 0.01754 | 0.02517 | 0 |
| candidate (this commit) | 6000 | 0.05333 | 0.06433 | 0.07767 | 0.08192 | 0 |

The split plus the commanded predicate adds about 48.4 microseconds at p95 and
60.1 microseconds at p99 for 4,096 entities, roughly 12 nanoseconds per entity
per tick: the fused loop is traversed twice instead of once, the `Vec2` is
written twice, and half the entities pay one active-intent membership test so a
commanded hull is not damped out of its authored acceleration. Both SHAs record
zero missed 50 ms budgets; the candidate's p99 is 0.16 percent of the 50 ms
budget. An earlier run of the same harness on the same two SHAs measured
p95 0.01788 / p99 0.02021 for the baseline and p95 0.06263 / p99 0.07537 for the
candidate, so the comparison is stable across runs on this host. This is
offline CPU evidence; live tick scheduling, Redis latency and browser rendering
remain unverified and are deferred to human testing.
