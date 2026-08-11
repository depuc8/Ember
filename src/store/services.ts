import { create } from "zustand";
import {
  errorMessage,
  hasBackend,
  ipc,
  NO_BACKEND_MESSAGE,
  type ServiceId,
  type ServiceStatus,
} from "../lib/ipc";

export const SERVICE_LABELS: Record<ServiceId, string> = {
  kiwix: "Kiwix",
  llm: "Gemma",
};

export const SERVICE_IDS: ServiceId[] = ["kiwix", "llm"];

interface ServicesState {
  /** Null until the backend has told us about the service. */
  statuses: Record<ServiceId, ServiceStatus | null>;
  /** Set when the backend cannot be reached or a command failed. */
  error: string | null;
  /** Subscribe to status changes and load the current ones. Returns the unsubscribe function. */
  connect: () => () => void;
  start: (service: ServiceId) => Promise<void>;
  stop: (service: ServiceId) => Promise<void>;
  restart: (service: ServiceId) => Promise<void>;
}

export const useServicesStore = create<ServicesState>()((set) => {
  const run = async (action: Promise<void>) => {
    try {
      await action;
      set({ error: null });
    } catch (error) {
      set({ error: errorMessage(error) });
    }
  };

  return {
    statuses: { kiwix: null, llm: null },
    error: null,

    connect: () => {
      if (!hasBackend()) {
        set({ error: NO_BACKEND_MESSAGE });
        return () => {};
      }

      let active = true;
      // Services an event has already reported on. The snapshot below must
      // not overwrite those with older information.
      const reported = new Set<ServiceId>();

      const unlisten = ipc.onServiceStatus((status) => {
        if (!active) return;
        reported.add(status.service);
        set((state) => ({ statuses: { ...state.statuses, [status.service]: status } }));
      });

      // Subscribe first, then take the snapshot, so nothing is missed in between.
      unlisten
        .then(() => ipc.serviceStatuses())
        .then((snapshot) => {
          if (!active) return;
          set((state) => {
            const statuses = { ...state.statuses };
            for (const status of snapshot) {
              if (!reported.has(status.service)) statuses[status.service] = status;
            }
            return { statuses, error: null };
          });
        })
        .catch((error) => active && set({ error: errorMessage(error) }));

      return () => {
        active = false;
        void unlisten.then((stop) => stop()).catch(() => {});
      };
    },

    start: (service) => run(ipc.startService(service)),
    stop: (service) => run(ipc.stopService(service)),
    restart: (service) => run(ipc.restartService(service)),
  };
});
