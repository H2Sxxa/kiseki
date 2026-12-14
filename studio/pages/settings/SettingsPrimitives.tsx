import { Text, View } from "nsh";
import type { JSX } from "nsh";
import { studioTokens } from "../../ui";

/** Section title and subtitle header used across Settings pages. */
export function SettingsSectionHeader(props: {
  title: () => string;
  desc: () => string;
}) {
  return (
    <View style={{ gap: 4 }}>
      <Text
        style={{
          fontSize: 17,
          fontWeight: "600",
          color: studioTokens().text.primary,
        }}
      >
        {props.title}
      </Text>
      <Text
        style={{
          fontSize: 12,
          color: studioTokens().text.secondary,
        }}
      >
        {props.desc}
      </Text>
    </View>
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
          {props.title}
        </Text>
        <Text
          style={{
            fontSize: 11.5,
            color: studioTokens().text.muted,
          }}
        >
          {props.description}
        </Text>
      </View>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 6,
          flexShrink: 0,
        }}
      >
        {props.children}
      </View>
    </View>
  );
}

/** Hairline horizontal separator inside a settings card. */
export function SettingsDivider() {
  return (
    <View
      style={{
        height: 1,
        backgroundColor: studioTokens().surface.high,
      }}
    />
  );
}
