# Destination Chaining Offline Cost Comparison

This is offline production-path CPU/serialization evidence, NOT live scheduling,
Redis/network latency, native-browser testing or full cross-surface acceptance.
No engine/app/Redis service or shared game was accessed. A build is not counted
as performance evidence.

## Reproduction

```
node scripts/benchmark-destination-chaining.mjs 6e8a252f01182dc4f873f50f41b0b5eae5f98c50
```

The runner archives baseline main@2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5
and that candidate into its own temporary directories. It never checks out or
changes main or another worker's worktree. The same checked-in Rust harness is
injected into both test builds; only a test-module declaration and baseline
preflight extraction instrument the old source. Candidate production code is
not patched. Release builds run one ignored offline test explicitly. Normal
controller validation does not run this longer benchmark.

Machine/toolchain, exact SHAs, harness SHA-256 and configuration are in
`docs/evidence/destination-chaining/manifest.json`. Raw samples are the adjacent
`baseline.csv` and `candidate.csv`. The extracted baseline preflight is retained
for audit as `baseline-preflight.txt`; it is the old activate_convoy validation
block verbatim except receiver references become borrowed fixture inputs. Old
APPEND rejection is measured through that actual validation, not a constant-cost
mock rejection. Candidate edits use the real edit_convoy_route adapter.

## Workload and Timer

- Fixed deterministic 1,152-entity peaceful fixture: 20 Convoy groups, including
  four 256-member groups and sixteen two-member groups; 64 ordinary Move controls
  and two 16-member Sentry groups. Same layout, types, entity counts and trace on
  both SHAs. No random or network input.
- Two workloads: common one-leg assembly/travel; mixed near-limit routes, with
  256-point Move/Sentry controls and Convoy retained origins. An identical prefill
  trace constructs near-limit candidate routes; baseline rejects those appends.
  Half the Convoy roots receive coincident endpoints, half distinct short legs,
  exercising one-advance bounds and real changed-member-target writes.
- Fifty warmup ticks, then 600 measured ticks, three repeats per workload/SHA:
  1,800 samples/workload/SHA. 20 TPS, 50 ms budget, 40-tick snapshot interval.
  Burst edits use the default 192-command/tick count bound. Fixtures include
  assembling/traveling groups, synchronized arrivals, natural route advances,
  detach and death. Finished roots are replenished from the same templates
  outside the timer, retaining detachments/deaths; this keeps entry group counts
  comparable without pretending baseline supports finite chains.
- The measured composition includes production intent preflight/mutation,
  lifecycle protobuf encoding for edits, commanded/maintained member preparation,
  autonomous combat targeting, individual Move preparation, ordinary physics,
  Convoy/Sentry formation movement, delta computation, Move/Sentry/Convoy route
  publication and acknowledgement, scheduled snapshot protobuf encoding and
  state-copy work. Candidate Convoy root/member transaction planning uses the
  real persistence diff and packed Redis pipeline encoder in memory.
- Markers outside the timer classify actual phase/cursor transitions, including
  coincident arrivals; these are not mislabeled steady ticks. Edit and snapshot
  labels take precedence if they coincide with a transition. CSV byte/row
  columns expose added serialization rather than hiding it in movement timing.

## Scope and Limits

Fixture creation/prefill/replenishment, HTTP, envelope UUID/sequence/dedup I/O,
Redis delivery/durability, telemetry, live tick waiting/scheduling and inactive
resource/NPC/script systems are outside the timer. There are no hostile weapons
in this peaceful fixture; combat targeting/preparation runs, but live shooting
and projectile workloads are not measured. Existing Sentry Redis transaction
encoding and per-member completion notification/clear I/O are also not measured;
Move/Sentry deltas and periodic checkpoint serialization ARE included. Therefore
absolute numbers are NOT whole Engine::run_one_tick latency or a live tick-budget
guarantee. They compare the changed movement/edit/publication path against the
same representative offline composition, including material new Convoy
transaction encoding. Redis/network and broader whole-engine tails remain
unverified, not waived or claimed passed.

