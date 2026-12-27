// The crossfade between pages, with the View Transitions API: only #main takes part (it has
// the `view-transition-name`, in app.css), so the sidebar stays still and stays live.

const reduced = matchMedia("(prefers-reduced-motion: reduce)");

/** The last transition, which a new one cuts short. */
let running = null;

/**
 * Runs `change`, which swaps the page and may resolve when the new one is ready to be seen,
 * and fades from the old page to the new. Nothing is painted until `change` resolves, so it
 * must not take long. Resolves when the change has been made, not when the fade ends.
 */
export async function crossfade(change) {
  if (!document.startViewTransition || reduced.matches || document.visibilityState !== "visible") {
    await change();
    return;
  }
  running?.skipTransition();
  const transition = document.startViewTransition(change);
  running = transition;
  transition.ready.catch(() => {}); // skipped: the change is still made
  transition.finished.catch(() => {}).then(() => {
    if (running === transition) running = null;
  });
  await transition.updateCallbackDone;
}
