import { View } from "nsh";
import { t } from "nsh/i18n";
import {
  isEditorOpen,
  isExecWidgetVisible,
  isFileTreeOpen,
  isPlayerOpen,
  isSandboxWidgetVisible,
  isTimelineVisible,
  toggleEditorPanel,
  toggleExecWidget,
  toggleFileTreePanel,
  togglePlayerPanel,
  toggleSandboxWidget,
  toggleTimelineDock,
} from "../../store/studioStore";
import { StudioSwitch, Surface } from "../../ui";
import { SettingsDivider, SettingsSectionHeader } from "./SettingsPrimitives";

/** Panel and HUD overlay visibility toggles. */
export function WidgetsSettingsSection() {
  return (
    <View style={{ gap: 12 }}>
      <SettingsSectionHeader
        title={() => t("settings.widgets.heading")}
        desc={() => t("settings.widgets.desc")}
      />

      <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
        <StudioSwitch
          label={t("settings.widgets.fileTree")}
          description={t("settings.widgets.fileTreeDesc")}
          checked={isFileTreeOpen()}
          onChange={() => toggleFileTreePanel()}
        />
        <SettingsDivider />
        <StudioSwitch
          label={t("settings.widgets.editor")}
          description={t("settings.widgets.editorDesc")}
          checked={isEditorOpen()}
          onChange={() => toggleEditorPanel()}
        />
        <SettingsDivider />
        <StudioSwitch
          label={t("settings.widgets.player")}
          description={t("settings.widgets.playerDesc")}
          checked={isPlayerOpen()}
          onChange={() => togglePlayerPanel()}
        />
        <SettingsDivider />
        <StudioSwitch
          label={t("settings.widgets.exec")}
          description={t("settings.widgets.execDesc")}
          checked={isExecWidgetVisible()}
          onChange={() => toggleExecWidget()}
        />
        <SettingsDivider />
        <StudioSwitch
          label={t("settings.widgets.sandbox")}
          description={t("settings.widgets.sandboxDesc")}
          checked={isSandboxWidgetVisible()}
          onChange={() => toggleSandboxWidget()}
        />
        <SettingsDivider />
        <StudioSwitch
          label={t("settings.widgets.timeline")}
          description={t("settings.widgets.timelineDesc")}
          checked={isTimelineVisible()}
          onChange={() => toggleTimelineDock()}
        />
      </Surface>
    </View>
  );
}
