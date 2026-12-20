import { Snackbar } from "nsh-m3";
import { dismissToast, toasts } from "../store/toastStore";

/** Global toast host backed by `nsh-m3` `Snackbar`. */
export function ToastHost() {
  const active = () => {
    const list = toasts();
    return list.length > 0 ? list[list.length - 1] : null;
  };

  return (
    <Snackbar
      open={active() !== null}
      message={active()?.message ?? ""}
      actionLabel={active()?.action?.label ?? null}
      closeable
      onAction={() => {
        const item = active();
        if (!item) return;
        dismissToast(item.key);
        item.action?.run();
      }}
      onDismiss={() => {
        const item = active();
        if (item) dismissToast(item.key);
      }}
    />
  );
}
