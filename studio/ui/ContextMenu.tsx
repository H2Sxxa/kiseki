import {
  createMotion,
  signal,
  Text,
  View,
  windowSize,
  type JSX,
  type StyleProp,
  type ViewStyle,
} from "nsh";
import { Icon } from "nsh-icon";
import { M3_MOTION, M3_SPRING, M3_TRANSITION } from "./motion";
import { iconClass, STUDIO_RADIUS, studioTokens } from "./theme";

interface ActiveContextMenu {
  x: number;
  y: number;
  minWidth: number;
  content: JSX.Element;
}

const _activeMenu = signal<ActiveContextMenu | null>(null);
let _handledInTick = false;
let _insideMenuPress = false;

/** Closes any currently open in-window `StudioContextMenu`. */
export function closeStudioContextMenu() {
  if (_activeMenu() !== null) {
    _activeMenu.set(null);
  }
}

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

/**
 * In-window themed context menu (no OS popup HWND, preventing Windows DWM/MPO monitor
 * flicker when `GpuView` is active in the same window).
 */
export function StudioContextMenu(props: StudioContextMenuProps) {
  return (
    <View
      style={props.style}
      onContextMenu={(e) => {
        if (props.disabled || _handledInTick) return;
        _handledInTick = true;
        queueMicrotask(() => {
          _handledInTick = false;
        });
        _activeMenu.set({
          x: e.pagePosition.x,
          y: e.pagePosition.y,
          minWidth: props.minWidth ?? 184,
          content: props.children,
        });
      }}
    >
      {props.trigger}
    </View>
  );
}

function ContextMenuCard(props: {
  left: number;
  top: number;
  minWidth: number;
  content: JSX.Element;
}) {
  const tk = studioTokens();
  const motion = createMotion({
    enter: M3_MOTION.menuEnter,
    spring: M3_SPRING.fastSpatial,
  });

  return (
    <View
      onPressDown={() => {
        _insideMenuPress = true;
        queueMicrotask(() => {
          _insideMenuPress = false;
        });
      }}
      class="shadow-xl"
      style={{
        position: "absolute",
        left: props.left,
        top: props.top,
        minWidth: props.minWidth,
        backgroundColor: tk.surface.high,
        borderWidth: 1,
        borderColor: tk.surface.highest,
        borderRadius: STUDIO_RADIUS.md,
        padding: 4,
        gap: 1,
        ...motion.style,
      }}
    >
      {props.content}
    </View>
  );
}

/** Root overlay host mounted once in `App.tsx` to render the active `StudioContextMenu`. */
export function StudioContextMenuHost() {
  return (
    <>
      {() => {
        const menu = _activeMenu();
        if (!menu) return null;
        const win = windowSize();
        const estWidth = Math.max(menu.minWidth, 196);
        const estHeight = 240;
        const left = Math.max(8, Math.min(menu.x, Math.max(8, win.width - estWidth - 8)));
        const top = Math.max(8, Math.min(menu.y, Math.max(8, win.height - estHeight - 8)));

        return (
          <View
            onPressDown={() => {
              if (_insideMenuPress) return;
              closeStudioContextMenu();
            }}
            onContextMenu={() => closeStudioContextMenu()}
            style={{
              position: "absolute",
              top: 0,
              right: 0,
              bottom: 0,
              left: 0,
            }}
          >
            <ContextMenuCard
              left={left}
              top={top}
              minWidth={menu.minWidth}
              content={menu.content}
            />
          </View>
        );
      }}
    </>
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
    <View
      onPress={() => {
        if (props.disabled) return;
        closeStudioContextMenu();
        props.onSelect?.();
      }}
      class={
        props.disabled
          ? "opacity-40"
          : props.destructive
            ? "hover:bg-red-500/15 active:scale-95"
            : "hover:bg-white/10 active:scale-95"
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
    </View>
  );
}

/** Subtle horizontal divider between groups inside a `StudioContextMenu`. */
export function StudioMenuSeparator() {
  return (
    <View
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
