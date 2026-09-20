import { useLayoutEffect, useRef } from "react";
import { ArrowUp, Square } from "lucide-react";
import clsx from "clsx";
import type { SourceScope } from "../../lib/ipc";
import { useChatStore } from "../../store/chat";
import { useLibrariesStore } from "../../store/libraries";
import { useServicesStore } from "../../store/services";

/** Tallest the input grows before it scrolls, in CSS pixels. */
const MAX_HEIGHT = 160;

/**
 * The question box. Enter sends, Shift+Enter adds a line. While an answer
 * is being written the send button becomes a stop button.
 */
export function Composer() {
  const draft = useChatStore((s) => s.draft);
  const sending = useChatStore((s) => s.sending);
  const answering = useChatStore((s) => s.answeringId !== null && s.answeringId === s.currentId);
  const setDraft = useChatStore((s) => s.setDraft);
  const send = useChatStore((s) => s.send);
  const stop = useChatStore((s) => s.stop);
  const modelReady = useServicesStore((s) => s.statuses.llm?.state === "ready");

  const input = useRef<HTMLTextAreaElement>(null);

  // Grow with the text, up to a limit.
  useLayoutEffect(() => {
    const element = input.current;
    if (!element) return;
    element.style.height = "auto";
    element.style.height = `${Math.min(element.scrollHeight, MAX_HEIGHT)}px`;
  }, [draft]);

  const canSend = modelReady && !sending && draft.trim() !== "";

  return (
    <form
      className="flex flex-shrink-0 flex-col gap-2 border-t border-zinc-800 p-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (canSend) void send();
      }}
    >
      <SourceToggle />
      <div className="flex items-end gap-2">
        <textarea
          ref={input}
          rows={1}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            // Enter sends; with Shift it is a new line. Not while an input
            // method is still composing a character.
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              if (canSend) void send();
            }
          }}
          placeholder={modelReady ? "Ask a question" : "The language model is not ready"}
          aria-label="Question"
          disabled={!modelReady}
          className="selectable min-h-9 flex-1 resize-none rounded-xl border border-zinc-700 bg-zinc-800 px-3 py-2 text-[13px] leading-snug text-zinc-200 outline-none placeholder:text-zinc-600 focus:border-ember-600 focus:ring-1 focus:ring-ember-600/30 disabled:opacity-60"
        />

        {answering ? (
          <button
            type="button"
            onClick={() => void stop()}
            title="Stop writing"
            aria-label="Stop writing"
            className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-xl bg-red-900 text-red-200 transition-colors hover:bg-red-800 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-red-500/60"
          >
            <Square size={13} fill="currentColor" />
          </button>
        ) : (
          <button
            type="submit"
            disabled={!canSend}
            title="Send"
            aria-label="Send"
            className="flex h-9 w-9 flex-shrink-0 items-center justify-center rounded-xl bg-ember-600 text-white transition-colors hover:bg-ember-500 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60 disabled:pointer-events-none disabled:opacity-40"
          >
            <ArrowUp size={16} />
          </button>
        )}
      </div>
    </form>
  );
}

const SCOPES: { scope: SourceScope; label: string }[] = [
  { scope: "active", label: "Active" },
  { scope: "all", label: "All" },
  { scope: "off", label: "Off" },
];

/** Which libraries answers draw on. */
function SourceToggle() {
  const scope = useChatStore((s) => s.scope);
  const setScope = useChatStore((s) => s.setScope);
  const libraries = useLibrariesStore((s) => s.libraries);
  const activeId = useLibrariesStore((s) => s.activeId);
  const active = libraries.find((library) => library.id === activeId);
  const activeName = active?.title ?? active?.file_name ?? null;
  const readable = libraries.filter((library) => library.book_name).length;

  const describe = (option: SourceScope) => {
    switch (option) {
      case "active":
        return activeName ? `Search “${activeName}” for sources` : "No library is chosen";
      case "all":
        return `Search all ${readable} ${readable === 1 ? "library" : "libraries"} for sources`;
      case "off":
        return "Answer without searching your libraries";
    }
  };

  return (
    <div className="flex items-center gap-2 text-[10px]">
      <span className="uppercase tracking-widest text-zinc-600">Sources</span>
      <div role="radiogroup" aria-label="Sources" className="flex rounded-md border border-zinc-800 bg-zinc-900 p-px">
        {SCOPES.map((option) => (
          <button
            key={option.scope}
            type="button"
            role="radio"
            aria-checked={scope === option.scope}
            title={describe(option.scope)}
            onClick={() => void setScope(option.scope)}
            className={clsx(
              "rounded px-2 py-0.5 font-medium transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60",
              scope === option.scope
                ? "bg-ember-600/20 text-ember-300"
                : "text-zinc-500 hover:bg-zinc-800 hover:text-zinc-300",
            )}
          >
            {option.label}
          </button>
        ))}
      </div>
      {scope === "active" && activeName && (
        <span className="min-w-0 truncate text-zinc-600" title={activeName}>
          {activeName}
        </span>
      )}
    </div>
  );
}
