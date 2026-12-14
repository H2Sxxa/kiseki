import { View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  FileCode,
  FolderTree,
  Moon,
  Orbit,
  Play,
  Settings,
  Sun,
} from "nsh-icon-lucide";
import {
  activeRoute,
  isDarkTheme,
  isEditorOpen,
  isFileTreeOpen,
  isPlayerOpen,
  navigateTo,
  toggleEditorPanel,
  toggleFileTreePanel,
  toggleLightDarkTheme,
  togglePlayerPanel,
} from "../store/studioStore";
import { iconClass, IconButton, studioTokens, Surface } from "../ui";

/** Persistent left 46px navigation rail: primary workspace panes, theme toggle, and settings. */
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
          backgroundColor:
            activeRoute() === "studio"
              ? studioTokens().accent.primaryContainer
              : "transparent",
          alignItems: "center",
          justifyContent: "center",
          marginBottom: 4,
        }}
      >
        <Icon
          icon={Orbit}
          size={18}
          strokeWidth={1.9}
          label="Kiseki Studio"
          class={iconClass("primary")}
        />
      </View>

      {/* Primary workspace pane toggles */}
      <IconButton
        icon={FolderTree}
        label={t("nav.fileTree")}
        variant="railToggle"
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
        variant="railToggle"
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
        variant="railToggle"
        selected={activeRoute() === "studio" && isPlayerOpen()}
        onPress={() => {
          if (activeRoute() !== "studio") {
            navigateTo("studio");
          } else {
            togglePlayerPanel();
          }
        }}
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
    </Surface>
  );
}
