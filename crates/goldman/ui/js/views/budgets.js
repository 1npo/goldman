// Budgets: a placeholder until phase 7b builds the view.

import { html, raw, render } from "../dom.js";
import { icon } from "../icons.js";

export default {
  id: "budgets",
  title: "Budgets",
  icon: "wallet",
  needsServer: true,

  mount(root) {
    render(root, html`<div class="empty-state">
      ${raw(icon("wallet"))}
      <h2>Budgets</h2>
      <p>This view is being built (phase 7b). The rest of the app works: the command palette (<kbd class="kbd">Ctrl+K</kbd>), settings, and About.</p>
    </div>`);
  },
};
