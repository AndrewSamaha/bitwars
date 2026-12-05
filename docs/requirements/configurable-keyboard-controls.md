# Configurable keyboard controls

Status: draft for discussion. Updated: 2026-12-05.

## Goal

Let players choose which keys activate existing actions in the web game. For
example, binding Move to `G` makes `G` enter the same targeting mode as clicking
Move. It does not issue a move until the player chooses a target. The action,
its eligibility, and its effect do not change when its key changes.

## First release

List these actions in Controls even when the current selection cannot use them:

| Group | Actions and shipped defaults |
| --- | --- |
| Camera | Pan up `W` / `Up`, left `A` / `Left`, down `S` / `Down`, right `D` / `Right`; center on selection `Z`; jump to latest minimap alert `X` |
| Selection and interface | Cycle owned selection `Space`; open and focus terminal `I` |
| Entity actions | Move `M`, Convoy `V`, Escort `E`, Sentry `P`, Assign `A`, Collect `C`, Resupply `H`, Deliver `L`, Transport `O`, Build `B`, Upgrade `U`, Research `T`, Repair `R`, Jettison Cargo `J`, Self-Destruct (open confirmation) `S`, Measure distance `D` |

Each pan direction has two independently editable slots; other actions have
one. Any slot can be cleared. `Escape` is fixed: the surface that owns focus
handles it. Build, Upgrade and Collect option slots, Collect's nearest option,
resource picker keys, and the self-destruct confirmation sequence keep their
existing context-specific keys. `Shift` plus a Build option still appends that
build. No changes to pointer gestures, picker contents, terminal commands, or
confirmation requirements.

Out of scope: macros, sequential bindings, new modifier bindings, controller
bindings, import/export, account sync, and per-unit profiles.

## Player flow

1. Open **Controls** from a visible, keyboard-accessible button on the play
   screen. No shortcut or selection is required. The dialog lists actions and
   assigned keys by group and explains fixed keys and context priority.
2. Choose **Change** for a slot and press a key. Only that slot captures the
   press; gameplay shortcuts are off throughout the dialog. Unsupported keys
   leave the draft unchanged and explain why. `Escape` exits capture without
   changing the slot; at dialog level it acts like Cancel. Tab navigation works
   normally. **Clear** unbinds a slot; **Reset to defaults** stages a full reset.
3. Show conflicts by naming both actions. Duplicate keys within Entity actions
   or within Camera + Selection and interface block Apply, including duplicate
   aliases on the same action. Reuse across those groups, or with a fixed picker
   shortcut, is allowed with a warning that explains which action wins and when.
   The shipped `A`/`S`/`D` overlaps are valid. Never silently reassign a key.
4. **Apply** makes the whole draft live, refreshes hints, and closes the dialog
   on a successful save. **Cancel** discards unapplied edits. Restore focus to
   the opening control on close. Store settings on this browser and origin,
   across reloads, logins, and game runs; no live cross-tab sync is required.
   If saving fails, apply for this page session and keep the dialog open with
   an "Active for this session only; not saved" notice and a Close action.

HUD badges, help, and tooltips use the effective profile. Omit the shortcut
badge when an action is unbound or its key would resolve to something else in
this selection or picker context; leave the action label and pointer control
intact. Controls still shows the assigned key and explains contextual overlap.
Apply does not restart or pause the game.

## Key resolution

Capture and match logical key names (`KeyboardEvent.key`): ASCII letters
case-insensitively, digits `0`-`9`, arrow keys, and Space. Defaults follow the
character, not the physical QWERTY position. This deliberately changes the
existing physical-letter camera bindings on non-QWERTY layouts; arrows still
work by default. Do not claim Ctrl, Meta, Alt, AltGraph, composing, or dead-key
events. Shift combinations are not assignable; only the existing Shift+Build
option gesture has gameplay meaning. Tab, Enter, and Escape are not bindable.
A shortcut the browser or OS never delivers cannot be captured.

One play-surface router takes the first applicable claim:

| Priority | Owner |
| --- | --- |
| 1 | Focused editable (including Terminal and contenteditable), open modal/capture, or focused control using its own native navigation or activation keys. Already-handled events and keys outside the play surface are not gameplay input. |
| 2 | Active self-destruct confirmation, then fixed Escape cancellation of the current gameplay mode. Confirmation input cannot fall through. Opening Controls cancels confirmation. |
| 3 | An available Build or Upgrade shortcut switching into its picker from a different mode. This preserves the existing ability to switch pickers. |
| 4 | A fixed shortcut for an option in the active picker. An unaffordable option still claims its key but keeps the existing affordability rules, including the Build append gesture. A slot without an option does not claim a key. |
| 5 | A currently available entity action, respecting the existing open-picker restrictions on Jettison Cargo and Self-Destruct. |
| 6 | An available camera, selection, or terminal action. |

