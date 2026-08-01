import { create } from "zustand";
import { persist } from "zustand/middleware";

/** Width limits, in CSS pixels, for the two side panels and the viewer between them. */
export const PANEL_LIMITS = {
  sidebar: { min: 220, max: 560, default: 340 },
  chat: { min: 280, max: 720, default: 380 },
  viewerMin: 320,
  /** Width of one resize handle; there are two. */
  handle: 4,
} as const;

export type SidePanel = "sidebar" | "chat";

interface LayoutState {
  /** The widths the user asked for. What is drawn may be narrower: see `fitPanels`. */
  sidebarWidth: number;
  chatWidth: number;
  setWidth: (panel: SidePanel, width: number) => void;
  resetWidth: (panel: SidePanel) => void;
}

const clamp = (value: number, min: number, max: number) =>
  Math.min(Math.max(value, min), Math.max(min, max));

export const useLayoutStore = create<LayoutState>()(
  persist(
    (set) => ({
      sidebarWidth: PANEL_LIMITS.sidebar.default,
      chatWidth: PANEL_LIMITS.chat.default,
      setWidth: (panel, width) => {
        const { min, max } = PANEL_LIMITS[panel];
        const next = Math.round(clamp(width, min, max));
        set(panel === "sidebar" ? { sidebarWidth: next } : { chatWidth: next });
      },
      resetWidth: (panel) =>
        set(
          panel === "sidebar"
            ? { sidebarWidth: PANEL_LIMITS.sidebar.default }
            : { chatWidth: PANEL_LIMITS.chat.default },
        ),
    }),
    {
      name: "ember.layout",
      version: 1,
      partialize: ({ sidebarWidth, chatWidth }) => ({ sidebarWidth, chatWidth }),
    },
  ),
);

export interface FittedPanels {
  sidebar: number;
  chat: number;
  /** Widest each panel may currently be dragged without squeezing the viewer. */
  sidebarMax: number;
  chatMax: number;
}

/**
 * Fit the requested panel widths into the space that is actually available,
 * always leaving the viewer its minimum width. The stored preferences are not
 * changed, so the panels grow back when the window does.
 */
export function fitPanels(
  containerWidth: number,
  sidebarWidth: number,
  chatWidth: number,
): FittedPanels {
  const { sidebar, chat, viewerMin, handle } = PANEL_LIMITS;
  const room = containerWidth - viewerMin - handle * 2;

  const sidebarMax = Math.min(sidebar.max, room - chat.min);
  const fittedSidebar = clamp(sidebarWidth, sidebar.min, sidebarMax);

  const chatMax = Math.min(chat.max, room - fittedSidebar);
  const fittedChat = clamp(chatWidth, chat.min, chatMax);

  return {
    sidebar: fittedSidebar,
    chat: fittedChat,
    sidebarMax: Math.max(sidebar.min, Math.min(sidebar.max, room - fittedChat)),
    chatMax: Math.max(chat.min, chatMax),
  };
}
