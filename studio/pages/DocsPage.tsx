import { createMotion, Scroll, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { t } from "nsh/i18n";
import {
  Button,
  Card,
  Divider,
  Icon,
  IconButton,
  M3,
  Sidebar,
  SidebarItem,
} from "nsh-m3";
import {
  AUTO_AWESOME,
  CLOSE,
  CODE,
  EXPLORE,
  EXTENSION,
  MENU_BOOK,
  MONITORING,
  PUBLIC,
} from "nsh-m3/icons/outlined";
import {
  getBuiltinGuides,
  hasWorkspace,
  navigateTo,
  type DocGuideId,
} from "../store/studioStore";
import { M3_MOTION, M3_SPRING, STUDIO_RADIUS } from "../ui";
import { MarkdownView } from "./docs/MarkdownView";

interface GuideNavItem {
  id: DocGuideId;
  label: () => string;
  icon: string;
}

const GUIDE_ITEMS: GuideNavItem[] = [
  { id: "spells", label: () => t("docs.cat.spells"), icon: CODE },
  { id: "danmaku", label: () => t("docs.cat.danmaku"), icon: AUTO_AWESOME },
  { id: "worlds", label: () => t("docs.cat.worlds"), icon: PUBLIC },
  { id: "rendering", label: () => t("docs.cat.rendering"), icon: MONITORING },
  { id: "workflow", label: () => t("docs.cat.workflow"), icon: EXTENSION },
];

/** Two-column built-in Kiseki syntax reference & authoring guide viewer. */
export function DocsPage() {
  const guides = getBuiltinGuides();
  const activeGuide = signal<DocGuideId>("spells");
  const filterQuery = signal("");
  const contentMotion = createMotion({
    enter: M3_MOTION.sectionEnter,
    spring: M3_SPRING.defaultSpatial,
  });

  function selectGuide(next: DocGuideId) {
    if (activeGuide() === next) return;
    activeGuide.set(next);
    contentMotion.play(M3_MOTION.sectionEnter, {
      spring: M3_SPRING.defaultSpatial,
    });
  }

  function currentMarkdown(): string {
    const id = activeGuide();
    return guides.find((g) => g.id === id)?.markdown ?? "";
  }

  return (
    <Card
      variant="filled"
      containerColor="surfaceContainerLow"
      shape="none"
      elevation={0}
      style={{
        flex: 1,
        flexDirection: "row",
        overflow: "hidden",
      }}
    >
      {/* Left Column: Guide Categories & Filter */}
      <View style={{ width: 256, flexShrink: 0, flexDirection: "column" }}>
        <Sidebar
          containerColor="surfaceContainerLow"
          style={{ flex: 1, width: 256 }}
          header={
            <View style={{ gap: 10, paddingHorizontal: 14, paddingTop: 10, paddingBottom: 4 }}>
              <View style={{ flexDirection: "row", alignItems: "center", gap: 10 }}>
                <Icon source={MENU_BOOK} size={20} class="text-m3-primary" />
                <Text
                  class="text-m3-on-surface"
                  style={{ ...M3.typography("titleMedium"), fontWeight: "600" }}
                >
                  {() => t("docs.title")}
                </Text>
              </View>

              <View
                style={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 4,
                }}
              >
                <Input
                  value={filterQuery()}
                  placeholder={t("docs.searchPlaceholder")}
                  onChange={({ value }) => filterQuery.set(value)}
                  class="bg-m3-surface-container-high text-m3-on-surface border-m3-outline-variant"
                  style={{
                    flex: 1,
                    height: 32,
                    borderRadius: STUDIO_RADIUS.sm,
                    borderWidth: 1,
                    paddingHorizontal: 10,
                    fontSize: 12,
                  }}
                />
                {() =>
                  filterQuery().length > 0 ? (
                    <IconButton
                      accessibilityLabel="Clear"
                      variant="text"
                      size={28}
                      onPress={() => filterQuery.set("")}
                    >
                      <Icon source={CLOSE} size={15} />
                    </IconButton>
                  ) : null
                }
              </View>
            </View>
          }
        >
          {GUIDE_ITEMS.map((item) => (
            <SidebarItem
              label={item.label()}
              icon={<Icon source={item.icon} size={19} />}
              selected={activeGuide() === item.id}
              onPress={() => selectGuide(item.id)}
            />
          ))}
        </Sidebar>

        <View style={{ paddingHorizontal: 14, paddingBottom: 14, gap: 12 }}>
          <Divider />
          <Button
            leadingIcon={<Icon source={EXPLORE} size={18} />}
            label={hasWorkspace() ? t("docs.back") : t("docs.backWelcome")}
            variant="tonal"
            size="small"
            onPress={() => navigateTo("studio")}
          />
        </View>
      </View>

      <Divider orientation="vertical" />

      {/* Right Column: Rendered Guide Content */}
      <Card
        variant="filled"
        containerColor="surface"
        shape="none"
        elevation={0}
        style={{
          flex: 1,
          minWidth: 0,
          overflow: "hidden",
        }}
      >
        <Scroll
          style={{ flex: 1 }}
          contentStyle={{
            alignItems: "center",
            paddingHorizontal: 36,
            paddingVertical: 32,
          }}
        >
          <View
            style={{
              maxWidth: 820,
              width: "100%",
              ...contentMotion.style,
            }}
          >
            <MarkdownView
              markdown={currentMarkdown()}
              query={filterQuery()}
            />
          </View>
        </Scroll>
      </Card>
    </Card>
  );
}