For example, `A` pans left when Assign is unavailable, opens Assign when it is
available, and selects all resources in the Deliver picker. Left Arrow still
pans in those cases unless it is unbound or claimed by a higher priority.
An unavailable top-level action does not claim the key. Once claimed, the press
never falls through, even if the action is refused later. Prevent browser
behavior only for claimed keys where needed. Empty Deliver/Transport picker
slots (and `A` when there is no Select All control) no longer swallow shortcuts.

Tap actions fire once per press, not on OS repeat. Resolve a held pan on
keydown and track release by physical key identity so a layout or focus change
cannot strand it. Holding both aliases for one direction is equivalent to
holding one; releasing one leaves the other active. Keep normalized diagonal
speed. Stop a hold on keyup, loss of gameplay focus (including window blur or
page hide), opening a dialog, loss of game readiness, unmount, or profile Apply.
Also stop it if a gameplay context change gives the held key to another owner.
A context change or repeat never starts or resumes a hold; the player must
release and press again.

## Client design and authority

- Replace the competing keyboard handlers in `GameStage` and
  `EntityDetailPanel` with a play-shell router. A registry owns stable action
  IDs, labels, shipped defaults, and tap/hold behavior. Existing action owners
  provide current eligibility and behavior; keyboard and pointer share action
  handlers and follow the same selection and targeting rules.
- Save a versioned local profile of overrides by ID and slot. Missing overrides
  inherit shipped defaults; explicit empty slots stay empty. Ignore unknown
  action IDs. If storage is unreadable, the version unsupported, or known
  overrides invalid or conflicting, use shipped defaults and show a notice in
  Controls. Do not overwrite the stored profile until explicit Apply.
- Use existing intent submission and lifecycle feedback. Local selection, mode,
  camera, and binding changes can update immediately. Pending, accepted,
  rejected, stale, and visibility-limited orders follow existing paths. A remap
  cannot bypass ownership, target/visibility, resource, or confirmation checks,
  change an intent payload, or expose unseen state. The server remains
  authoritative for outcomes.
- Rebuild lookup tables on profile changes. Resolution checks a fixed number
  of priority groups using existing eligibility state, with no world scan.
  Existing action costs remain unchanged (for example, cycling owned selection
  can scan client entities once per press). The render loop reads four held
  directions in constant time without new per-frame allocations. No server tick
  work, wire changes, or added simulation I/O.

## Acceptance checks

| Scenario | Pass condition |
| --- | --- |
| Defaults | On QWERTY, test the inventory in its applicable contexts, including `A`/`S`/`D`, Build-to-Upgrade, Shift+Build option, and Escape. Existing picker and targeting flows work. |
| Rebind and recover | Set Move to `G`. After Apply, `G` and clicking Move enter the same mode, `M` no longer invokes Move, and picking a valid target submits the same intent. Reload preserves overrides and explicit clears. Cancel discards drafts; reset + Apply restores defaults. |
| Conflicts and hints | A same-group duplicate blocks Apply. A shared key warns and routes once to its documented winner. HUD hints match routing as selection and picker change. |
| Focus and modifiers | Type in Terminal and a contenteditable, navigate Controls by keyboard, and activate a focused button with Space. No gameplay action or pan leaks through. Escape in Terminal does not cancel a gameplay mode. IME and browser-modifier keys are not claimed. |
| Holds and repeats | Holding a tap invokes it once. Exercise aliases, diagonals, blur, field focus, disconnection, remapping, and a context change that shadows a held key. Pan stops and does not resume until a fresh press. Verify a logical letter on a non-QWERTY layout. |
| Stale state and confirmation | A rebound self-destruct key only opens confirmation; opening Controls cancels it. Losing selection identity or eligibility does not send an order. An order rejected by the server retains existing feedback. |
| Storage errors | Corrupt and unsupported profiles fall back visibly. A failed write leaves the applied mapping usable for the session without claiming it will survive a reload. |

## Decisions to confirm

1. Are fixed picker shortcuts enough for v1, or should players also rebind
   picker slots? Prefer slots over per-blueprint bindings if this expands.
2. Should letter bindings follow the typed character (recommended here) or the
   physical key position, as the current camera letters do?
3. Are browser-local settings and single-key bindings enough, or are account
   sync or modifier combinations needed in v1?
