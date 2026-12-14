import { View } from "nsh";
import { t } from "nsh/i18n";
import {
  editorAutoSave,
  editorFontSize,
  editorIndentGuides,
  editorLineNumbers,
  editorLiveExecHighlight,
  editorParamHints,
  editorSoftWrap,
  setEditorAutoSave,
  setEditorFontSize,
  setEditorIndentGuides,
  setEditorLineNumbers,
  setEditorLiveExecHighlight,
  setEditorParamHints,
  setEditorSoftWrap,
} from "../../store/studioStore";
import { StudioButton, StudioSwitch, Surface } from "../../ui";
import {
  SettingsDivider,
  SettingsRow,
  SettingsSectionHeader,
} from "./SettingsPrimitives";

const FONT_SIZE_OPTIONS = [11, 12, 13, 14, 16];

/** Code editor typography, save behavior, and live LSP hints settings. */
export function EditorSettingsSection() {
  return (
    <View style={{ gap: 12 }}>
      <SettingsSectionHeader
        title={() => t("settings.editor.heading")}
        desc={() => t("settings.editor.desc")}
      />

      <Surface variant="inset" style={{ padding: 18, gap: 14 }}>
        <StudioSwitch
          label={t("settings.editor.autoSave")}
          description={t("settings.editor.autoSaveDesc")}
          checked={editorAutoSave()}
          onChange={setEditorAutoSave}
        />

        <SettingsDivider />

        <SettingsRow
          title={() => t("settings.editor.fontSize")}
          description={() => t("settings.editor.fontSizeDesc")}
        >
          {FONT_SIZE_OPTIONS.map((sz) => (
            <StudioButton
              label={`${sz}px`}
              variant="chip"
              size="xs"
              selected={editorFontSize() === sz}
              onPress={() => setEditorFontSize(sz)}
            />
          ))}
        </SettingsRow>

        <SettingsDivider />

        <StudioSwitch
          label={t("settings.editor.softWrap")}
          description={t("settings.editor.softWrapDesc")}
          checked={editorSoftWrap()}
          onChange={setEditorSoftWrap}
        />

        <SettingsDivider />

        <StudioSwitch
          label={t("settings.editor.lineNumbers")}
          description={t("settings.editor.lineNumbersDesc")}
          checked={editorLineNumbers()}
          onChange={setEditorLineNumbers}
        />

        <SettingsDivider />

        <StudioSwitch
          label={t("settings.editor.indentGuides")}
          description={t("settings.editor.indentGuidesDesc")}
          checked={editorIndentGuides()}
          onChange={setEditorIndentGuides}
        />

        <SettingsDivider />

        <StudioSwitch
          label={t("settings.editor.liveHighlight")}
          description={t("settings.editor.liveHighlightDesc")}
          checked={editorLiveExecHighlight()}
          onChange={setEditorLiveExecHighlight}
        />

        <SettingsDivider />

        <StudioSwitch
          label={t("settings.editor.paramHints")}
          description={t("settings.editor.paramHintsDesc")}
          checked={editorParamHints()}
          onChange={setEditorParamHints}
        />
      </Surface>
    </View>
  );
}
