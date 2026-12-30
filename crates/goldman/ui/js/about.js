// About: what this app is, which build it is and what it runs on, who wrote it, and its
// changelog and license to read. A dialog in the command palette's frame (index.html); the
// facts and both texts come from the bridge.

import { invoke } from "./tauri.js";
import { $, $$, escape, html, messageOf, raw, render, toast } from "./dom.js";
import { fullDate } from "./format.js";
import { icon } from "./icons.js";

const ENGINES = { linux: "WebKitGTK", windows: "WebView2", macos: "WKWebView" };

/** The web engine by name and version, as far as each is known: "WebKitGTK 2.54.5". */
export function engineName(os, version) {
  return [ENGINES[os], version].filter(Boolean).join(" ") || "Unknown";
}

/**
 * The releases of a changelog in the Keep a Changelog format, newest first as written:
 * `{version, date, sections: [{name, items}]}`. Only dated ones: what is Unreleased isn't
 * in any release. A line that is no heading or bullet is kept, as more of the item before
 * it when indented and as an item of its own otherwise.
 */
export function releases(changelog) {
  const found = [];
  let release = null;
  let section = null;
  for (const line of changelog.split(/\r?\n/)) {
    if (line.startsWith("## ")) {
      const heading = /^## \[([^\]]+)\] - (\d{4}-\d\d-\d\d)/.exec(line);
      release = heading ? { version: heading[1], date: heading[2], sections: [] } : null;
      section = null;
      if (release) found.push(release);
      continue;
    }
    // The links under the last release are the headings', not its notes.
    if (!release || !line.trim() || /^\[[^\]]+\]:/.test(line)) continue;
    if (line.startsWith("### ")) {
      section = { name: line.slice(4).trim(), items: [] };
      release.sections.push(section);
      continue;
    }
    if (!section) {
      section = { name: "", items: [] };
      release.sections.push(section);
    }
    const bullet = /^\s*[-*] (.*)/.exec(line);
    if (bullet) section.items.push(bullet[1]);
    else if (/^\s/.test(line) && section.items.length) section.items[section.items.length - 1] += ` ${line.trim()}`;
    else section.items.push(line.trim());
  }
  return found;
}

/** The inline Markdown a changelog uses: code, bold, and links, shown as their text. */
export function inlineMarkdown(text) {
  return raw(escape(text)
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>"));
}

/** A license's paragraphs, unwrapped, without the title that names it on its button. */
function paragraphs(text, title) {
  return text.trim().split(/\r?\n\s*\r?\n/)
    .map((block) => block.split(/\s+/).join(" "))
    .filter((block) => block !== title);
}

async function ask(command) {
  try {
    return await invoke(command);
  } catch (e) {
    toast("error", "About is missing some details", messageOf(e));
    return null;
  }
}

/** One panel at a time, and a second press closes it. */
function wirePanels(dialog) {
  const openers = $$(".about-actions > button", dialog);
  for (const button of openers) {
    button.addEventListener("click", () => {
      const opening = button.getAttribute("aria-expanded") !== "true";
      for (const other of openers) {
        const open = opening && other === button;
        other.setAttribute("aria-expanded", String(open));
        $(`#${other.getAttribute("aria-controls")}`, dialog).hidden = !open;
      }
    });
  }
}

/** The list of releases: the selected one's notes are shown beside it. */
function wireReleases(dialog, history) {
  const tabs = $$('[role="tab"]', dialog);
  const notes = $("#about-notes", dialog);
  const select = (index) => {
    tabs.forEach((tab, i) => {
      tab.setAttribute("aria-selected", String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
    });
    notes.setAttribute("aria-labelledby", tabs[index].id);
    render(notes, html`${history[index].sections.map(({ name, items }) => html`
      ${name ? html`<h3>${name}</h3>` : ""}<ul>${items.map((item) => html`<li>${inlineMarkdown(item)}</li>`)}</ul>`)}`);
    notes.scrollTop = 0;
  };
  tabs.forEach((tab, i) => tab.addEventListener("click", () => select(i)));
  $(".about-versions", dialog).addEventListener("keydown", (event) => {
    const at = tabs.indexOf(event.target);
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: tabs.length - 1 }[event.key];
    if (at < 0 || to === undefined) return;
    event.preventDefault();
    const next = Math.min(Math.max(to, 0), tabs.length - 1);
    select(next);
    tabs[next].focus();
  });
  if (tabs.length) select(0);
}

/** Opens the dialog; `state` is the bridge's. */
export async function showAbout(state) {
  const dialog = $("#about");
  if (dialog.open) return;
  const [details, documents] = await Promise.all([ask("details"), ask("documents")]);
  // Another dialog may have opened meanwhile, and About doesn't cover it.
  if ($("dialog[open]")) return;

  const { author, repository } = state;
  const license = `${state.license} License`;
  const history = releases(documents?.changelog ?? "");
  const facts = [
    ["App version", state.app_version],
    ["API version", `v${state.api_version}`],
    ["Build", html`<span class="mono">${state.build}</span>`],
    ["Web engine", engineName(details?.os, details?.webview)],
    ["Platform", details ? `${details.os} ${details.arch}` : "Unknown"],
    ["Locale", new Intl.DateTimeFormat().resolvedOptions().locale],
  ];
  const opener = (panel, glyph, name) => html`<button type="button" class="btn" data-variant="outline"
    aria-expanded="false" aria-controls="${panel}" ${documents ? "" : raw("disabled")}>${raw(icon(glyph))}${name}</button>`;

  render($("#about-body"), html`
    <div class="about-plate">
      <div class="about-seal">
        <span class="logo" aria-hidden="true"></span>
        <h2 id="about-title">goldman</h2>
        <p>${author}</p>
        <button type="button" class="btn" data-variant="link" id="about-repository">
          ${repository.replace(/^https:\/\//, "")}${raw(icon("external-link"))}</button>
      </div>
      <div class="about-main">
        <table class="about-spec selectable"><tbody>
          ${facts.map(([label, value]) => html`<tr><th scope="row">${label}</th><td>${value}</td></tr>`)}
        </tbody></table>
        <div class="about-actions">
          ${opener("about-changelog", "list-checks", "Changelog")}
          ${opener("about-license", "scale", license)}
        </div>
      </div>
    </div>
    <div class="about-panel" id="about-changelog" hidden>
      <div class="about-versions" role="tablist" aria-orientation="vertical" aria-label="Releases">
        ${history.map(({ version, date }, i) => html`<button type="button" role="tab" id="about-release-${i}"
          aria-controls="about-notes"><b>${version}</b><time datetime="${date}">${fullDate(date)}</time></button>`)}
      </div>
      <div class="about-notes selectable" id="about-notes" role="tabpanel" tabindex="0"></div>
    </div>
    <div class="about-panel about-license selectable" id="about-license" tabindex="0" hidden>
      ${paragraphs(documents?.license ?? "", license).map((text) => html`<p>${text}</p>`)}
    </div>`);

  $("#about-repository", dialog).addEventListener("click", async () => {
    try {
      await invoke("open_repository");
    } catch (e) {
      toast("error", "The page did not open", messageOf(e));
    }
  });

  wirePanels(dialog);
  wireReleases(dialog, history);

  // A click on the backdrop closes it. A drag that selects text and ends out there is
  // not one, though its click lands on the dialog too.
  let pressed = null;
  dialog.onpointerdown = (event) => {
    pressed = event.target;
  };
  dialog.onclick = (event) => {
    if (event.target === dialog && pressed === dialog) dialog.close();
  };
  dialog.showModal();
}
