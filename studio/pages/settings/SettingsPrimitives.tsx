import { Text, View } from "nsh";
import type { JSX, StyleProp, ViewStyle } from "nsh";
import { Card, Divider, M3, Switch } from "nsh-m3";

/** Section title and subtitle header used across Settings pages. */
export function SettingsSectionHeader(props: {
  title: () => string;
  desc?: () => string;
}) {
  return (
    <View style={{ gap: 3, paddingHorizontal: 4 }}>
      <Text
        class="text-m3-on-surface"
        style={{ ...M3.typography("titleMedium"), fontWeight: "600" }}
      >
        {props.title}
      </Text>
      {props.desc ? (
        <Text
          class="text-m3-on-surface-variant"
          style={M3.typography("bodySmall")}
        >
          {props.desc}
        </Text>
      ) : null}
    </View>
  );
}

/** Elevated tonal card grouping related settings rows. */
export function SettingsCard(props: {
  children?: JSX.Element;
  style?: StyleProp<ViewStyle>;
}) {
  return (
    <Card
      variant="filled"
      containerColor="surfaceContainer"
      shape="large"
      elevation={0}
      style={[{ paddingVertical: 4, overflow: "hidden" }, props.style]}
    >
      {props.children}
    </Card>
  );
}

/** Two-column settings row with label/description on the left and controls on the right. */
export function SettingsRow(props: {
  title: () => string;
  description: () => string;
  children?: JSX.Element;
}) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 20,
        paddingHorizontal: 20,
        paddingVertical: 14,
        minHeight: 62,
      }}
    >
      <View style={{ flex: 1, minWidth: 0, gap: 3 }}>
        <Text
          class="text-m3-on-surface"
          style={{ fontSize: 14, fontWeight: "500" }}
        >
          {props.title}
        </Text>
        <Text
          class="text-m3-on-surface-variant"
          style={{ fontSize: 12, lineHeight: 17 }}
        >
          {props.description}
        </Text>
      </View>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 8,
          flexShrink: 0,
        }}
      >
        {props.children}
      </View>
    </View>
  );
}

/** Settings row with a built-in M3E Switch matching `SettingsRow` rhythm. */
export function SettingsSwitchRow(props: {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <View
      style={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 20,
        paddingHorizontal: 20,
        paddingVertical: 14,
        minHeight: 62,
      }}
    >
      <View style={{ flex: 1, minWidth: 0, gap: 3 }}>
        <Text
          class="text-m3-on-surface"
          style={{ fontSize: 14, fontWeight: "500" }}
        >
          {props.label}
        </Text>
        {props.description ? (
          <Text
            class="text-m3-on-surface-variant"
            style={{ fontSize: 12, lineHeight: 17 }}
          >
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

/** Inset horizontal separator inside a settings card. */
export function SettingsDivider() {
  return <Divider inset="middleInset" />;
}
