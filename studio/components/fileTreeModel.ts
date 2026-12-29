import type { FileSummary } from "../store/studioStore";

export interface DirNode {
  type: "dir";
  name: string;
  label: string;
  path: string;
  children: TreeNode[];
}

export interface CodeFileNode {
  type: "file";
  name: string;
  path: string;
  file: FileSummary;
  fileIndex: number;
}

export interface AssetFileNode {
  type: "asset";
  name: string;
  path: string;
}

export type TreeNode = DirNode | CodeFileNode | AssetFileNode;

export type FlatRow =
  | { type: "dir"; depth: number; label: string; path: string; collapsed: boolean }
  | { type: "file"; depth: number; file: FileSummary; fileIndex: number }
  | { type: "asset"; depth: number; name: string; path: string };

/** Computes a POSIX relative path (`./...` or `../...`) from `fromFileRel` to `targetRel`. */
export function computeRelativePath(fromFileRel: string, targetRel: string): string {
  const fromDir = fromFileRel.split("/").filter(Boolean).slice(0, -1);
  const toParts = targetRel.split("/").filter(Boolean);
  let common = 0;
  while (
    common < fromDir.length &&
    common < toParts.length &&
    fromDir[common] === toParts[common]
  ) {
    common += 1;
  }
  const ups = fromDir.length - common;
  const tail = toParts.slice(common);
  if (ups === 0) {
    return `./${tail.join("/")}`;
  }
  return `${"../".repeat(ups)}${tail.join("/")}`;
}

/**
 * Builds a real directory tree with VS Code-style Compact Folders (single-child directory chains
 * merged into one node) and optional case-insensitive substring filtering.
 */
export function buildCompactFileTree(
  files: FileSummary[],
  assets: string[],
  dirs: string[],
): TreeNode[] {
  const root: DirNode = {
    type: "dir",
    name: "",
    label: "",
    path: "",
    children: [],
  };

  const ensureDir = (segments: string[]): DirNode => {
    let cur = root;
    let curPath = "";
    for (const seg of segments) {
      curPath = curPath ? `${curPath}/${seg}` : seg;
      let next = cur.children.find(
        (c): c is DirNode => c.type === "dir" && c.name === seg,
      );
      if (!next) {
        next = {
          type: "dir",
          name: seg,
          label: seg,
          path: curPath,
          children: [],
        };
        cur.children.push(next);
      }
      cur = next;
    }
    return cur;
  };

  // Seed all known directories (including empty ones).
  for (const dirPath of dirs) {
    const segs = dirPath.split("/").filter(Boolean);
    if (segs.length > 0) ensureDir(segs);
  }

  for (let i = 0; i < files.length; i++) {
    const file = files[i];
    const rel = file.relPath || file.name;
    const parts = rel.split("/").filter(Boolean);
    const parent = ensureDir(parts.slice(0, -1));
    parent.children.push({
      type: "file",
      name: parts[parts.length - 1] ?? file.name,
      path: rel,
      file,
      fileIndex: i,
    });
  }

  for (const assetPath of assets) {
    const parts = assetPath.split("/").filter(Boolean);
    if (parts.length === 0) continue;
    const parent = ensureDir(parts.slice(0, -1));
    parent.children.push({
      type: "asset",
      name: parts[parts.length - 1],
      path: assetPath,
    });
  }

  const sortAndCompact = (nodes: TreeNode[]): TreeNode[] => {
    const compacted: TreeNode[] = nodes.map((node) => {
      if (node.type !== "dir") return node;
      let cur: DirNode = {
        ...node,
        children: sortAndCompact(node.children),
      };
      while (cur.children.length === 1 && cur.children[0].type === "dir") {
        const only = cur.children[0];
        cur = {
          type: "dir",
          name: only.name,
          label: `${cur.label}/${only.label}`,
          path: only.path,
          children: only.children,
        };
      }
      return cur;
    });

    compacted.sort((a, b) => {
      const aDir = a.type === "dir" ? 0 : 1;
      const bDir = b.type === "dir" ? 0 : 1;
      if (aDir !== bDir) return aDir - bDir;
      const aName = a.type === "dir" ? a.label : a.name;
      const bName = b.type === "dir" ? b.label : b.name;
      return aName.localeCompare(bName, undefined, { sensitivity: "base" });
    });

    return compacted;
  };

  return sortAndCompact(root.children);
}

/** Flattens visible tree nodes into fixed-height render rows. */
export function flattenVisibleTree(
  nodes: TreeNode[],
  collapsed: Set<string>,
  depth = 0,
  out: FlatRow[] = [],
): FlatRow[] {
  for (const node of nodes) {
    if (node.type === "dir") {
      const isCollapsed = collapsed.has(node.path);
      out.push({
        type: "dir",
        depth,
        label: node.label,
        path: node.path,
        collapsed: isCollapsed,
      });
      if (!isCollapsed) {
        flattenVisibleTree(node.children, collapsed, depth + 1, out);
      }
    } else if (node.type === "file") {
      out.push({
        type: "file",
        depth,
        file: node.file,
        fileIndex: node.fileIndex,
      });
    } else {
      out.push({
        type: "asset",
        depth,
        name: node.name,
        path: node.path,
      });
    }
  }
  return out;
}

/** Collects every compacted directory node path in `nodes` (for Collapse All). */
export function collectAllDirPaths(nodes: TreeNode[], out: string[] = []): string[] {
  for (const node of nodes) {
    if (node.type === "dir") {
      out.push(node.path);
      collectAllDirPaths(node.children, out);
    }
  }
  return out;
}

/** Returns all compacted ancestor directory paths containing `targetFilePath` (for Reveal Active File). */
export function ancestorDirPaths(nodes: TreeNode[], targetFilePath: string): string[] {
  const result: string[] = [];
  const walk = (list: TreeNode[]): boolean => {
    for (const node of list) {
      if (node.type === "file" && node.path === targetFilePath) {
        return true;
      }
      if (node.type === "dir") {
        if (walk(node.children)) {
          result.push(node.path);
          return true;
        }
      }
    }
    return false;
  };
  walk(nodes);
  return result;
}

/**
 * Computes VS Code / Zed-style minimal disambiguating parent paths for colliding workspace names.
 * Unique workspace names map to `null` to keep the switcher menu uncluttered.
 */
export function buildWorkspaceDisambiguators(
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
