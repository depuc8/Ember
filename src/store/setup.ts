import { create } from "zustand";
import { errorMessage, hasBackend, ipc, type SetupItemId, type SetupReport } from "../lib/ipc";

interface SetupState {
  /** Null until the first check has finished. */
  report: SetupReport | null;
  /** Whether the setup screen is showing instead of the workspace. */
  open: boolean;
  /** The action in progress, if any, so its button can show it. */
  busy: "recheck" | SetupItemId | null;
  error: string | null;

  /** First check after launch. Opens the setup screen if something needed is missing. */
  load: () => Promise<void>;
  /** Look at the disk again and start whatever can now run. */
  recheck: () => Promise<void>;
  chooseFile: (item: SetupItemId) => Promise<void>;
  resetFile: (item: SetupItemId) => Promise<void>;
  openFolder: (item: SetupItemId) => Promise<void>;
  /** Carry on with the reader and no chat. Only possible once kiwix-serve is found. */
  continueWithoutChat: () => Promise<void>;
  show: () => void;
}

/** The screen must show when the reader cannot work, or chat cannot and the user has not waived it. */
const needsSetup = (report: SetupReport) =>
  !report.reader_ready || (!report.chat_ready && !report.reader_only);

const complete = (report: SetupReport) => report.reader_ready && report.chat_ready;

export const useSetupStore = create<SetupState>()((set, get) => {
  /** Run an action that yields a fresh report, tracking busy and error state. */
  const withReport = async (
    busy: SetupState["busy"],
    action: () => Promise<SetupReport | null>,
  ) => {
    if (get().busy) return;
    set({ busy, error: null });
    try {
      const report = await action();
      if (report) {
        // Once nothing is missing there is nothing left to do here.
        set({ report, open: get().open && !complete(report) });
      }
    } catch (error) {
      set({ error: errorMessage(error) });
    } finally {
      set({ busy: null });
    }
  };

  return {
    report: null,
    open: false,
    busy: null,
    error: null,

    load: async () => {
      if (!hasBackend()) return;
      try {
        const report = await ipc.setupReport();
        set({ report, open: needsSetup(report), error: null });
      } catch (error) {
        set({ error: errorMessage(error), open: true });
      }
    },

    recheck: () => withReport("recheck", ipc.recheckSetup),
    chooseFile: (item) => withReport(item, () => ipc.chooseSetupFile(item)),
    resetFile: (item) => withReport(item, () => ipc.resetSetupFile(item)),

    openFolder: async (item) => {
      try {
        await ipc.openSetupFolder(item);
        set({ error: null });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    continueWithoutChat: async () => {
      try {
        const report = await ipc.setReaderOnly(true);
        set({ report, open: !report.reader_ready, error: null });
      } catch (error) {
        set({ error: errorMessage(error) });
      }
    },

    show: () => {
      set({ open: true });
      // What is on disk may have changed since the last look.
      void get().recheck();
    },
  };
});
