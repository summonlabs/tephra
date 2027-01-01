// The colors of Tephra on OpenCode's interface kit: true black, charcoal for menus and cards, warm white for words, and ember orange for the one
// thing to see first.
import "@opencode/ui/styles";
import "@opencode/ui/styles/tokens";
import { resolveThemeVariant, themeToCss } from "@opencode/ui/theme/resolve";
import { resolveThemeVariantV2, themeV2ToCss } from "@opencode/ui/theme/v2/resolve";

const TEXT = "#e9e1d8", SOFT = "#a99d92", FAINT = "#857a70", HOT = "#ff6a2b";
const INK = "#180700"; // on warm white and orange
const hex = (n: number) => Math.round(n).toString(16).padStart(2, "0");
/** A warm tone as bright as a gray was: charcoal when it is dark, and nearly white when it is light. */
const warm = (gray: number, alpha = "") => { const x = Math.min(1, gray / 233), top = Math.min(233, gray); return `#${[1, 0.8 + 0.166 * x, 0.66 + 0.267 * x].map((c) => hex(c * top)).join("")}${alpha}`; };
const colored = (css: string) => css.replace(/#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})?\b/gi, (all, r, g, b, a) => {
  const [x, y, z] = [r, g, b].map((v: string) => parseInt(v, 16));
  return Math.max(x, y, z) > 0 && Math.max(x, y, z) - Math.min(x, y, z) < 12 ? warm((x + y + z) / 3, a) : all;
});
const GRAYS = { 50: 255, 100: 250, 200: 242, 300: 238, 400: 219, 500: 174, 600: 128, 700: 92, 800: 58, 900: 46, 1000: 36, 1100: 22, 1200: 8 };
const LIGHTS = [0, 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 30, 40, 50, 60, 70, 80, 90, 100];
const variant = {
  palette: {
    neutral: "#000000", ink: TEXT, primary: HOT, accent: HOT, interactive: HOT, success: "#5fc98a", warning: TEXT,
    error: "#f07178", info: "#7cc7ff", diffAdd: "#5fc98a", diffDelete: "#f07178",
  },
} as const;
const own = {
  "text-strong": TEXT, "text-base": TEXT, "text-weak": SOFT, "text-weaker": FAINT, "text-diff-add-base": "#5fc98a", "text-diff-delete-base": "#f07178",
  "v2-text-text-base": TEXT, "v2-text-text-muted": SOFT, "v2-text-text-faint": FAINT,
  ...Object.fromEntries(Object.entries(GRAYS).map(([n, v]) => [`v2-grey-${n}`, warm(v)])),
  ...Object.fromEntries(LIGHTS.map((n) => [`v2-alpha-light-${n}`, TEXT + hex(n * 2.55)])),
  "v2-background-bg-contrast": TEXT, "v2-background-bg-icon-button-contrast": TEXT, "v2-background-bg-inverse": TEXT,
  "v2-text-text-contrast": INK, "v2-text-text-inverse": INK, "v2-icon-icon-contrast": INK, "v2-icon-icon-inverse": INK,
  "v2-icon-icon-base": TEXT, "v2-icon-icon-muted": SOFT, "v2-icon-icon-faint": FAINT, "icon-base": SOFT,
};
const sheet = document.createElement("style");
sheet.textContent = `:root { color-scheme: dark; ${colored(`${themeToCss(resolveThemeVariant(variant, true))} ${themeV2ToCss(resolveThemeVariantV2(variant, true))}`)}
  ${Object.entries(own).map(([k, v]) => `--${k}: ${v};`).join(" ")} }`;
document.head.append(sheet);
