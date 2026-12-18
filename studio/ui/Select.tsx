import { reduceMotion, signal, Text, View } from "nsh";
import { Select } from "nsh/base";
import { Icon } from "nsh-icon";
import { Check, ChevronDown } from "nsh-icon-lucide";
import { M3_TRANSITION } from "./motion";
import { iconClass, STUDIO_RADIUS, studioTokens } from "./theme";

interface StudioSelectProps<T extends string> {
  label: string;
  value: T;
  items: { value: T; title: string; icon?: string; disabled?: boolean }[];
  onChange: (value: T) => void;
}

/** Tonal selector with an anchored Material menu. */
export function StudioSelect<T extends string>(props: StudioSelectProps<T>) {
  const expanded = signal(false);
  const optionFor = (value: string | null) => props.items.find((item) => item.value === value);
  const triggerRole = () => expanded() ? "onPrimary" : "onPrimaryContainer";

  return (
    <Select
      accessibilityLabel={props.label}
      items={props.items}
      value={props.value}
      presentation="popover"
      placement="bottom"
      cover={false}
      offset={6}
      onOpenChange={({ open }) => expanded.set(open)}
      onChange={({ value }) => {
        const item = optionFor(value);
        if (item && !item.disabled) props.onChange(item.value);
      }}
      trigger={
        <View
          class={reduceMotion() ? "" : "active:scale-95"}
          hoverStyle={{ borderColor: studioTokens().accent.primary }}
          focusVisibleStyle={{ borderColor: studioTokens().accent.primary }}
          style={{
            width: 156,
            height: 44,
            paddingHorizontal: 14,
            gap: 10,
            flexDirection: "row",
            alignItems: "center",
            borderRadius: expanded() ? STUDIO_RADIUS.lg : 22,
            borderWidth: 2,
            borderColor: "transparent",
            backgroundColor: expanded()
              ? studioTokens().accent.primary
              : studioTokens().accent.primaryContainer,
            ...(!reduceMotion() && M3_TRANSITION.button),
          }}
        >
          {() => {
            const icon = optionFor(props.value)?.icon;
            return icon ? (
              <Icon icon={icon} size={18} class={iconClass(triggerRole())} />
            ) : null;
          }}
          <Text
            style={{
              flex: 1,
              fontSize: 14,
              fontWeight: "600",
              color: studioTokens().accent[triggerRole()],
            }}
          >
            {() => optionFor(props.value)?.title}
          </Text>
          <View
            style={{
              transform: [{ rotate: expanded() ? "180deg" : "0deg" }],
              ...(!reduceMotion() && M3_TRANSITION.button),
            }}
          >
            <Icon icon={ChevronDown} size={18} class={iconClass(triggerRole())} />
          </View>
        </View>
      }
      popupClass="shadow-lg"
      popupStyle={{
        backgroundColor: studioTokens().surface.high,
        borderRadius: 24,
        padding: 6,
        ...(!reduceMotion() && M3_TRANSITION.shape),
      }}
      popupStartingStyle={reduceMotion() ? undefined : { opacity: 0, transform: [{ scale: 0.94 }] }}
      popupEndingStyle={reduceMotion() ? undefined : { opacity: 0, transform: [{ scale: 0.98 }] }}
      itemClass="group disabled:opacity-45"
      renderItem={(item) => {
        const selected = () => props.value === item.value;
        const icon = optionFor(item.value)?.icon;
        return (
          <View
            style={{
              borderRadius: 22,
              backgroundColor: selected() ? studioTokens().accent.primaryContainer : "transparent",
            }}
          >
            <View
              class="group-focus:bg-slate-500/15"
              style={{
                height: 44,
                borderRadius: 22,
                gap: 10,
                paddingHorizontal: 10,
                flexDirection: "row",
                alignItems: "center",
                transitionProperty: "background-color",
                transitionDuration: reduceMotion() ? 0 : 75,
                transitionTimingFunction: "ease-out",
              }}
            >
              {icon ? (
                <Icon
                  icon={icon}
                  size={18}
                  class={iconClass(selected() ? "onPrimaryContainer" : "secondary")}
                />
              ) : null}
              <Text
                style={{
                  flex: 1,
                  fontSize: 14,
                  fontWeight: selected() ? "600" : "500",
                  color: selected()
                    ? studioTokens().accent.onPrimaryContainer
                    : studioTokens().text.primary,
                }}
              >
                {item.title}
              </Text>
              {() => selected()
                ? <Icon icon={Check} size={18} strokeWidth={2.4} class={iconClass("primary")} />
                : null}
            </View>
          </View>
        );
      }}
    />
  );
}
