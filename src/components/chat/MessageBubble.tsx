import { Bot, User } from "lucide-react";
import clsx from "clsx";
import { formatClock } from "../../lib/format";
import type { ChatMessage } from "../../lib/ipc";
import { Markdown } from "./Markdown";

/** One message: a small role label, then the bubble. */
export function MessageBubble({ message }: { message: ChatMessage }) {
  const isUser = message.role === "user";
  const streaming = message.status === "streaming";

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
          {message.content ? (
            <div className={clsx("markdown selectable", streaming && "streaming-answer")}>
              <Markdown text={message.content} />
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
        </div>
      )}
    </li>
  );
}
