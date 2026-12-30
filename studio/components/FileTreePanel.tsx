import {
  AnimatedValue,
  Clipboard,
  effect,
  keymap,
  linkedSignal,
  platform,
  Scroll,
  signal,
  Text,
  untracked,
  View,
} from "nsh";
import { Button as BaseButton, Input } from "nsh/base";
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
  AUTO_AWESOME,
  CHECK,
  CHEVRON_RIGHT,
  CODE,
  CONTENT_COPY,
  CONTENT_CUT,
  CONTENT_PASTE,
  CREATE_NEW_FOLDER,
  DELETE,
  DOWNLOAD,
  EDIT,
  EXPAND_MORE,
  FOLDER,
  FOLDER_OPEN,
  HOME,
  IMAGE,
  NOTE_ADD,
  OPEN_IN_NEW,
  PLAY_ARROW,
  PUBLIC,
  REFRESH,
  RESTART_ALT,
  SAVE,
  UNFOLD_LESS,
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
  createWorkspaceDir,
  createWorkspaceFileInDir,
  deleteWorkspaceAsset,
  deleteWorkspaceDir,
  deleteWorkspaceFile,
  downloadActiveFile,
  duplicateWorkspaceFile,
  type FileSummary,
  importWorkspaceFile,
  moveWorkspaceAsset,
  moveWorkspaceDir,
  moveWorkspaceFile,
  openWorkspaceAt,
  pickAndCreateWorkspace,
  pickAndOpenWorkspace,
  recentWorkspaces,
  refreshWorkspaceFiles,
  renameWorkspaceAsset,
  renameWorkspaceDir,
  renameWorkspaceFile,
  resetBrowserWorkspace,
  revealInExplorer,
  saveWorkspaceFile,
  selectDmkFile,
  setShaderOverride,
  setWorldOverride,
  undoWorkspaceDelete,
  workspaceAssets,
  workspaceDirs,
  workspaceFiles,
  workspaceName,
  workspacePath,
} from "../store/studioStore";
import { isEditorOpen, setEditorOpen } from "../store/preferencesStore";
import { showToast } from "../store/toastStore";
import { studioTokens } from "../ui";
import {
  ancestorDirPaths,
  buildCompactFileTree,
  buildWorkspaceDisambiguators,
  collectAllDirPaths,
  computeRelativePath,
  type CreateDraft,
  flattenVisibleTree,
  type FlatRow,
} from "./fileTreeModel";

type ResourceKind = FileSummary["kind"];

const ROW_H = 30;
const ROW_GAP = 2;
const INDENT_BASE = 8;
const INDENT_STEP = 14;

type RenameTarget =
  | { kind: "file"; index: number }
  | { kind: "dir"; path: string }
  | { kind: "asset"; path: string };

type CutItem =
  | { kind: "file"; index: number; label: string }
  | { kind: "dir"; path: string; label: string }
  | { kind: "asset"; path: string; label: string };

function fileKindIcon(kind: ResourceKind): string {
  if (kind === "dmk") return CODE;
  if (kind === "world") return PUBLIC;
  return AUTO_AWESOME;
}

function draftKindIcon(kind: "file" | "dir", rawName: string): string {
  if (kind === "dir") return FOLDER;
  const trimmed = rawName.trim().toLowerCase();
  if (trimmed.endsWith(".world")) return PUBLIC;
  if (trimmed.endsWith(".wgsl")) return AUTO_AWESOME;
  if (trimmed.endsWith(".dmk")) return CODE;
  return NOTE_ADD;
}

function fileKindDotColor(kind: ResourceKind): string {
  if (kind === "dmk") return studioTokens().accent.primary;
  if (kind === "world") return "#34d399";
  return "#fbbf24";
}

function parentDirOf(relPath: string): string {
  const idx = relPath.lastIndexOf("/");
  return idx >= 0 ? relPath.slice(0, idx) : "";
}

function leafNameOf(relPath: string): string {
  const idx = relPath.lastIndexOf("/");
  return idx >= 0 ? relPath.slice(idx + 1) : relPath;
}

function rowKey(row: FlatRow): string {
  if (row.type === "dir") return `dir:${row.path}`;
  if (row.type === "asset") return `asset:${row.path}`;
  if (row.type === "create") return `create:${row.kind}:${row.parentDir}`;
  return `file:${row.file.relPath}`;
}

