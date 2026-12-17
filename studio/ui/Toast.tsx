import { createMotion, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Icon } from "nsh-icon";
import { Check, CircleAlert, TriangleAlert, X } from "nsh-icon-lucide";
import { dismissToast, toasts, type ToastMessage } from "../store/toastStore";
import { StudioButton } from "./Button";
import { IconButton } from "./IconButton";
import { M3_MOTION, M3_SPRING } from "./motion";
import { iconClass, STUDIO_RADIUS, studioTokens } from "./theme";

const icons = { success: Check, error: CircleAlert, warning: TriangleAlert };

function Toast(props: { item: ToastMessage }) {
  const { key, kind, message, action } = props.item;
  const motion = createMotion({
    enter: M3_MOTION.dockEnter,
    spring: M3_SPRING.defaultSpatial,
  });
  return (
    <View
      class="shadow-xl"
      style={{
        flexDirection: "row",
        alignItems: "center",
        backgroundColor: studioTokens().surface.highest,
        borderRadius: STUDIO_RADIUS.xl,
        paddingLeft: 14,
        paddingRight: 8,
        paddingVertical: 8,
        gap: 8,
        minHeight: 44,
        maxWidth: "100%",
        ...motion.style,
      }}
    >
      <Icon icon={icons[kind]} size={18} class={iconClass(kind === "error" ? "danger" : "primary")} />
      <Text style={{ flexShrink: 1, fontSize: 13, color: studioTokens().text.primary }}>
        {message}
      </Text>
      {action ? (
        <StudioButton
          label={action.label}
          variant="tonal"
          onPress={() => {
            dismissToast(key);
            action.run();
          }}
        />
      ) : null}
      <IconButton icon={X} label={t("toast.close")} onPress={() => dismissToast(key)} />
    </View>
  );
}

export function ToastHost() {
  return (
    <View
      style={{
        position: "absolute",
        bottom: 112,
        left: 12,
        right: 12,
        alignItems: "center",
        pointerEvents: "box-none",
      }}
    >
      <View style={{ width: "100%", maxWidth: 440, gap: 8, alignItems: "center", pointerEvents: "box-none" }}>
        {() => toasts().slice(-3).map((item) => <Toast item={item} />)}
      </View>
    </View>
  );
}
