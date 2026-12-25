import { ToastHost } from "./ui/Toast";
import { resolveUiTypography } from "./ui/typography";
import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { Divider, ThemeProvider, ThemeReveal } from "nsh-m3";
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
        {() => {
          const route = activeRoute();
          if (route === "settings" || route === "docs") {
            return (
              <>
                {hasWorkspace() ? (
                  <>
                    <NavRail />
                    <Divider orientation="vertical" />
                  </>
                ) : null}
                {route === "docs" ? <DocsPage /> : <SettingsPage />}
              </>
            );
          }
          if (!hasWorkspace()) return <WelcomePage />;
          return (
            <>
              <NavRail />
              <Divider orientation="vertical" />
              <StudioPage />
            </>
          );
        }}
        <ToastHost />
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
