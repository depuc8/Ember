import { useEffect, useLayoutEffect, useRef, type ReactNode } from "react";
import { Flame, History, LoaderCircle, Play, ScrollText, SquarePen, Wrench, X } from "lucide-react";
import clsx from "clsx";
import { useChatStore } from "../../store/chat";
import { useServicesStore } from "../../store/services";
import { useSetupStore } from "../../store/setup";
import { useUiStore } from "../../store/ui";
import { PanelHeader } from "../layout/PanelHeader";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Composer } from "./Composer";
import { ConversationList } from "./ConversationList";
import { MessageBubble } from "./MessageBubble";
import { nextPinned } from "../../lib/pinned";

export function ChatPanel() {
  const connect = useChatStore((s) => s.connect);
  const messages = useChatStore((s) => s.messages);
  const listOpen = useChatStore((s) => s.listOpen);
  const error = useChatStore((s) => s.error);
  const setListOpen = useChatStore((s) => s.setListOpen);
  const newChat = useChatStore((s) => s.newChat);
  const clearError = useChatStore((s) => s.clearError);
  const model = useModelNotice();

  useEffect(() => connect(), [connect]);

  return (
    <>
      <PanelHeader title={listOpen ? "Conversations" : "Chat"}>
        <IconButton
          label={listOpen ? "Back to the chat" : "Earlier conversations"}
          aria-pressed={listOpen}
          onClick={() => setListOpen(!listOpen)}
          className={clsx(listOpen && "bg-zinc-800 text-zinc-200")}
        >
          <History size={14} />
        </IconButton>
        <IconButton label="New chat" onClick={() => void newChat()}>
          <SquarePen size={14} />
        </IconButton>
      </PanelHeader>

      <div className="relative flex min-h-0 flex-1 flex-col">
        {error && (
          <p className="flex flex-shrink-0 items-start gap-2 border-b border-red-800 bg-red-950 px-3 py-2 text-[11px] leading-snug text-red-300">
            <span className="selectable min-w-0 flex-1 break-words">{error}</span>
            <button type="button" onClick={clearError} title="Dismiss" aria-label="Dismiss">
              <X size={12} />
            </button>
          </p>
        )}

        {messages.length === 0 ? <EmptyChat model={model} /> : <MessageList />}

        {/* With messages on screen the model's state has no empty space to
            sit in, so it goes in a strip above the question box. */}
        {messages.length > 0 && model && (
          <div className="flex flex-shrink-0 items-center gap-2 border-t border-zinc-800 bg-zinc-900/60 px-3 py-2">
            <p className="selectable min-w-0 flex-1 text-[11px] leading-snug text-zinc-400">
              <span className="text-zinc-300">{model.headline}.</span> {model.detail}
            </p>
            {model.action}
          </div>
        )}
        <Composer />

        {listOpen && <ConversationList />}
      </div>
    </>
  );
}

/** The messages of the conversation, kept scrolled to the newest. */
function MessageList() {
  const messages = useChatStore((s) => s.messages);
  const currentId = useChatStore((s) => s.currentId);
  const scroller = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  // Follow the newest message, unless the reader has scrolled up.
  const pinned = useRef(true);
  const lastTop = useRef(0);

  const followIfPinned = () => {
    const element = scroller.current;
    if (element && pinned.current) element.scrollTop = element.scrollHeight;
  };

  useLayoutEffect(followIfPinned, [messages]);

  // Opening another conversation starts at its end.
  useLayoutEffect(() => {
    pinned.current = true;
    followIfPinned();
  }, [currentId]);

  // Text reflows when the panel or window is resized, and a growing answer
  // changes height between renders. Neither fires a scroll event, so watch
  // the sizes directly.
  useEffect(() => {
    const observer = new ResizeObserver(followIfPinned);
    if (scroller.current) observer.observe(scroller.current);
    if (list.current) observer.observe(list.current);
    return () => observer.disconnect();
  }, []);

  return (
    <div
      ref={scroller}
      // The browser's own scroll anchoring moves the view to keep visible
      // text still when it reflows, and that scroll would unpin it. This
      // list keeps its own position, so anchoring is off.
      className="min-h-0 flex-1 overflow-y-auto px-3 py-3 [overflow-anchor:none]"
      onScroll={(e) => {
        const el = e.currentTarget;
        pinned.current = nextPinned(pinned.current, el, lastTop.current, 40);
        lastTop.current = el.scrollTop;
      }}
    >
      <ul ref={list} className="flex flex-col gap-4">
        {messages.map((message) => (
          <MessageBubble key={message.id} message={message} />
        ))}
      </ul>
    </div>
  );
}

interface ModelNotice {
  headline: string;
  detail: ReactNode;
  action: ReactNode;
}

/** What to say when the model cannot answer right now; null when it can. */
function useModelNotice(): ModelNotice | null {
  const llm = useServicesStore((s) => s.statuses.llm);
  const start = useServicesStore((s) => s.start);
  const showSetup = useSetupStore((s) => s.show);
  const showLogDrawer = useUiStore((s) => s.showLogDrawer);

  switch (llm?.state) {
    case "not_installed":
      return {
        headline: "Chat is not set up",
        detail: llm.message ?? "The language model or llama-server is missing.",
        action: (
          <Button size="sm" variant="soft" onClick={showSetup}>
            <Wrench size={11} /> Open setup
          </Button>
        ),
      };
    case "error":
      return {
        headline: "The language model is not running",
        detail: llm.message ?? "See the log for details.",
        action: (
          <Button size="sm" variant="soft" onClick={() => showLogDrawer("llm")}>
            <ScrollText size={11} /> Show log
          </Button>
        ),
      };
    case "stopped":
      return {
        headline: "The language model is stopped",
        detail: "Start it to ask questions.",
        action: (
          <Button size="sm" variant="soft" onClick={() => void start("llm")}>
            <Play size={11} /> Start
          </Button>
        ),
      };
    case "starting":
      return {
        headline: "Loading the language model",
        detail: "This takes a moment.",
        action: <LoaderCircle size={13} className="flex-shrink-0 animate-spin text-yellow-500" />,
      };
    default:
      return null;
  }
}

function EmptyChat({ model }: { model: ModelNotice | null }) {
  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
      <div className="ember-glow flex h-12 w-12 items-center justify-center rounded-2xl border border-ember-900 bg-ember-950">
        <Flame size={22} className="animate-ember-pulse text-ember-500" />
      </div>
      <div className="space-y-1">
        <p className="text-sm text-zinc-400">{model?.headline ?? "Ask anything"}</p>
        <p className="selectable line-clamp-4 text-xs text-zinc-600">
          {model?.detail ?? "Answers are written on this computer, offline."}
        </p>
      </div>
      {model?.action}
    </div>
  );
}