Baseline and candidate intentionally have different accepted work: baseline
rejects APPEND and finishes a one-leg trip, whereas candidate retains and advances
finite chains, serializing cursor/target transitions. Do not interpret the mixed
workload ratio as equal-output movement overhead. The common one-leg workload
isolates overhead on unchanged finite trips; steady mixed ticks isolate travel
from the additional accepted transitions. The pre-limit diagnostic workload used
during development was superseded by this count-bounded final trace and is not
the reported candidate comparison.

## Results

Final tables are generated from the retained raw CSV using nearest-rank p95/p99
(`ceil(p*n)-1`) and a strict duration >50 ms missed-budget test. Repeats are pooled
for each row; per-repeat aggregate rows and byte/transaction totals are retained
in `summary.json`. These are CPU/serialization observations, not acceptance of
unmeasured I/O or live gameplay.

| Workload / Phase | SHA | Samples | p95 ms | p99 ms | Missed 50 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| one-leg / all | baseline | 1800 | 1.389 | 1.490 | 0 |
| one-leg / steady | baseline | 1737 | 1.362 | 1.404 | 0 |
| one-leg / transition | baseline | 18 | 1.627 | 1.627 | 0 |
| one-leg / snapshot | baseline | 45 | 1.523 | 1.561 | 0 |
| mixed-near-limit / all | baseline | 1800 | 1.420 | 1.770 | 0 |
| mixed-near-limit / steady | baseline | 1728 | 1.389 | 1.420 | 0 |
| mixed-near-limit / transition | baseline | 18 | 1.574 | 1.574 | 0 |
| mixed-near-limit / snapshot | baseline | 36 | 1.731 | 1.770 | 0 |
| mixed-near-limit / edit | baseline | 18 | 8.411 | 8.411 | 0 |
| one-leg / all | candidate | 1800 | 1.408 | 1.538 | 0 |
| one-leg / steady | candidate | 1737 | 1.368 | 1.430 | 0 |
| one-leg / transition | candidate | 18 | 1.575 | 1.575 | 0 |
| one-leg / snapshot | candidate | 45 | 1.572 | 1.638 | 0 |
| mixed-near-limit / all | candidate | 1800 | 5.020 | 5.407 | 0 |
| mixed-near-limit / steady | candidate | 276 | 1.427 | 1.473 | 0 |
| mixed-near-limit / transition | candidate | 1470 | 4.984 | 5.113 | 0 |
| mixed-near-limit / snapshot | candidate | 36 | 5.238 | 5.325 | 0 |
| mixed-near-limit / edit | candidate | 18 | 16.286 | 16.286 | 0 |

| Workload | SHA | Convoy Transaction Bytes | Convoy Rows | Delta Bytes | Snapshot Bytes | Accepted / Rejected Measured Edits |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| one-leg | baseline | 0 | 0 | 36,630,339 | 3,613,746 | 0 / 0 |
| mixed-near-limit | baseline | 0 | 0 | 47,606,739 | 12,706,716 | 0 / 3456 |
| one-leg | candidate | 478,551 | 798 | 36,999,357 | 3,655,866 | 0 / 0 |
| mixed-near-limit | candidate | 697,585,860 | 777,900 | 136,707,912 | 14,548,113 | 873 / 2583 |

The 4,000-edit prefill per repeat is outside the timed samples: baseline rejects
it, candidate accepts it. Timed mixed bursts include both accepted growth edits
and atomic full/stale-member rejections. Zero measured missed budgets is not a
promise about unmeasured Redis/network latency. Added transition serialization
is material and visible in these totals; it is not present on steady anchor-only
ticks. Each accepted append is persisted/acknowledged separately inside the
measured command loop, matching activate_convoy; burst writes are NOT coalesced.
There is no added route I/O merely because the anchor moves.


## Round 2 Retirement Correction Supplement

