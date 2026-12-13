import { View } from "nsh";
import type { JSX } from "nsh";
import { ResizablePanel, ResizablePanelGroup } from "nsh/base";

export interface WorkspacePaneConfig {
  id: string;
  size?: () => number | null;
  minSize: number;
  maxSize?: number | null;
  fixed?: () => boolean;
  visible: () => boolean;
  collapseThreshold?: number;
  canCollapse?: () => boolean;
  onResize?: (size: number) => void;
  onCollapse?: () => void;
  content: () => JSX.Element;
}

export interface WorkspaceSplitProps {
  panes: WorkspacePaneConfig[];
}

/**
 * Content-agnostic horizontal workspace scheduler.
 * Mounts each pane once and binds visibility, size, and symmetric 6px+6px seam gutters
 * reactively so the native centered resize grip always sits dead-center between visible panes.
 */
export function WorkspaceSplit(props: WorkspaceSplitProps) {
  const hasVisibleBefore = (idx: number) =>
    props.panes.slice(0, idx).some((p) => p.visible());
  const hasVisibleAfter = (idx: number) =>
    props.panes.slice(idx + 1).some((p) => p.visible());

  return (
    <ResizablePanelGroup
      axis="horizontal"
      style={{ flex: 1, minWidth: 0, height: "100%" }}
      handleStyle={{ backgroundColor: "transparent" }}
      handleThumbClass="w-[3px] h-9 rounded-full bg-[#292d35] group-hover:w-[4px] group-hover:h-11 group-hover:bg-[#a8c7fa] group-active:w-[4px] group-active:h-11 group-active:bg-[#a8c7fa]"
    >
      {props.panes.map((pane, idx) => (
        <ResizablePanel
          size={pane.size ? pane.size() : null}
          minSize={pane.minSize}
          maxSize={pane.maxSize}
          fixed={pane.fixed ? pane.fixed() : false}
          visible={pane.visible()}
          onResize={({ size }) => {
            if (
              (pane.canCollapse ? pane.canCollapse() : false) &&
              pane.collapseThreshold !== undefined &&
              size <= pane.collapseThreshold
            ) {
              pane.onCollapse?.();
            } else {
              pane.onResize?.(size);
            }
          }}
        >
          <View
            style={{
              flex: 1,
              paddingLeft: hasVisibleBefore(idx) ? 6 : 0,
              paddingRight: hasVisibleAfter(idx) ? 6 : 0,
              overflow: "hidden",
            }}
          >
            {pane.content()}
          </View>
        </ResizablePanel>
      ))}
    </ResizablePanelGroup>
  );
}
