# Changelog

All notable changes to this project will be documented in this file.

The format is based on Keep a Changelog, and this project adheres to Semantic Versioning.

- Keep a Changelog: https://keepachangelog.com/en/1.1.0/
- Semantic Versioning: https://semver.org/spec/v2.0.0.html

## [Unreleased]

### Added
- Added the development-only Battle Sandbox at `/content/battle`: deploy and tune opposing units, save browser-local setups against pinned authored revisions, and replay deterministic production combat from an isolated Rust runner. Sandbox edits and runs do not publish or touch live game state.
- Military factories can build a kinetic fighter armed only with a projectile weapon. Shots fly in a straight line, hit the first hostile hull along both objects' movement paths, and expire at their own travel limit. Shots grant no vision; unseen kinetic kills and shot terminations are not reported as removals.
- Kinetic attacks accept `combat.attacks[].projectile.error_radians`, a non-negative maximum aim deviation sampled uniformly per shot. The sample derives from tick, attacker, target, and weapon ID, so spread replays identically after checkpoint restore without persisting RNG state. Defaults to 0; the kinetic fighter authors 0.005 rad.
- Self-destruct in the entity details panel now requires a four-word randomized NATO confirmation sequence. Wrong letters, Escape, clicking away, or changing selection cancel the sequence before any order is sent.
- Minimap sound pings now mark laser firing origins, explosions, and attacked units alongside existing discovery and construction pings; the red circle remains usable even when audio is muted.
- Selecting an owned entity now shows only its route on the world map: remaining move and sentry waypoints, escort position, or a collection circuit between storage and source (including intermediate waypoints). Collection circuits survive reconnects through the active-intent handshake; the server does not publish a collection waypoint cursor, so the initial approach is not shown as a current leg.
- Transport collectors now fail over from a full assigned hub or storage depot to a compatible linked depot in the same hub group, keeping the manual assignment and carried cargo. The chosen physical drop-off is shown separately and its change is announced once; full groups retain a waiting Collect route instead of canceling it.
- Added structured collection refusal diagnostics to live lifecycle events and owner-scoped Redis gameplay history, plus authenticated, explicitly client-observed reports when browser route planning blocks before submitting an intent.
- Persisted server-owned fog-of-war observations across refreshes, reconnects, and world checkpoint restoration. Player-scoped snapshot/delta delivery restores world and minimap sightings without exposing hidden changes; revisiting an empty last-known location clears stale markers. Removed browser-owned sightings and the separate localStorage hazard cache.
- Hubs (depots without `shareable_with_hub`) now withdraw configured resource types from nearby friendly storage depots when paying construction, research, repair, and operating costs; food and mineral containers declare their respective resource in the new array field. Stock stays in storage until an atomic payment, with no automatic deposits or cross-hub pooling.
- Added optional per-entity `initial_resources` with capacity/resource validation and creation-only grants. Workers and scouts now spawn and complete construction with 50 energy, 50 food, and 50 minerals each; restoration, content reload, and upgrades preserve existing inventory.
- Added configurable per-resource inventory regeneration using normalized Hill growth, including capacity limits and zero-stock exhaustion.
- Added the immobile, non-attacking `planet_blue_inhabitated` hub with directly spendable food regrowth, habitat depot services, and worker/scout construction. Default player starts now convert their selected blue planet instead of spawning a separate habitat.
- Extended yellow-star solar collection reach to 15,000 world units, with proximity production decreasing linearly to zero at the source's outer collection boundary.
- Added live content publication from authenticated definition and sprite editors: global SHA256 revisions, per-entity definition/artwork hashes, immutable versioned asset bundles, compatible tick-boundary activation, exact snapshot revision restoration, and live client visual updates without reconnecting.
- Added reload lifecycle/history inspection, client synchronization and retained error/recovery diagnostics to the content UI and game-query endpoints.
- Idle entities with the `Approach` near-enemy strategy now return to their pre-engagement position after autonomous combat ends. The anchor survives snapshots and restarts, a new engagement interrupts the return without moving the anchor, and accepted move or non-move orders cancel the return.
- `CHANGELOG.md` created and aligned with existing git history.
- Updated `README.md` Getting Started to match current tooling (`pnpm`, `turbo`) and Redis Stack via `docker-compose.yml`.
- Documentation index and links surfaced in `README.md` (see `docs/`).

