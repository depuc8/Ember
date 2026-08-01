import { Flame } from "lucide-react";
import { PanelHeader } from "../layout/PanelHeader";

export function ChatPanel() {
  return (
    <>
      <PanelHeader title="Chat" />
      <ChatEmptyState />
    </>
  );
}

function ChatEmptyState() {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
      <div className="ember-glow flex h-12 w-12 items-center justify-center rounded-2xl border border-ember-900 bg-ember-950">
        <Flame size={22} className="animate-ember-pulse text-ember-500" />
      </div>
      <div className="space-y-1">
        <p className="text-sm text-zinc-400">Ask anything about your library</p>
        <p className="text-xs text-zinc-600">Answers are written offline and cite their sources.</p>
      </div>
    </div>
  );
}
