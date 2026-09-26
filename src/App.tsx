import { useEffect } from "react";
import { Header } from "./components/layout/Header";
import { StatusBar } from "./components/layout/StatusBar";
import { Workspace } from "./components/layout/Workspace";
import { SetupScreen } from "./components/setup/SetupScreen";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { LogDrawer } from "./components/status/LogDrawer";
import { hasBackend, ipc } from "./lib/ipc";
import { useDownloadsStore } from "./store/downloads";
import { useLibrariesStore } from "./store/libraries";
import { useServicesStore } from "./store/services";
import { useSettingsStore } from "./store/settings";
import { useSetupStore } from "./store/setup";
import { useUiStore } from "./store/ui";

/**
 * Root application layout:
 *
 * ┌─────────────────────────────────────────────────────────┐
 * │ Header bar                                              │
 * ├───────────┬────────────────────────┬────────────────────┤
 * │ Library   │   Article viewer       │   Chat panel       │
 * │ sidebar   │                        │                    │
 * ├───────────┴────────────────────────┴────────────────────┤
 * │ Log drawer (when a status badge is clicked)             │
 * ├─────────────────────────────────────────────────────────┤
 * │ Status bar                                              │
 * └─────────────────────────────────────────────────────────┘
 *
 * The setup screen takes the place of the three panels while a helper
 * binary or the model is missing.
 */
export default function App() {
  const connectServices = useServicesStore((s) => s.connect);
  const connectLibraries = useLibrariesStore((s) => s.connect);
  const connectDownloads = useDownloadsStore((s) => s.connect);
  const loadSetup = useSetupStore((s) => s.load);
  const setupOpen = useSetupStore((s) => s.open);
  const logDrawer = useUiStore((s) => s.logDrawer);
  const settingsOpen = useSettingsStore((s) => s.open);

  // The window starts hidden; reveal it once this first render is on screen.
  useEffect(() => {
    if (!hasBackend()) return;
    const frame = requestAnimationFrame(() => void ipc.frontendReady().catch(() => {}));
    return () => cancelAnimationFrame(frame);
  }, []);

  useEffect(() => connectServices(), [connectServices]);
  useEffect(() => connectLibraries(), [connectLibraries]);
  useEffect(() => connectDownloads(), [connectDownloads]);
  useEffect(() => {
    void loadSetup();
  }, [loadSetup]);

  return (
    <div className="flex h-full flex-col overflow-hidden bg-zinc-950">
      <Header />
      {setupOpen ? <SetupScreen /> : <Workspace />}
      {logDrawer && <LogDrawer service={logDrawer} />}
      <StatusBar />
      {settingsOpen && <SettingsDialog />}
    </div>
  );
}