The original evidence above is retained. This fresh same-host comparison uses
baseline `2ce70c354fcdcba018a9a0d3766b6ae9a360c2e5` and corrected implementation
`7986bfb30f522fe93e29bb6021afb565588b1bab`, reproduced with:

```
node scripts/benchmark-destination-chaining.mjs 7986bfb30f522fe93e29bb6021afb565588b1bab
```

The unchanged harness SHA-256 is
`30ebeae80ef6117d8963e21812f8c8716155480c034f086443d1d9470beebab4`.
The final handoff adds documentation/evidence only after this implementation
SHA. Raw CSV, exact host/toolchain/configuration, baseline preflight and
per-repeat/pooled summaries are retained in
`docs/evidence/destination-chaining/round-2/`. Both release-mode offline runs
exit 0. The workload, 1,152 entities, 256-member groups/near-limit routes,
three repeats, 50 warmup/600 sampled ticks per repeat, 50 ms budget, timers,
serialization and excluded I/O are identical to the original report. No services
or live game were used. Dependency/build work is outside the timed samples.

| Workload / Phase | SHA | Samples | p95 ms | p99 ms | Missed 50 ms |
| --- | --- | ---: | ---: | ---: | ---: |
| one-leg / all | baseline | 1800 | 1.378 | 1.478 | 0 |
| one-leg / steady | baseline | 1737 | 1.357 | 1.387 | 0 |
| one-leg / transition | baseline | 18 | 1.551 | 1.551 | 0 |
| one-leg / snapshot | baseline | 45 | 1.524 | 1.531 | 0 |
| mixed-near-limit / all | baseline | 1800 | 1.429 | 1.956 | 0 |
| mixed-near-limit / steady | baseline | 1728 | 1.386 | 1.429 | 0 |
| mixed-near-limit / transition | baseline | 18 | 1.576 | 1.576 | 0 |
| mixed-near-limit / snapshot | baseline | 36 | 1.714 | 1.717 | 0 |
| mixed-near-limit / edit | baseline | 18 | 8.412 | 8.412 | 0 |
| one-leg / all | candidate | 1800 | 1.395 | 1.534 | 0 |
| one-leg / steady | candidate | 1737 | 1.370 | 1.402 | 0 |
| one-leg / transition | candidate | 18 | 1.567 | 1.567 | 0 |
| one-leg / snapshot | candidate | 45 | 1.571 | 1.579 | 0 |
| mixed-near-limit / all | candidate | 1800 | 5.082 | 5.570 | 0 |
| mixed-near-limit / steady | candidate | 276 | 1.460 | 1.518 | 0 |
| mixed-near-limit / transition | candidate | 1470 | 5.037 | 5.191 | 0 |
| mixed-near-limit / snapshot | candidate | 36 | 5.570 | 5.602 | 0 |
| mixed-near-limit / edit | candidate | 18 | 17.305 | 17.305 | 0 |

All pooled and per-repeat missed-budget counts/rates are zero in this offline
composition. Convoy transaction bytes/rows and delta/snapshot bytes exactly
match the original evidence: one-leg candidate 478,551 transaction bytes / 798
rows; mixed candidate 697,585,860 bytes / 777,900 rows. Accepted/rejected measured
mixed edits remain candidate 873/2,583 versus baseline 0/3,456. The root-identity
bookkeeping correction therefore adds no healthy-case serialization or I/O,
and no route copying/scanning on anchor-only ticks. Mixed-route timing still
includes the material additional accepted work, not equal-output movement cost.

The correction adds identities only: O(g+u) extra memory for g live roots and u
retired roots awaiting an independent channel's removal ACK. Each changed root
adds expected O(1) hash probes; the existing missing-root vector scan is
O((g+u)*g), reducing to the earlier O(g^2) on healthy acknowledged traffic. The
retained pending identities cannot be discarded merely because a live root
completed or a response was lost. Response-loss outage/churn tails with growing
u are NOT measured by this healthy-transport timing trace. Component injection
covers correctness under those failures; it is not latency evidence. Real Redis,
network, live scheduling and broader whole-engine tails remain unverified.
