# DSGN-003 — One event, multiple cues

When one occurrence warrants feedback in multiple channels, dispatch a semantic browser event that describes **what happened**, not what to play or show. Give it the entity IDs or positions its consumers need. Gameplay outcomes come from server-confirmed state or events; local actions and validation can produce their own feedback without implying server acceptance.

## Delivery

| Channel | Contract |
| --- | --- |
| Sound effect | The audio subscriber maps an event to a sound and requests playback. The event is not the sound. Muting, throttling, or unavailable audio must not suppress other cues. |
| Toast | Show a toast only for events that warrant an on-screen interruption. Format the title, body, and entity links once, and write that same content to the log when creating the toast. Give each occurrence one log writer so a toast and a log-only listener don't log it twice. |
| Terminal log | Record notices that should remain readable after the cue passes, including log-only notices. `log` reads the last 100 messages from browser HUD state; it does not fetch or replay server event history. |
| Minimap ping | When an event warrants a spatial cue, use its location or the relevant entity's position. Don't gate the ping on whether a sound actually played. |
| Focus Latest Event Entity | With gameplay focus, invoke **Focus Latest Event Entity** to select the entity from the latest eligible event and bring it into view. Entity-linked feedback events are eligible by default, even if they produce no toast, sound, log entry, or minimap ping. |

Each channel can choose whether to deliver and how to throttle or batch. Shared meaning does not require matching counts or timing across channels. For example, build completion produces a sound, a minimap ping, and a Terminal entry without a toast. A collection rejection produces a toast and its matching log entry.

### Focus Latest Event Entity

- Use the event's entity ID, not the last sound played, the last minimap ping, or a label parsed from a message. If an event involves several entities, designate its primary focus target in the event's semantics. Events without an eligible target leave the previous target in place.
- Update the target on live event delivery, before any channel-specific batching or throttling. Historical entries do not set the live target, and a player or game-run change clears it.
- When the player invokes **Focus Latest Event Entity**, resolve the target against the current player-visible, selectable entities. If it is gone or no longer selectable, leave selection and camera unchanged. Do not reveal hidden entities or let gameplay bindings intercept text input.

## Implementation

- [`gamestate/events.ts`](../../apps/web/src/features/gamestate/events.ts) defines and dispatches browser events. [`AudioEventBridge`](../../apps/web/src/features/audio/components/AudioEventBridge.tsx) and [`minimapSoundPings`](../../apps/web/src/features/pixijs/utils/minimapSoundPings.ts) subscribe independently.
- [`messages.ts`](../../apps/web/src/features/hud/messages.ts) defines message kinds and formats shared text and entity links. [`LifecycleToasts`](../../apps/web/src/features/hud/components/LifecycleToasts.tsx) writes toast notices to the log; [`GameplayMessageBridge`](../../apps/web/src/features/hud/components/GameplayMessageBridge.tsx) records gameplay cues without creating toasts. Add new message wording to the shared formatter rather than building it in channel handlers.

**Current gap:** [`GameStage`](../../apps/web/src/features/pixijs/components/GameStage.tsx) has separate **Cycle Owned Entities** and **Jump to Latest Minimap Ping** behaviors. The latter selects the ping's entity only if it is still live and owned. **Focus Latest Event Entity** is the intended action described here; its behavior is independent of any input binding.

See [Announce changes, not persistent conditions](drafts/announce-changes.md) for when to notify, [Place spatial alerts on the minimap](drafts/spatial-alerts-on-minimap.md) for where to show a spatial cue, and [ADR 004](../adr/004-render-effects-from-authoritative-state.md) for the authority boundary.

## Review checks

**Apply to:** a single occurrence intended to produce cues in multiple channels, or any entity-linked feedback event when checking event focus. Record the intended channels and any batching or throttling before testing.

| Rule | Observable pass condition |
| --- | --- |
| Shared meaning | Trigger one occurrence in isolation. Every intended cue refers to that occurrence and, where applicable, the same affected entity or location. If it creates both a toast and a log entry, compare the title, body, and entity link targets; they match. |
| Independent delivery | Repeat with audio muted. Any intended log, toast, or minimap cue still appears under its usual rules. A log-only occurrence does not create a toast. |
| No duplicate log entry | Trigger one unbatched toast-worthy occurrence. The Terminal log gains exactly one matching entry, not another copy from a separate listener. |
| Authority | Withhold server confirmation for a submitted action. Local pending or validation feedback may appear, but cues that announce success do not appear until confirmation. |
| Event focus follows the event | Deliver events for selectable entities A and then B. Give A a ping and let B produce no ping or toast. Deliver an entity-less event afterward. Invoke **Focus Latest Event Entity** with gameplay focus: B is selected and brought into view, including with audio muted. |
| Event focus respects visibility and input | Make the stored target disappear or become unselectable before invoking **Focus Latest Event Entity**: selection and camera are unchanged. With an editable focused, input matching the action's binding behaves normally for that field and does not invoke the action. |
