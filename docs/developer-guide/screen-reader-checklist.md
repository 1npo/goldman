# Screen reader checklist

Part of the [goldman developer guide](../DEVELOPER_GUIDE.md).

A few minutes with [Orca](https://orca.gnome.org/) on Linux, for what automated checks can't hear. Run it before claiming that a release conforms to WCAG 2.2 AA, and after changing tables, charts, messages, or forms.

Run one command:

```sh
scripts/screen-reader-check.sh
```

It opens the app with Orca on, using made-up data and a throwaway server. Close the window when you're done; that stops everything.

| Do | You should hear |
|---|---|
| `2`, `/`, type `zzzz` | that nothing matches |
| Clear the field, `Escape`, `Ctrl+Shift+R` | "Syncing", then that the sync failed |
| Check two rows with `Space`, `e`, pick a category, `Enter` | the confirmation; `Tab` reaches **Undo** |
| `3`, `Tab` to **Table** and press it; press **Chart**, `Tab` on to the chart | that Table is chosen, then the chart's name |
| `1`, `a`, `Enter` with no amount, `Escape` | which field needs a value |
| `2`, `o`, arrow down | each column and whether it is shown |

Report only what is silent, wrong, or won't stop talking.

Not covered, because the throwaway server can't produce them: the progress of a re-categorize, and the sliders of the Amazon import without a ZIP of your own.

> [!IMPORTANT]
> Don't use **Connect** in this app: it lists the real goldman servers on your network.
