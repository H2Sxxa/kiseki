import { locale, View } from "nsh";
import { t } from "nsh/i18n";
import { ButtonGroup, ButtonGroupItem, Icon } from "nsh-m3";
import {
  DARK_MODE,
  DESKTOP_WINDOWS,
  LIGHT_MODE,
} from "nsh-m3/icons/outlined";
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
import {
  SettingsCard,
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
  SettingsSwitchRow,
} from "./SettingsPrimitives";

/** Theme, language, and 3D viewport preferences. */
export function GeneralSettingsSection() {
  const isZh = () => locale().toLowerCase().startsWith("zh");
  return (
    <View style={{ gap: 28 }}>
      <View style={{ gap: 12 }}>
        <SettingsSectionHeader
          title={() => t("settings.general.heading")}
          desc={() => t("settings.general.desc")}
        />
        <SettingsCard>
          <SettingsRow
            title={() => t("settings.general.theme")}
            description={() => t("settings.general.themeDesc")}
          >
            <ButtonGroup variant="connected">
              <ButtonGroupItem
                leadingIcon={<Icon source={DARK_MODE} size={16} />}
                label={t("settings.general.themeDark")}
                selected={themePreference() === "dark"}
                onPress={() => setThemePreference("dark")}
              />
              <ButtonGroupItem
                leadingIcon={<Icon source={LIGHT_MODE} size={16} />}
                label={t("settings.general.themeLight")}
                selected={themePreference() === "light"}
                onPress={() => setThemePreference("light")}
              />
              <ButtonGroupItem
                leadingIcon={<Icon source={DESKTOP_WINDOWS} size={16} />}
                label={t("settings.general.themeSystem")}
                selected={themePreference() === "system"}
                onPress={() => setThemePreference("system")}
              />
            </ButtonGroup>
          </SettingsRow>

          <SettingsDivider />

          <SettingsRow
            title={() => t("settings.general.language")}
            description={() => t("settings.general.languageDesc")}
          >
            <ButtonGroup variant="connected">
              <ButtonGroupItem
                label="简体中文"
                selected={isZh()}
                onPress={() => setLocalePreference("zh-CN")}
              />
              <ButtonGroupItem
                label="English"
                selected={!isZh()}
                onPress={() => setLocalePreference("en-US")}
              />
            </ButtonGroup>
          </SettingsRow>
        </SettingsCard>
      </View>

      <View style={{ gap: 12 }}>
        <SettingsSectionHeader
          title={() => t("settings.viewport.heading")}
          desc={() => t("settings.viewport.desc")}
        />
        <SettingsCard>
          <SettingsRow
            title={() => t("settings.viewport.renderStyle")}
            description={() => t("settings.viewport.renderStyleDesc")}
          >
            <ButtonGroup variant="connected">
              <ButtonGroupItem
                label={t("settings.viewport.style3d")}
                selected={renderStyle() === "3d"}
                onPress={() => setRenderStyle("3d")}
              />
              <ButtonGroupItem
                label={t("settings.viewport.style2d")}
                selected={renderStyle() === "2d"}
                onPress={() => setRenderStyle("2d")}
              />
            </ButtonGroup>
          </SettingsRow>

          <SettingsDivider />

          <SettingsSwitchRow
            label={t("settings.viewport.autoOrbit")}
            description={t("settings.viewport.autoOrbitDesc")}
            checked={autoOrbitEnabled()}
            onChange={setAutoOrbit}
          />

          <SettingsDivider />

          <SettingsSwitchRow
            label={t("settings.viewport.grid")}
            description={t("settings.viewport.gridDesc")}
            checked={showGridEnabled()}
            onChange={setShowGrid}
          />
        </SettingsCard>
      </View>
    </View>
  );
}
