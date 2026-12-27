# Vendored frontend assets

Third-party files the UI embeds. Nothing is loaded from the network at run time, and
there is no build step: these are the published files, unmodified (except Lucide and LDRS, below).
To update one, download the new version from the same place, replace the file, and
update its row (version and SHA-256).

| File | Package and version | Source | Licence | SHA-256 |
|---|---|---|---|---|
| `basecoat/basecoat-nova.cdn.min.css` | basecoat-css 1.4.6, Nova style | `https://cdn.jsdelivr.net/npm/basecoat-css@1.4.6/dist/basecoat-nova.cdn.min.css` | MIT (`basecoat/LICENSE.md`) | `ce215b8254d3c116b0c813a1bf842bf933b5e295271d69e455a88e6a8ec43964` |
| `basecoat/all.min.js` | basecoat-css 1.4.6 | `…/basecoat-css@1.4.6/dist/js/all.min.js` | MIT | `14df5665b950697f21329c2fd6075e2d0467f582a1aec13966b6ba3a535aedba` |
| `basecoat/chart.min.js` | basecoat-css 1.4.6 (chart helper, beta) | `…/basecoat-css@1.4.6/dist/js/chart.min.js` | MIT | `4e82a2bc45d8ae9f5fc74341d38e71b6bfd4d691075f0cd08fd8ed6b01feff5c` |
| `chart.js/chart.umd.min.js` | chart.js 4.6.1 (the version Basecoat's chart helper documents) | `https://cdn.jsdelivr.net/npm/chart.js@4.6.1/dist/chart.umd.min.js` | MIT (`chart.js/LICENSE.md`) | `87364cc2b2a76a6684929e7d6b80b18a897794db38400caff1fcf1791c6925d2` |
| `geist/geist-latin-wght-normal.woff2` | @fontsource-variable/geist 5.3.1 | `https://cdn.jsdelivr.net/npm/@fontsource-variable/geist@5.3.1/files/geist-latin-wght-normal.woff2` | OFL 1.1 (`geist/LICENSE`) | `19f9c92546aa300c312235e3125af1b81394d8db9a4bc4a425cd5b641d2d54e1` |
| `geist/geist-mono-latin-wght-normal.woff2` | @fontsource-variable/geist-mono 5.3.1 | `…/@fontsource-variable/geist-mono@5.3.1/files/geist-mono-latin-wght-normal.woff2` | OFL 1.1 | `684ad5b531f81d43c1e8c7038262d5db7cdc1f68006e04d6c7769efa8d33c8cc` |
| `../js/icons.js` | lucide-static 1.93.0, a few icons | `https://cdn.jsdelivr.net/npm/lucide-static@1.93.0/icons/NAME.svg` | ISC (`lucide/LICENSE`) | made from the SVGs: each icon's inner elements, copied |
| `../js/spinner.js`, `.dot-spinner` in `../app.css` | ldrs 1.1.9, the Dot Spinner loader | `https://github.com/GriffinJohnston/ldrs/blob/main/src/elements/dotSpinner.ts` and `dotSpinner.scss` | MIT (`ldrs/LICENSE`) | made from the source: its markup and styles, at the sizes the app needs |

Basecoat's Nova stylesheet names the Geist fonts (`--font-sans`, `--font-mono`) but does
not ship them; `ui/app.css` declares them with `@font-face` from `geist/`.
