// Disconnect, and the warning that a token is left on a server. The server is checked
// when Disconnect is chosen. Reachable, two confirmations end the token there and here.
// Otherwise nothing changes unless the user chooses "Disconnect anyway" and confirms,
// which forgets the token here only. The policy is the Rust side's (ui/bridge.rs): this
// file asks.

import { api, invoke } from "./tauri.js";
import { html, toast } from "./dom.js";
import { alertBox } from "./alert.js";
import { commandBlock, onCopyClick } from "./copy.js";
import { form } from "./form.js";
import { reasonOf } from "./format.js";

/** What the user types to confirm. */
const WORD = "disconnect";

/** How long the check may take before a toast says it is going on (ms). */
const SLOW = 400;

const goldman = (version) => html`<strong>goldman${version ? ` v${version}` : ""}</strong>`;

const question = (version, url) => html`<p>Do you want to disconnect from the ${goldman(version)} server at
  <code>${url}</code>?</p>`;

const unable = (version, url, reason) => alertBox("error", html`<p>Unable to delete the token on the
  ${goldman(version)} server at <code>${url}</code>.</p><p class="alert-next">Reason: ${reason}</p>`, { title: "Error" });

const revoking = (commands) => html`<h3>To revoke the old token</h3>
  ${commands.list ? commandBlock(commands.list) : ""}${commandBlock(commands.revoke)}`;

const withCopy = (dialog) => dialog.addEventListener("click", onCopyClick);

let underWay = false;

/** The whole flow, from the button or the palette. */
export async function disconnect(app) {
  if (underWay || !app.state.server) return;
  underWay = true;
  try {
    await ask(app);
  } finally {
    underWay = false;
  }
}

/** Whether the server answers: its version if so, else why not. A token it refuses is as good as deleted. */
async function check() {
  let slow = null;
  const timer = setTimeout(() => { slow = toast("loading", "Checking the server…"); }, SLOW);
  try {
    return { version: (await api("GET", "/about")).app_version };
  } catch (e) {
    return e.status === 401 ? {} : { refused: e };
  } finally {
    clearTimeout(timer);
    slow?.close?.();
  }
}

async function ask(app) {
  let { version, refused } = await check();
  // Read after the check, which records what the server says about this device.
  const { server } = await invoke("state");
  if (!server) return app.disconnected();
  const { url, commands } = server;
  version ??= server.version;

  if (!refused) {
    const go = await form({
      title: "Disconnect",
      fields: html`${alertBox("warning", "This device will be unpaired. Its access token will be deleted here and on the server.",
        { title: "Destructive action" })}${question(version, url)}`,
      submit: "Continue",
      danger: true,
      errorFirst: true,
      save: () => true,
    });
    if (!go) return;
    const answer = await form({
      title: "Confirm destructive action",
      fields: html`<p>Are you sure? You will need to re-pair this device before using this server again.</p>`,
      submit: "Disconnect",
      confirmWord: WORD,
      danger: true,
      errorFirst: true,
      holdOpen: true,
      save: async () => {
        try {
          await invoke("disconnect", { localOnly: false });
        } catch (e) {
          // The server didn't delete the token: nothing has changed.
          if (e.kind === "api" || e.kind === "unreachable") return { refused: e };
          throw e;
        }
        app.disconnected();
        return {};
      },
    });
    if (!answer?.refused) return;
    refused = answer.refused;
  }

  const anyway = await form({
    title: "Disconnect",
    fields: html`${unable(version, url, reasonOf(refused, url))}
      ${alertBox("warning", "This device will remain paired on the server, but will appear disconnected in this client.",
        { title: "Destructive action" })}
      ${question(version, url)}`,
    submit: "Disconnect anyway…",
    cancel: "Close",
    preferCancel: true,
    danger: true,
    errorFirst: true,
    save: () => true,
  });
  if (!anyway) return;
  await form({
    title: "Confirm destructive action",
    fields: html`<p>Are you sure?</p>
      <p>Before you can use this server again, you will need to delete the old device token on the server and create a new one.</p>
      <div class="command-steps">${revoking(commands)}<h3>To issue a new token</h3>${commandBlock(commands.add)}</div>`,
    submit: "Disconnect",
    confirmWord: WORD,
    danger: true,
    errorFirst: true,
    holdOpen: true,
    init: withCopy,
    save: async () => {
      await invoke("disconnect", { localOnly: true });
      app.disconnected();
      return true;
    },
  });
}

/**
 * After connecting elsewhere: the token this machine had is still on its old server
 * (`left` is the bridge's `old_token`).
 */
export function leftoverDialog(left) {
  const { url, version, reason, commands } = left;
  return form({
    title: "Change servers",
    fields: html`${unable(version, url, reason)}
      ${alertBox("warning", html`This device will remain paired on <code>${url}</code> until you revoke its token.`,
        { title: "Warning" })}
      <div class="command-steps">${revoking(commands)}</div>`,
    submit: "Close",
    cancel: false,
    errorFirst: true,
    init: withCopy,
    save: () => true,
  });
}