### Changed
- Battle opens directly in development without a key or unlock prompt. An automatic browser session still scopes run and replay access.
- Pinned Rust to 1.100.0 locally and in schema-check CI, and upgraded the engine's Redis client from 0.25.4 to 1.8.2; migrated response parsing and preserved blocking stream reads across the new client timeouts.
- Bumped the engine and web intent protocol major from 22 to 23; deploy them together to avoid protocol mismatch rejections.
- Added the first-class `Colonize` intent, action state, and typed rejection detail to the engine/web protocol and bumped its major from 23 to 24; deploy engine and web together to avoid protocol mismatch rejections.
- Indexed shareable depot storage by owner and resource once per operating tick, avoiding repeated full-world scans while preserving live inventory debits and existing depot eligibility rules.
- Positioned the distance measurement label just above and left of the cursor instead of at the midpoint of the measurement line.
- Reworded the full-cargo collection notice to name the planned delivery depot and explain that the worker delivers its cargo before collecting more.
- Bumped the engine and web intent protocol major from 21 to 22; deploy them together to avoid protocol mismatch rejections.
- Added 60 minutes of maintenance-only storage capacity to factory, military factory, defense pylons, fighters, battleship, science vessel, and long-range scout types that previously had no capacity. Initial resource amounts are unchanged; sensor operating costs are additional.
- Set maximum energy storage to 200 for all three defense pylon types.

### Fixed
- The shared engine `load_env` now loads `services/rts-engine/.env` before the cwd-relative and root `.env`, and the battle runner pins its working directory to the engine package. A service-local `GAME_TPS`/friction override takes the same precedence for live and sandbox outcomes regardless of launch directory.
- Battle replay frames now record pursuit-snap and wall-clamped hull motion as `[id, start, stop, fraction]`; playback moves to the stop at that fraction and holds it, keeping nonlethal contact markers aligned with the authoritative stationary hull after a wall stop. Playback also clamps the cursor to the available frame range, fixing a runtime crash when the first animation frame preceded the effect start.
- The battle replay's decorative launch flash now honors `prefers-reduced-motion: reduce` while shot positions, contact/expiry/casualty markers, and the event log remain.
- Shift-click successive Move destinations to extend one route. Releasing Shift after chaining deselects only Move, without changing the entity selection or canceling submitted destinations; Sentry stays in destination mode on Shift release. A click sends a destination only when the mode is selected and, for a Shift click in any destination mode (Move, Sentry, or Convoy), Shift is held at both press and release. Letting go of Shift mid-click (even when only the pointer release reports it, with no keyup), pressing Escape mid-click, or starting the click from another action sends nothing and cancels nothing. A press that began with no HUD action keeps its ordinary select/pan/box outcome: a plain blank tap clears the selection and an entity tap selects it, and neither becomes a replacement route when Move is armed before the release. Escape or re-arming mid-click drops only the unfinished click, never a destination committed earlier. Closing the chain never overwrites an action the HUD armed in the same event, a later Move activation starts without the old chain, and a Shift release while a text field has focus, before boot, or while disconnected leaves the HUD action alone.
- Stopped collection routing from repeatedly replacing an active Collect intent with an identical waypoint plan when depot capacity or nearby geometry changes.
- Workers that partially unload at a hub now replan once on entering `waiting_for_dropoff` and deliver their remaining cargo to a linked depot with more room, even if hub spending keeps a tiny amount of capacity open.
- Made collection capacity and delivery resource-specific: full food or energy no longer blocks mineral collection or gets unloaded by mineral routes. Full/no-capacity warnings now refer only to the requested resource.
- Moved legacy sprites for `planet_blue`, `star_yellow`, `minerals`, and `raider` from the web public directory into `packages/content/assets` so hot-reload revisions include their artwork instead of falling back to the corvette texture.
- Replaced `packages/content/assets/theta/idle.png`, which contained a solar-collector image, with the correct theta star artwork already present in `public/assets`; republished and live-reloaded the revision.
- Kinetic kills now remain visible when the interpolated impact point falls just outside coverage: impact-time witnesses are joined by players whose sensors already covered the victim at tick start.
- Hardened kinetic sweeps against mid-tick entity list changes by keying pre-integration positions by entity ID. The grid query is padded by the Euclidean displacement length as an explicit safety margin; a per-axis L∞ pad was already sufficient for candidate inclusion, so no diagonal-only miss exists. A call-site rectangle test pins the Euclidean value and a point outside the L∞ rect, so a revert cannot narrow the query silently.
- Content validation now requires a positive `hull_radius` on every `combat_targetable` entity type, and kinetic attacks declare their projectile `entity_type_id` in content as the single source consumed by the engine and generated into the web client. Authored content that omits the field now fails validation; only retained v1 manifests are migrated. Pre-field retained manifests deserialize through a default and then fail with the actionable validation error instead of a serde restore failure.
- Retained v1 content manifests migrate on load by filling the former hardcoded kinetic projectile type, so pinned revisions remain loadable after restart; unloadable revisions report an actionable republish message.
- The web content publisher and the engine now both write manifest format v2; only pre-existing v1 revisions take the migration path.
- Kinetic tick tests now drive the shared motion-capture and sweep/spawn/ID helpers, attach the sweeper's witness list through the production delta helper, and build destruction events through the production event builder, including the unwitnessed attacker gate; client visibility tests distinguish witness metadata from the projectile fallback.

