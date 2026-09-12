import { useState } from "react";
import { Trash2 } from "lucide-react";
import clsx from "clsx";
import { formatWhen } from "../../lib/format";
import type { ConversationSummary } from "../../lib/ipc";
import { useChatStore } from "../../store/chat";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Modal } from "../ui/Modal";

/** Earlier conversations, most recently used first. Covers the chat while open. */
export function ConversationList() {
  const conversations = useChatStore((s) => s.conversations);
  const currentId = useChatStore((s) => s.currentId);
  const answeringId = useChatStore((s) => s.answeringId);
  const open = useChatStore((s) => s.open);
  const remove = useChatStore((s) => s.remove);
  const [deleting, setDeleting] = useState<ConversationSummary | null>(null);

  return (
    <div className="absolute inset-0 z-10 flex flex-col bg-zinc-950">
      {conversations.length === 0 ? (
        <p className="px-6 py-8 text-center text-xs text-zinc-500">
          No conversations yet. Questions you ask are kept here.
        </p>
      ) : (
        <ul className="min-h-0 flex-1 overflow-y-auto p-2">
          {conversations.map((conversation) => (
            <li
              key={conversation.id}
              className={clsx(
                "group flex items-center gap-1 rounded-lg",
                conversation.id === currentId ? "bg-zinc-800/70" : "hover:bg-zinc-800/40",
              )}
            >
              <button
                type="button"
                onClick={() => void open(conversation.id)}
                aria-current={conversation.id === currentId}
                className="min-w-0 flex-1 px-3 py-2 text-left focus-visible:outline-none"
              >
                <span className="block truncate text-xs text-zinc-200">
                  {conversation.title || "Untitled"}
                </span>
                <span className="block truncate text-[10px] text-zinc-500">
                  {formatWhen(conversation.updated_at)} · {conversation.message_count}{" "}
                  {conversation.message_count === 1 ? "message" : "messages"}
                  {conversation.id === answeringId && (
                    <span className="text-ember-500"> · writing…</span>
                  )}
                </span>
              </button>
              <IconButton
                label="Delete conversation"
                onClick={() => setDeleting(conversation)}
                className="mr-1 opacity-0 focus-visible:opacity-100 group-hover:opacity-100"
              >
                <Trash2 size={12} />
              </IconButton>
            </li>
          ))}
        </ul>
      )}

      {deleting && (
        <Modal title="Delete conversation" onClose={() => setDeleting(null)} className="w-[24rem]">
          <p className="px-4 py-4 text-xs leading-relaxed text-zinc-300">
            Delete <span className="font-medium text-zinc-100">{deleting.title || "Untitled"}</span>{" "}
            and its {deleting.message_count} {deleting.message_count === 1 ? "message" : "messages"}?
            This cannot be undone.
          </p>
          <div className="flex justify-end gap-2 border-t border-zinc-700/60 px-4 py-3">
            <Button onClick={() => setDeleting(null)}>Cancel</Button>
            <Button
              variant="primary"
              onClick={() => {
                void remove(deleting.id);
                setDeleting(null);
              }}
            >
              Delete
            </Button>
          </div>
        </Modal>
      )}
    </div>
  );
}
