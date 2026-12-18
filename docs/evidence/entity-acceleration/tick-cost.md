# Entity acceleration damping-order tick cost

Offline production-path CPU evidence only. No app, engine, Redis or shared game
was started. A build is not counted as performance evidence.

`physics::damp_entities` and `physics::advance_entities` split the former fused
`integrate` loop so damping runs before the controller and the position advances
by exactly the controller's velocity. That is one additional linear pass over
`GameState::entities` per tick, plus one membership probe per entity against a
commanded predicate. The predicate reads the active-intent map, the formation
member set and the engagement set, all of which the tick already holds; it adds
no allocation, no new collection, no content lookup and no spatial scan.

The formation member set is refreshed at most once per tick
(`IntentManager::refresh_formation_members`), guarded by the tick it was built
for, so the per-entity probe is a set lookup rather than a walk over orders. The
controller itself is `movement::steer`: two `hypot`s, one `sqrt`, and scalar
arithmetic, writing the velocity the tick already publishes.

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
- The measured region is exactly `physics::integrate` for the baseline and
  `physics::integrate_commanded` for the candidate: the damping pass with the
  commanded predicate followed by the advance pass. Movement commands, combat,
  economy, serialization and I/O are outside the timer, so these numbers do not
  claim whole-tick latency. The fixture marks every other entity commanded, so
  the predicate path is exercised at the density a crowded fight reaches.

## Results

| SHA | Samples | p50 ms | p95 ms | p99 ms | max ms | Missed 50 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| baseline `d448285` | 6000 | 0.01108 | 0.01454 | 0.01462 | 0.03404 | 0 |
| candidate (this commit) | 6000 | 0.05254 | 0.05546 | 0.05704 | 0.06875 | 0 |

The split plus the commanded predicate costs about 41 microseconds at p95 and
42 microseconds at p99 for 4,096 entities, roughly 10 nanoseconds per entity per
tick. Both SHAs record zero missed 50 ms budgets; the candidate's p99 is 0.11
percent of the 50 ms budget. Earlier runs of the same harness measured
p95 0.01592 / p99 0.01754 for the baseline and p95 0.06433 / p99 0.07767 for the
candidate, and p95 0.01788 / p99 0.02021 against p95 0.06263 / p99 0.07537, so
the comparison is stable across runs on this host and the current candidate is
the cheapest of the three. This is offline CPU evidence; live tick scheduling,
Redis latency and browser rendering remain unverified and are deferred to human
testing.
