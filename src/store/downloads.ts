import { create } from "zustand";
import { errorMessage, hasBackend, ipc, type DownloadInfo } from "../lib/ipc";

interface DownloadsState {
  /** Unfinished downloads, oldest first. A finished one becomes a library. */
  downloads: DownloadInfo[];
  error: string | null;

  /** Load the list and keep it up to date. Returns the unsubscribe function. */
  connect: () => () => void;
  /** Download a book from the current catalog results. */
  start: (id: string) => Promise<void>;
  pause: (id: string) => Promise<void>;
  resume: (id: string) => Promise<void>;
  /** Stop, delete the partial file and forget the download. */
  cancel: (id: string) => Promise<void>;
  clearError: () => void;
}

export const useDownloadsStore = create<DownloadsState>()((set) => {
  const reload = async () => {
    try {
      set({ downloads: await ipc.listDownloads() });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  };

  const run = async (action: Promise<void>) => {
    try {
      await action;
      set({ error: null });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  };

  return {
    downloads: [],
    error: null,

    connect: () => {
      if (!hasBackend()) return () => {};
      let active = true;
      const onChanged = ipc.onDownloadsChanged(() => {
        if (active) void reload();
      });
      // Live numbers replace the matching entry. One for a download that is
      // not in the list any more (just finished or cancelled) is dropped.
      const onProgress = ipc.onDownloadProgress((info) => {
        if (!active) return;
        set((state) => ({
          downloads: state.downloads.map((d) => (d.id === info.id ? info : d)),
        }));
      });
      void Promise.all([onChanged, onProgress]).then(reload);
      return () => {
        active = false;
        for (const unlisten of [onChanged, onProgress]) {
          void unlisten.then((stop) => stop()).catch(() => {});
        }
      };
    },

    start: (id) => run(ipc.startDownload(id)),
    pause: (id) => run(ipc.pauseDownload(id)),
    resume: (id) => run(ipc.resumeDownload(id)),
    cancel: (id) => run(ipc.cancelDownload(id)),
    clearError: () => set({ error: null }),
  };
});
