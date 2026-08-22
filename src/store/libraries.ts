import { create } from "zustand";
import { errorMessage, hasBackend, ipc, type AddOutcome, type Library } from "../lib/ipc";

interface LibrariesState {
  libraries: Library[];
  activeId: string | null;
  /** Where catalog downloads are saved. */
  downloadDir: string;
  /** False until the first list has arrived. */
  loaded: boolean;
  error: string | null;
  /** Files from the last "Add" that could not be added, with the reason. */
  rejected: AddOutcome["failed"];
  /** True while the file dialog is open or files are being added. */
  adding: boolean;

  /** Load the list and keep it up to date. Returns the unsubscribe function. */
  connect: () => () => void;
  /** Open the file dialog and add what the user picks. */
  add: () => Promise<void>;
  remove: (id: string, deleteFile: boolean) => Promise<boolean>;
  setActive: (id: string) => Promise<void>;
  chooseDownloadDir: () => Promise<void>;
  dismissRejected: () => void;
  clearError: () => void;
}

export const useLibrariesStore = create<LibrariesState>()((set, get) => {
  const reload = async () => {
    try {
      const list = await ipc.listLibraries();
      set({
        libraries: list.libraries,
        activeId: list.active_id,
        downloadDir: list.download_dir,
        loaded: true,
      });
    } catch (error) {
      set({ error: errorMessage(error), loaded: true });
    }
  };

  return {
    libraries: [],
    activeId: null,
    downloadDir: "",
    loaded: false,
    error: null,
    rejected: [],
    adding: false,

    connect: () => {
      if (!hasBackend()) return () => {};
      let active = true;
      const unlisten = ipc.onLibrariesChanged(() => {
        if (active) void reload();
      });
      // Subscribe first, then load, so a change in between is not missed.
      void unlisten.then(reload);
      return () => {
        active = false;
        void unlisten.then((stop) => stop()).catch(() => {});
      };
    },

    add: async () => {
      if (get().adding) return;
      set({ adding: true, error: null });
      try {
        const outcome = await ipc.addLibraryFiles();
        if (outcome) set({ rejected: outcome.failed });
      } catch (error) {
        set({ error: errorMessage(error) });
      } finally {
        set({ adding: false });
      }
    },

    remove: async (id, deleteFile) => {
      try {
        await ipc.removeLibrary(id, deleteFile);
        set({ error: null });
        return true;
      } catch (error) {
        set({ error: errorMessage(error) });
        return false;
      }
    },

    setActive: async (id) => {
      if (get().activeId === id) return;
      try {
        await ipc.setActiveLibrary(id);
        set({ error: null });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    chooseDownloadDir: async () => {
      try {
        const chosen = await ipc.chooseDownloadDir();
        if (chosen) set({ downloadDir: chosen, error: null });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    dismissRejected: () => set({ rejected: [] }),
    clearError: () => set({ error: null }),
  };
});
