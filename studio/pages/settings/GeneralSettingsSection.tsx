import { locale, signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Button, ButtonGroup, ButtonGroupItem, Icon } from "nsh-m3";
import {
  DARK_MODE,
  DESKTOP_WINDOWS,
  EXPAND_MORE,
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
  UI_FONT_GOOGLE_SANS_FLEX,
  UI_FONT_SYSTEM,
  uiFallbackFontPreference,
  uiFontPreference,
} from "../../store/studioStore";
import { FontPickerDialog, type FontPickerMode } from "./FontPickerDialog";
import {
  SettingsCard,
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
  SettingsSwitchRow,
} from "./SettingsPrimitives";

/** Theme, language, interface font, and 3D viewport preferences. */
export function GeneralSettingsSection() {
  const isZh = () => locale().toLowerCase().startsWith("zh");
  const fontPickerOpen = signal(false);
  const fontPickerMode = signal<FontPickerMode>("primary");

  function openFontPicker(mode: FontPickerMode) {
    fontPickerMode.set(mode);
    fontPickerOpen.set(true);
  }

  function currentFontLabel(): string {
    const pref = uiFontPreference();
    if (pref === UI_FONT_GOOGLE_SANS_FLEX) {
      return t("settings.general.fontGoogleFlex");
    }
    if (pref === UI_FONT_SYSTEM) {
      return t("settings.general.fontSystem");
    }
    return pref;
  }

  function currentFallbackFontLabel(): string {
    const pref = uiFallbackFontPreference();
    if (pref === UI_FONT_SYSTEM) {
      return t("settings.general.fontSystem");
    }
    return pref;
  }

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

          <SettingsDivider />

          <SettingsRow
            title={() => t("settings.general.font")}
            description={() => t("settings.general.fontDesc")}
          >
            <Button
              variant="outlined"
              label={currentFontLabel()}
              trailingIcon={<Icon source={EXPAND_MORE} size={18} />}
              onPress={() => openFontPicker("primary")}
            />
          </SettingsRow>

          <SettingsDivider />

          <SettingsRow
            title={() => t("settings.general.fallbackFont")}
            description={() => t("settings.general.fallbackFontDesc")}
          >
            <Button
              variant="outlined"
              label={currentFallbackFontLabel()}
              trailingIcon={<Icon source={EXPAND_MORE} size={18} />}
              onPress={() => openFontPicker("fallback")}
            />
          </SettingsRow>
        </SettingsCard>
      </View>

      <FontPickerDialog
        open={fontPickerOpen}
        mode={fontPickerMode}
        onDismiss={() => fontPickerOpen.set(false)}
      />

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
