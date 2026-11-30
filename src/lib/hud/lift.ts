// A popover a component opens in its own place in the DOM (the project picker's list, an (i)'s note) is
// lifted into the top layer while it shows: no ancestor's overflow clips it and no root's mask (the
// kit's holes under a pane) cuts it, and the root it stands in is masked under it as under any pane.
// It stays where it is in the DOM, so the component's own "inside or outside" checks are unchanged.
// An engine without popovers (before WebKit 17) keeps it where it is, with its own ground.

export const canLift = typeof HTMLElement !== "undefined" && "showPopover" in HTMLElement.prototype;

/** The `popover` attribute for the element: manual, so the component still decides when it closes. */
export const liftAttr = canLift ? "manual" : undefined;

/** Into the top layer, once it is in the DOM. */
export function lift(el: HTMLElement | null | undefined): void {
  if (!canLift || !el || !el.isConnected || el.matches(":popover-open")) return;
  try {
    el.showPopover();
  } catch {
    /* not a popover after all */
  }
}
