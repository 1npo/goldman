// The theme: "system" follows the desktop's light or dark setting; "light" and
// "dark" override it. Basecoat's dark styles key on <html class="dark">.

const query = window.matchMedia("(prefers-color-scheme: dark)");
let choice = "system";

function apply() {
  const dark = choice === "dark" || (choice === "system" && query.matches);
  document.documentElement.classList.toggle("dark", dark);
}

query.addEventListener("change", apply);

export function setTheme(theme) {
  choice = theme;
  apply();
}

export function currentTheme() {
  return choice;
}

export const THEMES = ["system", "light", "dark"];
