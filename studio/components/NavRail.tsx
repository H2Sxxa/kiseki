import { colorScheme, View } from "nsh";
import { t } from "nsh/i18n";
import { Card, Icon, IconButton, ThemeToggleButton, Tooltip } from "nsh-m3";
import {
  ACCOUNT_TREE,
  CODE,
  EXPLORE,
  MENU_BOOK,
  PLAY_ARROW,
  SETTINGS,
} from "nsh-m3/icons/outlined";
import {
  activeRoute,
  isEditorOpen,
  isFileTreeOpen,
  isPlayerOpen,
  navigateTo,
  setThemePreference,
  toggleEditorPanel,
  toggleFileTreePanel,
  togglePlayerPanel,
} from "../store/studioStore";

/** Persistent left navigation rail: primary workspace panes, theme toggle, and settings. */
export function NavRail() {
  return (
    <Card
      variant="filled"
      containerColor="surfaceContainerLow"
      shape="none"
      elevation={0}
      style={{
        width: 50,
        paddingTop: 10,
        paddingBottom: 10,
        alignItems: "center",
        gap: 6,
      }}
    >
      {/* Brand mark -> return to main Studio page */}
      <Tooltip text="Kiseki Studio" placement="right">
        <IconButton
          accessibilityLabel="Kiseki Studio"
          variant={activeRoute() === "studio" ? "tonal" : "text"}
          size={34}
          shape="square"
          onPress={() => navigateTo("studio")}
        >
          <Icon source={EXPLORE} size={20} />
        </IconButton>
      </Tooltip>

      {/* Primary workspace pane toggles */}
      <Tooltip text={t("nav.fileTree")} placement="right">
        <IconButton
          accessibilityLabel={t("nav.fileTree")}
          variant="tonal"
          size={34}
          selected={activeRoute() === "studio" && isFileTreeOpen()}
          onPress={() => {
            if (activeRoute() !== "studio") {
              navigateTo("studio");
            } else {
              toggleFileTreePanel();
            }
          }}
        >
          <Icon source={ACCOUNT_TREE} size={18} />
        </IconButton>
      </Tooltip>

      <Tooltip text={t("nav.editor")} placement="right">
        <IconButton
          accessibilityLabel={t("nav.editor")}
          variant="tonal"
          size={34}
          selected={activeRoute() === "studio" && isEditorOpen()}
          onPress={() => {
            if (activeRoute() !== "studio") {
              navigateTo("studio");
            } else {
              toggleEditorPanel();
            }
          }}
        >
          <Icon source={CODE} size={18} />
        </IconButton>
      </Tooltip>

      <Tooltip text={t("nav.player")} placement="right">
        <IconButton
          accessibilityLabel={t("nav.player")}
          variant="tonal"
          size={34}
          selected={activeRoute() === "studio" && isPlayerOpen()}
          onPress={() => {
            if (activeRoute() !== "studio") {
              navigateTo("studio");
            } else {
              togglePlayerPanel();
            }
          }}
        >
          <Icon source={PLAY_ARROW} size={20} />
        </IconButton>
      </Tooltip>

      <View style={{ flex: 1 }} />

      <Tooltip text={t("nav.docs")} placement="right">
        <IconButton
          accessibilityLabel={t("nav.docs")}
          variant="tonal"
          size={34}
          selected={activeRoute() === "docs"}
          onPress={() => navigateTo("docs")}
        >
          <Icon source={MENU_BOOK} size={18} />
        </IconButton>
      </Tooltip>

      <View
        onPressUp={() => {
          queueMicrotask(() => {
            setThemePreference(colorScheme() === "dark" ? "dark" : "light");
          });
        }}
      >
        <Tooltip text={t("nav.theme")} placement="right">
          <ThemeToggleButton accessibilityLabel={t("nav.theme")} size={34} />
        </Tooltip>
      </View>

      <Tooltip text={t("nav.settings")} placement="right">
        <IconButton
          accessibilityLabel={t("nav.settings")}
          variant="tonal"
          size={34}
          selected={activeRoute() === "settings"}
          onPress={() => navigateTo("settings")}
        >
          <Icon source={SETTINGS} size={18} />
        </IconButton>
      </Tooltip>
    </Card>
  );
}
