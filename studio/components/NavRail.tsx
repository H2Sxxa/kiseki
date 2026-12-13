import { View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  Activity,
  Boxes,
  Clock,
  FileCode,
  FolderTree,
  History,
  Moon,
  Orbit,
  Play,
  Save,
  Settings,
  Sun,
} from "nsh-icon-lucide";
import {
  activeRoute,
  isDarkTheme,
  isEditorOpen,
  isExecWidgetVisible,
  isFileTreeOpen,
  isPlayerOpen,
  isSandboxWidgetVisible,
  isTimelineVisible,
  navigateTo,
  saveActiveDmkFile,
  toggleEditorPanel,
  toggleExecWidget,
  toggleFileTreePanel,
  toggleLightDarkTheme,
  togglePlayerPanel,
  toggleSandboxWidget,
  toggleTimelineDock,
} from "../store/studioStore";
import { iconClass, IconButton, studioTokens, Surface } from "../ui";

/** Persistent left 46px navigation rail: route switcher, studio widget toggles, and save action. */
export function NavRail() {
  return (
    <Surface
      variant="panel"
      style={{
        width: 46,
        paddingTop: 10,
        paddingBottom: 10,
        alignItems: "center",
        gap: 6,
      }}
    >
      {/* Brand mark -> return to main Studio page */}
      <View
        onPress={() => navigateTo("studio")}
        style={{
          width: 32,
          height: 32,
          borderRadius: 9,
          backgroundColor: studioTokens().accent.primaryContainer,
          alignItems: "center",
          justifyContent: "center",
          marginBottom: 6,
        }}
      >
        <Icon
          icon={Orbit}
          size={18}
          strokeWidth={1.85}
          label="Kiseki Studio"
          class={iconClass("primary")}
        />
      </View>

      {/* Studio workbench pane & widget toggles */}
      <IconButton
        icon={FolderTree}
        label={t("nav.fileTree")}
        variant="rail"
        selected={activeRoute() === "studio" && isFileTreeOpen()}
        onPress={() => {
          if (activeRoute() !== "studio") {
            navigateTo("studio");
          } else {
            toggleFileTreePanel();
          }
        }}
      />
      <IconButton
        icon={FileCode}
        label={t("nav.editor")}
        variant="rail"
        selected={activeRoute() === "studio" && isEditorOpen()}
        onPress={() => {
          if (activeRoute() !== "studio") {
            navigateTo("studio");
          } else {
            toggleEditorPanel();
          }
        }}
      />
      <IconButton
        icon={Play}
        label={t("nav.player")}
        variant="rail"
        selected={activeRoute() === "studio" && isPlayerOpen()}
        onPress={() => {
          if (activeRoute() !== "studio") {
            navigateTo("studio");
          } else {
            togglePlayerPanel();
          }
        }}
      />
      <IconButton
        icon={Activity}
        label={t("nav.exec")}
        variant="rail"
        selected={activeRoute() === "studio" && isExecWidgetVisible()}
        onPress={() => {
          if (activeRoute() !== "studio") navigateTo("studio");
          toggleExecWidget();
        }}
      />
      <IconButton
        icon={Boxes}
        label={t("nav.sandbox")}
        variant="rail"
        selected={activeRoute() === "studio" && isSandboxWidgetVisible()}
        onPress={() => {
          if (activeRoute() !== "studio") navigateTo("studio");
          toggleSandboxWidget();
        }}
      />
      <IconButton
        icon={Clock}
        label={t("nav.timeline")}
        variant="rail"
        selected={activeRoute() === "studio" && isTimelineVisible()}
        onPress={() => {
          if (activeRoute() !== "studio") navigateTo("studio");
          toggleTimelineDock();
        }}
      />

      {/* Subtle spacer divider between workbench widgets and secondary pages */}
      <View
        style={{
          width: 20,
          height: 1,
          backgroundColor: studioTokens().surface.highest,
          marginTop: 4,
          marginBottom: 4,
        }}
      />

      {/* Secondary pages */}
      <IconButton
        icon={History}
        label={t("nav.replay")}
        variant="rail"
        selected={activeRoute() === "replay"}
        onPress={() => navigateTo("replay")}
      />

      <View style={{ flex: 1 }} />

      <IconButton
        icon={isDarkTheme() ? Sun : Moon}
        label={t("nav.theme")}
        variant="rail"
        onPress={toggleLightDarkTheme}
      />

      <IconButton
        icon={Settings}
        label={t("nav.settings")}
        variant="rail"
        selected={activeRoute() === "settings"}
        onPress={() => navigateTo("settings")}
      />

      <IconButton
        icon={Save}
        label={t("nav.save")}
        variant="rail"
        onPress={saveActiveDmkFile}
      />
    </Surface>
  );
}
