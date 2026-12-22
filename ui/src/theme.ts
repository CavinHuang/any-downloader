const key = "appearance";
const dark = window.matchMedia("(prefers-color-scheme: dark)");
export const themeChoice = () => localStorage.getItem(key) || "system";
function apply() {
  const value = themeChoice();
  document.documentElement.dataset.theme = value === "system" ? (dark.matches ? "dark" : "light") : value;
}
export function setTheme(value: string) {
  localStorage.setItem(key, value);
  apply();
}
dark.addEventListener("change", apply);
window.addEventListener("storage", (e) => {
  if (e.key === key) apply();
});
apply();
