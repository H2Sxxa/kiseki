import { Text, View } from "nsh";
import { Switch } from "nsh-m3";

export interface StudioSwitchProps {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

/** Labeled toggle row backed by `nsh-m3` `Switch`. */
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
          class="text-m3-on-surface"
          style={{ fontSize: 13, fontWeight: "500" }}
        >
          {props.label}
        </Text>
        {props.description ? (
          <Text class="text-m3-on-surface-variant" style={{ fontSize: 11.5 }}>
            {props.description}
          </Text>
        ) : null}
      </View>

      <Switch
        checked={props.checked}
        icons
        accessibilityLabel={props.label}
        onChange={({ checked }) => props.onChange(checked)}
      />
    </View>
  );
}
