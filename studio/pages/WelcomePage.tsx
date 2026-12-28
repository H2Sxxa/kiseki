import {
  colorScheme,
  Image,
  platform,
  Scroll,
  signal,
  Text,
  View,
} from "nsh";
import { t } from "nsh/i18n";
import {
  BottomSheet,
  Button,
  Card,
  Icon,
  IconButton,
  M3,
  Shape,
  ThemeToggleButton,
  Tooltip,
  type ColorRole,
  type MaterialShape,
} from "nsh-m3";
import {
  AUTO_AWESOME,
  CLOSE,
  CREATE_NEW_FOLDER,
  EXPAND_LESS,
  FOLDER,
  FOLDER_OPEN,
  HISTORY,
  MENU_BOOK,
  PLAY_ARROW,
  SETTINGS,
} from "nsh-m3/icons/outlined";
import kisekiLogo from "../assets/kiseki.png";
import {
  navigateTo,
  openDemoWorkspace,
  openWorkspaceAt,
  pickAndCreateWorkspace,
  pickAndOpenWorkspace,
  recentWorkspaces,
  removeRecentWorkspace,
  setThemePreference,
  type RecentWorkspace,
} from "../store/studioStore";

type WelcomeBreakpoint = "wide" | "medium" | "compact";

function classifyBreakpoint(width: number): WelcomeBreakpoint {
  if (width >= 760) return "wide";
  if (width >= 460) return "medium";
  return "compact";
}

const WORKSPACE_SHAPES: readonly MaterialShape[] = [
  "cookie6Sided",
  "clover4Leaf",
  "flower",
  "sunny",
  "cookie9Sided",
  "gem",
];

const HERO_EMBLEM_SHAPES: readonly MaterialShape[] = [
  "softBurst",
  "flower",
  "cookie9Sided",
  "clover4Leaf",
  "sunny",
];

interface LaunchActionTileProps {
  label: () => string;
  icon: string;
  shape: MaterialShape;
  shapeBg: ColorRole;
  shapeFg: ColorRole;
  isCompact: () => boolean;
  onPress: () => void;
}

/** Tactile M3 Expressive secondary launch tile with a crisp M3E Shape medallion. */
function LaunchActionTile(props: LaunchActionTileProps) {
  const hovered = signal(false);

  return (
    <Card
      variant="filled"
      containerColor={hovered() ? "surfaceContainerHigh" : "surfaceContainerLow"}
      shape="extraLarge"
      elevation={0}
      onMouseEnter={() => hovered.set(true)}
      onMouseLeave={() => hovered.set(false)}
      style={{
        flex: props.isCompact() ? 0 : 1,
        width: props.isCompact() ? "100%" : undefined,
        overflow: "hidden",
      }}
    >
      <View
        onPress={props.onPress}
        style={{
          flexDirection: "row",
          alignItems: "center",
          gap: 12,
          paddingHorizontal: 14,
          paddingVertical: 11,
          cursor: "pointer",
        }}
      >
        <Shape
          shape={props.shape}
          size={38}
          containerColor={props.shapeBg}
          contentColor={props.shapeFg}
        >
          <Icon source={props.icon} size={18} />
        </Shape>
        <Text
          class="text-m3-on-surface"
          style={{
            ...M3.typography("labelLarge"),
            fontWeight: "600",
            flex: 1,
            numberOfLines: 1,
            textOverflow: "ellipsis",
          }}
        >
          {props.label}
        </Text>
      </View>
    </Card>
  );
}

interface RecentWorkspaceRowProps {
  item: RecentWorkspace;
  index: number;
  total: number;
  onOpen?: () => void;
}

