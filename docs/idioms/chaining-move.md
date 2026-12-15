# Chaining Move, Sentry, and Convoy destinations

Status: Agreed interaction contract. Move is in merged main; the Sentry/Convoy
[follow-up candidate](../destination-chaining-delivery.md) awaits independent review
and exact-SHA validation. Native/browser/live/cross-surface user testing is deferred.
That specification supersedes the former Sentry/Convoy exceptions. Resupply and
Build are excluded, even though they have their own queueing controls.

Select eligible entities and activate Move, Sentry, or Convoy using its Entity
Details button or assigned shortcut. A plain world click submits one destination
and deselects that mode. To chain destinations, hold Shift and click locations
in the order you want the selected entities to visit them. Each completed click submits its
location immediately; it does not wait for Shift release or server confirmation.
The server still decides whether a submitted destination is accepted.

## What counts as a click

A click includes both mouse-down and its matching mouse-up, without becoming a
pan or selection box. Mouse-down alone never submits a destination.

- The destination mode must be selected before mouse-down and remain active for
  the same ordered entity selection through mouse-up. Dismissing, switching, or
  rearming a mode cannot revive an unfinished click from the old activation.
- For a Shift click, Shift must stay held through mouse-up. Releasing Shift
  before mouse-up discards that click, even if Shift is pressed again before
  mouse-up. This applies to the first destination as well as later ones.
- Escape cancels the unfinished destination click whether Shift is held or not.
  The release sends no order and does not fall through into selection.
- A press that began with no action remains an ordinary selection/pan/box
  gesture. Activating a destination mode before mouse-up does not make it a
  destination: a plain blank click clears selection, an entity click selects that entity,
  and a short blank Shift click changes nothing. The mode arms the next click.

The targeting lifecycle applies equally to all three modes. Plain destinations
remain one-shot and do not require Shift. Move/Sentry retain their route policies;
Convoy needs the server-owned append support specified in the follow-up rather
than successive one-shot replacements. Resupply and Build behavior is unchanged.

## Ending a destination chain

Releasing Shift after chaining deselects **the destination mode**, not the
entities. It neither cancels nor resubmits destinations already handed to the
intent queue. A
cancelled or discarded destination click leaves entity selection intact.
The next world click follows ordinary selection unless a destination mode is
activated again.

| State when Shift is released | Result |
| --- | --- |
| Mode armed, no completed chain and no unfinished Shift click | Mode stays armed; nothing is submitted. |
| First Shift destination click unfinished | Discard that click and deselect the mode. |
| Chain established, no click in flight | Deselect the mode; keep all submitted destinations. |
| Chain established, next click unfinished | Discard only that click and deselect the mode. |

A pointer event explicitly reporting Shift up recovers a missed keyup. Blur alone
is not proof of release: returning with Shift still held may continue the chain.
A guarded keyboard event (text input focused, game not ready, disconnected, or
claimed upstream) does not dismiss the HUD action or retire its activation.
Release evidence still invalidates an unfinished Shift click; the next eligible
world input reconciles a missed chain exit. Hover-only renders do not change
these outcomes. A stale click never dismisses a newer activation.

## Review checks

| Gesture | Expected behavior |
| --- | --- |
| Activate each mode and plain-click a valid world location. | One destination; that mode deselected. |
| Hold Shift and click two distinct world locations. | One destination per completed click, in order; the mode stays selected. |
| Release Shift after the two clicks, then click a third location. | Keyup deselects only the mode; the third click sends no destination. |
| Release Shift between mouse-down and mouse-up on the first or a later destination. | No destination from that click; mode deselected; entity selection and previous destinations unchanged. |
| Press Escape during a Move, Sentry, or Convoy click, Shift held or not. | No destination and no selection fall-through. |
| Start a click with no action, then arm a destination mode before release. | No destination; the original selection gesture completes. |
| Lose keyup, then return with a plain world click or a pan over an entity. | The mode closes without replacing the route; no hit leaks into a subsequent blank click. |
| Shift-box empty space without changing the ordered selection, then release Shift. | The existing chain still closes; an equal new selection array does not reset it. |

Run these review checks for Move, Sentry, and Convoy. Passing Move alone does not
establish parity. Convoy's formation must traverse its accepted route, while
Sentry continues patrolling after targeting exits. Keep Resupply/Build as
negative-scope regressions, not new instances of this targeting lifecycle.
