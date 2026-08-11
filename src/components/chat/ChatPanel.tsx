import type { ReactNode } from "react";
import { Flame, LoaderCircle, Play, ScrollText, Wrench } from "lucide-react";
import { useServicesStore } from "../../store/services";
import { useSetupStore } from "../../store/setup";
import { useUiStore } from "../../store/ui";
import { PanelHeader } from "../layout/PanelHeader";
import { Button } from "../ui/Button";

export function ChatPanel() {
  return (
    <>
      <PanelHeader title="Chat" />
      <ChatEmptyState />
    </>
  );
}

function ChatEmptyState() {
  const llm = useServicesStore((s) => s.statuses.llm);
  const start = useServicesStore((s) => s.start);
  const showSetup = useSetupStore((s) => s.show);
  const showLogDrawer = useUiStore((s) => s.showLogDrawer);

  // What the model is doing decides what can honestly be said here.
  let headline = "Ask anything about your library";
  let detail: ReactNode = "Answers are written offline and cite their sources.";
  let action: ReactNode = null;

  switch (llm?.state) {
    case "not_installed":
      headline = "Chat is not set up";
      detail = llm.message ?? "The language model or llama-server is missing.";
      action = (
        <Button variant="soft" onClick={showSetup}>
          <Wrench size={13} /> Open setup
        </Button>
      );
      break;
    case "error":
      headline = "The language model failed to start";
      detail = llm.message ?? "See the log for details.";
      action = (
        <Button variant="soft" onClick={() => showLogDrawer("llm")}>
          <ScrollText size={13} /> Show log
        </Button>
      );
      break;
    case "stopped":
      headline = "The language model is stopped";
      detail = "Start it to ask questions.";
      action = (
        <Button variant="soft" onClick={() => void start("llm")}>
          <Play size={13} /> Start
        </Button>
      );
      break;
    case "starting":
      detail = (
        <span className="inline-flex items-center gap-1.5">
          <LoaderCircle size={12} className="animate-spin text-yellow-500" />
          Loading the language model…
        </span>
      );
      break;
  }

  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
      <div className="ember-glow flex h-12 w-12 items-center justify-center rounded-2xl border border-ember-900 bg-ember-950">
        <Flame size={22} className="animate-ember-pulse text-ember-500" />
      </div>
      <div className="space-y-1">
        <p className="text-sm text-zinc-400">{headline}</p>
        <p className="selectable line-clamp-4 text-xs text-zinc-600">{detail}</p>
      </div>
      {action}
    </div>
  );
}