/** M3E segmented recent workspace row with Shape badge and middle-ellipsized path. */
function RecentWorkspaceRow(props: RecentWorkspaceRowProps) {
  const hovered = signal(false);
  const { item, index, total, onOpen } = props;
  const isFirst = index === 0;
  const isLast = index === total - 1;
  const topRadius = isFirst ? 18 : 6;
  const bottomRadius = isLast ? 18 : 6;

  const badgeShape: MaterialShape = item.exists
    ? WORKSPACE_SHAPES[index % WORKSPACE_SHAPES.length]
    : "ghostish";

  return (
    <Card
      variant="filled"
      containerColor={
        hovered() && item.exists
          ? "surfaceContainerHigh"
          : "surfaceContainerLowest"
      }
      shape="none"
      elevation={0}
      onMouseEnter={() => hovered.set(true)}
      onMouseLeave={() => hovered.set(false)}
      style={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        paddingLeft: 12,
        paddingRight: 8,
        paddingVertical: 10,
        borderTopLeftRadius: topRadius,
        borderTopRightRadius: topRadius,
        borderBottomLeftRadius: bottomRadius,
        borderBottomRightRadius: bottomRadius,
        opacity: item.exists ? 1 : 0.65,
      }}
    >
      {/* Main clickable workspace body (kept separate from the remove button to prevent bubbling) */}
      <View
        onPress={() => {
          if (item.exists) {
            onOpen?.();
            openWorkspaceAt(item.path);
          }
        }}
        style={{
          flex: 1,
          minWidth: 0,
          flexDirection: "row",
          alignItems: "center",
          gap: 12,
          cursor: item.exists ? "pointer" : "default",
        }}
      >
        <Shape
          shape={badgeShape}
          size={36}
          containerColor={item.exists ? "primaryContainer" : "errorContainer"}
          contentColor={item.exists ? "onPrimaryContainer" : "onErrorContainer"}
        >
          <Icon source={FOLDER} size={17} />
        </Shape>
        <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
          <Text
            class="text-m3-on-surface"
            style={{
              ...M3.typography("titleSmall"),
              fontWeight: "600",
              numberOfLines: 1,
              textOverflow: "ellipsis",
            }}
          >
            {item.name}
          </Text>
          <Text
            class="text-m3-on-surface-variant"
            style={{
              ...M3.typography("bodySmall"),
              numberOfLines: 1,
              textOverflow: "ellipsis-middle",
            }}
          >
            {item.exists
              ? item.path
              : t("welcome.missingDir", { path: item.path })}
          </Text>
        </View>
      </View>

      <Tooltip text={t("welcome.removeRecent")} placement="left">
        <IconButton
          accessibilityLabel={t("welcome.removeRecent")}
          variant="text"
          size={28}
          onPress={() => removeRecentWorkspace(item.path)}
        >
          <Icon source={CLOSE} size={15} />
        </IconButton>
      </Tooltip>
    </Card>
  );
}

interface RecentWorkspacesBodyProps {
  onOpen?: () => void;
  paddingHorizontal?: number;
}

/** Shared scrollable recent workspaces list + M3E empty state used in both the desktop panel and mobile BottomSheet. */
function RecentWorkspacesBody(props: RecentWorkspacesBodyProps) {
  const padX = props.paddingHorizontal ?? 14;

  return (
    <>
      {() => {
        const list = recentWorkspaces();
        if (list.length === 0) {
          return (
            <View
              style={{
                flex: 1,
                alignItems: "center",
                justifyContent: "center",
                paddingHorizontal: 28,
                paddingVertical: 28,
                gap: 14,
              }}
            >
              <Shape
                shape="clover4Leaf"
                size={68}
                containerColor="secondaryContainer"
                contentColor="onSecondaryContainer"
              >
                <Icon source={FOLDER_OPEN} size={26} />
              </Shape>
              <Text
                class="text-m3-on-surface-variant"
                style={{
                  ...M3.typography("bodySmall"),
                  textAlign: "center",
                  maxWidth: 280,
                }}
              >
                {() => t("welcome.hint")}
              </Text>
            </View>
          );
        }
        return (
          <Scroll
            style={{ flex: 1, minHeight: 0 }}
            contentStyle={{
              paddingHorizontal: padX,
              paddingBottom: 14,
              gap: 3,
            }}
          >
            {list.map((item, idx) => (
              <RecentWorkspaceRow
                item={item}
                index={idx}
                total={list.length}
                onOpen={props.onOpen}
              />
            ))}
          </Scroll>
        );
      }}
    </>
  );
}

