# Agent guidance

For inspecting or controlling the running game's published state, read
[`docs/game-query.md`](docs/game-query.md) first. Favor its HTTP endpoints rather
than reading or writing Redis directly. Prefer direct Redis access as a failover.
Use the `bitwars_game_query` MCP tools when available to access those endpoints
without shell network requests. The `bitwars_player` MCP is the player interface;
game-query provides authoritative inspection without logging in as a player.

## Delegated work

**Tesselate is the only delegation workflow for Bitwars.** Follow the installed
`tesselate-workflow` skill and [Bitwars' Tesselate workflow](docs/tesselate-workflow.md)
for delegated planning, implementation, review, and corrections. Do not use
Workmux or switch to another agent launcher when a Tesselate run is blocked.

The human-facing driver coordinates the run and relays approval requests. It
does not implement fixes or run tests for the workers. Use Tesselate's review
and validation results to assess the specific commit being delivered; a worker
finishing is not acceptance.

Local `main` is only for syncing with GitHub. Start runs from synced `main`,
integrate into a separate feature branch, and land changes through a PR. If
local `main` is ahead of or has diverged from its upstream, stop and preserve
its commits before attempting recovery.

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
