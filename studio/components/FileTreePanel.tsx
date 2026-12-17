import { platform, Scroll, signal, Text, View } from "nsh";
import { Button as BaseButton, Input } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  Upload,
  FileCode,
  FilePlus,
  Globe,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Sparkles,
  Trash2,
} from "nsh-icon-lucide";
import {
  activeDmkIndex,
  activeFileIndex,
  activeShaderIndex,
  activeWorldIndex,
  createNewDmkFile,
  createNewShaderFile,
  createNewWorldFile,
  deleteWorkspaceFile,
  downloadActiveFile,
  importWorkspaceFile,
  duplicateWorkspaceFile,
  type FileSummary,
  refreshWorkspaceFiles,
  renameWorkspaceFile,
  saveWorkspaceFile,
  selectDmkFile,
  setShaderOverride,
  setWorldOverride,
  workspaceFiles,
  workspaceName,
} from "../store/studioStore";
import {
  iconClass,
  IconButton,
  STUDIO_RADIUS,
  StudioContextMenu,
  StudioMenuItem,
  StudioMenuSeparator,
  studioTokens,
  Surface,
} from "../ui";

type ResourceKind = FileSummary["kind"];

interface CategorySpec {
  kind: ResourceKind;
  subdir: string;
  labelKey: "fileTree.spells" | "fileTree.worlds" | "fileTree.shaders";
  icon: typeof FileCode;
  activeDotColor: () => string;
  onCreate: () => void;
}

const CATEGORIES: CategorySpec[] = [
  {
    kind: "dmk",
    subdir: "spells",
    labelKey: "fileTree.spells",
    icon: FileCode,
    activeDotColor: () => studioTokens().accent.primary,
    onCreate: createNewDmkFile,
  },
  {
    kind: "world",
    subdir: "worlds",
    labelKey: "fileTree.worlds",
    icon: Globe,
    activeDotColor: () => "#34d399",
    onCreate: createNewWorldFile,
  },
  {
    kind: "wgsl",
    subdir: "shaders",
    labelKey: "fileTree.shaders",
    icon: Sparkles,
    activeDotColor: () => "#fbbf24",
    onCreate: createNewShaderFile,
  },
];

function displayLabelForFile(file: FileSummary, categorySubdir: string): string {
  const prefix = `${categorySubdir}/`;
  if (file.relPath && file.relPath.startsWith(prefix)) {
    return file.relPath.slice(prefix.length);
  }
  return file.name;
}

