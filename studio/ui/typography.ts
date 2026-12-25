import { M3, type Typography } from "nsh-m3";
import GoogleSansFlex from "../assets/fonts/GoogleSansFlex.woff2";
import { UI_FONT_GOOGLE_SANS_FLEX, UI_FONT_SYSTEM } from "../store/types";

/** Registered family name of the bundled Google Sans Flex variable font. */
export const BUNDLED_GOOGLE_SANS_FLEX_FAMILY: string = GoogleSansFlex;

function quoteFontFamily(family: string): string {
  const trimmed = family.trim();
  if (!trimmed) return "";
  if (
    trimmed.startsWith("'") ||
    trimmed.startsWith('"') ||
    trimmed.includes(",") ||
    /^[a-zA-Z0-9_-]+$/.test(trimmed)
  ) {
    return trimmed;
  }
  return `'${trimmed.replace(/'/g, "\\'")}'`;
}

function composeFontFamilyStack(primary: string, fallback: string): string {
  if (!fallback || fallback === UI_FONT_SYSTEM || fallback === primary) {
    return primary;
  }
  return `${quoteFontFamily(primary)}, ${quoteFontFamily(fallback)}`;
}

/**
 * Resolves persisted primary + fallback (CJK) UI font preferences into an M3 `Typography`.
 *
 * - Primary `"google-sans-flex"` uses the bundled OFL Google Sans Flex variable font with full M3E axes,
 *   optionally chained with a user-selected CJK/fallback family via CSS `fontFamily` fallback syntax.
 * - Primary `"system"` with fallback `"system"` returns `null` to keep the platform's default UI font.
 * - Any other non-empty family name is paired with the best matching M3 variable-font preset.
 */
export function resolveUiTypography(
  primaryPref: string,
  fallbackPref: string,
): Typography | null {
  if (primaryPref === UI_FONT_SYSTEM) {
    if (fallbackPref === UI_FONT_SYSTEM) return null;
    return M3.opticalTypography(fallbackPref);
  }
  if (primaryPref === UI_FONT_GOOGLE_SANS_FLEX) {
    const stack = composeFontFamilyStack(GoogleSansFlex, fallbackPref);
    return M3.googleSansFlexTypography(stack);
  }
  const stack = composeFontFamilyStack(primaryPref, fallbackPref);
  const lower = primaryPref.toLowerCase();
  if (lower.includes("google sans flex")) {
    return M3.googleSansFlexTypography(stack);
  }
  if (lower.includes("roboto flex")) {
    return M3.robotoFlexTypography(stack);
  }
  return M3.opticalTypography(stack);
}
