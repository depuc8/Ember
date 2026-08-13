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

export interface PanelWidths {
  sidebarWidth: number;
  chatWidth: number;
}

interface LayoutState extends PanelWidths {
  /**
   * Set one panel's width from a drag or key press. `containerWidth` is the
   * space the three panels share right now.
   */
  resize: (panel: SidePanel, width: number, containerWidth: number) => void;
  resetWidth: (panel: SidePanel) => void;
}

const clamp = (value: number, min: number, max: number) =>
  Math.min(Math.max(value, min), Math.max(min, max));

/** The width the two side panels can share while the viewer keeps its minimum. */
const sideRoom = (containerWidth: number) =>
  containerWidth - PANEL_LIMITS.viewerMin - PANEL_LIMITS.handle * 2;

export interface FittedPanels {
  sidebar: number;
  chat: number;
  /** Widest each panel can be dragged right now, pushing the other to its minimum if need be. */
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
  const { sidebar, chat } = PANEL_LIMITS;
  const room = sideRoom(containerWidth);

  const sidebarMax = clamp(room - chat.min, sidebar.min, sidebar.max);
  const fittedSidebar = clamp(sidebarWidth, sidebar.min, sidebarMax);
  const fittedChat = clamp(chatWidth, chat.min, Math.min(chat.max, room - fittedSidebar));

  return {
    sidebar: fittedSidebar,
    chat: fittedChat,
    sidebarMax,
    chatMax: clamp(room - sidebar.min, chat.min, chat.max),
  };
}

/**
 * The widths after the user sets `panel` to `width`. Starts from what is on
 * screen, so the panel being dragged never jumps, and when the two no longer
 * fit side by side the other panel gives way.
 */
export function resizePanels(
  containerWidth: number,
  current: PanelWidths,
  panel: SidePanel,
  width: number,
): PanelWidths {
  const limits = PANEL_LIMITS;
  const room = sideRoom(containerWidth);
  const fitted = fitPanels(containerWidth, current.sidebarWidth, current.chatWidth);
  let { sidebar, chat } = fitted;

  if (panel === "sidebar") {
    sidebar = clamp(width, limits.sidebar.min, fitted.sidebarMax);
    chat = clamp(Math.min(chat, room - sidebar), limits.chat.min, limits.chat.max);
  } else {
    chat = clamp(width, limits.chat.min, fitted.chatMax);
    sidebar = clamp(Math.min(sidebar, room - chat), limits.sidebar.min, limits.sidebar.max);
  }
  return { sidebarWidth: Math.round(sidebar), chatWidth: Math.round(chat) };
}

export const useLayoutStore = create<LayoutState>()(
  persist(
    (set) => ({
      sidebarWidth: PANEL_LIMITS.sidebar.default,
      chatWidth: PANEL_LIMITS.chat.default,
      resize: (panel, width, containerWidth) =>
        set((state) => resizePanels(containerWidth, state, panel, width)),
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
