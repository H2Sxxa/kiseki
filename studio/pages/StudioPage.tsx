import { KisekiStudio } from "kiseki-studio-native";
import { t } from "nsh/i18n";
import { gpuView, signal, Text, View, windowSize } from "nsh";
import { DmkWorkspacePanel } from "../components/DmkWorkspacePanel";
import { ExecutionWidget } from "../components/ExecutionWidget";
import { FileTreePanel } from "../components/FileTreePanel";
import { PlayerMenuPopover } from "../components/PlayerMenuPopover";
import { SandboxToolbar } from "../components/SandboxToolbar";
import { SandboxWidget } from "../components/SandboxWidget";
import { TimelineDock } from "../components/TimelineDock";
import {
  editorPanelWidth,
  fileTreeWidth,
  isEditorOpen,
  isExecWidgetVisible,
  isFileTreeOpen,
  isPlayerOpen,
  isSandboxWidgetVisible,
  isTimelineVisible,
  orbitCamera,
  panCamera,
  setEditorOpen,
  setEditorPanelWidth,
  setFileTreeOpen,
  setFileTreeWidth,
  setPlayerOpen,
  zoomCamera,
} from "../store/studioStore";
import { STUDIO_RADIUS, studioTokens, WorkspaceSplit } from "../ui";

const KisekiGpuViewport = gpuView("kiseki/viewport", {
  props: [],
  events: [],
});

const MIN_FILE_TREE_PX = 156;
const MIN_EDITOR_PX = 240;
const MIN_PLAYER_PX = 320;
const SNAP_EPSILON_PX = 4;

/** Encapsulated 3D Danmaku Player pane with responsive overlay HUD layout. */
function PlayerStagePane() {
  const hasGpu = KisekiStudio.hasGpuApi();
  const stageWidth = signal(720);
  const isCompactToolbar = () => stageWidth() < 740;
  const isNarrowStage = () => stageWidth() < 540;
  let viewportArmed = false;
  let draggingViewport = false;
  let lastMouseX: number | null = null;
  let lastMouseY: number | null = null;

  const clearDrag = () => {
    draggingViewport = false;
    lastMouseX = null;
    lastMouseY = null;
  };

  const leaveViewport = () => {
    viewportArmed = false;
    clearDrag();
  };

  return (
    <View
      onLayout={({ bounds }) => {
        const w = bounds.size.width;
        if (Math.abs(w - stageWidth()) > 8) {
          stageWidth.set(w);
        }
      }}
      style={{
        flex: 1,
        borderRadius: STUDIO_RADIUS.lg,
        overflow: "hidden",
        backgroundColor: studioTokens().surface.stage,
      }}
    >
      {/* Interactive 3D Viewport Layer: Left-drag Orbit, Right/Middle/Shift-drag Pan, Wheel Zoom */}
      <View
        onMouseEnter={(e) => {
          // Only arm dragging if the pointer enters with no button already held
          // (prevents drags started on the timeline slider or split divider from orbiting the camera).
          viewportArmed = e.pressedButton === null;
          clearDrag();
        }}
        onPressDown={(e) => {
          viewportArmed = true;
          draggingViewport = true;
          lastMouseX = e.position.x;
          lastMouseY = e.position.y;
        }}
        onMouseMove={(e) => {
          if (e.pressedButton === null) {
            viewportArmed = true;
            clearDrag();
            return;
          }
          if (!draggingViewport) {
            if (!viewportArmed) {
              return;
            }
            draggingViewport = true;
            lastMouseX = e.position.x;
            lastMouseY = e.position.y;
            return;
          }
          if (lastMouseX === null || lastMouseY === null) {
            lastMouseX = e.position.x;
            lastMouseY = e.position.y;
            return;
          }
          const dx = e.position.x - lastMouseX;
          const dy = e.position.y - lastMouseY;
          lastMouseX = e.position.x;
          lastMouseY = e.position.y;
          if (
            e.pressedButton === "right" ||
            e.pressedButton === "middle" ||
            (e.pressedButton === "left" && e.modifiers.shift)
          ) {
            panCamera(dx, dy);
          } else if (e.pressedButton === "left") {
            orbitCamera(-dx * 0.008, dy * 0.007);
          }
        }}
        onPressUp={clearDrag}
        onMouseUp={clearDrag}
        onMouseLeave={leaveViewport}
        onWheel={(e) => {
          const step =
            e.deltaMode === "lines" ? e.delta.y * 0.12 : e.delta.y * 0.003;
          zoomCamera(Math.exp(step));
        }}
        style={{
          position: "absolute",
          top: 0,
          right: 0,
          bottom: 0,
          left: 0,
        }}
      >
        {() =>
          !hasGpu ? (
            <Text style={{ marginTop: 96, textAlign: "center", color: studioTokens().text.muted }}>
              {t("player.noWebGpu")}
            </Text>
          ) : isPlayerOpen() ? (
            <KisekiGpuViewport
              style={{
                position: "absolute",
                top: 0,
                right: 0,
                bottom: 0,
                left: 0,
              }}
            />
          ) : null
        }
      </View>

      {/* Responsive Top Overlay Row: toolbar on left, floating widgets on right (stacks cleanly when narrow) */}
      <View
        style={{
          position: "absolute",
          top: 12,
          left: 12,
          right: 12,
          flexDirection: isNarrowStage() ? "column" : "row",
          alignItems: isNarrowStage() ? "stretch" : "flex-start",
          justifyContent: "space-between",
          gap: 10,
        }}
      >
        <SandboxToolbar compact={isCompactToolbar} />

        <View
          style={{
            alignItems: "flex-end",
            gap: 8,
            width: isNarrowStage() ? "100%" : undefined,
          }}
        >
          <PlayerMenuPopover />
          {() =>
            isExecWidgetVisible() || isSandboxWidgetVisible() ? (
              <View
                style={{
                  width: isNarrowStage() ? "100%" : isCompactToolbar() ? 220 : 256,
                  gap: 8,
                }}
              >
                {() => (isExecWidgetVisible() ? <ExecutionWidget /> : null)}
                {() => (isSandboxWidgetVisible() ? <SandboxWidget /> : null)}
              </View>
            ) : null
          }
        </View>
      </View>

      {() =>
        isTimelineVisible() ? (
          <TimelineDock compact={isNarrowStage} />
        ) : null
      }
    </View>
  );
}

