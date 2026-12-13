import { View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Icon } from "nsh-icon";
import { iconClass, studioTokens } from "./theme";

export type IconButtonVariant =
  | "rail"
  | "railToggle"
  | "tool"
  | "primary"
  | "chip";

export interface IconButtonProps {
  icon: string;
  label: string;
  variant?: IconButtonVariant;
  selected?: boolean;
  onPress?: () => void;
}

/** Styled icon-only button wrapping `nsh/base` `Button` with reactive light/dark tokens. */
export function IconButton(props: IconButtonProps) {
  const variant = props.variant ?? "tool";

  const dims =
    variant === "rail" || variant === "railToggle"
      ? { width: 34, height: 32, radius: 8, iconSize: 16.5 }
      : variant === "primary"
        ? { width: 34, height: 28, radius: 8, iconSize: 14 }
        : variant === "chip"
          ? { width: 26, height: 26, radius: 7, iconSize: 14 }
          : { width: 28, height: 28, radius: 7, iconSize: 14 };

  const bgColor = () => {
    const tk = studioTokens();
    if (variant === "railToggle") {
      return props.selected ? tk.surface.high : "transparent";
    }
    if (props.selected) return tk.accent.primaryContainer;
    if (variant === "primary") return tk.accent.primary;
    if (variant === "chip") return tk.surface.high;
    return "transparent";
  };

  const getIconClass = () => {
    if (variant === "railToggle") {
      return props.selected ? iconClass("primary") : iconClass("muted");
    }
    if (props.selected) return iconClass("onPrimaryContainer");
    if (variant === "primary") return iconClass("onPrimary");
    if (variant === "chip") return iconClass("primary");
    return iconClass("secondary");
  };

  return (
    <BaseButton
      selected={variant === "railToggle" ? false : props.selected}
      accessibilityLabel={props.label}
      onPress={props.onPress}
      style={{
        width: dims.width,
        height: dims.height,
        borderRadius: dims.radius,
        alignItems: "center",
        justifyContent: "center",
        backgroundColor: bgColor(),
      }}
    >
      {variant === "railToggle" && props.selected ? (
        <View
          style={{
            position: "absolute",
            left: 2,
            top: 8,
            bottom: 8,
            width: 2,
            borderRadius: 1,
            backgroundColor: studioTokens().accent.primary,
          }}
        />
      ) : null}
      <Icon
        icon={props.icon}
        size={dims.iconSize}
        strokeWidth={variant === "primary" ? 2 : 1.75}
        class={getIconClass()}
      />
    </BaseButton>
  );
}
