import { Scroll, signal, Text, View } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  ChevronDown,
  ChevronRight,
  FileCode,
  FilePlus,
  Folder,
  FolderOpen,
  Globe,
  Save,
  Sparkles,
} from "nsh-icon-lucide";
import {
  activeDmkIndex,
  activeFileIndex,
  activeShaderIndex,
  activeWorldIndex,
  createNewDmkFile,
  createNewShaderFile,
  createNewWorldFile,
  saveActiveDmkFile,
  selectDmkFile,
  workspaceFiles,
} from "../store/studioStore";
import { iconClass, IconButton, STUDIO_RADIUS, studioTokens, Surface } from "../ui";

/** Independent VS Code-style File Tree Explorer widget for managing `.dmk` spell cards. */
export function FileTreePanel() {
  const folderExpanded = signal(true);

  return (
    <Surface
      variant="panel"
      style={{
        flex: 1,
        overflow: "hidden",
      }}
    >
      {/* Explorer Header */}
      <View
        style={{
          height: 36,
          paddingLeft: 12,
          paddingRight: 8,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <Text
          style={{
            fontSize: 10.5,
            fontWeight: "600",
            letterSpacing: 0.7,
            color: studioTokens().text.muted,
          }}
        >
          {() => t("fileTree.explorer")}
        </Text>

        <View style={{ flexDirection: "row", alignItems: "center", gap: 2 }}>
          <IconButton
            icon={FilePlus}
            label={t("editor.newFile")}
            onPress={createNewDmkFile}
          />
          <IconButton
            icon={Globe}
            label={t("editor.newWorld")}
            onPress={createNewWorldFile}
          />
          <IconButton
            icon={Sparkles}
            label={t("editor.newShader")}
            onPress={createNewShaderFile}
          />
          <IconButton
            icon={Save}
            label={t("nav.save")}
            onPress={saveActiveDmkFile}
          />
        </View>
      </View>

      {/* Collapsible Workspace Tree */}
      <Scroll
        style={{ flex: 1, paddingLeft: 6, paddingRight: 6, paddingBottom: 8 }}
      >
        <View style={{ gap: 2 }}>
          {/* Root folder row: assets/ */}
          <BaseButton
            onPress={() => folderExpanded.set(!folderExpanded())}
            style={{
              height: 26,
              paddingLeft: 6,
              paddingRight: 8,
              borderRadius: STUDIO_RADIUS.sm,
              flexDirection: "row",
              alignItems: "center",
              justifyContent: "space-between",
            }}
          >
            <View
              style={{
                flexDirection: "row",
                alignItems: "center",
                gap: 5,
              }}
            >
              <Icon
                icon={folderExpanded() ? ChevronDown : ChevronRight}
                size={13}
                strokeWidth={1.9}
                class={iconClass("muted")}
              />
              <Icon
                icon={folderExpanded() ? FolderOpen : Folder}
                size={14}
                strokeWidth={1.8}
                class={iconClass("primary")}
              />
              <Text
                style={{
                  fontSize: 12,
                  fontWeight: "600",
                  color: studioTokens().text.primary,
                }}
              >
                assets
              </Text>
            </View>
            <Text style={{ fontSize: 10.5, color: studioTokens().text.muted }}>
              {() => `${workspaceFiles().length}`}
            </Text>
          </BaseButton>

          {/* Indented .dmk / .world file items (bound ONLY to low-frequency workspace signals) */}
          {() => {
            if (!folderExpanded()) return null;
            const curFile = activeFileIndex();
            const curDmk = activeDmkIndex();
            const curWorld = activeWorldIndex();
            const curShader = activeShaderIndex();
            return workspaceFiles().map((f, idx) => {
              const isFocused = idx === curFile;
              const isPairedActive =
                idx === curDmk || idx === curWorld || idx === curShader;
              return (
                <BaseButton
                  selected={isFocused}
                  onPress={() => selectDmkFile(idx)}
                  style={{
                    height: 28,
                    paddingLeft: 24,
                    paddingRight: 8,
                    borderRadius: STUDIO_RADIUS.sm,
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 6,
                    backgroundColor: isFocused
                      ? studioTokens().accent.primaryContainer
                      : "transparent",
                  }}
                >
                  <View
                    style={{
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 7,
                      flex: 1,
                      minWidth: 0,
                      overflow: "hidden",
                    }}
                  >
                    <Icon
                      icon={
                        f.kind === "world"
                          ? Globe
                          : f.kind === "wgsl"
                            ? Sparkles
                            : FileCode
                      }
                      size={13.5}
                      strokeWidth={1.8}
                      class={
                        isFocused
                          ? iconClass("onPrimaryContainer")
                          : isPairedActive
                            ? iconClass("primary")
                            : iconClass("secondary")
                      }
                    />
                    <Text
                      class="truncate"
                      style={{
                        flex: 1,
                        fontSize: 12,
                        fontWeight: isFocused || isPairedActive ? "600" : "400",
                        color: isFocused
                          ? studioTokens().accent.onPrimaryContainer
                          : isPairedActive
                            ? studioTokens().text.primary
                            : studioTokens().text.secondary,
                      }}
                    >
                      {f.name}
                    </Text>
                  </View>

                  <View
                    style={{
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 5,
                      flexShrink: 0,
                    }}
                  >
                    {f.dirty ? (
                      <View
                        style={{
                          width: 6,
                          height: 6,
                          borderRadius: 3,
                          backgroundColor: studioTokens().accent.primary,
                        }}
                      />
                    ) : null}
                    {isPairedActive ? (
                      <View
                        style={{
                          paddingLeft: 5,
                          paddingRight: 5,
                          paddingTop: 1,
                          paddingBottom: 1,
                          borderRadius: 4,
                          backgroundColor: isFocused
                            ? studioTokens().surface.high
                            : studioTokens().accent.primaryContainer,
                        }}
                      >
                        <Text
                          style={{
                            fontSize: 9.5,
                            fontWeight: "600",
                            color: isFocused
                              ? studioTokens().accent.primary
                              : studioTokens().accent.onPrimaryContainer,
                          }}
                        >
                          {t("fileTree.active")}
                        </Text>
                      </View>
                    ) : (
                      <Text
                        style={{
                          fontSize: 10,
                          color: studioTokens().text.muted,
                        }}
                      >
                        {`${f.lines}L`}
                      </Text>
                    )}
                  </View>
                </BaseButton>
              );
            });
          }}
        </View>
      </Scroll>
    </Surface>
  );
}
