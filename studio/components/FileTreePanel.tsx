import { platform, Scroll, signal, Text, View } from "nsh";
import { Button as BaseButton, Input } from "nsh/base";
import { t } from "nsh/i18n";
import {
  Button,
  Card,
  ContextMenu,
  Icon,
  IconButton,
  Menu,
  MenuDivider,
  MenuItem,
} from "nsh-m3";
import {
  ADD,
  AUTO_AWESOME,
  CHECK,
  CHEVRON_RIGHT,
  CODE,
  CONTENT_COPY,
  CREATE_NEW_FOLDER,
  DELETE,
  DOWNLOAD,
  EDIT,
  EXPAND_MORE,
  FOLDER,
  FOLDER_OPEN,
  HOME,
  NOTE_ADD,
  PLAY_ARROW,
  PUBLIC,
  REFRESH,
  RESTART_ALT,
  SAVE,
  UPLOAD,
} from "nsh-m3/icons/outlined";
import {
  activeDmkIndex,
  activeFileIndex,
  activeShaderIndex,
  activeWorldIndex,
  closeWorkspace,
  createNewDmkFile,
  createNewShaderFile,
  createNewWorldFile,
  deleteWorkspaceFile,
  downloadActiveFile,
  importWorkspaceFile,
  duplicateWorkspaceFile,
  type FileSummary,
  openWorkspaceAt,
  pickAndCreateWorkspace,
  pickAndOpenWorkspace,
  recentWorkspaces,
  refreshWorkspaceFiles,
  renameWorkspaceFile,
  resetBrowserWorkspace,
  saveWorkspaceFile,
  selectDmkFile,
  setShaderOverride,
  setWorldOverride,
  workspaceFiles,
  workspaceName,
  workspacePath,
} from "../store/studioStore";
import { isEditorOpen, setEditorOpen } from "../store/preferencesStore";
import { STUDIO_RADIUS, studioTokens } from "../ui";

type ResourceKind = FileSummary["kind"];

interface CategorySpec {
  kind: ResourceKind;
  subdir: string;
  labelKey: "fileTree.spells" | "fileTree.worlds" | "fileTree.shaders";
  icon: string;
  activeDotColor: () => string;
  onCreate: () => void;
}