/** Categorized `{workspace}/{spells,worlds,shaders}` explorer with componentized popup context menus and inline rename. */
export function FileTreePanel() {
  const expandedSpells = signal(true);
  const expandedWorlds = signal(true);
  const expandedShaders = signal(true);
  const renamingIndex = signal<number | null>(null);
  const renameDraft = signal("");

  const isCategoryExpanded = (kind: ResourceKind) => {
    if (kind === "dmk") return expandedSpells();
    if (kind === "world") return expandedWorlds();
    return expandedShaders();
  };

  const toggleCategory = (kind: ResourceKind) => {
    if (kind === "dmk") expandedSpells.set(!expandedSpells());
    else if (kind === "world") expandedWorlds.set(!expandedWorlds());
    else expandedShaders.set(!expandedShaders());
  };

  const beginRename = (idx: number, currentName: string) => {
    renamingIndex.set(idx);
    renameDraft.set(currentName);
  };

  const cancelRename = () => {
    renamingIndex.set(null);
    renameDraft.set("");
  };

  const commitRename = () => {
    const idx = renamingIndex();
    if (idx === null) return;
    const next = renameDraft().trim();
    renamingIndex.set(null);
    if (next.length > 0) {
      renameWorkspaceFile(idx, next);
    }
  };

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
        <View
          style={{
            flexDirection: "row",
            alignItems: "center",
            gap: 6,
            minWidth: 0,
            flex: 1,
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
          <Text
            class="truncate"
            style={{
              fontSize: 10.5,
              color: studioTokens().text.muted,
              opacity: 0.7,
            }}
          >
            {() => workspaceName()}
          </Text>
        </View>

        <View style={{ flexDirection: "row", alignItems: "center", gap: 2 }}>
          {platform.os === "web" ? (
            <View style={{ flexDirection: "row", gap: 2 }}>
              <IconButton icon={Upload} label={t("fileTree.import")} onPress={importWorkspaceFile} />
              <IconButton icon={Download} label={t("fileTree.download")} onPress={downloadActiveFile} />
            </View>
          ) : null}
          <IconButton
            icon={RefreshCw}
            label={t("fileTree.refresh")}
            onPress={refreshWorkspaceFiles}
          />
        </View>
      </View>

      {/* Categorized Workspace Tree ({workspace}/spells, worlds, shaders) */}
      <StudioContextMenu
        style={{ flex: 1 }}
        trigger={
          <Scroll
            style={{
              flex: 1,
              paddingLeft: 6,
              paddingRight: 6,
              paddingBottom: 10,
            }}
          >
            <View style={{ gap: 8 }}>
              {() => {
                const files = workspaceFiles();
                const dmkCount = files.filter((f) => f.kind === "dmk").length;
                const curFile = activeFileIndex();
                const curDmk = activeDmkIndex();
                const curWorld = activeWorldIndex();
                const curShader = activeShaderIndex();
                const editIdx = renamingIndex();

                return CATEGORIES.map((cat) => {
                  const expanded = isCategoryExpanded(cat.kind);
                  const items = files
                    .map((file, idx) => ({ file, idx }))
                    .filter((entry) => entry.file.kind === cat.kind);

                  return (
                    <View style={{ gap: 2 }}>
                      {/* Category Header with scoped popup context menu */}
                      <StudioContextMenu
                        trigger={
                          <View
                            style={{
                              height: 24,
                              paddingLeft: 4,
                              paddingRight: 2,
                              flexDirection: "row",
                              alignItems: "center",
                              justifyContent: "space-between",
                            }}
                          >
                            <BaseButton
                              onPress={() => toggleCategory(cat.kind)}
                              style={{
                                flex: 1,
                                height: 24,
                                paddingLeft: 2,
                                paddingRight: 4,
                                borderRadius: STUDIO_RADIUS.sm,
                                flexDirection: "row",
                                alignItems: "center",
                                gap: 5,
                              }}
                            >
                              <Icon
                                icon={expanded ? ChevronDown : ChevronRight}
                                size={12}
                                strokeWidth={2}
                                class={iconClass("muted")}
                              />
                              <Icon
                                icon={cat.icon}
                                size={12.5}
                                strokeWidth={1.8}
                                class={iconClass("secondary")}
                              />
                              <Text
                                style={{
                                  fontSize: 11,
                                  fontWeight: "600",
                                  letterSpacing: 0.4,
                                  color: studioTokens().text.secondary,
                                }}
                              >
                                {t(cat.labelKey)}
                              </Text>
                              <Text
                                style={{
                                  fontSize: 10,
                                  color: studioTokens().text.muted,
                                  marginLeft: 2,
                                }}
                              >
                                {`${items.length}`}
                              </Text>
                            </BaseButton>

                            <IconButton
                              icon={Plus}
                              label={
                                cat.kind === "dmk"
                                  ? t("editor.newFile")
                                  : cat.kind === "world"
                                    ? t("editor.newWorld")
                                    : t("editor.newShader")
                              }
                              onPress={cat.onCreate}
                            />
                          </View>
                        }
                      >
                        <StudioMenuItem
                          icon={
                            cat.kind === "dmk"
                              ? FilePlus
                              : cat.kind === "world"
                                ? Globe
                                : Sparkles
                          }
                          label={
                            cat.kind === "dmk"
                              ? t("fileTree.menu.newSpell")
                              : cat.kind === "world"
                                ? t("fileTree.menu.newWorld")
                                : t("fileTree.menu.newShader")
                          }
                          onSelect={cat.onCreate}
                        />
                        <StudioMenuSeparator />
                        <StudioMenuItem
                          icon={RefreshCw}
                          label={t("fileTree.menu.refresh")}
                          onSelect={refreshWorkspaceFiles}
                        />
                      </StudioContextMenu>

                      {/* Category File Rows */}
                      {expanded ? (
                        items.length === 0 ? (
                          <View
                            style={{
                              height: 24,
                              paddingLeft: 26,
                              justifyContent: "center",
                            }}
                          >
                            <Text
                              style={{
                                fontSize: 11,
                                color: studioTokens().text.muted,
                                opacity: 0.7,
                              }}
                            >
                              {t("fileTree.emptyCategory")}
                            </Text>
                          </View>
                        ) : (
                          items.map(({ file, idx }) => {
                            const isFocused = idx === curFile;
                            const isSimActive =
                              idx === curDmk ||
                              idx === curWorld ||
                              idx === curShader;
                            const isRenaming = editIdx === idx;
                            const isLastDmk =
                              file.kind === "dmk" && dmkCount <= 1;
                            const isActiveWorld = idx === curWorld;
                            const isActiveShader = idx === curShader;
                            const label = displayLabelForFile(file, cat.subdir);

                            if (isRenaming) {
                              return (
                                <View
                                  style={{
                                    height: 28,
                                    paddingLeft: 18,
                                    paddingRight: 6,
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: 6,
                                  }}
                                >
                                  <Icon
                                    icon={cat.icon}
                                    size={13}
                                    strokeWidth={1.8}
                                    class={iconClass("primary")}
                                  />
                                  <Input
                                    value={renameDraft()}
                                    autoFocus
                                    selectTextOnFocus
                                    submitBehavior="submit"
                                    onChange={({ value }) =>
                                      renameDraft.set(value)
                                    }
                                    onKeyDown={(e) => {
                                      if (e.key === "Escape") cancelRename();
                                      else if (e.key === "Enter")
                                        commitRename();
                                    }}
                                    onSubmit={commitRename}
                                    onBlur={commitRename}
                                    style={{
                                      flex: 1,
                                      height: 22,
                                      fontSize: 12,
                                      color: studioTokens().text.primary,
                                      backgroundColor:
                                        studioTokens().surface.dim,
                                      borderRadius: 4,
                                      paddingLeft: 6,
                                      paddingRight: 6,
                                    }}
                                  />
                                </View>
                              );
                            }

                            return (
                              <StudioContextMenu
                                trigger={
                                  <View
                                    style={{
                                      position: "relative",
                                      flexDirection: "row",
                                      alignItems: "center",
                                    }}
                                  >
                                    {isFocused ? (
                                      <View
                                        style={{
                                          position: "absolute",
                                          left: 2,
                                          top: 6,
                                          bottom: 6,
                                          width: 2,
                                          borderRadius: 1,
                                          backgroundColor:
                                            studioTokens().accent.primary,
                                        }}
                                      />
                                    ) : null}
                                    <BaseButton
                                      selected={isFocused}
                                      onPress={() => selectDmkFile(idx)}
                                      style={{
                                        flex: 1,
                                        height: 27,
                                        paddingLeft: 18,
                                        paddingRight: 8,
                                        borderRadius: STUDIO_RADIUS.sm,
                                        flexDirection: "row",
                                        alignItems: "center",
                                        justifyContent: "space-between",
                                        gap: 6,
                                        backgroundColor: isFocused
                                          ? studioTokens().accent
                                              .primaryContainer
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
                                          icon={cat.icon}
                                          size={13}
                                          strokeWidth={1.8}
                                          class={
                                            isFocused
                                              ? iconClass("onPrimaryContainer")
                                              : isSimActive
                                                ? iconClass("primary")
                                                : iconClass("secondary")
                                          }
                                        />
                                        <Text
                                          class="truncate"
                                          style={{
                                            flex: 1,
                                            fontSize: 12,
                                            fontWeight: isFocused
                                              ? "600"
                                              : isSimActive
                                                ? "500"
                                                : "400",
                                            color: isFocused
                                              ? studioTokens().accent
                                                  .onPrimaryContainer
                                              : isSimActive
                                                ? studioTokens().text.primary
                                                : studioTokens().text.secondary,
                                          }}
                                        >
                                          {label}
                                        </Text>
                                      </View>

                                      {/* Quiet status indicators: dirty dot + active simulation dot */}
                                      {file.dirty || isSimActive ? (
                                        <View
                                          style={{
                                            flexDirection: "row",
                                            alignItems: "center",
                                            gap: 5,
                                            flexShrink: 0,
                                          }}
                                        >
                                          {file.dirty ? (
                                            <View
                                              style={{
                                                width: 5,
                                                height: 5,
                                                borderRadius: 2.5,
                                                backgroundColor:
                                                  studioTokens().text.muted,
                                              }}
                                            />
                                          ) : null}
                                          {isSimActive ? (
                                            <View
                                              style={{
                                                width: 6,
                                                height: 6,
                                                borderRadius: 3,
                                                backgroundColor:
                                                  cat.activeDotColor(),
                                              }}
                                            />
                                          ) : null}
                                        </View>
                                      ) : null}
                                    </BaseButton>
                                  </View>
                                }
                              >
                                <StudioMenuItem
                                  icon={Play}
                                  label={t("fileTree.menu.open")}
                                  onSelect={() => selectDmkFile(idx)}
                                />
                                {file.kind === "world" && !isActiveWorld ? (
                                  <StudioMenuItem
                                    icon={Globe}
                                    label={t("fileTree.menu.setActiveWorld")}
                                    onSelect={() => setWorldOverride(idx)}
                                  />
                                ) : null}
                                {file.kind === "wgsl" && !isActiveShader ? (
                                  <StudioMenuItem
                                    icon={Sparkles}
                                    label={t("fileTree.menu.setActiveShader")}
                                    onSelect={() => setShaderOverride(idx)}
                                  />
                                ) : null}
                                {file.kind === "wgsl" && isActiveShader ? (
                                  <StudioMenuItem
                                    icon={RotateCcw}
                                    label={t("fileTree.menu.useBuiltinShader")}
                                    onSelect={() => setShaderOverride(-1)}
                                  />
                                ) : null}
                                <StudioMenuSeparator />
                                <StudioMenuItem
                                  icon={Save}
                                  label={t("fileTree.menu.save")}
                                  disabled={!file.dirty}
                                  onSelect={() => saveWorkspaceFile(idx)}
                                />
                                <StudioMenuItem
                                  icon={Pencil}
                                  label={t("fileTree.menu.rename")}
                                  onSelect={() => beginRename(idx, file.name)}
                                />
                                <StudioMenuItem
                                  icon={Copy}
                                  label={t("fileTree.menu.duplicate")}
                                  onSelect={() => duplicateWorkspaceFile(idx)}
                                />
                                <StudioMenuSeparator />
                                <StudioMenuItem
                                  icon={Trash2}
                                  label={t("fileTree.menu.delete")}
                                  destructive
                                  disabled={isLastDmk}
                                  onSelect={() => deleteWorkspaceFile(idx)}
                                />
                              </StudioContextMenu>
                            );
                          })
                        )
                      ) : null}
                    </View>
                  );
                });
              }}
            </View>
          </Scroll>
        }
      >
        <StudioMenuItem
          icon={FilePlus}
          label={t("fileTree.menu.newSpell")}
          onSelect={createNewDmkFile}
        />
        <StudioMenuItem
          icon={Globe}
          label={t("fileTree.menu.newWorld")}
          onSelect={createNewWorldFile}
        />
        <StudioMenuItem
          icon={Sparkles}
          label={t("fileTree.menu.newShader")}
          onSelect={createNewShaderFile}
        />
        <StudioMenuSeparator />
        <StudioMenuItem
          icon={RefreshCw}
          label={t("fileTree.menu.refresh")}
          onSelect={refreshWorkspaceFiles}
        />
      </StudioContextMenu>
    </Surface>
  );
}
