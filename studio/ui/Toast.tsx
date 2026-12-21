import { cleanup } from "nsh";
import { SnackbarHost, type SnackbarHostRef } from "nsh-m3";
import {
  attachToastHost,
  handleToastAction,
  handleToastDismiss,
} from "../store/toastStore";

/** Global toast host backed by `nsh-m3` `SnackbarHost`. */
export function ToastHost() {
  cleanup(() => attachToastHost(null));

  return (
    <SnackbarHost
      ref={(el: SnackbarHostRef) => attachToastHost(el)}
      placement="bottomRight"
      maxVisible={3}
      onAction={({ id }) => handleToastAction(id)}
      onDismiss={({ id }) => handleToastDismiss(id)}
    />
  );
}
