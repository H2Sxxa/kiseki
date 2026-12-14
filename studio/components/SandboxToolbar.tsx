import { Box, Crosshair, Layers, Orbit } from "nsh-icon-lucide";
import { t } from "nsh/i18n";
import {
  focusCameraOnEmitter,
  renderStyle,
  setCameraPreset,
  showGridEnabled,
  showTargetEnabled,
  showTerrainEnabled,
  toggleHomingTarget,
  toggleRenderStyle,
  toggleVoxelTerrain,
  toggleWorldGrid,
} from "../store/studioStore";
import { IconButton, StudioButton, Surface } from "../ui";

export interface SandboxToolbarProps {
  /** Compact icon-only mode when the 3D stage is narrow. */
  compact?: () => boolean;
}

/** Top-left floating viewport controls & camera view presets over the 3D stage. */
export function SandboxToolbar(props: SandboxToolbarProps) {
  const isCompact = () => props.compact?.() ?? false;

  return (
    <Surface
      variant="float"
      style={{
        flexDirection: "row",
        flexWrap: "wrap",
        alignItems: "center",
        gap: 3,
        padding: 4,
        borderRadius: 10,
      }}
    >
      {() =>
        isCompact() ? (
          <>
            <IconButton
              icon={Crosshair}
              label={t("toolbar.entities")}
              selected={showTargetEnabled()}
              onPress={toggleHomingTarget}
            />
            <IconButton
              icon={Box}
              label={t("toolbar.voxelWall")}
              selected={showTerrainEnabled()}
              onPress={toggleVoxelTerrain}
            />
            <IconButton
              icon={Layers}
              label={t("toolbar.grid")}
              selected={showGridEnabled()}
              onPress={toggleWorldGrid}
            />
          </>
        ) : (
          <>
            <StudioButton
              icon={Crosshair}
              label={t("toolbar.entities")}
              selected={showTargetEnabled()}
              onPress={toggleHomingTarget}
            />
            <StudioButton
              icon={Box}
              label={t("toolbar.voxelWall")}
              selected={showTerrainEnabled()}
              onPress={toggleVoxelTerrain}
            />
            <StudioButton
              icon={Layers}
              label={t("toolbar.grid")}
              selected={showGridEnabled()}
              onPress={toggleWorldGrid}
            />
          </>
        )
      }
      <StudioButton
        label={t("toolbar.camPersp")}
        variant="chip"
        size="xs"
        onPress={() => setCameraPreset("persp")}
      />
      <StudioButton
        label={t("toolbar.camTop")}
        variant="chip"
        size="xs"
        onPress={() => setCameraPreset("top")}
      />
      <StudioButton
        label={t("toolbar.camSide")}
        variant="chip"
        size="xs"
        onPress={() => setCameraPreset("side")}
      />
      <StudioButton
        label={
          renderStyle() === "3d"
            ? t("toolbar.style3d")
            : t("toolbar.style2d")
        }
        variant="chip"
        size="xs"
        selected={renderStyle() === "3d"}
        onPress={toggleRenderStyle}
      />
      <IconButton
        icon={Orbit}
        label={t("toolbar.camFocus")}
        onPress={focusCameraOnEmitter}
      />
    </Surface>
  );
}
