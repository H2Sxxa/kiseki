import { Text } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Icon } from "nsh-icon";
import { M3_TRANSITION } from "./motion";
import { iconClass, STUDIO_RADIUS, studioTokens } from "./theme";

export type ButtonVariant = "primary" | "tonal" | "ghost" | "chip";
export type ButtonSize = "xs" | "sm" | "md";

export interface StudioButtonProps {
  label: string;
  icon?: string;
  variant?: ButtonVariant;
  size?: ButtonSize;
  selected?: boolean;
  disabled?: boolean;
  onPress: () => void;
}

/** Styled button wrapping `nsh/base` `Button` with reactive light/dark tonal tokens. */
export function StudioButton(props: StudioButtonProps) {
  const variant = props.variant ?? "ghost";
  const size = props.size ?? "sm";

  const height = size === "xs" ? 22 : size === "sm" ? 28 : 32;
  const padX = size === "xs" ? 8 : size === "sm" ? 10 : 12;
  const fontSize = size === "xs" ? 10.5 : size === "sm" ? 12 : 12.5;
  const restingRadius =
    variant === "primary" || variant === "tonal"
      ? STUDIO_RADIUS.pill
      : size === "xs"
        ? STUDIO_RADIUS.sm
        : STUDIO_RADIUS.md;
  const radius = () =>
    props.selected
      ? size === "xs"
        ? STUDIO_RADIUS.md
        : STUDIO_RADIUS.lg
      : restingRadius;

  const bgColor = () => {
    const tk = studioTokens();
    if (props.selected) return tk.accent.primaryContainer;
    switch (variant) {
      case "primary":
        return tk.accent.primary;
      case "tonal":
        return tk.accent.primaryContainer;
      case "chip":
        return tk.surface.high;
      case "ghost":
      default:
        return "transparent";
    }
  };

  const textColor = () => {
    const tk = studioTokens();
    if (props.selected) return tk.accent.onPrimaryContainer;
    switch (variant) {
      case "primary":
        return tk.accent.onPrimary;
      case "tonal":
        return tk.accent.onPrimaryContainer;
      case "chip":
        return tk.text.primary;
      case "ghost":
      default:
        return tk.text.secondary;
    }
  };

  const getIconClass = () => {
    if (props.selected) return iconClass("onPrimaryContainer");
    switch (variant) {
      case "primary":
        return iconClass("onPrimary");
      case "tonal":
        return iconClass("onPrimaryContainer");
      case "chip":
        return iconClass("ink");
      case "ghost":
      default:
        return iconClass("secondary");
    }
  };

  return (
    <BaseButton
      selected={props.selected}
      disabled={props.disabled}
      onPress={props.onPress}
      class={props.disabled ? "opacity-45" : "active:scale-95"}
      style={{
        height,
        paddingLeft: padX,
        paddingRight: padX,
        borderRadius: radius(),
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "center",
        gap: 6,
        backgroundColor: bgColor(),
        ...M3_TRANSITION.button,
      }}
    >
      {props.icon ? (
        <Icon
          icon={props.icon}
          size={size === "xs" ? 12 : 14}
          strokeWidth={1.8}
          class={getIconClass()}
        />
      ) : null}
      <Text
        style={{
          fontSize,
          fontWeight: variant === "primary" ? "600" : "500",
          color: textColor(),
        }}
      >
        {props.label}
      </Text>
    </BaseButton>
  );
}
