import { colorScheme, Image, platform, Scroll, Text, View } from "nsh";
import { t } from "nsh/i18n";
import {
  Button,
  Icon,
  IconButton,
  List,
  ListItem,
  M3,
  ThemeToggleButton,
  Tooltip,
} from "nsh-m3";
import {
  CLOSE,
  FOLDER,
  FOLDER_OPEN,
  MENU_BOOK,
  PLAY_ARROW,
  SETTINGS,
} from "nsh-m3/icons/outlined";
import kisekiLogo from "../assets/kiseki.png";
import {
  navigateTo,
  openDemoWorkspace,
  openWorkspaceAt,
  pickAndCreateWorkspace,
  pickAndOpenWorkspace,
  recentWorkspaces,
  removeRecentWorkspace,
  setThemePreference,
} from "../store/studioStore";

/** Minimal centered workspace welcome screen. */
export function WelcomePage() {
  const isDesktop = platform.os !== "web";

  return (
    <View style={{ flex: 1, overflow: "hidden" }}>
      {/* Top-right utility actions */}
      <View
        style={{
          flexDirection: "row",
          justifyContent: "flex-end",
          alignItems: "center",
          gap: 6,
          paddingTop: 14,
          paddingRight: 16,
        }}
      >
        <Tooltip text={t("nav.docs")} placement="bottom">
          <IconButton
            accessibilityLabel={t("nav.docs")}
            variant="text"
            size={34}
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
          <Tooltip text={t("nav.theme")} placement="bottom">
            <ThemeToggleButton accessibilityLabel={t("nav.theme")} size={34} />
          </Tooltip>
        </View>
        <Tooltip text={t("nav.settings")} placement="bottom">
          <IconButton
            accessibilityLabel={t("nav.settings")}
            variant="text"
            size={34}
            onPress={() => navigateTo("settings")}
          >
            <Icon source={SETTINGS} size={18} />
          </IconButton>
        </Tooltip>
      </View>

      <Scroll
        style={{ flex: 1 }}
        contentStyle={{
          flexGrow: 1,
          alignItems: "center",
          justifyContent: "center",
          paddingHorizontal: 32,
          paddingBottom: 56,
        }}
      >
        <View
          style={{
            width: "100%",
            maxWidth: 420,
            alignItems: "center",
            gap: 24,
          }}
        >
          {/* Large Centered Brand Logo */}
          <View style={{ alignItems: "center", gap: 8 }}>
            <Image
              src={kisekiLogo}
              accessibilityLabel="Kiseki Studio"
              style={{
                width: 280,
                height: 141,
              }}
            />

            <Text
              class="text-m3-on-surface-variant"
              style={{
                ...M3.typography("titleSmall"),
                letterSpacing: 1.4,
              }}
            >
              STUDIO
            </Text>
          </View>

          {/* Single Primary Action + Quiet Secondary Links */}
          <View style={{ alignItems: "center", gap: 10 }}>
            {isDesktop ? (
              <>
                <Button
                  variant="filled"
                  size="small"
                  leadingIcon={<Icon source={FOLDER_OPEN} size={18} />}
                  label={t("welcome.openFolder")}
                  onPress={pickAndOpenWorkspace}
                />
                <View style={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
                  <Button
                    variant="text"
                    size="extraSmall"
                    label={t("welcome.createFolder")}
                    onPress={pickAndCreateWorkspace}
                  />
                  <Text class="text-m3-on-surface-variant" style={{ fontSize: 12 }}>
                    ·
                  </Text>
                  <Button
                    variant="text"
                    size="extraSmall"
                    label={t("welcome.tryDemo")}
                    onPress={openDemoWorkspace}
                  />
                </View>
              </>
            ) : (
              <Button
                variant="filled"
                size="small"
                leadingIcon={<Icon source={PLAY_ARROW} size={18} />}
                label={t("welcome.tryDemo")}
                onPress={openDemoWorkspace}
              />
            )}
          </View>

          {/* Quiet Recent Workspaces List */}
          {() => {
            const list = recentWorkspaces();
            if (list.length === 0) return null;
            return (
              <View style={{ width: "100%", gap: 8, marginTop: 8 }}>
                <Text
                  class="text-m3-on-surface-variant"
                  style={{ ...M3.typography("labelMedium"), paddingLeft: 4 }}
                >
                  {() => t("welcome.recent")}
                </Text>
                <List variant="segmented">
                  {list.slice(0, 4).map((item) => (
                    <ListItem
                      leading={
                        <Icon
                          source={FOLDER}
                          size={18}
                          class="text-m3-primary"
                        />
                      }
                      headline={item.name}
                      supportingText={
                        item.exists
                          ? item.path
                          : t("welcome.missingDir", { path: item.path })
                      }
                      disabled={!item.exists}
                      trailing={
                        <Tooltip text={t("welcome.removeRecent")} placement="left">
                          <IconButton
                            accessibilityLabel={t("welcome.removeRecent")}
                            variant="text"
                            size={28}
                            onPress={() => removeRecentWorkspace(item.path)}
                          >
                            <Icon source={CLOSE} size={15} />
                          </IconButton>
                        </Tooltip>
                      }
                      onPress={() => {
                        if (item.exists) openWorkspaceAt(item.path);
                      }}
                    />
                  ))}
                </List>
              </View>
            );
          }}
        </View>
      </Scroll>
    </View>
  );
}
