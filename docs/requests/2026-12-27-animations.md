# Animations

* Add clean, graceful, elegant, and performant (quick, snappy) animations for the
following page transitions.
  * I'm not a frontend developer, so I don't actually know which animations are most commonly used for these types of transitions, or how to implement them, so I asked you to provide suggestions in another session. Try these out. If I don't like them, I'll ask you to change them.
    * Moving between sidebar pages: content-only crossfade (120ms, View Transitions API), sidebar stays still
    * Opening the command palette: fade with scale-up (95% to 100%, 100ms)
    * Scrolling: native scrolling, with a sticky-header shadow once scrolled
    * Collapsing and expanding the sidebar: already done
* The sidebar collapse/expand animation is smooth on all the pages except the Transactions page. It's still very choppy and slow there when showing all transactions. Fix this.
* When scrolling on a page with multiple cards - (I don't know what this type of scrolling behavior is called so I'll just describe it.) When a card's title hits the page's top titlebar, instead of scrolling behind it and disappearing, the card title should freeze under the page title and remain visibile while that card's contents are still intersecting the bottom border of the page title. Once the whole card has scrolled past, the card's title should also scroll past gracefully. This should be repeated for the next card.
* Change the loading animation to LDRS Dot Stream with size 150 and speed 2.5.

# Sidebar

* Remove the "About" button, and move the "Live/production" button down to where the "About" button was. The keybind should remain the same, but I don't like that there are 2 buttons leading to the same place on the sidebar.I like the detail that the current "Live/production" button shows, but I also want it to show a type hint. Find a way to fit it. Adjust the design/layout as needed.
* I don't like that there's one section called "Money" with all the links in it. If there's only one named section, there shouldn't be any named sections. Suggest a new set of groupings for the existing sidebar pages.

# Command palette

* Add a visible scrollbar to the command palette
* Commands that currently always appear in the palette regardless of the page should still be present, but should be clearly segregated/distinguished from page-specific commands.
* Add a hint bar at the bottom of the palette that shows the keybinds available to use within the palette itself (eg, "ESC" will close the palette)

# Pages

## Budgets

* Under the Spend bar in the Overview card, the "Excess" belongs to Categories spend, but it's justified to the right side of the spend bar, so it looks like it's grouped with the Contributions legend keys(Target/Surplus/Excess). It should be left justified so it sits next to the Budget legend key.

## Settings

* In the Paydays card:
  * Make it more clear that this table is showing you an example of which upcoming days will be considered paydays, given the user-provided payday information above it.
  * Don't assume that an early deposit will happen as early as Monday. At my bank, the absolute earliest an early paycheck will arrive is Wednesday, but sometimes it will even be on a Thursday, depending on the week (my bank's FAQ says "available up to 2 days before your regular payday"). So "early deposits" should be a feature the user can toggle on/off, with a default of 2 days in advance.
* The "Server" card should probably move to the "About" section, which is being reworked into a more comprehensive client/server detail page.

## About

* Change the color of the logo and app title in the first card so they're golden, like they are in the sidebar.

I want this page to show more detailed information about both the server and the client. Some additional server details I'm interested in seeing:

1. Details about all the clients that are currently connected to the server
2. Full log outputs (including the full detail behind "Latest Jobs")

I'm sure there's other information available about the client and server both that I might want to explore on this page. Add a few cards with some suggested items. Make changes to existing cards to fit the content if needed.

I also don't like this page being called "About". Rename it appropriately given the changes requested above.
