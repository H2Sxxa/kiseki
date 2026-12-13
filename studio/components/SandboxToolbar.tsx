import {
  Box,
  Crosshair,
  Layers,
  Orbit,
  RotateCcw,
  RotateCw,
} from "nsh-icon-lucide";
import { t } from "nsh/i18n";
import {
  orbitCamera,
  resetStudioCamera,
  studioSnap,
  toggleHomingTarget,
  toggleVoxelTerrain,
  toggleWorldGrid,
} from "../store/studioStore";
import { IconButton, StudioButton, Surface } from "../ui";

export interface SandboxToolbarProps {
  /** Compact icon-only mode when the 3D stage is narrow. */
  compact?: () => boolean;
}

/** Top-left floating pure viewport controls over the 3D stage. */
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
              selected={studioSnap().showTarget}
              onPress={toggleHomingTarget}
            />
            <IconButton
              icon={Box}
              label={t("toolbar.voxelWall")}
              selected={studioSnap().showTerrain}
              onPress={toggleVoxelTerrain}
            />
            <IconButton
              icon={Layers}
              label={t("toolbar.grid")}
              selected={studioSnap().showGrid}
              onPress={toggleWorldGrid}
            />
          </>
        ) : (
          <>
            <StudioButton
              icon={Crosshair}
              label={t("toolbar.entities")}
              selected={studioSnap().showTarget}
              onPress={toggleHomingTarget}
            />
            <StudioButton
              icon={Box}
              label={t("toolbar.voxelWall")}
              selected={studioSnap().showTerrain}
              onPress={toggleVoxelTerrain}
            />
            <StudioButton
              icon={Layers}
              label={t("toolbar.grid")}
              selected={studioSnap().showGrid}
              onPress={toggleWorldGrid}
            />
          </>
        )
      }
      <IconButton
        icon={RotateCcw}
        label={t("toolbar.orbitLeft")}
        onPress={() => orbitCamera(-0.25, 0)}
      />
      <IconButton
        icon={RotateCw}
        label={t("toolbar.orbitRight")}
        onPress={() => orbitCamera(0.25, 0)}
      />
      <IconButton
        icon={Orbit}
        label={t("settings.viewport.reset")}
        onPress={resetStudioCamera}
      />
    </Surface>
  );
}
