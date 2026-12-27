// From one page to the next: the old page fades out, and then the new one fades in. The two
// are never on screen together, so their texts can't overlap. Only the opacity of the page
// itself (#view) is animated: the title, the banners, and the sidebar stay still, and the
// background never changes. (The View Transitions API fades pictures of the two pages over
// each other, and WebKitGTK flashes as it swaps the pictures for the page.)

const OUT_MS = 70;
const IN_MS = 120;

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const still = () => reduced.matches || document.visibilityState !== "visible";

/** The animation that keeps the old page out of sight until the new one is ready. */
let hiding = null;

/** Fades `view` out. It stays out of sight until fadeIn(). */
export async function fadeOut(view) {
  if (still() || !view.firstElementChild) return;
  if (!hiding) {
    const opacity = [getComputedStyle(view).opacity, 0]; // it may still be fading in
    for (const a of view.getAnimations()) a.cancel();
    hiding = view.animate({ opacity }, { duration: OUT_MS, easing: "ease-in", fill: "forwards" });
  }
  // The timer, too, as an animation in a window that gets covered may never finish.
  await Promise.race([hiding.finished.catch(() => {}), new Promise((done) => setTimeout(done, 2 * OUT_MS))]);
}

/** Fades in what is in `view` now. */
export function fadeIn(view) {
  if (!still()) view.animate({ opacity: [0, 1] }, { duration: IN_MS, easing: "ease-out" });
  hiding?.cancel();
  hiding = null;
}
