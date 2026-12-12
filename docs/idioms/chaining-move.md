# Chaining Move destinations

Select an entity with the Move ability and activate Move using its Entity
Details button or assigned shortcut. A plain world click submits one destination
and deselects Move. To chain destinations, hold Shift and click locations in the
order you want the entity to visit them. Each completed click submits its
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
  gesture. Activating Move before mouse-up does not make it a destination:
  a plain blank click clears selection, an entity click selects that entity,
  and a short blank Shift click changes nothing. Move arms the next click.

These click-eligibility rules also apply to Sentry and Convoy. Their existing
submission policies remain unchanged; releasing Shift does not dismiss Sentry
or Convoy. Plain Move remains a one-shot destination and does not require Shift.

## Ending a Move chain

Releasing Shift after chaining deselects **Move**, not the entities. It neither
cancels nor resubmits destinations already handed to the intent queue. A
cancelled or discarded destination click leaves entity selection intact.
The next world click follows ordinary selection unless Move is activated again.

| State when Shift is released | Result |
| --- | --- |
| Move armed, no completed chain and no unfinished Shift click | Move stays armed; nothing is submitted. |
| First Shift destination click unfinished | Discard that click and deselect Move. |
| Chain established, no click in flight | Deselect Move; keep all submitted destinations. |
| Chain established, next click unfinished | Discard only that click and deselect Move. |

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
| Activate Move and plain-click a valid world location. | One destination; Move deselected. |
| Hold Shift and click two distinct world locations. | One destination per completed click, in order; Move stays selected. |
| Release Shift after the two clicks, then click a third location. | Keyup deselects only Move; the third click sends no destination. |
| Release Shift between mouse-down and mouse-up on the first or a later destination. | No destination from that click; Move deselected; entity selection and previous destinations unchanged. |
| Press Escape during a Move, Sentry, or Convoy click, Shift held or not. | No destination and no selection fall-through. |
| Start a click with no action, then arm Move before release. | No destination; the original selection gesture completes. |
| Lose keyup, then return with a plain world click or a pan over an entity. | Move closes without replacing the route; no hit leaks into a subsequent blank click. |
| Shift-box empty space without changing the ordered selection, then release Shift. | The existing chain still closes; an equal new selection array does not reset it. |
