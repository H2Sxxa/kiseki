import { locale, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Fonts } from "nsh-fonts";
import {
  ButtonGroup,
  ButtonGroupItem,
  Combobox,
  Icon,
  type SelectItemContext,
  type SelectOption,
} from "nsh-m3";
import {
  CHECK,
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
  setUiFallbackFontPreference,
  setUiFontPreference,
  showGridEnabled,
  themePreference,
  UI_FONT_GOOGLE_SANS_FLEX,
  UI_FONT_SYSTEM,
  uiFallbackFontPreference,
  uiFontPreference,
} from "../../store/studioStore";
import { BUNDLED_GOOGLE_SANS_FLEX_FAMILY } from "../../ui/typography";
import {
  SettingsCard,
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
  SettingsSwitchRow,
} from "./SettingsPrimitives";

let cachedSystemFonts: string[] | null = null;

function getSystemFonts(): string[] {
  if (cachedSystemFonts !== null) return cachedSystemFonts;
  cachedSystemFonts = Fonts.available() ? Fonts.families() : [];
  return cachedSystemFonts;
}

function previewFamilyForOption(value: string): string | undefined {
  if (value === UI_FONT_SYSTEM) return undefined;
  if (value === UI_FONT_GOOGLE_SANS_FLEX) {
    return BUNDLED_GOOGLE_SANS_FLEX_FAMILY;
  }
  return value;
}

function renderFontOption(item: SelectItemContext, sample: string) {
  const previewFamily = previewFamilyForOption(item.value);
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 12,
        width: "100%",
      }}
    >
      <Text
        style={{
          flex: 1,
          minWidth: 0,
          fontSize: 13.5,
          fontWeight: item.selected ? "600" : "400",
          ...(previewFamily ? { fontFamily: previewFamily } : {}),
        }}
      >
        {item.label}
      </Text>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 8,
          flexShrink: 0,
        }}
      >
        <Text
          class={
            item.selected
              ? "text-m3-on-secondary-container"
              : "text-m3-on-surface-variant"
          }
          style={{
            fontSize: 12,
            opacity: 0.78,
            ...(previewFamily ? { fontFamily: previewFamily } : {}),
          }}
        >
          {sample}
        </Text>
        {item.selected ? (
          <Icon source={CHECK} size={18} color="onSecondaryContainer" />
        ) : null}
      </View>
    </View>
  );
}

/** Theme, language, interface fonts, and 3D viewport preferences. */
export function GeneralSettingsSection() {
  const isZh = () => locale().toLowerCase().startsWith("zh");

  function primaryFontOptions(): SelectOption[] {
    return [
      {
        value: UI_FONT_GOOGLE_SANS_FLEX,
        label: t("settings.general.fontGoogleFlex"),
      },
      {
        value: UI_FONT_SYSTEM,
        label: t("settings.general.fontSystem"),
      },
      ...getSystemFonts().map((family) => ({ value: family, label: family })),
    ];
  }

  function fallbackFontOptions(): SelectOption[] {
    return [
      {
        value: UI_FONT_SYSTEM,
        label: t("settings.general.fontSystem"),
      },
      ...getSystemFonts().map((family) => ({ value: family, label: family })),
    ];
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
            <Combobox
              variant="outlined"
              size="compact"
              clearable={false}
              style={{ width: 280 }}
              value={uiFontPreference()}
              options={primaryFontOptions()}
              placeholder={t("settings.general.fontSearchPlaceholder")}
              emptyText={t("settings.general.fontEmpty")}
              renderItem={(item) => renderFontOption(item, "AaBb")}
              onChange={({ value }) => {
                if (value) setUiFontPreference(value);
              }}
            />
          </SettingsRow>

          <SettingsDivider />

          <SettingsRow
            title={() => t("settings.general.fallbackFont")}
            description={() => t("settings.general.fallbackFontDesc")}
          >
            <Combobox
              variant="outlined"
              size="compact"
              clearable={false}
              style={{ width: 280 }}
              value={uiFallbackFontPreference()}
              options={fallbackFontOptions()}
              placeholder={t("settings.general.fontSearchPlaceholder")}
              emptyText={t("settings.general.fontEmpty")}
              renderItem={(item) => renderFontOption(item, "中文")}
              onChange={({ value }) => {
                if (value) setUiFallbackFontPreference(value);
              }}
            />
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
