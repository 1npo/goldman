import { render } from "../../ui/js/dom.js";

/** The text of the markup html`` returns, as `render` would put it in the page. */
export function markupOf(markup) {
  const element = { innerHTML: "", querySelectorAll: () => [] };
  render(element, markup);
  return element.innerHTML;
}
