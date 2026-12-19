# Entity acceleration controller parity

`services/rts-engine/crates/sim` cannot depend on `rts-engine`, so the shared
velocity controller is mirrored in `crates/sim/src/movement.rs`. The duplication
is deliberate and is pinned by tests on both sides:

- `services/rts-engine/src/movement.rs` and `crates/sim/src/movement.rs` both
  carry `floor_speed`, `braking_distance`, `stopping_speed_limit`,
  `brake_target`, `closing_step`, `steer`, `redirect`, `clamp_speed` and
  `rate_limit`, and both test modules run the same tick tables: floors
  2/2/2.2/8/16, full braking distances 0.4950/10.1200/15.1189/199.92/799.68,
  the flat +20 u/s ramp at ticks 1/5/6/20/40, the full-speed and from-rest
  approach tables, the floor hold, one-tick arrival, cancel-coast, the dt-only
  scaling, and the brake target's derived floor.
- `movement::tests::engine_and_sim_agree_on_a_misaligned_brake` runs the same
  misaligned-heading scenario through both controllers tick by tick and asserts
  the same velocity components and the same arrival tick.
- `physics::tests::the_commanded_ramp_matches_the_sim_crate_tick_for_tick`
  asserts the damped engine ramp matches the sim ramp at 400 and 800 u/s.
- `sim/tests/determinism.rs` and `sim/tests/chaos.rs` pin the fixed-pack replay
  goldens, so a divergence in the mirror fails a determinism assertion rather
  than drifting silently.
