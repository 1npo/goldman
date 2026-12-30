---
Status: Done
Date: 2026-12-27
Request: "UI performance, the Dot Spinner and the System page"
---

# 009: UI performance, the Dot Spinner, and the System page

Asked for on 2026-12-27, after 0.36.0. Branch `feat/ui-performance-and-system`. Show the
before and after numbers before anything is released.

## Cause (measured at the user's window, 1127×1233, 500 transactions, 16,974 elements)

- Transactions builds every row; anything that touches the page touches them all. One layout
  is about 240 ms, the palette takes about 530 ms to appear (40 rows: 20 ms and 70 ms).
- The sidebar's slide animates `width` and `margin-left`, a layout at every frame.

## Performance

- [x] `Table` builds only the rows on screen, plus a few; all stay loaded (sort, checks, ranges, Ctrl+A).
- [x] Blank room on a fast scroll shows a spinner.
- [x] The slide lays the page out once, then only moves it.
- [x] Delete `row-window.js`.
- [x] A speed check with 500 rows at that window size that fails when the slide or palette is slow.

## Everywhere

- [x] Every loading animation, large and small, is LDRS Dot Spinner.
- [x] System's button in the sidebar looks like the ones above it in every theme.
- [x] The theme picker has an outline like the buttons.

## Settings, Paydays

- [x] Remove "Turn this on if…" and the text under "What these settings mean".
- [x] A narrower table; even spacing of the fields.

## System

- [x] "This client" becomes "Client" (card and log button); "Log" becomes "Logs"; "Clients" becomes "Connected clients".
- [x] "(linux x86_64)" muted, as other asides are.
- [x] Facts sorted and organized one way in every card.
- [x] Connected clients: true connection times, the same facts for every client, Connected and Platform columns.
- [x] Choosing Server or Client in Logs doesn't scroll the page.
- [x] A button to change the schedule.
- [x] Cards grouped in sections.
- [x] Logs, the server's and the client's, show new lines as they are written, with a Follow switch.
- [x] A refresh, or the server going away and coming back, doesn't scroll the page.
