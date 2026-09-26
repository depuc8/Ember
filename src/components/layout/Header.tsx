import { Flame, Settings } from "lucide-react";
import { hasBackend } from "../../lib/ipc";
import { useSettingsStore } from "../../store/settings";
import { IconButton } from "../ui/IconButton";

export function Header() {
  const showSettings = useSettingsStore((s) => s.show);

  return (
    <header className="z-10 flex flex-shrink-0 items-center justify-between border-b border-zinc-800 bg-zinc-900/80 px-4 py-2.5 backdrop-blur-sm">
      <div className="flex items-center gap-2">
        <div className="flex h-6 w-6 items-center justify-center rounded border border-ember-800 bg-ember-950">
          <Flame size={14} className="text-ember-500" />
        </div>
        <span className="text-sm font-semibold tracking-tight text-zinc-200">Ember</span>
        <span className="font-mono text-[10px] text-zinc-600">v{__APP_VERSION__}</span>
      </div>
      {hasBackend() && (
        <IconButton label="Settings" onClick={() => void showSettings()}>
          <Settings size={14} />
        </IconButton>
      )}
    </header>
  );
}
