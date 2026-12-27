// What scrolling the page shows: a card's title stays under the page's title while any of
// the card is still below it (CSS: `position: sticky`), on System under the section's title,
// which stays too. Whatever is lowest of these casts a shadow on what passes beneath it.
// This marks which that is: the stuck card title or section title (`data-stuck`), or the
// page's title bar when there is none (`data-scrolled` on #main).

import { $, $$ } from "./dom.js";

/** The titles that stick: a card's header, or the heading of a card of tables. */
const TITLES = ".page .card > header, .page .card.sums > h3";

/** The titles of a page's sections that stick. */
const SECTIONS = ".about-section > h2";

/** Pages with a sticky bar of their own, which draw their own shadow. */
const OWN_BAR = ".sticky-bar";

function mark() {
  const view = $("#view");
  const top = view.getBoundingClientRect().top;
  const scrolled = view.scrollTop > 1;
  const under = (title, from) => {
    const box = title.parentElement.getBoundingClientRect();
    return scrolled && box.top < from - 1 && box.bottom > from + 1;
  };
  // Read first, then write, so that the page is laid out once.
  const sections = $$(SECTIONS, view);
  const cardsFrom = top + (sections[0]?.offsetHeight ?? 0);
  const cards = $$(TITLES, view).map((title) => [title, under(title, cardsFrom)]);
  const card = cards.some(([, on]) => on);
  const headings = sections.map((title) => [title, !card && under(title, top)]);
  let stuck = false;
  for (const [title, on] of [...cards, ...headings]) {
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
