import {
  AnimatedValue,
  effect,
  platform,
  Scroll,
  signal,
  Text,
  View,
} from "nsh";
import { Button as BaseButton, Collapsible, Input } from "nsh/base";
import { t } from "nsh/i18n";
import {
  Button,
  Card,
  ContextMenu,
  Divider,
  Icon,
  IconButton,
  M3,
  Menu,
  MenuDivider,
  MenuItem,
  Tooltip,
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
  duplicateWorkspaceFile,
  type FileSummary,
  importWorkspaceFile,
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
import { studioTokens } from "../ui";

type ResourceKind = FileSummary["kind"];

const CATEGORY_HEADER_H = 28;
const FILE_ROW_H = 30;
const ROW_GAP = 2;
const CATEGORY_GAP = 8;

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

/**
 * Computes VS Code / Zed-style minimal disambiguating parent paths for colliding workspace names.
 * Unique workspace names map to `null` to keep the switcher menu uncluttered.
 */
function buildWorkspaceDisambiguators(
  workspaces: { name: string; path: string }[],
): Map<string, string | null> {
  const result = new Map<string, string | null>();
  const groups = new Map<string, { name: string; path: string }[]>();

  for (const ws of workspaces) {
    const key = ws.name.toLowerCase();
    const bucket = groups.get(key);
    if (bucket) bucket.push(ws);
    else groups.set(key, [ws]);
  }

  for (const bucket of groups.values()) {
    if (bucket.length <= 1) {
      result.set(bucket[0].path, null);
      continue;
    }
    const parents = bucket.map((ws) => {
      const segs = ws.path.split(/[/\\]+/).filter((s) => s.length > 0);
      return segs.slice(0, Math.max(0, segs.length - 1));
    });
    const maxDepth = Math.max(1, ...parents.map((p) => p.length));
    let depth = 1;
    while (depth < maxDepth) {
      const labels = parents.map((p) => p.slice(-depth).join("/").toLowerCase());
      if (new Set(labels).size === bucket.length) break;
      depth += 1;
    }
    for (let i = 0; i < bucket.length; i++) {
      const suffix = parents[i].slice(-depth).join("/");
      result.set(bucket[i].path, suffix || bucket[i].path);
    }
  }

  return result;
}

/** Computes the exact vertical offset of the active file row for the M3E sliding highlight pill. */
function computeActivePillY(
  files: FileSummary[],
  curFile: number,
  expanded: Record<ResourceKind, boolean>,
): number | null {
  let y = 0;
  for (let c = 0; c < CATEGORIES.length; c++) {
    if (c > 0) y += CATEGORY_GAP;
    const cat = CATEGORIES[c];
    const items = files
      .map((file, idx) => ({ file, idx }))
      .filter((entry) => entry.file.kind === cat.kind);
    let catHeight = CATEGORY_HEADER_H;
    if (expanded[cat.kind]) {
      if (items.length === 0) {
        catHeight += ROW_GAP + FILE_ROW_H;
      } else {
        for (let i = 0; i < items.length; i++) {
          const rowY = y + catHeight + ROW_GAP;
          if (items[i].idx === curFile) {
            return rowY;
          }
          catHeight += ROW_GAP + FILE_ROW_H;
        }
      }
    }
    y += catHeight;
  }
  return null;
}

/** Categorized `{workspace}/{spells,worlds,shaders}` explorer with M3E sliding highlight pill and inline rename. */
export function FileTreePanel() {
  const expandedSpells = signal(true);
  const expandedWorlds = signal(true);
  const expandedShaders = signal(true);
  const renamingIndex = signal<number | null>(null);
  const renameDraft = signal("");
  let lastClickIdx = -1;
  let lastClickAt = 0;

  const pillY = new AnimatedValue(0);
  const pillOpacity = new AnimatedValue(0);
  let pillInitialized = false;

  effect(() => {
    const targetY = computeActivePillY(workspaceFiles(), activeFileIndex(), {
      dmk: expandedSpells(),
      world: expandedWorlds(),
      wgsl: expandedShaders(),
    });
    if (targetY === null) {
      if (!pillInitialized) {
        pillOpacity.set(0);
        pillInitialized = true;
      } else {
        pillOpacity.spring(0, M3.motion("fastEffects"));
      }
      return;
    }
    if (!pillInitialized) {
      pillY.set(targetY);
      pillOpacity.set(1);
      pillInitialized = true;
    } else {
      pillY.spring(targetY, M3.motion("fastSpatial"));
      pillOpacity.spring(1, M3.motion("fastEffects"));
    }
  });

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
          height: 40,
          paddingLeft: 8,
          paddingRight: 8,
          flexDirection: "row",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 4,
        }}
      >
        <Tooltip
          text={workspacePath()}
          disabled={!workspacePath()}
          placement="bottom"
        >
          <Menu
            placement="bottom"
            align="start"
            trigger={
              <Button
                variant="text"
                size={30}
                leadingIcon={<Icon source={FOLDER} size={16} />}
                trailingIcon={<Icon source={EXPAND_MORE} size={16} />}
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
              const disambiguators = buildWorkspaceDisambiguators(list);
              return (
                <>
                  <MenuDivider />
                  {list.map((item) => (
                    <MenuItem
                      label={item.name}
                      trailingText={disambiguators.get(item.path) ?? undefined}
                      role="menuitemradio"
                      checked={current === item.path}
                      leadingIcon={<Icon source={FOLDER} size={18} />}
                      trailingIcon={
                        current === item.path ? (
                          <Icon source={CHECK} size={16} />
                        ) : undefined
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
        </Tooltip>

        <View style={{ flexDirection: "row", alignItems: "center", gap: 2 }}>
          {platform.os === "web" ? (
            <View style={{ flexDirection: "row", gap: 2 }}>
              <IconButton
                accessibilityLabel={t("fileTree.import")}
                variant="text"
                size={28}
                onPress={importWorkspaceFile}
              >
                <Icon source={UPLOAD} size={16} />
              </IconButton>
              <IconButton
                accessibilityLabel={t("fileTree.download")}
                variant="text"
                size={28}
                onPress={downloadActiveFile}
              >
                <Icon source={DOWNLOAD} size={16} />
              </IconButton>
            </View>
          ) : null}
          <IconButton
            accessibilityLabel={t("fileTree.refresh")}
            variant="text"
            size={28}
            onPress={refreshWorkspaceFiles}
          >
            <Icon source={REFRESH} size={16} />
          </IconButton>
        </View>
      </View>

      <Divider />

      {/* Categorized Workspace Tree ({workspace}/spells, worlds, shaders) */}
      <ContextMenu
        presentation="popover"
        style={{ flex: 1 }}
        trigger={
          <Scroll
            style={{
              flex: 1,
              paddingLeft: 8,
              paddingRight: 8,
              paddingTop: 8,
              paddingBottom: 12,
            }}
          >
            <View style={{ position: "relative", gap: CATEGORY_GAP }}>
              {/* M3 Expressive vertically sliding active pill indicator */}
              <View
                class="bg-m3-secondary-container pointer-events-none"
                style={{
                  position: "absolute",
                  left: 0,
                  right: 0,
                  top: 0,
                  height: FILE_ROW_H,
                  borderRadius: FILE_ROW_H / 2,
                  opacity: pillOpacity,
                  transform: [{ translateY: pillY }],
                }}
              />

              {CATEGORIES.map((cat) => (
                <Collapsible
                  open={isCategoryExpanded(cat.kind)}
                  reveal
                  revealSpring={M3.motion("fastEffects")}
                  content={
                    <View style={{ paddingTop: ROW_GAP, gap: ROW_GAP }}>
                      {() => {
                        const files = workspaceFiles();
                        const dmkCount = files.filter(
                          (f) => f.kind === "dmk",
                        ).length;
                        const curFile = activeFileIndex();
                        const curDmk = activeDmkIndex();
                        const curWorld = activeWorldIndex();
                        const curShader = activeShaderIndex();
                        const editIdx = renamingIndex();
                        const items = files
                          .map((file, idx) => ({ file, idx }))
                          .filter((entry) => entry.file.kind === cat.kind);

                        if (items.length === 0) {
                          return (
                            <View
                              style={{
                                height: FILE_ROW_H,
                                paddingLeft: 28,
                                justifyContent: "center",
                              }}
                            >
                              <Text
                                class="text-m3-on-surface-variant"
                                style={{
                                  ...M3.typography("bodySmall"),
                                  opacity: 0.65,
                                }}
                              >
                                {t("fileTree.emptyCategory")}
                              </Text>
                            </View>
                          );
                        }

                        return items.map(({ file, idx }) => {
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
                                  height: FILE_ROW_H,
                                  paddingLeft: 14,
                                  paddingRight: 8,
                                  flexDirection: "row",
                                  alignItems: "center",
                                  gap: 7,
                                }}
                              >
                                <Icon
                                  source={cat.icon}
                                  size={15}
                                  color="primary"
                                />
                                <Input
                                  value={renameDraft()}
                                  autoFocus
                                  selectTextOnFocus
                                  submitBehavior="submit"
                                  class="bg-m3-surface-container-highest text-m3-on-surface outline outline-1 outline-m3-primary"
                                  onChange={({ value }) =>
                                    renameDraft.set(value)
                                  }
                                  onKeyDown={(e) => {
                                    if (e.key === "Escape") cancelRename();
                                    else if (e.key === "Enter") commitRename();
                                  }}
                                  onSubmit={commitRename}
                                  onBlur={commitRename}
                                  style={{
                                    flex: 1,
                                    height: 24,
                                    fontSize: 12,
                                    borderRadius: 12,
                                    paddingLeft: 8,
                                    paddingRight: 8,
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
                                  class="rounded-full hover:bg-m3-on-surface/8 active:bg-m3-on-surface/10 transition-colors"
                                  style={{
                                    flex: 1,
                                    height: FILE_ROW_H,
                                    paddingLeft: 14,
                                    paddingRight: 10,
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
                                      gap: 8,
                                      flex: 1,
                                      minWidth: 0,
                                      overflow: "hidden",
                                    }}
                                  >
                                    <Icon
                                      source={cat.icon}
                                      size={15}
                                      color={
                                        isFocused
                                          ? "onSecondaryContainer"
                                          : isSimActive
                                            ? "primary"
                                            : "onSurfaceVariant"
                                      }
                                    />
                                    <Text
                                      class={
                                        isFocused
                                          ? "truncate text-m3-on-secondary-container"
                                          : isSimActive
                                            ? "truncate text-m3-on-surface"
                                            : "truncate text-m3-on-surface-variant"
                                      }
                                      style={{
                                        flex: 1,
                                        fontSize: 12.5,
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
                                          class={
                                            isFocused
                                              ? "bg-m3-on-secondary-container"
                                              : "bg-m3-on-surface-variant"
                                          }
                                          style={{
                                            width: 5,
                                            height: 5,
                                            borderRadius: 2.5,
                                            opacity: 0.75,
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
                                leadingIcon={
                                  <Icon source={PLAY_ARROW} size={18} />
                                }
                                label={t("fileTree.menu.open")}
                                onSelect={() => openFileInEditor(idx)}
                              />
                              {file.kind === "world" && !isActiveWorld ? (
                                <MenuItem
                                  leadingIcon={
                                    <Icon source={PUBLIC} size={18} />
                                  }
                                  label={t("fileTree.menu.setActiveWorld")}
                                  onSelect={() => setWorldOverride(idx)}
                                />
                              ) : null}
                              {file.kind === "wgsl" && !isActiveShader ? (
                                <MenuItem
                                  leadingIcon={
                                    <Icon source={AUTO_AWESOME} size={18} />
                                  }
                                  label={t("fileTree.menu.setActiveShader")}
                                  onSelect={() => setShaderOverride(idx)}
                                />
                              ) : null}
                              {file.kind === "wgsl" && isActiveShader ? (
                                <MenuItem
                                  leadingIcon={
                                    <Icon source={RESTART_ALT} size={18} />
                                  }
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
                                leadingIcon={
                                  <Icon source={CONTENT_COPY} size={18} />
                                }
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
                        });
                      }}
                    </View>
                  }
                >
                  {/* Category Header with scoped popup context menu */}
                  <ContextMenu
                    presentation="popover"
                    trigger={
                      <View
                        style={{
                          position: "relative",
                          height: CATEGORY_HEADER_H,
                          flexDirection: "row",
                          alignItems: "center",
                        }}
                      >
                        <BaseButton
                          onPress={() => toggleCategory(cat.kind)}
                          class="rounded-full hover:bg-m3-on-surface/8 active:bg-m3-on-surface/10 transition-colors"
                          style={{
                            flex: 1,
                            height: CATEGORY_HEADER_H,
                            paddingLeft: 8,
                            paddingRight: 30,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: 6,
                          }}
                        >
                          <Icon
                            source={
                              isCategoryExpanded(cat.kind)
                                ? EXPAND_MORE
                                : CHEVRON_RIGHT
                            }
                            size={15}
                            color="onSurfaceVariant"
                          />
                          <Icon
                            source={cat.icon}
                            size={14}
                            color="onSurfaceVariant"
                          />
                          <Text
                            class="text-m3-on-surface-variant"
                            style={{
                              ...M3.typography("labelMedium"),
                              fontWeight: "600",
                            }}
                          >
                            {t(cat.labelKey)}
                          </Text>
                          <View
                            class="bg-m3-surface-container-highest"
                            style={{
                              minWidth: 18,
                              height: 16,
                              paddingHorizontal: 5,
                              borderRadius: 8,
                              alignItems: "center",
                              justifyContent: "center",
                            }}
                          >
                            <Text
                              class="text-m3-on-surface-variant"
                              style={{ fontSize: 10, fontWeight: "600" }}
                            >
                              {() =>
                                `${workspaceFiles().filter((f) => f.kind === cat.kind).length}`
                              }
                            </Text>
                          </View>
                        </BaseButton>

                        <View
                          style={{
                            position: "absolute",
                            right: 2,
                            top: 0,
                            bottom: 0,
                            justifyContent: "center",
                          }}
                        >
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
                            <Icon source={ADD} size={15} />
                          </IconButton>
                        </View>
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
                </Collapsible>
              ))}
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
