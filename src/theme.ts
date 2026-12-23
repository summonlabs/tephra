// OpenCode's interface kit in Tephra's colors: true black, gold text, orange accent.
import "@opencode/ui/styles";
import "@opencode/ui/styles/tokens";
import { resolveThemeVariant, themeToCss } from "@opencode/ui/theme/resolve";
import { resolveThemeVariantV2, themeV2ToCss } from "@opencode/ui/theme/v2/resolve";

const GOLD = "#ffb400", SOFT = "#b07f14", FAINT = "#86610f", HOT = "#ff6a2b";
const variant = {
  palette: {
    neutral: "#000000", ink: GOLD, primary: HOT, accent: HOT, interactive: HOT, success: "#5fc98a", warning: GOLD,
    error: "#f07178", info: "#7cc7ff", diffAdd: "#5fc98a", diffDelete: "#f07178",
  },
} as const;
const own = {
  "text-strong": GOLD, "text-base": GOLD, "text-weak": SOFT, "text-weaker": FAINT, "text-diff-add-base": "#5fc98a", "text-diff-delete-base": "#f07178",
  "v2-text-text-base": GOLD, "v2-text-text-muted": SOFT, "v2-text-text-faint": FAINT,
  "v2-icon-icon-base": GOLD, "v2-icon-icon-muted": SOFT, "v2-icon-icon-faint": FAINT, "icon-base": SOFT,
};
const sheet = document.createElement("style");
sheet.textContent = `:root { color-scheme: dark; ${themeToCss(resolveThemeVariant(variant, true))} ${themeV2ToCss(resolveThemeVariantV2(variant, true))}
  ${Object.entries(own).map(([k, v]) => `--${k}: ${v};`).join(" ")} }`;
document.head.append(sheet);
