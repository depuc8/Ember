import { create } from "zustand";
import {
  errorMessage,
  hasBackend,
  ipc,
  type ChatMessage,
  type ConversationSummary,
} from "../lib/ipc";

interface ChatState {
  /** Every conversation, most recently used first. */
  conversations: ConversationSummary[];
  /** The conversation showing; null for a new chat that has no message yet. */
  currentId: string | null;
  messages: ChatMessage[];
  /** The conversation an answer is being written in, if any. */
  answeringId: string | null;
  /** What is typed in the composer. */
  draft: string;
  /** True from pressing send until the question has been accepted. */
  sending: boolean;
  /** Whether the list of past conversations is showing. */
  listOpen: boolean;
  error: string | null;

  /** Load the conversations and listen for answers. Returns the unsubscribe function. */
  connect: () => () => void;
  setDraft: (draft: string) => void;
  /** Send what is in the composer. */
  send: () => Promise<void>;
  /** Stop the answer being written; what was written is kept. */
  stop: () => Promise<void>;
  /** Start an empty chat. An answer in progress is stopped and kept. */
  newChat: () => Promise<void>;
  /** Show an earlier conversation. An answer in progress is stopped and kept. */
  open: (id: string) => Promise<void>;
  remove: (id: string) => Promise<void>;
  setListOpen: (open: boolean) => void;
  clearError: () => void;
}

export const useChatStore = create<ChatState>()((set, get) => {
  // An answer can start arriving before the call that started it has
  // returned the message it belongs to. Pieces for a message not yet in the
  // list are kept here until it is.
  const earlyText = new Map<number, string>();
  const earlyEnd = new Map<number, ChatMessage>();

  const fail = (error: unknown) => set({ error: errorMessage(error) });

  const refreshList = async () => {
    try {
      set({ conversations: await ipc.listConversations() });
    } catch (error) {
      fail(error);
    }
  };

  /** Stop whatever is being answered and wait until its text is saved. */
  const stopAnswer = async () => {
    const { answeringId } = get();
    if (!answeringId) return;
    try {
      await ipc.stopChat(answeringId);
    } catch (error) {
      fail(error);
    }
  };

  return {
    conversations: [],
    currentId: null,
    messages: [],
    answeringId: null,
    draft: "",
    sending: false,
    listOpen: false,
    error: null,

    connect: () => {
      if (!hasBackend()) return () => {};
      let active = true;

      const onDelta = ipc.onChatDelta((delta) => {
        if (!active) return;
        const known = get().messages.some((m) => m.id === delta.message_id);
        if (!known) {
          // Only a question being sent right now can have an answer that is
          // not in the list yet. Anything else belongs to a conversation
          // that is not showing.
          if (get().sending) {
            earlyText.set(delta.message_id, (earlyText.get(delta.message_id) ?? "") + delta.text);
          }
          return;
        }
        set((state) => ({
          messages: state.messages.map((m) =>
            m.id === delta.message_id ? { ...m, content: m.content + delta.text } : m,
          ),
        }));
      });

      const onFinished = ipc.onChatFinished((message) => {
        if (!active) return;
        if (get().sending && !get().messages.some((m) => m.id === message.id)) {
          earlyEnd.set(message.id, message);
        }
        set((state) => ({
          // The final text replaces what was pieced together from deltas.
          messages: state.messages.map((m) => (m.id === message.id ? message : m)),
          answeringId:
            state.answeringId === message.conversation_id ? null : state.answeringId,
        }));
        void refreshList();
      });

      void Promise.all([onDelta, onFinished])
        .then(() => ipc.chatState())
        .then((state) => {
          if (!active) return;
          set({
            conversations: state.conversations,
            currentId: state.current?.summary.id ?? null,
            messages: state.current?.messages ?? [],
            answeringId: state.answering,
          });
        })
        .catch(fail);

      return () => {
        active = false;
        for (const unlisten of [onDelta, onFinished]) {
          void unlisten.then((stop) => stop()).catch(() => {});
        }
      };
    },

    setDraft: (draft) => set({ draft }),

    send: async () => {
      const { draft, sending, currentId } = get();
      const text = draft.trim();
      if (!text || sending) return;
      set({ sending: true, error: null });
      try {
        const started = await ipc.sendChatMessage(currentId, text);
        // Anything that arrived for the answer before this point.
        const ended = earlyEnd.get(started.answer.id);
        const answer: ChatMessage = ended ?? {
          ...started.answer,
          content: earlyText.get(started.answer.id) ?? "",
        };
        earlyText.clear();
        earlyEnd.clear();

        set((state) => ({
          currentId: started.conversation.id,
          // Asked in the conversation that is showing: add to it. (A new
          // chat has no messages yet, so this covers that case too.)
          messages: [...state.messages, started.question, answer],
          answeringId: ended ? null : started.conversation.id,
          draft: "",
        }));
        void refreshList();
      } catch (error) {
        fail(error);
      } finally {
        set({ sending: false });
      }
    },

    stop: stopAnswer,

    newChat: async () => {
      await stopAnswer();
      set({ currentId: null, messages: [], listOpen: false, error: null });
      try {
        await ipc.startNewChat();
      } catch (error) {
        fail(error);
      }
    },

    open: async (id) => {
      if (id === get().currentId) {
        set({ listOpen: false });
        return;
      }
      await stopAnswer();
      try {
        const conversation = await ipc.openConversation(id);
        set({
          currentId: conversation.summary.id,
          messages: conversation.messages,
          listOpen: false,
          error: null,
        });
      } catch (error) {
        fail(error);
        void refreshList();
      }
    },

    remove: async (id) => {
      try {
        await ipc.deleteConversation(id);
        if (get().currentId === id) set({ currentId: null, messages: [] });
        await refreshList();
      } catch (error) {
        fail(error);
      }
    },

    setListOpen: (open) => {
      set({ listOpen: open });
      if (open) void refreshList();
    },

    clearError: () => set({ error: null }),
  };
});
