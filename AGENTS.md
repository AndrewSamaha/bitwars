# Agent guidance

For inspecting or controlling the running game's published state, read
[`docs/game-query.md`](docs/game-query.md) first. Favor its HTTP endpoints rather
than reading or writing Redis directly. Prefer direct Redis access as a failover.
Use the `bitwars_game_query` MCP tools when available to access those endpoints
without shell network requests. The `bitwars_player` MCP is the player interface;
game-query provides authoritative inspection without logging in as a player.

## Code comments

Do not add explanatory code comments in authored code. Use clear names and
structure; put rationale in docs instead. Preserve required compiler/tooling
directives, legal notices, existing Rust doctests, and generated files. Follow
the narrow allowlist and legacy-baseline policy in
[the comment policy](docs/tools/comments.md); do not expand the baseline as an
autofix. Run `pnpm comments:check` before delivery and include that shared check
in every custom Tesselate validation script after dependency setup.

## Delegated work

**Tesselate is the only delegation workflow for Bitwars.** Follow the installed
`tesselate-workflow` skill and [Bitwars' Tesselate workflow](docs/tesselate-workflow.md)
for delegated planning, implementation, review, and corrections. Do not switch
to another agent launcher when a Tesselate run is blocked.

The Driver/Human Liaison designs the squad and workflow graph for the agreed
specification or explicitly selects a template. Examples and role presets are
optional starting points, not a fixed roster. Tesselate executes the approved
graph subject to supported node kinds, independent-review policy, validation,
authorization, and resource limits; custom role labels do not grant authority.

The human-facing driver coordinates the run and relays approval requests. It
does not implement fixes or run tests for the workers. Use Tesselate's review
and validation results to assess the specific commit being delivered; a worker
finishing is not acceptance.

Local `main` is only for syncing with GitHub. Start runs from synced `main`,
integrate into a separate feature branch, and land changes through a PR. If
local `main` is ahead of or has diverged from its upstream, stop and preserve
its commits before attempting recovery.

For new supervised runs, explicitly opt in with `supervision: {enabled: true}`.
These start/continue/resume operations detach automatically and return launch
receipts; legacy runs still need background execution. A launch receipt is not
completion. Follow the workflow guide for controls, recovery, and exact-commit
validation; do not assume upgrading Tesselate migrates an existing run.

## Architecture and tick performance

- **Server authority.** Clients send intents and may predict or render feedback,
  but the server decides gameplay outcomes. Client predictions and presentation
  state must not become authoritative. See
  [ADR 004](docs/adr/004-render-effects-from-authoritative-state.md).
- **Tick hot path.** Explain how added work scales with entities and intents.
  Justify new scans, allocations, serialization, and I/O on the simulation tick
  path. For material changes to tick cost, compare p95/p99 tick duration and
  missed tick budgets against a baseline using the same representative workload.

### Role checklist

Apply these responsibilities to the roles the Driver selected; this is not a
requirement to create every listed role as a separate agent. Carry the relevant
checks into the chosen briefs even when responsibilities are combined.

- **Architect:** Identify where authority lives, what runs per tick, how it
  scales, and how to verify correctness and performance.
- **Plan selector (supervisor):** Reject plans that break server authority or add
  unbounded tick work. Compare viable plans on tick cost, complexity, and how
  well their proposed checks cover the requirements.
- **UI/UX designer:** Describe the player's goal, inputs, feedback, and recovery
  before coding. Cover applicable pending, accepted, rejected, stale, and
  visibility-limited states. Specify what the client may predict and what must
  wait for server confirmation. Reuse existing interactions where possible,
  and flag new server signals or per-tick work for reconciliation with the
  architect and supervisor.
- **Coder:** Preserve these invariants and flag material deviations from the
  selected plan. Avoid unnecessary per-tick work.
- **Code reviewer:** Trace the actual authority boundary and tick path in the
  diff. Flag missing evidence for material performance changes; a passing build
  does not establish tick performance.
  For player-facing changes, also check the agreed interaction flow and edge
  states, not just the happy path.