/** Primary 3D Danmaku Workbench page: purely schedules fluid responsive panes via `WorkspaceSplit`. */
export function StudioPage() {
  const visibleCount = () =>
    (isFileTreeOpen() ? 1 : 0) +
    (isEditorOpen() ? 1 : 0) +
    (isPlayerOpen() ? 1 : 0);

  const hasRightOfFileTree = () => isEditorOpen() || isPlayerOpen();
  const isCompactWindow = () => windowSize().width < 960;

  return (
    <WorkspaceSplit
      panes={[
        {
          id: "file-tree",
          size: () => (hasRightOfFileTree() ? fileTreeWidth() : null),
          minSize: MIN_FILE_TREE_PX,
          maxSize: null,
          fixed: () => hasRightOfFileTree() && !isCompactWindow(),
          visible: isFileTreeOpen,
          canCollapse: () => visibleCount() > 1,
          collapseThreshold: MIN_FILE_TREE_PX + SNAP_EPSILON_PX,
          onResize: (size) => {
            if (hasRightOfFileTree()) setFileTreeWidth(size);
          },
          onCollapse: () => setFileTreeOpen(false),
          content: () => <FileTreePanel />,
        },
        {
          id: "dmk-editor",
          size: () => (isPlayerOpen() ? editorPanelWidth() : null),
          minSize: MIN_EDITOR_PX,
          maxSize: null,
          // Fluid on window resize so editor + 3D player scale proportionally together!
          fixed: () => false,
          visible: isEditorOpen,
          canCollapse: () => visibleCount() > 1,
          collapseThreshold: MIN_EDITOR_PX + SNAP_EPSILON_PX,
          onResize: (size) => {
            if (isPlayerOpen()) setEditorPanelWidth(size);
          },
          onCollapse: () => setEditorOpen(false),
          content: () => <DmkWorkspacePanel />,
        },
        {
          id: "player-stage",
          minSize: MIN_PLAYER_PX,
          maxSize: null,
          visible: isPlayerOpen,
          canCollapse: () => visibleCount() > 1,
          collapseThreshold: MIN_PLAYER_PX + SNAP_EPSILON_PX,
          onCollapse: () => setPlayerOpen(false),
          content: () => <PlayerStagePane />,
        },
      ]}
    />
  );
}
