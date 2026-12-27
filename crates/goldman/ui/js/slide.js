// The sidebar's slide. The page is laid out once, in the place where it ends up, and is then
// moved there from where it was with a transform, which the compositor does by itself: how
// much is on the page makes no difference to it. A width or a margin that changes at every
// frame would lay the page out at every frame.

const reduced = matchMedia("(prefers-reduced-motion: reduce)");

let running = [];

const leftOf = (element) => element.getBoundingClientRect().left;

/**
 * Runs `change`, which gives the sidebar its other width, and moves `main`, and in it the
 * page (which may be centered, and then moves less), from where they were. `ms` and `easing`
 * are the sidebar's own.
 */
export function slide(main, change, ms, easing) {
  const page = main.querySelector("#view > .page");
  const from = [leftOf(main), page && leftOf(page)]; // mid-slide too: from where it is now
  for (const animation of running) animation.cancel();
  running = [];
  change();
  if (reduced.matches) return;
  const by = from[0] - leftOf(main);
  const pageBy = page ? from[1] - leftOf(page) - by : 0;
  const move = (element, distance) => {
    if (Math.abs(distance) < 0.5) return;
    running.push(element.animate([{ transform: `translateX(${distance}px)` }, { transform: "none" }], { duration: ms, easing }));
  };
  move(main, by);
  if (page) move(page, pageBy);
}
