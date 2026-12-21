import { t } from "nsh/i18n";
import {
  Button,
  Divider,
  Icon,
  IconButton,
  Menu,
  MenuDivider,
  MenuItem,
  Toolbar,
  Tooltip,
} from "nsh-m3";
import {
  CENTER_FOCUS_STRONG,
  GRID_ON,
  MY_LOCATION,
  VIDEOCAM,
  VIEW_IN_AR,
} from "nsh-m3/icons/outlined";
import {
  focusCameraOnEmitter,
  renderStyle,
  setCameraPreset,
  showEmitterEnabled,
  showGridEnabled,
  showTargetEnabled,
  showTerrainEnabled,
  toggleEmitterAnchor,
  toggleHomingTarget,
  toggleRenderStyle,
  toggleVoxelTerrain,
  toggleWorldGrid,
} from "../store/studioStore";

/** Compact top-left floating M3E Toolbar for viewport layers, camera menu, and 3D/2D mode. */
export function SandboxToolbar() {
  return (
    <Toolbar
      variant="floating"
      color="standard"
      accessibilityLabel="Viewport controls"
      style={{
        minHeight: 42,
        paddingHorizontal: 6,
        paddingVertical: 4,
        gap: 2,
      }}
    >
      <Tooltip text={t("toolbar.entities")} placement="bottom">
        <IconButton
          accessibilityLabel={t("toolbar.entities")}
          variant="tonal"
          size={32}
          selected={showTargetEnabled()}
          onPress={toggleHomingTarget}
        >
          <Icon source={MY_LOCATION} size={17} />
        </IconButton>
      </Tooltip>
      <Tooltip text={t("toolbar.voxelWall")} placement="bottom">
        <IconButton
          accessibilityLabel={t("toolbar.voxelWall")}
          variant="tonal"
          size={32}
          selected={showTerrainEnabled()}
          onPress={toggleVoxelTerrain}
        >
          <Icon source={VIEW_IN_AR} size={17} />
        </IconButton>
      </Tooltip>
      <Tooltip text={t("toolbar.grid")} placement="bottom">
        <IconButton
          accessibilityLabel={t("toolbar.grid")}
          variant="tonal"
          size={32}
          selected={showGridEnabled()}
          onPress={toggleWorldGrid}
        >
          <Icon source={GRID_ON} size={17} />
        </IconButton>
      </Tooltip>
      <Tooltip text={t("playerMenu.emitterAnchor")} placement="bottom">
        <IconButton
          accessibilityLabel={t("playerMenu.emitterAnchor")}
          variant="tonal"
          size={32}
          selected={showEmitterEnabled()}
          onPress={toggleEmitterAnchor}
        >
          <Icon source={CENTER_FOCUS_STRONG} size={17} />
        </IconButton>
      </Tooltip>

      <Divider orientation="vertical" style={{ height: 20, marginHorizontal: 4 }} />

      <Menu
        placement="bottom"
        align="start"
        trigger={
          <IconButton
            accessibilityLabel={t("toolbar.camera")}
            variant="text"
            size={32}
          >
            <Icon source={VIDEOCAM} size={17} />
          </IconButton>
        }
      >
        <MenuItem label={t("toolbar.camPersp")} onSelect={() => setCameraPreset("persp")} />
        <MenuItem label={t("toolbar.camTop")} onSelect={() => setCameraPreset("top")} />
        <MenuItem label={t("toolbar.camSide")} onSelect={() => setCameraPreset("side")} />
        <MenuDivider />
        <MenuItem
          leadingIcon={<Icon source={CENTER_FOCUS_STRONG} size={18} />}
          label={t("toolbar.camFocus")}
          onSelect={focusCameraOnEmitter}
        />
      </Menu>

      <Button
        label={
          renderStyle() === "3d"
            ? t("toolbar.style3d")
            : t("toolbar.style2d")
        }
        variant={renderStyle() === "3d" ? "tonal" : "outlined"}
        size={28}
        onPress={toggleRenderStyle}
      />
    </Toolbar>
  );
}
