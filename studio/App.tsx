import { HoverCardHost } from "./ui/HoverCardHost";
import { M3_MOTION } from "./ui/motion";
import { ToastHost } from "./ui/Toast";
import { resolveUiTypography } from "./ui/typography";
import { createMotion, type JSX, mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { Divider, M3, ThemeProvider, ThemeReveal } from "nsh-m3";
import { NavRail } from "./components/NavRail";
import { DocsPage } from "./pages/DocsPage";
import { SettingsPage } from "./pages/SettingsPage";
import { StudioPage } from "./pages/StudioPage";
import { WelcomePage } from "./pages/WelcomePage";
import {
  activeRoute,
  hasWorkspace,
  startStudioTicker,
  uiFallbackFontPreference,
  uiFontPreference,
} from "./store/studioStore";

/** M3 Fade-Through entrance wrapper for top-level page transitions. */
function PageTransition(props: { children: JSX.Element }) {
  const motion = createMotion({
    enter: M3_MOTION.pageEnter,
    spring: M3.motion("defaultEffects"),
  });

  return (
    <View
      style={{
        flex: 1,
        minWidth: 0,
        flexDirection: "row",
        overflow: "hidden",
        ...motion.style,
      }}
    >
      {props.children}
    </View>
  );
}

function App() {
  return (
    <ThemeReveal>
      <ThemeProvider
        seed="#2563eb"
        scheme="tonalSpot"
        containerColor="surface"
        typography={resolveUiTypography(
          uiFontPreference(),
          uiFallbackFontPreference(),
        )}
        style={{
          flex: 1,
          width: "100%",
          height: "100%",
          flexDirection: "row",
          overflow: "hidden",
        }}
      >
        {/* Persistent navigation rail whenever a workspace is active */}
        {() =>
          hasWorkspace() ? (
            <>
              <NavRail />
              <Divider orientation="vertical" />
            </>
          ) : null
        }

        {/* Animated page stage */}
        {() => {
          const route = activeRoute();
          if (route === "docs") {
            return (
              <PageTransition>
                <DocsPage />
              </PageTransition>
            );
          }
          if (route === "settings") {
            return (
              <PageTransition>
                <SettingsPage />
              </PageTransition>
            );
          }
          if (!hasWorkspace()) {
            return (
              <PageTransition>
                <WelcomePage />
              </PageTransition>
            );
          }
          return (
            <PageTransition>
              <StudioPage />
            </PageTransition>
          );
        }}
        <ToastHost />
        <HoverCardHost />
      </ThemeProvider>
    </ThemeReveal>
  );
}

startStudioTicker();
mount(() => (
  <Window id="main" title="Kiseki Studio">
    {App}
  </Window>
));
