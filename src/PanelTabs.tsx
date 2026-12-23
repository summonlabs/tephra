// The one header Settings and the context views share, so each is a click from the others.
import { Tabs } from "@opencode/ui/tabs";
import { panel, setPanel, setWhole, whole } from "./panel";

const go = (tab: string) => { setWhole(tab === "all"); setPanel(tab === "settings" ? "settings" : "context"); };
export const PanelTabs = () => (
  <Tabs variant="pill" value={panel() === "settings" ? "settings" : whole() ? "all" : "context"} onChange={go}>
    <Tabs.List>
      <Tabs.Trigger value="settings">Settings</Tabs.Trigger>
      <Tabs.Trigger value="context">Context</Tabs.Trigger>
      <Tabs.Trigger value="all">All sessions</Tabs.Trigger>
    </Tabs.List>
  </Tabs>
);
