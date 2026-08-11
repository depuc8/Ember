import { create } from "zustand";
import type { ServiceId } from "../lib/ipc";

interface UiState {
  /** Which helper's log the drawer is showing; null when it is closed. */
  logDrawer: ServiceId | null;
  /** Open the drawer on `service`, or close it if it is already showing that service. */
  toggleLogDrawer: (service: ServiceId) => void;
  showLogDrawer: (service: ServiceId) => void;
  closeLogDrawer: () => void;
}

export const useUiStore = create<UiState>()((set) => ({
  logDrawer: null,
  toggleLogDrawer: (service) =>
    set((state) => ({ logDrawer: state.logDrawer === service ? null : service })),
  showLogDrawer: (service) => set({ logDrawer: service }),
  closeLogDrawer: () => set({ logDrawer: null }),
}));
