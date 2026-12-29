// About: what this app is, which build, who wrote it, and under what license. A dialog
// in the command palette's frame (index.html); the facts come from the bridge's state.

import { invoke } from "./tauri.js";
import { $, html, render, messageOf, toast } from "./dom.js";

/** Opens the dialog; `state` is the bridge's. */
export function showAbout({ app_version, build, author, repository, license }) {
  const dialog = $("#about");
  if (dialog.open) return;
  render($("#about-body"), html`
    <span class="logo" aria-hidden="true"></span>
    <h2 id="about-title">goldman</h2>
    <p>Version ${app_version}</p>
    <p class="muted small">Build <span class="mono">${build}</span></p>
    <p>By ${author}</p>
    <button type="button" class="btn" data-variant="link" id="about-repository">${repository.replace(/^https:\/\//, "")}</button>
    <p class="muted small">${license} License</p>`);
  $("#about-repository", dialog).addEventListener("click", async () => {
    try {
      await invoke("open_repository");
    } catch (e) {
      toast("error", "The page did not open", messageOf(e));
    }
  });
  // A click on the backdrop closes it.
  dialog.onclick = (event) => {
    if (event.target === dialog) dialog.close();
  };
  dialog.showModal();
}