/** Framed, non-scrolling Material 3 Expressive welcome screen (split panel on wide, BottomSheet on narrow). */
export function WelcomePage() {
  const isDesktop = platform.os !== "web";
  const breakpoint = signal<WelcomeBreakpoint>("wide");
  const heroShapeIdx = signal(0);
  const recentSheetOpen = signal(false);
  const recentTriggerHovered = signal(false);
  const isWide = () => breakpoint() === "wide";
  const isCompact = () => breakpoint() === "compact";

  const cycleHeroShape = () => {
    heroShapeIdx.set((heroShapeIdx() + 1) % HERO_EMBLEM_SHAPES.length);
  };

  return (
    <View
      onLayout={({ bounds }) => {
        const next = classifyBreakpoint(bounds.size.width);
        if (next !== breakpoint()) {
          breakpoint.set(next);
          if (next === "wide" && recentSheetOpen()) {
            recentSheetOpen.set(false);
          }
        }
      }}
      style={{
        flex: 1,
        overflow: "hidden",
        flexDirection: "column",
      }}
    >
      {/* Top utility bar */}
      <View
        style={{
          flexShrink: 0,
          flexDirection: "row",
          justifyContent: "flex-end",
          alignItems: "center",
          gap: 6,
          paddingTop: 14,
          paddingRight: 18,
          paddingBottom: 6,
        }}
      >
        <Tooltip text={t("nav.docs")} placement="bottom">
          <IconButton
            accessibilityLabel={t("nav.docs")}
            variant="text"
            size={34}
            onPress={() => navigateTo("docs")}
          >
            <Icon source={MENU_BOOK} size={18} />
          </IconButton>
        </Tooltip>
        <View
          onPressUp={() => {
            queueMicrotask(() => {
              setThemePreference(colorScheme() === "dark" ? "dark" : "light");
            });
          }}
        >
          <Tooltip text={t("nav.theme")} placement="bottom">
            <ThemeToggleButton accessibilityLabel={t("nav.theme")} size={34} />
          </Tooltip>
        </View>
        <Tooltip text={t("nav.settings")} placement="bottom">
          <IconButton
            accessibilityLabel={t("nav.settings")}
            variant="text"
            size={34}
            onPress={() => navigateTo("settings")}
          >
            <Icon source={SETTINGS} size={18} />
          </IconButton>
        </Tooltip>
      </View>

      {/* Main viewport-locked stage (zero outer scroll) */}
      <View
        style={{
          flex: 1,
          overflow: "hidden",
          alignItems: "center",
          justifyContent: "center",
          paddingHorizontal: isWide() ? 40 : 20,
          paddingTop: isWide() ? 8 : 4,
          paddingBottom: isWide() ? 32 : 24,
        }}
      >
        <View
          style={{
            width: "100%",
            maxWidth: isWide() ? 1020 : 440,
            flex: 1,
            maxHeight: isWide() ? 580 : undefined,
            flexDirection: isWide() ? "row" : "column",
            gap: isWide() ? 32 : 0,
            overflow: "hidden",
          }}
        >
          {/* Left / Main Stage: Expressive Brand Showcase & Launchpad */}
          <View
            style={{
              flex: isWide() ? 1.05 : 1,
              justifyContent: "center",
              alignItems: "center",
              position: "relative",
              overflow: "hidden",
              paddingHorizontal: isWide() ? 16 : 8,
              paddingVertical: 12,
            }}
          >
            {/* Subtle M3E celestial Shape backdrop framing the Kiseki brand */}
            <View
              style={{
                position: "absolute",
                top: isWide() ? 24 : 18,
                left: isWide() ? 14 : 8,
                opacity: colorScheme() === "dark" ? 0.2 : 0.45,
                pointerEvents: "none",
              }}
            >
              <Shape
                shape={HERO_EMBLEM_SHAPES[heroShapeIdx()]}
                size={isWide() ? 132 : 96}
                containerColor="primaryContainer"
                rotation={-12}
              />
            </View>
            <View
              style={{
                position: "absolute",
                top: isWide() ? 66 : 44,
                right: isWide() ? 18 : 10,
                opacity: colorScheme() === "dark" ? 0.22 : 0.48,
                pointerEvents: "none",
              }}
            >
              <Shape
                shape="clover4Leaf"
                size={isWide() ? 76 : 58}
                containerColor="tertiaryContainer"
                rotation={18}
              />
            </View>
            <View
              style={{
                position: "absolute",
                bottom: isWide() ? 24 : 28,
                left: isWide() ? 36 : 20,
                opacity: colorScheme() === "dark" ? 0.16 : 0.36,
                pointerEvents: "none",
              }}
            >
              <Shape
                shape="sunny"
                size={isWide() ? 54 : 44}
                containerColor="secondaryContainer"
                rotation={8}
              />
            </View>

            <View
              style={{
                width: "100%",
                maxWidth: 400,
                alignItems: "center",
                gap: isCompact() ? 16 : 22,
              }}
            >
              {/* Brand Logo (tap to morph the M3E backdrop shape) */}
              <View
                onPress={cycleHeroShape}
                style={{
                  alignItems: "center",
                  gap: 10,
                  cursor: "pointer",
                }}
              >
                <Image
                  src={kisekiLogo}
                  accessibilityLabel="Kiseki Studio"
                  style={{
                    width: isCompact() ? 204 : 256,
                    height: isCompact() ? 103 : 129,
                  }}
                />
                <Text
                  class="text-m3-on-surface-variant"
                  style={{
                    ...M3.typography("bodyMedium"),
                    textAlign: "center",
                  }}
                >
                  {() => t("welcome.subtitle")}
                </Text>
              </View>

              {/* Launch Actions */}
              <View style={{ width: "100%", gap: 10 }}>
                {isDesktop ? (
                  <>
                    <Button
                      variant="filled"
                      size="medium"
                      shape="round"
                      leadingIcon={<Icon source={FOLDER_OPEN} size={20} />}
                      label={t("welcome.openFolder")}
                      onPress={pickAndOpenWorkspace}
                      style={{ width: "100%" }}
                    />
                    <View
                      style={{
                        flexDirection: isCompact() ? "column" : "row",
                        gap: 10,
                        width: "100%",
                      }}
                    >
                      <LaunchActionTile
                        label={() => t("welcome.createFolder")}
                        icon={CREATE_NEW_FOLDER}
                        shape="cookie6Sided"
                        shapeBg="primaryContainer"
                        shapeFg="onPrimaryContainer"
                        isCompact={isCompact}
                        onPress={pickAndCreateWorkspace}
                      />
                      <LaunchActionTile
                        label={() => t("welcome.tryDemo")}
                        icon={AUTO_AWESOME}
                        shape="softBurst"
                        shapeBg="tertiaryContainer"
                        shapeFg="onTertiaryContainer"
                        isCompact={isCompact}
                        onPress={openDemoWorkspace}
                      />
                    </View>
                  </>
                ) : (
                  <Button
                    variant="filled"
                    size="medium"
                    shape="round"
                    leadingIcon={<Icon source={PLAY_ARROW} size={20} />}
                    label={t("welcome.tryDemo")}
                    onPress={openDemoWorkspace}
                    style={{ width: "100%" }}
                  />
                )}

                {/* Narrow-screen trigger pill to open Recent Workspaces BottomSheet */}
                {() => {
                  if (isWide()) return null;
                  const count = recentWorkspaces().length;
                  return (
                    <Card
                      variant="filled"
                      containerColor={
                        recentTriggerHovered()
                          ? "surfaceContainerHigh"
                          : "surfaceContainerLow"
                      }
                      shape="full"
                      elevation={0}
                      onMouseEnter={() => recentTriggerHovered.set(true)}
                      onMouseLeave={() => recentTriggerHovered.set(false)}
                      style={{
                        width: "100%",
                        overflow: "hidden",
                        marginTop: 4,
                      }}
                    >
                      <View
                        onPress={() => recentSheetOpen.set(true)}
                        style={{
                          flexDirection: "row",
                          alignItems: "center",
                          justifyContent: "space-between",
                          paddingHorizontal: 16,
                          paddingVertical: 11,
                          cursor: "pointer",
                        }}
                      >
                        <View
                          style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: 10,
                          }}
                        >
                          <Icon
                            source={HISTORY}
                            size={18}
                            class="text-m3-primary"
                          />
                          <Text
                            class="text-m3-on-surface"
                            style={{
                              ...M3.typography("labelLarge"),
                              fontWeight: "600",
                            }}
                          >
                            {() => t("welcome.recent")}
                          </Text>
                          {count > 0 ? (
                            <Card
                              variant="filled"
                              containerColor="surfaceContainerHighest"
                              shape="full"
                              elevation={0}
                              style={{
                                paddingHorizontal: 8,
                                paddingVertical: 2,
                              }}
                            >
                              <Text
                                class="text-m3-on-surface-variant"
                                style={{
                                  ...M3.typography("labelSmall"),
                                  fontWeight: "600",
                                }}
                              >
                                {String(count)}
                              </Text>
                            </Card>
                          ) : null}
                        </View>
                        <Icon
                          source={EXPAND_LESS}
                          size={18}
                          class="text-m3-on-surface-variant"
                        />
                      </View>
                    </Card>
                  );
                }}
              </View>

              {/* Quiet workspace layout hint */}
              {() =>
                isWide() ? (
                  <Text
                    class="text-m3-on-surface-variant"
                    style={{
                      ...M3.typography("labelSmall"),
                      textAlign: "center",
                      opacity: 0.78,
                      paddingHorizontal: 8,
                    }}
                  >
                    {() => t("welcome.hint")}
                  </Text>
                ) : null
              }
            </View>
          </View>

          {/* Wide-screen Right Stage: Persistent Bounded Recent Workspaces Panel */}
          {() =>
            isWide() ? (
              <Card
                variant="filled"
                containerColor="surfaceContainerLow"
                shape="extraLarge"
                elevation={0}
                style={{
                  flex: 1,
                  minHeight: 0,
                  overflow: "hidden",
                  flexDirection: "column",
                }}
              >
                {/* Pinned Panel Header */}
                <View
                  style={{
                    flexShrink: 0,
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    paddingHorizontal: 20,
                    paddingTop: 18,
                    paddingBottom: 12,
                  }}
                >
                  <View
                    style={{
                      flexDirection: "row",
                      alignItems: "center",
                      gap: 8,
                    }}
                  >
                    <Icon source={HISTORY} size={18} class="text-m3-primary" />
                    <Text
                      class="text-m3-on-surface"
                      style={{
                        ...M3.typography("titleSmall"),
                        fontWeight: "600",
                      }}
                    >
                      {() => t("welcome.recent")}
                    </Text>
                  </View>
                  {() => {
                    const count = recentWorkspaces().length;
                    if (count === 0) return null;
                    return (
                      <Card
                        variant="filled"
                        containerColor="surfaceContainerHigh"
                        shape="full"
                        elevation={0}
                        style={{
                          paddingHorizontal: 10,
                          paddingVertical: 3,
                        }}
                      >
                        <Text
                          class="text-m3-on-surface-variant"
                          style={{
                            ...M3.typography("labelSmall"),
                            fontWeight: "600",
                          }}
                        >
                          {String(count)}
                        </Text>
                      </Card>
                    );
                  }}
                </View>

                <RecentWorkspacesBody />
              </Card>
            ) : null
          }
        </View>
      </View>

      {/* Narrow-screen Modal BottomSheet for Recent Workspaces */}
      <BottomSheet
        open={!isWide() && recentSheetOpen()}
        modal
        showHandle
        title={t("welcome.recent")}
        accessibilityLabel={t("welcome.recent")}
        onDismiss={() => recentSheetOpen.set(false)}
      >
        <View
          style={{
            height: 300,
            maxHeight: 360,
            flexDirection: "column",
          }}
        >
          <RecentWorkspacesBody
            paddingHorizontal={0}
            onOpen={() => recentSheetOpen.set(false)}
          />
        </View>
      </BottomSheet>
    </View>
  );
}
