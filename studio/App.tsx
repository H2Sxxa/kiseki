import { storageError } from "./store/config";
import { mount, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { NavRail } from "./components/NavRail";
import { SettingsPage } from "./pages/SettingsPage";
import { StudioPage } from "./pages/StudioPage";
import { activeRoute, startStudioTicker } from "./store/studioStore";
import { StudioContextMenuHost, studioTokens } from "./ui";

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
        if (route === "settings") return <SettingsPage />;
        return <StudioPage />;
      }}
      <StudioContextMenuHost />
      {() => storageError() ? (
        <View
          style={{
            position: "absolute", bottom: 18, left: 60, right: 18,
            padding: 12, borderRadius: 10, backgroundColor: studioTokens().surface.dim,
          }}
          onPress={() => storageError.set("")}
        >
          <Text style={{ color: studioTokens().status.danger }}>{storageError()}  ×</Text>
        </View>
      ) : null}
    </View>
  );
}

mount(() => (
  <Window id="main" title="Kiseki Studio">
    {App}
  </Window>
));
