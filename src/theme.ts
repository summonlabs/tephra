// OpenCode's interface kit in Tephra's colors: true black, orange accent, and gold wherever the kit has gray.
import "@opencode/ui/styles";
import "@opencode/ui/styles/tokens";
import { resolveThemeVariant, themeToCss } from "@opencode/ui/theme/resolve";
import { resolveThemeVariantV2, themeV2ToCss } from "@opencode/ui/theme/v2/resolve";

const GOLD = "#ffb400", SOFT = "#b07f14", FAINT = "#86610f", HOT = "#ff6a2b";
const INK = "#180700"; // on gold and orange
const hex = (n: number) => Math.round(n).toString(16).padStart(2, "0");
/** The gold as bright as a gray was, from black up to the gold of the text. */
const gold = (gray: number, alpha = "") => `#${[0xff, 0xb4, 0x00].map((c) => hex(c * Math.min(1, (gray / 255) * 1.6))).join("")}${alpha}`;
const colored = (css: string) => css.replace(/#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})?\b/gi, (all, r, g, b, a) => {
  const [x, y, z] = [r, g, b].map((v: string) => parseInt(v, 16));
  return Math.max(x, y, z) > 0 && Math.max(x, y, z) - Math.min(x, y, z) < 12 ? gold((x + y + z) / 3, a) : all;
});
const GRAYS = { 50: 255, 100: 250, 200: 242, 300: 238, 400: 219, 500: 174, 600: 128, 700: 92, 800: 58, 900: 46, 1000: 36, 1100: 22, 1200: 8 };
const LIGHTS = [0, 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 30, 40, 50, 60, 70, 80, 90, 100];
const variant = {
  palette: {
    neutral: "#000000", ink: GOLD, primary: HOT, accent: HOT, interactive: HOT, success: "#5fc98a", warning: GOLD,
    error: "#f07178", info: "#7cc7ff", diffAdd: "#5fc98a", diffDelete: "#f07178",
  },
} as const;
const own = {
  "text-strong": GOLD, "text-base": GOLD, "text-weak": SOFT, "text-weaker": FAINT, "text-diff-add-base": "#5fc98a", "text-diff-delete-base": "#f07178",
  "v2-text-text-base": GOLD, "v2-text-text-muted": SOFT, "v2-text-text-faint": FAINT,
  ...Object.fromEntries(Object.entries(GRAYS).map(([n, v]) => [`v2-grey-${n}`, gold(v)])),
  ...Object.fromEntries(LIGHTS.map((n) => [`v2-alpha-light-${n}`, GOLD + hex(n * 2.55)])),
  "v2-background-bg-contrast": GOLD, "v2-background-bg-icon-button-contrast": GOLD, "v2-background-bg-inverse": GOLD,
  "v2-text-text-contrast": INK, "v2-text-text-inverse": INK, "v2-icon-icon-contrast": INK, "v2-icon-icon-inverse": INK,
  "v2-icon-icon-base": GOLD, "v2-icon-icon-muted": SOFT, "v2-icon-icon-faint": FAINT, "icon-base": SOFT,
};
const sheet = document.createElement("style");
sheet.textContent = `:root { color-scheme: dark; ${colored(`${themeToCss(resolveThemeVariant(variant, true))} ${themeV2ToCss(resolveThemeVariantV2(variant, true))}`)}
  ${Object.entries(own).map(([k, v]) => `--${k}: ${v};`).join(" ")} }`;
document.head.append(sheet);
