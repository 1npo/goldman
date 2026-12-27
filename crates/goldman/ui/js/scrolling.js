// What scrolling the page shows: a card's title stays under the page's title while any of
// the card is still below it (CSS: `position: sticky`), and whatever is at the top casts a
// shadow on what passes beneath it. This marks which that is: the stuck card title
// (`data-stuck`), or the page's title bar when there is none (`data-scrolled` on #main).

import { $, $$ } from "./dom.js";

/** The titles that stick: a card's header, or the heading of a card of tables. */
const TITLES = ".page .card > header, .page .card.sums > h3";

/** Pages with a sticky bar of their own, which draw their own shadow. */
const OWN_BAR = ".sticky-bar";

function mark() {
  const view = $("#view");
  const top = view.getBoundingClientRect().top;
  const scrolled = view.scrollTop > 1;
  let stuck = false;
  // Read first, then write, so that the page is laid out once.
  const titles = $$(TITLES, view).map((title) => {
    const card = title.parentElement.getBoundingClientRect();
    return [title, scrolled && card.top < top - 1 && card.bottom > top + 1];
  });
  for (const [title, on] of titles) {
    if (on) stuck = true;
    if (title.hasAttribute("data-stuck") !== on) title.toggleAttribute("data-stuck", on);
  }
  $("#main").toggleAttribute("data-scrolled", scrolled && !stuck && !$(OWN_BAR, view));
}

/** Follows the page's scrolling, and pages that change under it. */
export function followScrolling() {
  let queued = false;
  const queue = () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      mark();
    });
  };
  $("#view").addEventListener("scroll", queue, { passive: true });
  new MutationObserver(queue).observe($("#view"), { childList: true });
}
