import { batch, cleanup, computed, signal, View, type JSX } from "nsh";

export interface WorkspacePaneConfig {
  id: string;
  size?: () => number | null;
  minSize: number;
  maxSize?: number | null;
  fixed?: () => boolean;
  visible: () => boolean;
  canCollapse?: () => boolean;
  onResize?: (size: number) => void;
  onCollapse?: () => void;
  content: () => JSX.Element;
}

export interface WorkspaceSplitProps {
  panes: WorkspacePaneConfig[];
}

const DIVIDER_SIZE = 12;
const DIVIDER_OVERLAP = DIVIDER_SIZE / 2;
const KEYBOARD_STEP = 10;

const DIVIDER_THUMB_CLASS =
  "w-[3px] h-9 rounded-full bg-[#292d35] group-hover:w-[4px] group-hover:h-11 group-hover:bg-[#a8c7fa] group-focus-visible:w-[4px] group-focus-visible:h-11 group-focus-visible:bg-[#a8c7fa]";

function resizePanes(
  panes: WorkspacePaneConfig[],
  widths: number[],
  left: number,
  delta: number,
  minimumScale: number,
): number[] {
  const right = panes.findIndex((pane, i) => i > left && pane.visible());
  if (right < 0 || !widths[left] || !widths[right]) return widths;

  const next = widths.slice();
  const growing = delta > 0 ? left : right;
  const step = delta > 0 ? 1 : -1;
  const maxWidth = panes[growing].maxSize ?? Infinity;
  const minimumWidth = (index: number) =>
    panes[index].minSize * minimumScale;
  let remaining = Math.min(
    Math.abs(delta),
    Math.max(0, maxWidth - widths[growing]),
  );

  // Take space from the nearest visible neighbor first.
  for (let i = growing + step; panes[i] && remaining > 0; i += step) {
    if (!panes[i].visible()) continue;
    const amount = Math.min(
      remaining,
      Math.max(0, widths[i] - minimumWidth(i)),
    );
    next[i] -= amount;
    next[growing] += amount;
    remaining -= amount;
  }

  // Snap only after exhausting the space on this side of the divider.
  // Recomputing from the press widths makes the snap reversible.
  const shrinking = delta > 0 ? right : left;
  const pane = panes[shrinking];
  const paneMinimum = minimumWidth(shrinking);
  const collapsedWidth = next[growing] + next[shrinking];
  if (
    remaining >= paneMinimum / 2 &&
    collapsedWidth <= maxWidth &&
    pane.onCollapse &&
    pane.canCollapse?.()
  ) {
    next[growing] = collapsedWidth;
    next[shrinking] = 0;
  }
  return next;
}

