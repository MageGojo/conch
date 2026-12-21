import { mount, View } from "nsh";
import { ServiceDialog } from "./Services";
import { currentWindow } from "nsh/desktop";
import { GroupDialog, RemoveConnectionDialog } from "./ConnectionMenu";
import { DeletePrompt, Feedback } from "./Feedback";
import { colors as c, fill } from "./theme";
import { Navigation, Sidebar, sidebarWidth, StatusBar } from "./Navigation";
import { ConnectionPicker } from "./ConnectionPicker";
import { Dashboard } from "./Dashboard";
import { EditConnection } from "./EditConnection";
import { Workbench } from "./Workbench";
import { Files } from "./Files";
import { Monitor } from "./Monitor";
import { Mcp } from "./Mcp";
import { Settings } from "./Settings";
import { approval, editor, error, notice, page, start } from "./workspace";

function App() {
  currentWindow().set({ title: "Conch", minSize: { width: 810, height: 540 } });
  start();
  return (
    <View testID="shell" style={{ ...fill, backgroundColor: c().canvas }}>
      <View style={{ ...fill, flexDirection: "row" }}>
        <Navigation />
        {sidebarWidth() ? <Sidebar /> : null}
        <View style={fill}>
          {error() || notice() ? <Feedback /> : null}
          {editor()
            ? <EditConnection />
            : page() === "连接"
            ? <Dashboard />
            : page() === "终端"
            ? <Workbench />
            : page() === "文件"
            ? <Files />
            : page() === "监控"
            ? <Monitor />
            : page() === "MCP"
            ? <Mcp />
            : <Settings />}
        </View>
      </View>
      <StatusBar />
      <GroupDialog />
      <ServiceDialog />
      <ConnectionPicker />
      <RemoveConnectionDialog />
      {approval() ? <DeletePrompt /> : null}
    </View>
  );
}
mount(App);