/**
 * VS Code-aligned real directory tree explorer with Compact Folders, empty folder visibility,
 * inline file/folder creation & rename, cut/paste move, PNG asset management, live filter,
 * Collapse All, Reveal in File Explorer (desktop), Reveal Active File, and delete confirmation.
 */
export function FileTreePanel() {
  // Global Ctrl+Z / Cmd+Z undo for deleted files/folders when not editing text in Editor/Input.
  keymap.bind(
    "mod+z",
    () => {
      undoWorkspaceDelete();
    },
    { when: "notEditing" },
  );

  let lastWorkspacePath = workspacePath();
  let lastActiveFile = activeFileIndex();
  let lastClickIdx = -1;
  let lastClickAt = 0;

  const pillY = new AnimatedValue(0);
  const pillOpacity = new AnimatedValue(0);
  let pillInitialized = false;

  const treeNodes = () =>
    buildCompactFileTree(
      workspaceFiles(),
      workspaceAssets(),
      workspaceDirs(),
    );

  // Reset UI states when switching workspaces, and expand collapsed ancestors when active file changes.
  let currentCollapsed = new Set<string>();
  const collapsedDirs = linkedSignal<Set<string>>(() => {
    const wsPath = workspacePath();
    const curIdx = activeFileIndex();

    if (wsPath !== lastWorkspacePath) {
      lastWorkspacePath = wsPath;
      lastActiveFile = curIdx;
      currentCollapsed = new Set();
      return currentCollapsed;
    }

    if (curIdx !== lastActiveFile) {
      lastActiveFile = curIdx;
      const active = untracked(workspaceFiles)[curIdx];
      if (active) {
        const ancestors = ancestorDirPaths(
          untracked(treeNodes),
          active.relPath || active.name,
        );
        if (ancestors.some((a) => currentCollapsed.has(a))) {
          const next = new Set(currentCollapsed);
          for (const a of ancestors) next.delete(a);
          currentCollapsed = next;
          return currentCollapsed;
        }
      }
    }

    return currentCollapsed;
  });

  const setCollapsedDirs = (next: Set<string>) => {
    currentCollapsed = next;
    collapsedDirs.set(next);
  };

  const renameTarget = linkedSignal<RenameTarget | null>(() => {
    workspacePath();
    return null;
  });
  const renameDraft = signal("");
  const createDraft = linkedSignal<CreateDraft | null>(() => {
    workspacePath();
    return null;
  });
  const createInput = signal("");
  const cutItem = linkedSignal<CutItem | null>(() => {
    workspacePath();
    return null;
  });
  const selectedRowKey = signal<string | null>(null);

  const visibleRows = () =>
    flattenVisibleTree(treeNodes(), collapsedDirs(), createDraft());

  // Keep M3E sliding highlight pill aligned with the active file row.
  effect(() => {
    const rows = visibleRows();
    const curFile = activeFileIndex();
    const rowIdx = rows.findIndex(
      (row) => row.type === "file" && row.fileIndex === curFile,
    );
    if (rowIdx < 0) {
      if (!pillInitialized) {
        pillOpacity.set(0);
        pillInitialized = true;
      } else {
        pillOpacity.spring(0, M3.motion("fastEffects"));
      }
      return;
    }
    const targetY = rowIdx * (ROW_H + ROW_GAP);
    if (!pillInitialized) {
      pillY.set(targetY);
      pillOpacity.set(1);
      pillInitialized = true;
    } else {
      pillY.spring(targetY, M3.motion("fastSpatial"));
      pillOpacity.spring(1, M3.motion("fastEffects"));
    }
  });

  const toggleDir = (dirPath: string) => {
    const next = new Set(collapsedDirs());
    if (next.has(dirPath)) next.delete(dirPath);
    else next.add(dirPath);
    setCollapsedDirs(next);
  };

  const collapseAllDirs = () => {
    const all = collectAllDirPaths(treeNodes());
    setCollapsedDirs(new Set(all));
  };

  const openFileInEditor = (idx: number) => {
    selectDmkFile(idx);
    if (!isEditorOpen()) {
      setEditorOpen(true);
    }
  };

  const handleFilePress = (idx: number, key: string) => {
    selectedRowKey.set(key);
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

  const copyPathToClipboard = (pathToCopy: string) => {
    Clipboard.writeText(pathToCopy)
      .then(() => {
        showToast({
          key: `copy:${pathToCopy}`,
          kind: "success",
          message: t("fileTree.toast.copiedPath", { path: pathToCopy }),
        });
      })
      .catch(() => {});
  };

  const copyRelativeToActiveDmk = (targetRelPath: string) => {
    const activeDmk = workspaceFiles()[activeDmkIndex()];
    const pathToCopy = activeDmk
      ? computeRelativePath(activeDmk.relPath, targetRelPath)
      : targetRelPath;
    copyPathToClipboard(pathToCopy);
  };

  const targetDirForHeaderCreate = (): string => {
    const key = selectedRowKey();
    if (!key) return "";
    if (key.startsWith("dir:")) return key.slice(4);
    if (key.startsWith("file:")) return parentDirOf(key.slice(5));
    if (key.startsWith("asset:")) return parentDirOf(key.slice(6));
    return "";
  };

  const beginCreate = (kind: "file" | "dir", parentDir: string) => {
    renameTarget.set(null);
    if (parentDir) {
      const ancestors = ancestorDirPaths(treeNodes(), parentDir);
      const next = new Set(collapsedDirs());
      next.delete(parentDir);
      for (const a of ancestors) next.delete(a);
      setCollapsedDirs(next);
    }
    createDraft.set({ kind, parentDir });
    createInput.set("");
  };

  const cancelCreate = () => {
    createDraft.set(null);
    createInput.set("");
  };

  const commitCreate = () => {
    const draft = createDraft();
    if (!draft) return;
    const raw = createInput().trim();
    createDraft.set(null);
    createInput.set("");
    if (!raw) return;
    if (draft.kind === "file") {
      createWorkspaceFileInDir(draft.parentDir, raw);
    } else {
      const target = draft.parentDir ? `${draft.parentDir}/${raw}` : raw;
      createWorkspaceDir(target);
    }
  };

  const beginRename = (target: RenameTarget, initialName: string) => {
    createDraft.set(null);
    renameTarget.set(target);
    renameDraft.set(initialName);
  };

  const cancelRename = () => {
    renameTarget.set(null);
    renameDraft.set("");
  };

  const commitRename = () => {
    const target = renameTarget();
    if (!target) return;
    const next = renameDraft().trim();
    renameTarget.set(null);
    if (!next) return;
    if (target.kind === "file") {
      renameWorkspaceFile(target.index, next);
    } else if (target.kind === "asset") {
      renameWorkspaceAsset(target.path, next);
    } else {
      const parent = parentDirOf(target.path);
      const nextPath = parent ? `${parent}/${next}` : next;
      renameWorkspaceDir(target.path, nextPath);
    }
  };

  const beginCut = (item: CutItem) => {
    cutItem.set(item);
    showToast({
      key: `cut:${item.label}`,
      kind: "success",
      message: t("fileTree.toast.cutItem", { name: item.label }),
    });
  };

  const pasteInto = (targetDir: string) => {
    const item = cutItem();
    if (!item) return;
    cutItem.set(null);
    if (item.kind === "file") {
      moveWorkspaceFile(item.index, targetDir);
    } else if (item.kind === "dir") {
      moveWorkspaceDir(item.path, targetDir);
    } else {
      moveWorkspaceAsset(item.path, targetDir);
    }
  };

  const handleTreeKeyDown = (e: {
    key: string;
    modifiers?: { control: boolean; platform: boolean; shift: boolean };
  }) => {
    if (renameTarget() || createDraft()) return;
    if (
      (e.modifiers?.control || e.modifiers?.platform) &&
      !e.modifiers?.shift &&
      e.key.toLowerCase() === "z"
    ) {
      undoWorkspaceDelete();
      return;
    }
    if (e.key === "Escape") {
      if (cutItem()) cutItem.set(null);
      return;
    }

    const rows = visibleRows();
    if (rows.length === 0) return;

    const currentKey = selectedRowKey();
    let idx = currentKey ? rows.findIndex((r) => rowKey(r) === currentKey) : -1;
    if (idx < 0) {
      idx = rows.findIndex(
        (r) => r.type === "file" && r.fileIndex === activeFileIndex(),
      );
    }

    if (e.key === "ArrowDown") {
      const next = Math.min(rows.length - 1, idx + 1);
      selectedRowKey.set(rowKey(rows[next]));
    } else if (e.key === "ArrowUp") {
      const prev = Math.max(0, idx <= 0 ? 0 : idx - 1);
      selectedRowKey.set(rowKey(rows[prev]));
    } else if (idx >= 0) {
      const row = rows[idx];
      if (e.key === "ArrowRight" && row.type === "dir" && row.collapsed) {
        toggleDir(row.path);
      } else if (e.key === "ArrowLeft" && row.type === "dir" && !row.collapsed) {
        toggleDir(row.path);
      } else if (e.key === "Enter") {
        if (row.type === "dir") toggleDir(row.path);
        else if (row.type === "file") openFileInEditor(row.fileIndex);
        else if (row.type === "asset") copyRelativeToActiveDmk(row.path);
      } else if (e.key === "F2") {
        if (row.type === "file") {
          beginRename({ kind: "file", index: row.fileIndex }, row.file.name);
        } else if (row.type === "dir") {
          beginRename({ kind: "dir", path: row.path }, leafNameOf(row.path));
        } else if (row.type === "asset") {
          beginRename({ kind: "asset", path: row.path }, row.name);
        }
      } else if (e.key === "Delete") {
        const dmkCount = workspaceFiles().filter((f) => f.kind === "dmk").length;
        if (row.type === "file" && !(row.file.kind === "dmk" && dmkCount <= 1)) {
          deleteWorkspaceFile(row.fileIndex);
        } else if (row.type === "dir") {
          deleteWorkspaceDir(row.path);
        } else if (row.type === "asset") {
          deleteWorkspaceAsset(row.path);
        }
      }
    }
  };

  const isDesktop = platform.os !== "web";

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
      {/* Explorer Header with Workspace Switcher & Toolbar */}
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
            {isDesktop ? (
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
                <MenuItem
                  leadingIcon={<Icon source={OPEN_IN_NEW} size={18} />}
                  label={t("fileTree.menu.revealInExplorer")}
                  onSelect={() => revealInExplorer("")}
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

        <View style={{ flexDirection: "row", alignItems: "center", gap: 1 }}>
          <Tooltip text={t("fileTree.menu.newFile")} placement="bottom">
            <IconButton
              accessibilityLabel={t("fileTree.menu.newFile")}
              variant="text"
              size={26}
              onPress={() => beginCreate("file", targetDirForHeaderCreate())}
            >
              <Icon source={NOTE_ADD} size={15} />
            </IconButton>
          </Tooltip>
          <Tooltip text={t("fileTree.menu.newFolder")} placement="bottom">
            <IconButton
              accessibilityLabel={t("fileTree.menu.newFolder")}
              variant="text"
              size={26}
              onPress={() => beginCreate("dir", targetDirForHeaderCreate())}
            >
              <Icon source={CREATE_NEW_FOLDER} size={15} />
            </IconButton>
          </Tooltip>
          <Tooltip text={t("fileTree.collapseAll")} placement="bottom">
            <IconButton
              accessibilityLabel={t("fileTree.collapseAll")}
              variant="text"
              size={26}
              onPress={collapseAllDirs}
            >
              <Icon source={UNFOLD_LESS} size={15} />
            </IconButton>
          </Tooltip>
          {!isDesktop ? (
            <View style={{ flexDirection: "row", gap: 1 }}>
              <IconButton
                accessibilityLabel={t("fileTree.import")}
                variant="text"
                size={26}
                onPress={importWorkspaceFile}
              >
                <Icon source={UPLOAD} size={15} />
              </IconButton>
              <IconButton
                accessibilityLabel={t("fileTree.download")}
                variant="text"
                size={26}
                onPress={downloadActiveFile}
              >
                <Icon source={DOWNLOAD} size={15} />
              </IconButton>
            </View>
          ) : null}
          <Tooltip text={t("fileTree.refresh")} placement="bottom">
            <IconButton
              accessibilityLabel={t("fileTree.refresh")}
              variant="text"
              size={26}
              onPress={refreshWorkspaceFiles}
            >
              <Icon source={REFRESH} size={15} />
            </IconButton>
          </Tooltip>
        </View>
      </View>

      <Divider />

      {/* Real Directory Tree with Compact Folders */}
      <ContextMenu
        presentation="popover"
        style={{ flex: 1 }}
        trigger={
          <Scroll
            onKeyDown={handleTreeKeyDown}
            style={{
              flex: 1,
              paddingLeft: 8,
              paddingRight: 8,
              paddingTop: 8,
              paddingBottom: 12,
            }}
          >
            <View style={{ position: "relative", gap: ROW_GAP }}>
              {/* M3 Expressive vertically sliding active pill indicator */}
              <View
                class="bg-m3-secondary-container pointer-events-none"
                style={{
                  position: "absolute",
                  left: 0,
                  right: 0,
                  top: 0,
                  height: ROW_H,
                  borderRadius: ROW_H / 2,
                  opacity: pillOpacity,
                  transform: [{ translateY: pillY }],
                }}
              />

              {() => {
                const rows = visibleRows();
                const files = workspaceFiles();
                const dmkCount = files.filter((f) => f.kind === "dmk").length;
                const curFile = activeFileIndex();
                const curDmk = activeDmkIndex();
                const curWorld = activeWorldIndex();
                const curShader = activeShaderIndex();
                const renaming = renameTarget();
                const activeCut = cutItem();

                if (rows.length === 0) {
                  return (
                    <View
                      style={{
                        height: ROW_H,
                        paddingLeft: 14,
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

                return rows.map((row) => {
                  const padLeft = INDENT_BASE + row.depth * INDENT_STEP;
                  const key = rowKey(row);

                  if (row.type === "create") {
                    const leftOffset =
                      row.kind === "dir" ? padLeft : padLeft + 10;
                    return (
                      <View
                        style={{
                          height: ROW_H,
                          paddingLeft: leftOffset,
                          paddingRight: 4,
                          flexDirection: "row",
                          alignItems: "center",
                        }}
                      >
                        <View
                          class="bg-m3-surface-container-highest border border-m3-primary"
                          style={{
                            flex: 1,
                            height: 26,
                            borderRadius: 8,
                            paddingLeft: 8,
                            paddingRight: 8,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: 6,
                          }}
                        >
                          {() => (
                            <Icon
                              source={draftKindIcon(row.kind, createInput())}
                              size={15}
                              color="primary"
                            />
                          )}
                          <Input
                            value={createInput()}
                            placeholder={
                              row.kind === "dir"
                                ? t("fileTree.newFolderPlaceholder")
                                : t("fileTree.newFilePlaceholder")
                            }
                            autoFocus
                            submitBehavior="submit"
                            class="text-m3-on-surface"
                            onChange={({ value }) => createInput.set(value)}
                            onKeyDown={(e) => {
                              if (e.key === "Escape") cancelCreate();
                              else if (e.key === "Enter") commitCreate();
                            }}
                            onSubmit={commitCreate}
                            onBlur={cancelCreate}
                            style={{
                              flex: 1,
                              height: 22,
                              fontSize: 12,
                            }}
                          />
                        </View>
                      </View>
                    );
                  }

                  if (row.type === "dir") {
                    const isRenaming =
                      renaming?.kind === "dir" && renaming.path === row.path;
                    const isCut =
                      activeCut?.kind === "dir" && activeCut.path === row.path;

                    if (isRenaming) {
                      return (
                        <View
                          style={{
                            height: ROW_H,
                            paddingLeft: padLeft,
                            paddingRight: 4,
                            flexDirection: "row",
                            alignItems: "center",
                          }}
                        >
                          <View
                            class="bg-m3-surface-container-highest border border-m3-primary"
                            style={{
                              flex: 1,
                              height: 26,
                              borderRadius: 8,
                              paddingLeft: 8,
                              paddingRight: 8,
                              flexDirection: "row",
                              alignItems: "center",
                              gap: 6,
                            }}
                          >
                            <Icon source={FOLDER} size={15} color="primary" />
                            <Input
                              value={renameDraft()}
                              autoFocus
                              selectTextOnFocus
                              submitBehavior="submit"
                              class="text-m3-on-surface"
                              onChange={({ value }) => renameDraft.set(value)}
                              onKeyDown={(e) => {
                                if (e.key === "Escape") cancelRename();
                                else if (e.key === "Enter") commitRename();
                              }}
                              onSubmit={commitRename}
                              onBlur={commitRename}
                              style={{
                                flex: 1,
                                height: 22,
                                fontSize: 12,
                              }}
                            />
                          </View>
                        </View>
                      );
                    }

                    return (
                      <ContextMenu
                        presentation="popover"
                        trigger={
                          <Tooltip text={row.path} placement="right">
                            <BaseButton
                              onPress={() => {
                                selectedRowKey.set(key);
                                toggleDir(row.path);
                              }}
                              class="rounded-full hover:bg-m3-on-surface/8 active:bg-m3-on-surface/10 transition-colors"
                              style={{
                                height: ROW_H,
                                paddingLeft: padLeft,
                                paddingRight: 8,
                                flexDirection: "row",
                                alignItems: "center",
                                gap: 6,
                                opacity: isCut ? 0.45 : 1,
                              }}
                            >
                              <Icon
                                source={
                                  row.collapsed ? CHEVRON_RIGHT : EXPAND_MORE
                                }
                                size={15}
                                color="onSurfaceVariant"
                              />
                              <Icon
                                source={row.collapsed ? FOLDER : FOLDER_OPEN}
                                size={15}
                                color="onSurfaceVariant"
                              />
                              <Text
                                class="truncate text-m3-on-surface-variant"
                                style={{
                                  flex: 1,
                                  fontSize: 12,
                                  fontWeight: "600",
                                }}
                              >
                                {row.label}
                              </Text>
                            </BaseButton>
                          </Tooltip>
                        }
                      >
                        <MenuItem
                          leadingIcon={<Icon source={NOTE_ADD} size={18} />}
                          label={t("fileTree.menu.newFile")}
                          onSelect={() => beginCreate("file", row.path)}
                        />
                        <MenuItem
                          leadingIcon={
                            <Icon source={CREATE_NEW_FOLDER} size={18} />
                          }
                          label={t("fileTree.menu.newFolder")}
                          onSelect={() => beginCreate("dir", row.path)}
                        />
                        {activeCut ? (
                          <MenuItem
                            leadingIcon={
                              <Icon source={CONTENT_PASTE} size={18} />
                            }
                            label={t("fileTree.menu.paste")}
                            onSelect={() => pasteInto(row.path)}
                          />
                        ) : null}
                        <MenuDivider />
                        <MenuItem
                          leadingIcon={<Icon source={EDIT} size={18} />}
                          label={t("fileTree.menu.rename")}
                          onSelect={() =>
                            beginRename(
                              { kind: "dir", path: row.path },
                              leafNameOf(row.path),
                            )
                          }
                        />
                        <MenuItem
                          leadingIcon={<Icon source={CONTENT_CUT} size={18} />}
                          label={t("fileTree.menu.cut")}
                          onSelect={() =>
                            beginCut({
                              kind: "dir",
                              path: row.path,
                              label: row.label,
                            })
                          }
                        />
                        <MenuItem
                          leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                          label={t("fileTree.menu.copyPath")}
                          onSelect={() => copyPathToClipboard(row.path)}
                        />
                        {isDesktop ? (
                          <MenuItem
                            leadingIcon={
                              <Icon source={OPEN_IN_NEW} size={18} />
                            }
                            label={t("fileTree.menu.revealInExplorer")}
                            onSelect={() => revealInExplorer(row.path)}
                          />
                        ) : null}
                        <MenuDivider />
                        <MenuItem
                          leadingIcon={<Icon source={DELETE} size={18} />}
                          label={t("fileTree.menu.delete")}
                          destructive
                          onSelect={() => deleteWorkspaceDir(row.path)}
                        />
                      </ContextMenu>
                    );
                  }

                  if (row.type === "asset") {
                    const isRenaming =
                      renaming?.kind === "asset" && renaming.path === row.path;
                    const isCut =
                      activeCut?.kind === "asset" && activeCut.path === row.path;

                    if (isRenaming) {
                      return (
                        <View
                          style={{
                            height: ROW_H,
                            paddingLeft: padLeft + 10,
                            paddingRight: 4,
                            flexDirection: "row",
                            alignItems: "center",
                          }}
                        >
                          <View
                            class="bg-m3-surface-container-highest border border-m3-primary"
                            style={{
                              flex: 1,
                              height: 26,
                              borderRadius: 8,
                              paddingLeft: 8,
                              paddingRight: 8,
                              flexDirection: "row",
                              alignItems: "center",
                              gap: 6,
                            }}
                          >
                            <Icon source={IMAGE} size={15} color="primary" />
                            <Input
                              value={renameDraft()}
                              autoFocus
                              selectTextOnFocus
                              submitBehavior="submit"
                              class="text-m3-on-surface"
                              onChange={({ value }) => renameDraft.set(value)}
                              onKeyDown={(e) => {
                                if (e.key === "Escape") cancelRename();
                                else if (e.key === "Enter") commitRename();
                              }}
                              onSubmit={commitRename}
                              onBlur={commitRename}
                              style={{
                                flex: 1,
                                height: 22,
                                fontSize: 12,
                              }}
                            />
                          </View>
                        </View>
                      );
                    }

                    return (
                      <ContextMenu
                        presentation="popover"
                        trigger={
                          <Tooltip text={row.path} placement="right">
                            <BaseButton
                              onPress={() => {
                                selectedRowKey.set(key);
                                copyRelativeToActiveDmk(row.path);
                              }}
                              class="rounded-full hover:bg-m3-on-surface/8 active:bg-m3-on-surface/10 transition-colors"
                              style={{
                                height: ROW_H,
                                paddingLeft: padLeft + 10,
                                paddingRight: 10,
                                flexDirection: "row",
                                alignItems: "center",
                                gap: 8,
                                opacity: isCut ? 0.45 : 1,
                              }}
                            >
                              <Icon
                                source={IMAGE}
                                size={15}
                                color="onSurfaceVariant"
                              />
                              <Text
                                class="truncate text-m3-on-surface-variant"
                                style={{
                                  flex: 1,
                                  fontSize: 12,
                                  opacity: 0.85,
                                }}
                              >
                                {row.name}
                              </Text>
                            </BaseButton>
                          </Tooltip>
                        }
                      >
                        <MenuItem
                          leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                          label={t("fileTree.menu.copyRelativePath")}
                          onSelect={() => copyRelativeToActiveDmk(row.path)}
                        />
                        <MenuItem
                          leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                          label={t("fileTree.menu.copyPath")}
                          onSelect={() => copyPathToClipboard(row.path)}
                        />
                        <MenuDivider />
                        <MenuItem
                          leadingIcon={<Icon source={EDIT} size={18} />}
                          label={t("fileTree.menu.rename")}
                          onSelect={() =>
                            beginRename(
                              { kind: "asset", path: row.path },
                              row.name,
                            )
                          }
                        />
                        <MenuItem
                          leadingIcon={<Icon source={CONTENT_CUT} size={18} />}
                          label={t("fileTree.menu.cut")}
                          onSelect={() =>
                            beginCut({
                              kind: "asset",
                              path: row.path,
                              label: row.name,
                            })
                          }
                        />
                        {isDesktop ? (
                          <MenuItem
                            leadingIcon={
                              <Icon source={OPEN_IN_NEW} size={18} />
                            }
                            label={t("fileTree.menu.revealInExplorer")}
                            onSelect={() => revealInExplorer(row.path)}
                          />
                        ) : null}
                        <MenuDivider />
                        <MenuItem
                          leadingIcon={<Icon source={DELETE} size={18} />}
                          label={t("fileTree.menu.delete")}
                          destructive
                          onSelect={() => deleteWorkspaceAsset(row.path)}
                        />
                      </ContextMenu>
                    );
                  }

                  const { file, fileIndex: idx } = row;
                  const isFocused = idx === curFile;
                  const isSimActive =
                    idx === curDmk || idx === curWorld || idx === curShader;
                  const isRenaming =
                    renaming?.kind === "file" && renaming.index === idx;
                  const isCut =
                    activeCut?.kind === "file" && activeCut.index === idx;
                  const isLastDmk = file.kind === "dmk" && dmkCount <= 1;
                  const isActiveWorld = idx === curWorld;
                  const isActiveShader = idx === curShader;
                  const icon = fileKindIcon(file.kind);

                  if (isRenaming) {
                    return (
                      <View
                        style={{
                          height: ROW_H,
                          paddingLeft: padLeft + 10,
                          paddingRight: 4,
                          flexDirection: "row",
                          alignItems: "center",
                        }}
                      >
                        <View
                          class="bg-m3-surface-container-highest border border-m3-primary"
                          style={{
                            flex: 1,
                            height: 26,
                            borderRadius: 8,
                            paddingLeft: 8,
                            paddingRight: 8,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: 6,
                          }}
                        >
                          <Icon source={icon} size={15} color="primary" />
                          <Input
                            value={renameDraft()}
                            autoFocus
                            selectTextOnFocus
                            submitBehavior="submit"
                            class="text-m3-on-surface"
                            onChange={({ value }) => renameDraft.set(value)}
                            onKeyDown={(e) => {
                              if (e.key === "Escape") cancelRename();
                              else if (e.key === "Enter") commitRename();
                            }}
                            onSubmit={commitRename}
                            onBlur={commitRename}
                            style={{
                              flex: 1,
                              height: 22,
                              fontSize: 12,
                            }}
                          />
                        </View>
                      </View>
                    );
                  }

                  return (
                    <ContextMenu
                      presentation="popover"
                      trigger={
                        <BaseButton
                          selected={isFocused}
                          onPress={() => handleFilePress(idx, key)}
                          class="rounded-full hover:bg-m3-on-surface/8 active:bg-m3-on-surface/10 transition-colors"
                          style={{
                            flex: 1,
                            height: ROW_H,
                            paddingLeft: padLeft + 10,
                            paddingRight: 10,
                            flexDirection: "row",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 6,
                            opacity: isCut ? 0.45 : 1,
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
                              source={icon}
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
                              {file.name}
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
                                    backgroundColor: fileKindDotColor(file.kind),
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
                        onSelect={() =>
                          beginRename({ kind: "file", index: idx }, file.name)
                        }
                      />
                      <MenuItem
                        leadingIcon={<Icon source={CONTENT_CUT} size={18} />}
                        label={t("fileTree.menu.cut")}
                        onSelect={() =>
                          beginCut({
                            kind: "file",
                            index: idx,
                            label: file.name,
                          })
                        }
                      />
                      <MenuItem
                        leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                        label={t("fileTree.menu.duplicate")}
                        onSelect={() => duplicateWorkspaceFile(idx)}
                      />
                      <MenuItem
                        leadingIcon={<Icon source={CONTENT_COPY} size={18} />}
                        label={t("fileTree.menu.copyPath")}
                        onSelect={() => copyPathToClipboard(file.relPath)}
                      />
                      {isDesktop ? (
                        <MenuItem
                          leadingIcon={<Icon source={OPEN_IN_NEW} size={18} />}
                          label={t("fileTree.menu.revealInExplorer")}
                          onSelect={() => revealInExplorer(file.relPath)}
                        />
                      ) : null}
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
          </Scroll>
        }
      >
        <MenuItem
          leadingIcon={<Icon source={NOTE_ADD} size={18} />}
          label={t("fileTree.menu.newFile")}
          onSelect={() => beginCreate("file", "")}
        />
        <MenuItem
          leadingIcon={<Icon source={CREATE_NEW_FOLDER} size={18} />}
          label={t("fileTree.menu.newFolder")}
          onSelect={() => beginCreate("dir", "")}
        />
        {() =>
          cutItem() ? (
            <MenuItem
              leadingIcon={<Icon source={CONTENT_PASTE} size={18} />}
              label={t("fileTree.menu.paste")}
              onSelect={() => pasteInto("")}
            />
          ) : null
        }
        <MenuDivider />
        <MenuItem
          leadingIcon={<Icon source={CODE} size={18} />}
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
        {isDesktop ? (
          <>
            <MenuDivider />
            <MenuItem
              leadingIcon={<Icon source={OPEN_IN_NEW} size={18} />}
              label={t("fileTree.menu.revealInExplorer")}
              onSelect={() => revealInExplorer("")}
            />
          </>
        ) : null}
        <MenuDivider />
        <MenuItem
          leadingIcon={<Icon source={RESTART_ALT} size={18} />}
          label={t("fileTree.menu.undoDelete")}
          onSelect={undoWorkspaceDelete}
        />
        <MenuItem
          leadingIcon={<Icon source={REFRESH} size={18} />}
          label={t("fileTree.menu.refresh")}
          onSelect={refreshWorkspaceFiles}
        />
      </ContextMenu>
    </Card>
  );
}
