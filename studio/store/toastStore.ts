import type { SnackbarHostRef, SnackbarTone } from "nsh-m3";

export interface ToastMessage {
  key: string;
  kind: "success" | "error" | "warning";
  message: string;
  action?: { label: string; run: () => void };
}

const KIND_TONE: Record<ToastMessage["kind"], SnackbarTone> = {
  success: "tertiary",
  warning: "secondary",
  error: "error",
};

const KIND_DURATION_MS: Record<ToastMessage["kind"], number> = {
  success: 2500,
  warning: 4000,
  error: 0,
};

let hostRef: SnackbarHostRef | null = null;
const actions = new Map<string, () => void>();
const pending: ToastMessage[] = [];

function dispatchToHost(host: SnackbarHostRef, item: ToastMessage) {
  if (item.action) {
    actions.set(item.key, item.action.run);
  } else {
    actions.delete(item.key);
  }
  host.show({
    id: item.key,
    tone: KIND_TONE[item.kind],
    message: item.message,
    actionLabel: item.action?.label ?? null,
    closeable: true,
    durationMs: KIND_DURATION_MS[item.kind],
  });
}

export function attachToastHost(host: SnackbarHostRef | null) {
  hostRef = host;
  if (host && pending.length > 0) {
    for (const item of pending.splice(0, pending.length)) {
      dispatchToHost(host, item);
    }
  }
}

export function handleToastAction(id: string) {
  const run = actions.get(id);
  actions.delete(id);
  run?.();
}

export function handleToastDismiss(id: string) {
  actions.delete(id);
}

export function dismissToast(key: string) {
  actions.delete(key);
  const pendingIdx = pending.findIndex((item) => item.key === key);
  if (pendingIdx !== -1) pending.splice(pendingIdx, 1);
  hostRef?.dismiss(key);
}

export function showToast(item: ToastMessage) {
  if (!hostRef) {
    const idx = pending.findIndex((entry) => entry.key === item.key);
    if (idx !== -1) {
      pending[idx] = item;
    } else {
      pending.push(item);
    }
    return;
  }
  dispatchToHost(hostRef, item);
}

export function reportStorageError(message: string) {
  if (message) showToast({ key: message, kind: "error", message });
}
