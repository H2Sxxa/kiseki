import { signal, untracked } from "nsh";

export interface ToastMessage {
  key: string;
  kind: "success" | "error" | "warning";
  message: string;
  action?: { label: string; run: () => void };
}

export const toasts = signal<ToastMessage[]>([]);
const timers = new Map<string, ReturnType<typeof setTimeout>>();

export function dismissToast(key: string) {
  const timer = timers.get(key);
  if (timer !== undefined) clearTimeout(timer);
  timers.delete(key);
  const current = untracked(toasts);
  if (current.some((item) => item.key === key)) {
    toasts.set(current.filter((item) => item.key !== key));
  }
}

export function showToast(item: ToastMessage) {
  dismissToast(item.key);
  const current = untracked(toasts);
  toasts.set([...current, item]);
  if (item.kind === "success") {
    timers.set(item.key, setTimeout(() => dismissToast(item.key), 2000));
  }
}

export function reportStorageError(message: string) {
  if (message) showToast({ key: message, kind: "error", message });
}
