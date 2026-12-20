import { ToastHost } from "./ui/Toast";
import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { ThemeProvider, ThemeReveal } from "nsh-m3";
import { NavRail } from "./components/NavRail";
import { SettingsPage } from "./pages/SettingsPage";
import { StudioPage } from "./pages/StudioPage";
import { activeRoute, startStudioTicker } from "./store/studioStore";

function App() {
  return (
    <ThemeReveal>
      <ThemeProvider
        seed="#2563eb"
        scheme="tonalSpot"
        containerColor="surfaceDim"
        style={{
          flex: 1,
          width: "100%",
          height: "100%",
          flexDirection: "row",
          padding: 10,
          gap: 10,
          overflow: "hidden",
        }}
      >
        <NavRail />
        {() => {
          const route = activeRoute();
          if (route === "settings") return <SettingsPage />;
          return <StudioPage />;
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
