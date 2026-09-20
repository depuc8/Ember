import { Bot, LoaderCircle, SearchX, User } from "lucide-react";
import clsx from "clsx";
import { formatClock } from "../../lib/format";
import type { ChatMessage, Grounding } from "../../lib/ipc";
import { Markdown } from "./Markdown";
import { openSource, SourceCards, useCanOpen } from "./SourceCards";

/** What an answer without sources says about where it came from. */
const GROUNDING_NOTES: Partial<Record<Grounding, string>> = {
  none_found: "No sources found in your library. This answer is from the model's own knowledge.",
  unavailable:
    "Your library could not be searched, so this answer is from the model's own knowledge.",
  off: "Library sources were off for this answer.",
};

/** One message: a small role label, then the bubble. */
export function MessageBubble({ message }: { message: ChatMessage }) {
  const isUser = message.role === "user";
  const streaming = message.status === "streaming";
  // An answer that has not yet learned what it draws on is still searching.
  const searching = streaming && message.grounding === null && !message.content;
  const canOpen = useCanOpen();

  return (
    <li className="chat-message">
      <div
        className={clsx(
          "mb-1 flex items-center gap-1.5 text-[10px] uppercase tracking-widest",
          isUser ? "ml-4 text-zinc-600" : "text-ember-700",
        )}
      >
        {isUser ? <User size={10} /> : <Bot size={10} />}
        <span>{isUser ? "You" : "Ember"}</span>
        <span className="text-[9px] normal-case tracking-normal text-zinc-700">
          {formatClock(message.created_at)}
        </span>
      </div>

      {isUser ? (
        <div className="selectable ml-4 whitespace-pre-wrap break-words rounded-xl bg-zinc-800 px-3 py-2 text-[13px] leading-relaxed text-zinc-200">
          {message.content}
        </div>
      ) : (
        <div className="rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2 text-[13px] leading-relaxed text-zinc-300">
          {searching ? (
            <p className="flex items-center gap-2 text-xs text-zinc-500">
              <LoaderCircle size={12} className="animate-spin text-ember-500" />
              Searching your library…
            </p>
          ) : message.content ? (
            <div className={clsx("markdown selectable", streaming && "streaming-answer")}>
              <Markdown
                text={message.content}
                sources={message.sources}
                onCite={(source) => canOpen(source) && openSource(source)}
              />
            </div>
          ) : (
            streaming && <span className="streaming-cursor" aria-label="Writing" />
          )}

          {message.status === "stopped" && (
            <p className={clsx("text-[10px] text-zinc-600", message.content && "mt-1.5")}>
              {message.content ? "Stopped" : "Stopped before anything was written"}
            </p>
          )}
          {message.status === "error" && (
            <p
              className={clsx(
                "selectable rounded-lg border border-red-800 bg-red-950 px-2 py-1.5 text-[11px] leading-snug text-red-300",
                message.content && "mt-2",
              )}
            >
              {message.error ?? "The answer failed."}
            </p>
          )}

          {message.sources.length > 0 && <SourceCards sources={message.sources} />}
          {message.grounding && GROUNDING_NOTES[message.grounding] && message.status !== "stopped" && (
            <p
              className={clsx(
                "flex items-start gap-1.5 text-[10px] leading-snug text-zinc-600",
                (message.content || streaming) && "mt-2 border-t border-zinc-800 pt-2",
              )}
            >
              {message.grounding !== "off" && <SearchX size={11} className="mt-px flex-shrink-0" />}
              {GROUNDING_NOTES[message.grounding]}
            </p>
          )}
        </div>
      )}
    </li>
  );
}