### Notes
- See the development milestones in `docs/milestones.md` for the incremental feature plan (M0–M10).
- For decision context on scripting/determinism, see `docs/adr/001-scripting-engine-and-sandbox.md`.

## [2025-09-26]

### Chore
- Design docs: Entity Intent System captured (Issue #27, PR #28). Adds/updates `docs/requirements/entity-intents.md` with lifecycle, reservations, versioning, and networking details; complements `docs/milestones.md` and `docs/glossary.md`.

## [2025-09-25]

### Added
- UI/UX: Hovering over entity shows state indicator (PR #25) to aid debugging of gamestate and intent progress.

## [2025-09-22]

### Refactor
- Cleans up TypeScript errors across the web app (PR #24) to stabilize local dev experience and CI lint/typecheck.

## [2025-09-21]

### Added
- Web app structure: HUD context provider introduced and `TerminalPanel` modularized (PR #23) for clearer state management and UI composition.

## [2025-09-20]

### Fixed
- Streaming: Addressed issue where streaming did not work on first `/play` (PR #22).

## [2025-09-12]

### Added
- Auth UX: Loading states added to login flow (PR #21) for improved feedback.

## [2025-09-11]

### Refactor
- Gamestate pipeline migrated to use protobuf types (PR #16). This aligns with the shared schema approach under `packages/schemas/` and generated types in `packages/shared/`.

## [2025-09-10]

### Added
- Observability: Snapshot listener/counter (PR #14) to validate periodic snapshot emission.

### Fixed
- Redis I/O: Correctly reading binary streams from Redis (PR #13), unblocking robust delta/snapshot handling.

## [2025-09-07]

### Added
- Engine → Redis: `rts-engine` publishes delta stream and snapshots to Redis (PR #12). Establishes the server-authoritative state export for the client to consume.
- Engine: Proof-of-concept game loop in `services/rts-engine/src/main.rs`.
- Build: Proto types flow into `rts-engine` (prost build pipeline).

### Chore
- README updates and Rust-specific `.gitignore` additions for cleaner workspace.

## [2025-09-06]

### Added
- Protobuf: Basic world definitions introduced to support typed gamestate across services.

### Changed
- Repo layout: Moved `rts-engine` out of a same-named parent directory to a clean `services/rts-engine/` location.
- Docs: README updated with monorepo folder structure and conventions.

### Fixed
- Rendering: Typeguard added to render loop (PR #11).

### Chore
- Build system: Set up protobuf type generation (PR #10) to produce TS types in `packages/shared/`.

## [2025-09-05]

### Chore
- Monorepo migration (PR #6): Adopted `pnpm` workspaces and `turbo` for builds. Introduced `packages/schemas/` and `packages/shared/`, prepared `apps/web/` and `services/` layout.

## [2025-09-03]

### Added
- Frontend tech: PixiJS and Miniplex ECS setup (PR #4) to bootstrap rendering and simple ECS on the client.

## [2025-09-01]

### Added
- Auth: Initial login flow (PR #3).

### Changed
- Docs: README updates (PR #1).
- Coordinate system: Entities now use `x, y` for position consistently.

### Chore
- Data: Adds `entityDoc` schema for early data modeling.

## [2025-08-31]

### Added
- Infrastructure: Redis Stack `docker-compose.yml` for local dev, including browser UI at `http://localhost:8001/redis-stack/browser`.
- Data layer: Basic Redis CRUD for early persistence.
- Networking: Proof-of-concept streaming route to demonstrate client consumption of server updates.