// NSH 0.10 ResizablePanel writes its parent's tick during registration and
// prop effects. Keep pane contents mounted and resize only from input events.
export function WorkspaceSplit(props: WorkspaceSplitProps) {
  const widths: number[] = [];
  const available = signal(Infinity);
  const minimum = computed(() =>
    props.panes.reduce(
      (sum, pane) => sum + (pane.visible() ? pane.minSize : 0),
      0,
    ),
  );
  const scale = computed(() =>
    minimum() > 0 ? Math.min(1, available() / minimum()) : 1,
  );
  const preview = signal<number[] | null>(null);
  const active = signal<number | null>(null);
  const isPaneVisible = (index: number) =>
    props.panes[index].visible() && preview()?.[index] !== 0;
  const hasBefore = (index: number) =>
    props.panes.some((_, i) => i < index && isPaneVisible(i));
  const hasAfter = (index: number) =>
    props.panes.some((_, i) => i > index && isPaneVisible(i));

  function divider(index: number) {
    let origin = 0;
    let initial: number[] = [];
    let latestX = 0;
    let frame: number | undefined;

    cleanup(() => {
      if (frame !== undefined) cancelAnimationFrame(frame);
    });

    function begin(x: number) {
      origin = x;
      initial = widths.slice();
      active.set(index);
    }

    function move(x: number) {
      if (active() !== index) return;
      latestX = x;
      if (frame !== undefined) return;
      frame = requestAnimationFrame(() => {
        frame = undefined;
        const sizes = resizePanes(
          props.panes,
          initial,
          index,
          latestX - origin,
          scale(),
        );
        const current = preview() ?? initial;
        if (sizes.some((size, i) => size !== current[i])) {
          preview.set(sizes);
        }
      });
    }

    function cancel() {
      if (frame !== undefined) {
        cancelAnimationFrame(frame);
        frame = undefined;
      }
      active.set(null);
      preview.set(null);
    }

    function finish(x: number) {
      if (active() !== index) return;
      const sizes = resizePanes(
        props.panes,
        initial,
        index,
        x - origin,
        scale(),
      );
      batch(() => {
        cancel();
        props.panes.forEach((pane, i) => {
          const size = sizes[i];
          if (size === initial[i] || !pane.visible()) return;
          if (size === 0) {
            pane.onCollapse?.();
          } else {
            pane.onResize?.(size);
          }
        });
      });
    }

    function step(by: number) {
      if (active() !== null) return;
      begin(0);
      finish(by);
    }

    function balance() {
      if (scale() < 1) return;
      const right = props.panes.findIndex(
        (pane, i) => i > index && pane.visible(),
      );
      if (right < 0 || !widths[index] || !widths[right]) return;
      const half = (widths[right] - widths[index]) / 2;
      const lower = props.panes[index].minSize - widths[index];
      const upper = widths[right] - props.panes[right].minSize;
      step(Math.max(lower, Math.min(half, upper)));
    }

    return (
      <View
        class="group"
        role="adjustable"
        focusable
        accessibilityActions={[
          { name: "increment" },
          { name: "decrement" },
        ]}
        captureKeys={["ArrowLeft", "ArrowRight", "Escape"]}
        onKeyDown={({ key }) => {
          if (key === "Escape" && active() === index) cancel();
          if (key === "ArrowLeft") step(-KEYBOARD_STEP);
          if (key === "ArrowRight") step(KEYBOARD_STEP);
        }}
        onAccessibilityAction={({ actionName }) => {
          if (actionName === "increment") step(KEYBOARD_STEP);
          if (actionName === "decrement") step(-KEYBOARD_STEP);
        }}
        onPressDown={({ clickCount }) => {
          if (clickCount === 2) {
            cancel();
            balance();
          }
        }}
        onStartShouldSetResponder={() => active() === null}
        onResponderGrant={({ pageX }) => {
          begin(pageX);
          return true;
        }}
        onResponderMove={({ pageX }) => move(pageX)}
        onResponderRelease={({ pageX }) => finish(pageX)}
        onResponderTerminationRequest={() => false}
        onResponderTerminate={cancel}
        style={{
          display: isPaneVisible(index) && hasAfter(index) ? "flex" : "none",
          width: DIVIDER_SIZE,
          marginHorizontal: -DIVIDER_OVERLAP,
          flexShrink: 0,
          zIndex: active() === index ? 2 : 1,
          cursor: "col-resize",
          alignItems: "center",
          justifyContent: "center",
          backgroundColor: "transparent",
        }}
      >
        <View
          class={DIVIDER_THUMB_CLASS}
          style={{
            // FIXME: Maybe workaround here
            // NSH clears the pressed state once a drag passes press slop.
            // Keep the active grip from the responder state while dragging.
            width: active() === index ? 4 : undefined,
            height: active() === index ? 44 : undefined,
            backgroundColor: active() === index ? "#a8c7fa" : undefined,
            pointerEvents: "none",
            flexShrink: 0,
          }}
        />
      </View>
    );
  }

  return (
    <View
      onLayout={({ bounds }) => available.set(bounds.size.width)}
      style={{
        flex: 1,
        minWidth: 0,
        height: "100%",
        flexDirection: "row",
        cursor: active() !== null ? "col-resize" : "auto",
      }}
    >
      {props.panes.flatMap((pane, i) => [
        <View
          onLayout={({ bounds }) => {
            widths[i] = bounds.size.width;
          }}
          style={{
            display: isPaneVisible(i) ? "flex" : "none",
            pointerEvents: active() === null ? "auto" : "none",
            flexBasis:
              preview()?.[i] ??
              Math.min(
                pane.size?.() ?? 0,
                pane.minSize + Math.max(0, available() - minimum()),
              ),
            flexGrow: pane.size?.() == null ? 1 : 0,
            flexShrink: pane.fixed?.() ? 0 : 1,
            minWidth: pane.minSize * scale(),
            maxWidth: pane.maxSize ?? undefined,
            paddingLeft: hasBefore(i) ? 6 : 0,
            paddingRight: hasAfter(i) ? 6 : 0,
            overflow: "hidden",
          }}
        >
          {pane.content()}
        </View>,
        i < props.panes.length - 1 ? divider(i) : null,
      ])}
    </View>
  );
}
