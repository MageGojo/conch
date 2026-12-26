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
        <If when={sidebarWidth() > 0}><Sidebar /></If>
        <View style={fill}>
          <If when={!!(error() || notice())}><Feedback /></If>
          <If
            when={!!editor()}
            else={
              <If
                when={page() === "连接"}
                else={
                  <If
                    when={page() === "终端"}
                    else={
                      <If
                        when={page() === "文件"}
                        else={
                          <If
                            when={page() === "监控"}
                            else={
                              <If when={page() === "MCP"} else={<Settings />}>
                                <Mcp />
                              </If>
                            }
                          >
                            <Monitor />
                          </If>
                        }
                      >
                        <Files />
                      </If>
                    }
                  >
                    <Workbench />
                  </If>
                }
              >
                <Dashboard />
              </If>
            }
          >
            <EditConnection />
          </If>
        </View>
      </View>
      <StatusBar />
      <GroupDialog />
      <ServiceDialog />
      <ConnectionPicker />
      <RemoveConnectionDialog />
      <If when={!!approval()}><DeletePrompt /></If>
    </View>
  );
}
mount(App);
