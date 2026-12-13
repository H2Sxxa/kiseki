import { colorScheme } from "nsh";

export interface StudioPalette {
  surface: {
    dim: string;
    stage: string;
    base: string;
    high: string;
    highest: string;
    float: string;
    inset: string;
  };
  text: {
    primary: string;
    secondary: string;
    muted: string;
  };
  accent: {
    primary: string;
    onPrimary: string;
    primaryContainer: string;
    onPrimaryContainer: string;
  };
  status: {
    danger: string;
    dangerContainer: string;
    execPrimaryLine: string;
    execSecondaryLine: string;
  };
  radius: {
    sm: number;
    md: number;
    lg: number;
    xl: number;
    pill: number;
  };
}

const RADIUS = {
  sm: 6,
  md: 8,
  lg: 12,
  xl: 14,
  pill: 99,
} as const;

const DARK_TOKENS: StudioPalette = {
  surface: {
    dim: "#0f1013",
    stage: "#090a0c",
    base: "#16181c",
    high: "#1f2228",
    highest: "#292d35",
    float: "rgba(22, 24, 28, 0.86)",
    inset: "rgba(15, 16, 19, 0.72)",
  },
  text: {
    primary: "#e5e7ec",
    secondary: "#989da7",
    muted: "#696e78",
  },
  accent: {
    primary: "#a8c7fa",
    onPrimary: "#0b192c",
    primaryContainer: "#24334b",
    onPrimaryContainer: "#d5e4ff",
  },
  status: {
    danger: "#f87171",
    dangerContainer: "rgba(248, 113, 113, 0.14)",
    execPrimaryLine: "rgba(168, 199, 250, 0.14)",
    execSecondaryLine: "rgba(168, 199, 250, 0.07)",
  },
  radius: RADIUS,
};

const LIGHT_TOKENS: StudioPalette = {
  surface: {
    dim: "#eceef2",
    stage: "#0d0f14",
    base: "#f7f8fa",
    high: "#e4e7ee",
    highest: "#d6dbe5",
    float: "rgba(247, 248, 250, 0.90)",
    inset: "rgba(232, 235, 242, 0.82)",
  },
  text: {
    primary: "#14171f",
    secondary: "#4b5262",
    muted: "#777f90",
  },
  accent: {
    primary: "#2563eb",
    onPrimary: "#ffffff",
    primaryContainer: "#dbe7ff",
    onPrimaryContainer: "#173c8a",
  },
  status: {
    danger: "#dc2626",
    dangerContainer: "rgba(220, 38, 38, 0.10)",
    execPrimaryLine: "rgba(37, 99, 235, 0.12)",
    execSecondaryLine: "rgba(37, 99, 235, 0.06)",
  },
  radius: RADIUS,
};

export type IconRole =
  | "primary"
  | "onPrimary"
  | "onPrimaryContainer"
  | "ink"
  | "secondary"
  | "muted"
  | "danger";

const DARK_ICON_CLASS: Record<IconRole, string> = {
  primary: "text-[#a8c7fa]",
  onPrimary: "text-[#0b192c]",
  onPrimaryContainer: "text-[#d5e4ff]",
  ink: "text-[#e5e7ec]",
  secondary: "text-[#989da7]",
  muted: "text-[#696e78]",
  danger: "text-[#f87171]",
};

const LIGHT_ICON_CLASS: Record<IconRole, string> = {
  primary: "text-[#2563eb]",
  onPrimary: "text-[#ffffff]",
  onPrimaryContainer: "text-[#173c8a]",
  ink: "text-[#14171f]",
  secondary: "text-[#4b5262]",
  muted: "text-[#777f90]",
  danger: "text-[#dc2626]",
};

/** Reactive semantic token accessor following NSH's active `colorScheme()`. */
export function studioTokens(): StudioPalette {
  return colorScheme() === "light" ? LIGHT_TOKENS : DARK_TOKENS;
}

/** Reactive icon color class matching the active `colorScheme()`. */
export function iconClass(role: IconRole): string {
  return colorScheme() === "light"
    ? LIGHT_ICON_CLASS[role]
    : DARK_ICON_CLASS[role];
}

export { RADIUS as STUDIO_RADIUS };
