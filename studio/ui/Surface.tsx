import { View } from "nsh";
import type { JSX, StyleProp, ViewStyle } from "nsh";
import { STUDIO_RADIUS, studioTokens } from "./theme";

export type SurfaceVariant = "panel" | "float" | "inset" | "danger";

export interface SurfaceProps {
  variant?: SurfaceVariant;
  style?: StyleProp<ViewStyle>;
  children?: JSX.Element;
}

/** Borderless tonal surface container reacting live to light/dark color scheme. */
export function Surface(props: SurfaceProps) {
  const variant = props.variant ?? "panel";

  const bgColor = () => {
    const tk = studioTokens();
    if (variant === "float") return tk.surface.float;
    if (variant === "inset") return tk.surface.inset;
    if (variant === "danger") return tk.status.dangerContainer;
    return tk.surface.base;
  };

  const radius =
    variant === "inset" || variant === "danger"
      ? STUDIO_RADIUS.md
      : STUDIO_RADIUS.lg;

  return (
    <View
      style={[
        {
          backgroundColor: bgColor(),
          borderRadius: radius,
        },
        props.style,
      ]}
    >
      {props.children}
    </View>
  );
}
