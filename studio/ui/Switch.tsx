import { Text, View } from "nsh";
import { Switch as BaseSwitch } from "nsh/base";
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
        trackStyle={{
          width: 36,
          height: 20,
          borderRadius: STUDIO_RADIUS.pill,
          padding: 2,
          justifyContent: "center",
          alignItems: props.checked ? "flex-end" : "flex-start",
          backgroundColor: props.checked
            ? studioTokens().accent.primary
            : studioTokens().surface.highest,
        }}
        thumbStyle={{
          width: 16,
          height: 16,
          borderRadius: 8,
          backgroundColor: props.checked
            ? studioTokens().accent.onPrimary
            : studioTokens().text.secondary,
        }}
      />
    </View>
  );
}
