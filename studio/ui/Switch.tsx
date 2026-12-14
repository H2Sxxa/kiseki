import { Text, View } from "nsh";
import { Switch as BaseSwitch } from "nsh/base";
import { M3_TRANSITION } from "./motion";
import { STUDIO_RADIUS, studioTokens } from "./theme";

export interface StudioSwitchProps {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

/** Styled toggle switch wrapping `nsh/base` `Switch` with reactive light/dark tokens. */
export function StudioSwitch(props: StudioSwitchProps) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 20,
      }}
    >
      <View style={{ flex: 1, minWidth: 0, gap: 3 }}>
        <Text
          style={{
            fontSize: 13,
            fontWeight: "500",
            color: studioTokens().text.primary,
          }}
        >
          {props.label}
        </Text>
        {props.description ? (
          <Text style={{ fontSize: 11.5, color: studioTokens().text.muted }}>
            {props.description}
          </Text>
        ) : null}
      </View>

      <BaseSwitch
        checked={props.checked}
        accessibilityLabel={props.label}
        onChange={({ checked }) => props.onChange(checked)}
        class="active:scale-95"
        trackStyle={{
          width: 38,
          height: 22,
          borderRadius: STUDIO_RADIUS.pill,
          padding: 3,
          justifyContent: "center",
          alignItems: "flex-start",
          backgroundColor: props.checked
            ? studioTokens().accent.primary
            : studioTokens().surface.highest,
          ...M3_TRANSITION.color,
        }}
        thumbStyle={{
          width: 16,
          height: 16,
          borderRadius: 8,
          transform: [
            { translateX: props.checked ? 16 : 0 },
            { scale: props.checked ? 1 : 0.78 },
          ],
          backgroundColor: props.checked
            ? studioTokens().accent.onPrimary
            : studioTokens().text.secondary,
          ...M3_TRANSITION.button,
        }}
      />
    </View>
  );
}