const CATEGORIES: CategorySpec[] = [
  {
    kind: "dmk",
    subdir: "spells",
    labelKey: "fileTree.spells",
    icon: CODE,
    activeDotColor: () => studioTokens().accent.primary,
    onCreate: createNewDmkFile,
  },
  {
    kind: "world",
    subdir: "worlds",
    labelKey: "fileTree.worlds",
    icon: PUBLIC,
    activeDotColor: () => "#34d399",
    onCreate: createNewWorldFile,
  },
  {
    kind: "wgsl",
    subdir: "shaders",
    labelKey: "fileTree.shaders",
    icon: AUTO_AWESOME,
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
  let lastClickIdx = -1;
  let lastClickAt = 0;

  const openFileInEditor = (idx: number) => {
    selectDmkFile(idx);
    if (!isEditorOpen()) {
      setEditorOpen(true);
    }
  };

  const handleFilePress = (idx: number) => {
    const now = Date.now();
    const isDoubleClick = idx === lastClickIdx && now - lastClickAt <= 350;
    lastClickIdx = isDoubleClick ? -1 : idx;
    lastClickAt = isDoubleClick ? 0 : now;
    if (isDoubleClick) {
      openFileInEditor(idx);
    } else {
      selectDmkFile(idx);
    }
  };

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
    <Card
      variant="filled"
      containerColor="surfaceContainerLow"
      shape="none"
      elevation={0}
      style={{
        flex: 1,
        overflow: "hidden",
      }}
    >
      {/* Explorer Header with Workspace Switcher */}
      <View
        style={{
          height: 36,
          paddingLeft: 8,
          paddingRight: 8,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 4,
        }}
      >
        <Menu
          placement="bottom"
          align="start"
          trigger={
            <Button
              variant="text"
              size={28}
              leadingIcon={<Icon source={FOLDER} size={15} />}
              trailingIcon={<Icon source={EXPAND_MORE} size={15} />}
              label={workspaceName()}
            />
          }
        >
          {platform.os !== "web" ? (
            <>
              <MenuItem
                leadingIcon={<Icon source={FOLDER_OPEN} size={18} />}
                label={t("welcome.openFolder")}
                onSelect={pickAndOpenWorkspace}
              />
              <MenuItem
                leadingIcon={<Icon source={CREATE_NEW_FOLDER} size={18} />}
                label={t("welcome.createFolder")}
                onSelect={pickAndCreateWorkspace}
              />
            </>
          ) : (
            <MenuItem
              leadingIcon={<Icon source={RESTART_ALT} size={18} />}
              label={t("fileTree.resetWorkspace")}
              destructive
              onSelect={resetBrowserWorkspace}
            />
          )}
          {() => {
            const list = recentWorkspaces().filter((r) => r.exists).slice(0, 5);
            if (list.length === 0) return null;
            const current = workspacePath();
            return (
              <>
                <MenuDivider />
                {list.map((item) => (
                  <MenuItem
                    label={item.name}
                    role="menuitemradio"
                    checked={current === item.path}
                    leadingIcon={<Icon source={FOLDER} size={18} />}
                    trailingIcon={
                      current === item.path
                        ? <Icon source={CHECK} size={16} />
                        : undefined
                    }
                    onSelect={() => openWorkspaceAt(item.path)}
                  />
                ))}
              </>
            );
          }}
          <MenuDivider />
          <MenuItem
            leadingIcon={<Icon source={HOME} size={18} />}
            label={t("welcome.backToWelcome")}
            onSelect={closeWorkspace}
          />
        </Menu>

        <View style={{ flexDirection: "row", alignItems: "center", gap: 2 }}>
          {platform.os === "web" ? (
            <View style={{ flexDirection: "row", gap: 2 }}>
              <IconButton
                accessibilityLabel={t("fileTree.import")}
                variant="text"
                size={26}
                onPress={importWorkspaceFile}
              >
                <Icon source={UPLOAD} size={16} />
              </IconButton>
              <IconButton
                accessibilityLabel={t("fileTree.download")}
                variant="text"
                size={26}
                onPress={downloadActiveFile}
              >
                <Icon source={DOWNLOAD} size={16} />
              </IconButton>
            </View>
          ) : null}
          <IconButton
            accessibilityLabel={t("fileTree.refresh")}
            variant="text"
            size={26}
            onPress={refreshWorkspaceFiles}
          >
            <Icon source={REFRESH} size={16} />
          </IconButton>
        </View>
      </View>

      {/* Categorized Workspace Tree ({workspace}/spells, worlds, shaders) */}
      <ContextMenu
        presentation="popover"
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
                      <ContextMenu
                        presentation="popover"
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
                                source={expanded ? EXPAND_MORE : CHEVRON_RIGHT}
                                size={15}
                                class="text-m3-on-surface-variant"
                              />
                              <Icon
                                source={cat.icon}
                                size={14}
                                class="text-m3-on-surface-variant"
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
                              accessibilityLabel={
                                cat.kind === "dmk"
                                  ? t("editor.newFile")
                                  : cat.kind === "world"
                                    ? t("editor.newWorld")
                                    : t("editor.newShader")
                              }
                              variant="text"
                              size={24}
                              onPress={cat.onCreate}
                            >
                              <Icon source={ADD} size={16} />
                            </IconButton>
                          </View>
                        }
                      >
                        <MenuItem
                          leadingIcon={
                            <Icon
                              source={
                                cat.kind === "dmk"
                                  ? NOTE_ADD
                                  : cat.kind === "world"
                                    ? PUBLIC
                                    : AUTO_AWESOME
                              }
                              size={18}
                            />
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
                        <MenuDivider />
                        <MenuItem
                          leadingIcon={<Icon source={REFRESH} size={18} />}
                          label={t("fileTree.menu.refresh")}
                          onSelect={refreshWorkspaceFiles}
                        />
                      </ContextMenu>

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
                                    source={cat.icon}
                                    size={15}
                                    class="text-m3-primary"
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
                              <ContextMenu
                                presentation="popover"
                                trigger={
                                  <BaseButton
                                    selected={isFocused}
                                    onPress={() => handleFilePress(idx)}
                                    class={isFocused ? "bg-m3-primary-container" : ""}
                                    style={{
                                      flex: 1,
                                      height: 28,
                                      paddingLeft: 16,
                                      paddingRight: 8,
                                      borderRadius: STUDIO_RADIUS.md,
                                      flexDirection: "row",
                                      alignItems: "center",
                                      justifyContent: "space-between",
                                      gap: 6,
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
                                        source={cat.icon}
                                        size={15}
                                        class={
                                          isFocused
                                            ? "text-m3-on-primary-container"
                                            : isSimActive
                                              ? "text-m3-primary"
                                              : "text-m3-on-surface-variant"
                                        }
                                      />
                                      <Text
                                        class={
                                          isFocused
                                            ? "truncate text-m3-on-primary-container"
                                            : isSimActive
                                              ? "truncate text-m3-on-surface"
                                              : "truncate text-m3-on-surface-variant"
                                        }
                                        style={{
                                          flex: 1,
                                          fontSize: 12,
                                          fontWeight: isFocused
                                            ? "600"
                                            : isSimActive
                                              ? "500"
                                              : "400",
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
                                            class="bg-m3-on-surface-variant"
                                            style={{
                                              width: 5,
                                              height: 5,
                                              borderRadius: 2.5,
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
                                }
                              >
                                <MenuItem
                                  leadingIcon={<Icon source={PLAY_ARROW} size={18} />}
                                  label={t("fileTree.menu.open")}
                                  onSelect={() => openFileInEditor(idx)}
                                />
                                {file.kind === "world" && !isActiveWorld ? (
                                  <MenuItem
                                    leadingIcon={<Icon source={PUBLIC} size={18} />}
                                    label={t("fileTree.menu.setActiveWorld")}
                                    onSelect={() => setWorldOverride(idx)}
                                  />
                                ) : null}
                                {file.kind === "wgsl" && !isActiveShader ? (
                                  <MenuItem
                                    leadingIcon={<Icon source={AUTO_AWESOME} size={18} />}
                                    label={t("fileTree.menu.setActiveShader")}
                                    onSelect={() => setShaderOverride(idx)}
                                  />
                                ) : null}
                                {file.kind === "wgsl" && isActiveShader ? (
                                  <MenuItem
                                    leadingIcon={<Icon source={RESTART_ALT} size={18} />}
                                    label={t("fileTree.menu.useBuiltinShader")}
                                    onSelect={() => setShaderOverride(-1)}
                                  />
                                ) : null}
                                <MenuDivider />
                                <MenuItem
                                  leadingIcon={<Icon source={SAVE} size={18} />}
                                  label={t("fileTree.menu.save")}
                                  disabled={!file.dirty}
                                  onSelect={() => saveWorkspaceFile(idx)}
                                />
                                <MenuItem
                                  leadingIcon={<Icon source={EDIT} size={18} />}
                                  label={t("fileTree.menu.rename")}
                                  onSelect={() => beginRename(idx, file.name)}
                                />
                                <MenuItem
                                  leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                                  label={t("fileTree.menu.duplicate")}
                                  onSelect={() => duplicateWorkspaceFile(idx)}
                                />
                                <MenuDivider />
                                <MenuItem
                                  leadingIcon={<Icon source={DELETE} size={18} />}
                                  label={t("fileTree.menu.delete")}
                                  destructive
                                  disabled={isLastDmk}
                                  onSelect={() => deleteWorkspaceFile(idx)}
                                />
                              </ContextMenu>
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
        <MenuItem
          leadingIcon={<Icon source={NOTE_ADD} size={18} />}
          label={t("fileTree.menu.newSpell")}
          onSelect={createNewDmkFile}
        />
        <MenuItem
          leadingIcon={<Icon source={PUBLIC} size={18} />}
          label={t("fileTree.menu.newWorld")}
          onSelect={createNewWorldFile}
        />
        <MenuItem
          leadingIcon={<Icon source={AUTO_AWESOME} size={18} />}
          label={t("fileTree.menu.newShader")}
          onSelect={createNewShaderFile}
        />
        <MenuDivider />
        <MenuItem
          leadingIcon={<Icon source={REFRESH} size={18} />}
          label={t("fileTree.menu.refresh")}
          onSelect={refreshWorkspaceFiles}
        />
      </ContextMenu>
    </Card>
  );
}
