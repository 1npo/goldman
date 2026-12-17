// Transactions: a placeholder until phase 7b builds the view.

import { html, raw, render } from "../dom.js";
import { icon } from "../icons.js";

export default {
  id: "transactions",
  title: "Transactions",
  icon: "receipt-text",
  needsServer: true,

  mount(root) {
    render(root, html`<div class="empty-state">
      ${raw(icon("receipt-text"))}
      <h2>Transactions</h2>
      <p>This view is being built (phase 7b). The rest of the app works: the command palette (<kbd class="kbd">Ctrl+K</kbd>), settings, and About.</p>
    </div>`);
  },
};
