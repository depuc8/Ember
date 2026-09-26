import { create } from "zustand";
import { errorMessage, ipc, type SetupItemId, type Settings, type SettingsView } from "../lib/ipc";
import { useSetupStore } from "./setup";

interface SettingsState {
  /** Whether the Settings dialog is showing. */
  open: boolean;
  /** What the backend last reported; null until loaded. */
  view: SettingsView | null;
  /** The values being edited; applied on save. */
  draft: Settings | null;
  /** The model chosen in the dialog, if it differs from the one in use. */
  draftModel: string | null;
  saving: boolean;
  error: string | null;

  show: () => Promise<void>;
  close: () => void;
  edit: (change: Partial<Settings>) => void;
  pickModel: (path: string) => void;
  restoreDefaults: () => void;
  /** Apply the draft: the model first, if changed, then the settings. */
  save: () => Promise<void>;
  /** Pick a helper program or model file elsewhere on disk. Applies at once. */
  chooseFile: (item: SetupItemId) => Promise<void>;
  /** Go back to looking in the default folder. Applies at once. */
  resetFile: (item: SetupItemId) => Promise<void>;
}

/** The longest answer allowed for a context size: half of it. */
export const maxAnswerFor = (contextSize: number) => Math.floor(contextSize / 2);

export const useSettingsStore = create<SettingsState>()((set, get) => {
  const fail = (error: unknown) => set({ error: errorMessage(error) });

  /** Reload what the backend reports, keeping unsaved edits. */
  const refresh = async () => {
    const view = await ipc.getSettings();
    set((state) => ({ view, draft: state.draft ?? view.settings }));
    // The setup screen shows the same files.
    void useSetupStore.getState().load();
  };

  return {
    open: false,
    view: null,
    draft: null,
    draftModel: null,
    saving: false,
    error: null,

    show: async () => {
      set({ open: true, draft: null, draftModel: null, error: null });
      try {
        await refresh();
      } catch (error) {
        fail(error);
      }
    },

    close: () => set({ open: false }),

    edit: (change) =>
      set((state) => {
        if (!state.draft) return state;
        const draft = { ...state.draft, ...change };
        // A smaller context leaves less room for the answer.
        draft.max_tokens = Math.min(draft.max_tokens, maxAnswerFor(draft.context_size));
        return { draft };
      }),

    pickModel: (path) =>
      set((state) => ({ draftModel: path === state.view?.model?.path ? null : path })),

    restoreDefaults: () =>
      set((state) => (state.view ? { draft: { ...state.view.defaults } } : state)),

    save: async () => {
      const { draft, draftModel, saving } = get();
      if (!draft || saving) return;
      set({ saving: true, error: null });
      try {
        if (draftModel) await ipc.selectModel(draftModel);
        const view = await ipc.saveSettings(draft);
        set({ view, draft: view.settings, draftModel: null, open: false });
      } catch (error) {
        fail(error);
      } finally {
        set({ saving: false });
      }
    },

    chooseFile: async (item) => {
      try {
        const chosen = await ipc.chooseSetupFile(item);
        if (chosen) await refresh();
      } catch (error) {
        fail(error);
      }
    },

    resetFile: async (item) => {
      try {
        await ipc.resetSetupFile(item);
        await refresh();
      } catch (error) {
        fail(error);
      }
    },
  };
});
