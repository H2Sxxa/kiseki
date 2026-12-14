import { locale, View } from "nsh";
import { t } from "nsh/i18n";
import { Monitor, Moon, Sun } from "nsh-icon-lucide";
import {
  autoOrbitEnabled,
  renderStyle,
  setAutoOrbit,
  setLocalePreference,
  setRenderStyle,
  setShowGrid,
  setThemePreference,
  showGridEnabled,
  themePreference,
} from "../../store/studioStore";
import { StudioButton, StudioSwitch, Surface } from "../../ui";
import {
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
} from "./SettingsPrimitives";

/** Theme, language, and 3D viewport preferences. */
export function GeneralSettingsSection() {
  const isZh = () => locale().toLowerCase().startsWith("zh");
  return (
    <View style={{ gap: 22 }}>
      <View style={{ gap: 12 }}>
        <SettingsSectionHeader
          title={() => t("settings.general.heading")}
          desc={() => t("settings.general.desc")}
        />
        <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
          <SettingsRow
            title={() => t("settings.general.theme")}
            description={() => t("settings.general.themeDesc")}
          >
            <StudioButton
              icon={Moon}
              label={t("settings.general.themeDark")}
              variant="chip"
              size="sm"
              selected={themePreference() === "dark"}
              onPress={() => setThemePreference("dark")}
            />
            <StudioButton
              icon={Sun}
              label={t("settings.general.themeLight")}
              variant="chip"
              size="sm"
              selected={themePreference() === "light"}
              onPress={() => setThemePreference("light")}
            />
            <StudioButton
              icon={Monitor}
              label={t("settings.general.themeSystem")}
              variant="chip"
              size="sm"
              selected={themePreference() === "system"}
              onPress={() => setThemePreference("system")}
            />
          </SettingsRow>

          <SettingsDivider />

          <SettingsRow
            title={() => t("settings.general.language")}
            description={() => t("settings.general.languageDesc")}
          >
            <StudioButton
              label="简体中文"
              variant="chip"
              size="sm"
              selected={isZh()}
              onPress={() => setLocalePreference("zh-CN")}
            />
            <StudioButton
              label="English"
              variant="chip"
              size="sm"
              selected={!isZh()}
              onPress={() => setLocalePreference("en-US")}
            />
          </SettingsRow>
        </Surface>
      </View>

      <View style={{ gap: 12 }}>
        <SettingsSectionHeader
          title={() => t("settings.viewport.heading")}
          desc={() => t("settings.viewport.desc")}
        />
        <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
          <SettingsRow
            title={() => t("settings.viewport.renderStyle")}
            description={() => t("settings.viewport.renderStyleDesc")}
          >
            <StudioButton
              label={t("settings.viewport.style3d")}
              variant="chip"
              size="sm"
              selected={renderStyle() === "3d"}
              onPress={() => setRenderStyle("3d")}
            />
            <StudioButton
              label={t("settings.viewport.style2d")}
              variant="chip"
              size="sm"
              selected={renderStyle() === "2d"}
              onPress={() => setRenderStyle("2d")}
            />
          </SettingsRow>

          <SettingsDivider />

          <StudioSwitch
            label={t("settings.viewport.autoOrbit")}
            description={t("settings.viewport.autoOrbitDesc")}
            checked={autoOrbitEnabled()}
            onChange={setAutoOrbit}
          />

          <SettingsDivider />

          <StudioSwitch
            label={t("settings.viewport.grid")}
            description={t("settings.viewport.gridDesc")}
            checked={showGridEnabled()}
            onChange={setShowGrid}
          />
        </Surface>
      </View>
    </View>
  );
}
