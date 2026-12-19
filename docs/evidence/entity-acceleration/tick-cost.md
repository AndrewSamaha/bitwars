# Entity acceleration mixed tick cost

## Scaling and allocations

Velocity preparation is one `O(E)` pass over entities, replacing the original
post-command damping with pre-combat selection and the usual integration pass.
Its membership checks are constant-time hash probes. It resolves a definition
only for a live, uncommanded hull with momentum; eligible combatants defer their
coast decision until the combat loop has acquired or ruled out a target. The
combat loop reads the current intent and formation membership instead of
building commanded, moving, and maintained ID sets. Sentry motion reads the
existing current-tick engagement map. Neither the previous engagement keys nor
scripted IDs are copied into a second engine-owned set. Lua's existing target
and raider indexes still run, and the controller reuses the definition already
resolved for the raider.

Formation membership is refreshed once per tick in `O(F)` for `F` reserved
slots, reusing one map. For each active Move, the existing entity lookup remains
and steering adds constant work: at most one route lookahead and a brake check
when following travel would reach the final leg. There is no waypoint scan or
route copy at the steering call. Ordinary integration uses one formation probe
and one probe for a truncated movement path. The bounded hull-sweep map is reused
for Move and slot clamps; combat borrows it instead of cloning it. A clamp entry
is emitted only for a position step that stops early (or a completed Move snap).
There can be at most one entry per moving hull. Map growth and delta-vector
allocations are included in the measured workload.

Formation validation and slot application retain the existing member entity
searches (worst-case `O(E * F)`, not a new scan over the whole world per order).
Convoy and Sentry do one type probe per member during validation to select the
slowest anchor limits, and one when steering that member. Before acceleration,
validation and anchor-speed selection also resolved types and assembly resolved
its member speeds. The second lookup in travel is for the actual member cap and
rate, not another anchor pass: members can differ from the anchor and from one
another. There is no per-member scratch collection, cache keyed by stale content,
or new Escort spacing pass. Each member gets one controller call and one
position integration.

No new I/O or serialization pass is added. Order checkpoints carry a nonzero
anchor speed as a protobuf float and key. The existing entity delta encodes
velocity on exact change; this can add a velocity field (or delta entry) for a
change that previously fell below the epsilon. The benchmark includes protobuf
encoding and reports the resulting payload size rather than assuming it is free.

## Reproduction and workload

```
node scripts/benchmark-acceleration-tick-cost.mjs <candidate SHA>
```

The runner archives original `d448285`, rejected `67bb904`, and the candidate
inside the assigned checkout's ignored `target` directory. It injects the same
mixed harness with adapters for the three revisions' production APIs and uses
isolated Cargo build output for each. It runs one release-mode Rust test, not the
app, engine service, Redis, or any shared game.

The fixed 1,024-hull fixture has 256 three-leg Moves, 16 eight-member Convoys,
eight eight-member Sentries, 16 two-guard Escorts, 288 fighting hulls, 24 Lua
raiders, and 232 environmental drifters. Each of 20 repetitions warms up for 12
ticks and samples 60 ticks at 20 TPS. Actual engagement and scripted-ID counts,
route/formation publications, and kinetic sweeps exercise the bookkeeping.
The timer includes Move, current script commands with Lua, velocity preparation,
combat, Convoy/Sentry/Escort, integration, kinetic sweep, snapshot projection
for delta comparison, and protobuf encoding. It excludes unrelated economy and
visibility updates, network/Redis, and fixture and Lua initialization. The Rust
allocator meter counts alloc, alloc-zeroed, and realloc calls and requested bytes
on the measured thread, not live heap size or Lua's internal C allocator. Lua's
CPU time, including its internal allocation, is inside the timer. These are
mixed simulation-phase measurements, not whole-server scheduling claims.

## Results

Apple M1 arm64, Rust 1.100.0, release profile. The table is a serial rerun of the
three compiled test binaries after the builds and other checks finished. Each
row contains 1,200 samples at a 50 ms budget.

| Revision | p95 (ms) | p99 (ms) | Missed | Mean Rust allocation calls | Mean requested bytes | Mean encoded delta bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original `d448285` | 5.6771 | 6.1177 | 0 | 9,667 | 4,030,317 | 17,922 |
| Rejected `67bb904` | 5.7169 | 6.2052 | 0 | 9,638 | 4,020,306 | 16,778 |
| Corrected `7a4b2ca` | 5.7205 | 6.1348 | 0 | 9,605 | 4,002,176 | 20,939 |

Every row averaged 288 combat engagements and 24 scripted IDs per measured
tick. The corrected build emitted 8,960 Move and 10,240 formation order updates
across the run. Relative to original, corrected p95 was 0.0434 ms higher and
p99 was 0.0171 ms higher, with roughly 0.7% fewer requested Rust allocation
bytes. Relative to the rejected candidate, p95 was 0.0036 ms higher and p99
0.0704 ms lower. These small timing differences do not establish a speedup;
the observed budgets were unchanged. Encoded delta bytes rose about 25% over
the rejected build in this workload, which deliberately includes moving
hulls and drifting entities. This measures the combined trajectory and exact
velocity-publication change, not the isolated cost of the delta predicate.

The measured code predates `ba2367b`, which adjusts only the wireless
zero-yield boundary's rounding. This fixture does not run collection. The
release comparison initially encountered stale build artifacts when revisions
shared a target directory; the checked-in runner uses isolated build outputs.
