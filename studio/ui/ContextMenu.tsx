import { Text, type JSX, type StyleProp, type ViewStyle } from "nsh";
import {
  ContextMenu as BaseContextMenu,
  MenuItem as BaseMenuItem,
  MenuSeparator as BaseMenuSeparator,
} from "nsh/base";
import { Icon } from "nsh-icon";
import { M3_TRANSITION } from "./motion";
import { iconClass, STUDIO_RADIUS, studioTokens } from "./theme";

export interface StudioContextMenuProps {
  /** Element that opens this popup menu on secondary click (right-click). */
  trigger: JSX.Element;
  /** Menu items (`StudioMenuItem`, `StudioMenuSeparator`) rendered inside the popup. */
  children?: JSX.Element;
  /** Minimum popup width in logical pixels (defaults to `184`). */
  minWidth?: number;
  /** Disables opening the context menu when `true`. */
  disabled?: boolean;
  /** Optional host container style (e.g. `{ flex: 1 }` for full-height triggers). */
  style?: StyleProp<ViewStyle>;
}

/** Componentized themed popup context menu wrapping `nsh/base` `ContextMenu`. */
export function StudioContextMenu(props: StudioContextMenuProps) {
  return (
    <BaseContextMenu
      presentation="popover"
      disabled={props.disabled}
      style={props.style}
      offset={4}
      margin={8}
      trigger={props.trigger}
      popupClass="shadow-xl"
      popupStyle={{
        minWidth: props.minWidth ?? 184,
        backgroundColor: studioTokens().surface.high,
        borderWidth: 1,
        borderColor: studioTokens().surface.highest,
        borderRadius: STUDIO_RADIUS.md,
        padding: 4,
        gap: 1,
      }}
    >
      {props.children}
    </BaseContextMenu>
  );
}

export interface StudioMenuItemProps {
  label: string;
  icon?: string;
  disabled?: boolean;
  destructive?: boolean;
  onSelect?: () => void;
}

/** Styled action row inside a `StudioContextMenu`. */
export function StudioMenuItem(props: StudioMenuItemProps) {
  return (
    <BaseMenuItem
      disabled={props.disabled}
      destructive={props.destructive}
      accessibilityLabel={props.label}
      onSelect={props.onSelect}
      class={
        props.destructive
          ? "focus:bg-red-500/15 active:scale-95 disabled:opacity-40"
          : "focus:bg-slate-500/15 active:scale-95 disabled:opacity-40"
      }
      style={{
        height: 28,
        paddingLeft: 8,
        paddingRight: 10,
        borderRadius: STUDIO_RADIUS.sm,
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        ...M3_TRANSITION.button,
      }}
    >
      {props.icon ? (
        <Icon
          icon={props.icon}
          size={13.5}
          strokeWidth={1.8}
          class={props.destructive ? iconClass("danger") : iconClass("secondary")}
        />
      ) : null}
      <Text
        style={{
          fontSize: 12,
          fontWeight: "400",
          color: props.destructive
            ? studioTokens().status.danger
            : studioTokens().text.primary,
        }}
      >
        {props.label}
      </Text>
    </BaseMenuItem>
  );
}

/** Subtle horizontal divider between groups inside a `StudioContextMenu`. */
export function StudioMenuSeparator() {
  return (
    <BaseMenuSeparator
      style={{
        height: 1,
        marginTop: 3,
        marginBottom: 3,
        marginLeft: 6,
        marginRight: 6,
        backgroundColor: studioTokens().surface.highest,
      }}
    />
  );
}
