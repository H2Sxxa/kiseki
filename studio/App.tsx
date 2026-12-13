import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { NavRail } from "./components/NavRail";
import { ReplayPage } from "./pages/ReplayPage";
import { SettingsPage } from "./pages/SettingsPage";
import { StudioPage } from "./pages/StudioPage";
import { activeRoute, startStudioTicker } from "./store/studioStore";
import { studioTokens } from "./ui";

function App() {
  startStudioTicker();

  return (
    <View
      style={{
        flex: 1,
        width: "100%",
        height: "100%",
        flexDirection: "row",
        backgroundColor: studioTokens().surface.dim,
        padding: 10,
        gap: 10,
        overflow: "hidden",
      }}
    >
      <NavRail />
      {() => {
        const route = activeRoute();
        if (route === "replay") return <ReplayPage />;
        if (route === "settings") return <SettingsPage />;
        return <StudioPage />;
      }}
    </View>
  );
}

mount(() => (
  <Window id="main" title="Kiseki Studio">
    {App}
  </Window>
));
