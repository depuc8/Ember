import { Header } from "./components/layout/Header";
import { StatusBar } from "./components/layout/StatusBar";
import { Workspace } from "./components/layout/Workspace";

/**
 * Root application layout:
 *
 * ┌─────────────────────────────────────────────────────────┐
 * │ Header bar                                              │
 * ├───────────┬────────────────────────┬────────────────────┤
 * │ Library   │   Article viewer       │   Chat panel       │
 * │ sidebar   │                        │                    │
 * ├───────────┴────────────────────────┴────────────────────┤
 * │ Status bar                                              │
 * └─────────────────────────────────────────────────────────┘
 */
export default function App() {
  return (
    <div className="flex h-full flex-col overflow-hidden bg-zinc-950">
      <Header />
      <Workspace />
      <StatusBar />
    </div>
  );
}
