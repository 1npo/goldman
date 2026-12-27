// The jobs the server runs by itself, as `[schedule]` sets them, and the dialog that
// changes when they run.

import { api } from "./tauri.js";
import { $, $$, html, raw } from "./dom.js";
import { form } from "./form.js";

/** Each job: its `[schedule]` key, its name, and the time its switch starts from when off. */
export const JOBS = [
  ["sync-every-hours", "Sync"],
  ["refresh", "Refresh at the banks, then sync", "06:45"],
  ["report-daily", "Daily report", "07:00"],
  ["report-weekly", "Weekly report", "07:05"],
  ["report-monthly", "Monthly report", "07:10"],
  ["report-quarterly", "Quarterly report", "07:15"],
  ["report-annual", "Annual report", "07:20"],
  ["backup", "Backup", "03:30"],
];

const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/** `report-weekly` as a day and a time: "sun 07:05", or a time alone, which is on Monday. */
function weekly(value) {
  const [time, day = "mon"] = value.split(/\s+/).reverse();
  return { time, day: day.slice(0, 3).toLowerCase() };
}

/** When a job runs, in words. `values` are the schedule's, by key. */
export function describeWhen(key, values) {
  const value = values[key];
  if (value === "off") return "Off";
  if (key === "sync-every-hours") {
    const minute = String(values["sync-minute"] ?? 0).padStart(2, "0");
    return Number(value) === 1 ? `Every hour, at :${minute}` : `Every ${value} hours, at :${minute}`;
  }
  if (key === "report-weekly") {
    const { day, time } = weekly(value);
    return `${DAYS.find((d) => d.toLowerCase().startsWith(day)) ?? day}, ${time}`;
  }
  return value;
}

/** Asks for the schedule, starting from `entries` (GET /schedule), and saves what changed. */
export function editSchedule(entries) {
  const values = Object.fromEntries(entries.map((e) => [e.key, e.value]));
  const known = JOBS.filter(([key]) => key in values);
  return form({
    title: "Change the schedule",
    description: "Times are the server's.",
    submit: "Save",
    fields: html`<div class="schedule-fields">${known.map(([key, name, usual]) => {
      if (key === "sync-every-hours") {
        return html`<span>${name}</span><span class="schedule-when">every
          <input class="input" type="number" name="sync-every-hours" min="1" max="24" required value="${values[key]}" aria-label="Sync every how many hours"> hours, at minute
          <input class="input" type="number" name="sync-minute" min="0" max="59" required value="${values["sync-minute"]}" aria-label="At which minute"></span>`;
      }
      const off = values[key] === "off";
      const { time, day } = weekly(off ? usual : values[key]);
      return html`<label for="on-${key}">${name}</label><span class="schedule-when">
        <input class="input" type="checkbox" role="switch" id="on-${key}" data-job="${key}" ${off ? "" : "checked"}>
        <span class="schedule-time" data-time="${key}" ${off ? raw("hidden") : ""}>
          ${key === "report-weekly" ? html`<select class="select" name="${key}-day" aria-label="${name}: day">${DAYS.map((d) => {
            const short = d.slice(0, 3).toLowerCase();
            return html`<option value="${short}" ${short === day ? "selected" : ""}>${d}</option>`;
          })}</select>` : ""}
          <input class="input" type="time" name="${key}" required value="${time}" aria-label="${name}: time"></span></span>`;
    })}</div>`,
    init: (dialog) => {
      for (const job of $$("[data-job]", dialog)) {
        job.addEventListener("change", () => { $(`[data-time="${job.dataset.job}"]`, dialog).hidden = !job.checked; });
      }
    },
    save: async (given) => {
      const on = (key) => $(`#on-${key}`)?.checked;
      const wanted = { "sync-every-hours": given["sync-every-hours"], "sync-minute": given["sync-minute"] };
      for (const [key, name] of known.slice(1)) {
        if (!on(key)) {
          wanted[key] = "off";
        } else if (!given[key]) {
          throw new Error(`Give a time for ${name}.`);
        } else {
          const { day } = weekly(values[key]);
          const picked = given[`${key}-day`];
          // A time alone is on Monday: not a change from "mon 07:05".
          wanted[key] = picked ? `${picked} ${given[key]}` : given[key];
          if (picked && values[key] !== "off" && picked === day && given[key] === weekly(values[key]).time) wanted[key] = values[key];
        }
      }
      let latest = null;
      for (const [key, value] of Object.entries(wanted)) {
        if (value !== undefined && value !== String(values[key])) latest = await api("PUT", "/schedule", { key, value });
        if (latest) values[key] = value; // saved: not again, should a later one be refused
      }
      return latest?.entries ?? entries;
    },
  });
}
