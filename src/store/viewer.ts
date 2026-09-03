import { create } from "zustand";
import {
  errorMessage,
  hasBackend,
  ipc,
  type Bookmark,
  type HistoryEntry,
  type Library,
  type SavedTab,
} from "../lib/ipc";
import {
  contentParts,
  contentUrl,
  fallbackTitle,
  isPdfUrl,
  withoutHash,
} from "../lib/viewerUrl";
import { useLibrariesStore } from "./libraries";

export type EntryKind = "page" | "pdf";

/** One step in a tab's own back/forward list. */
export interface Entry {
  url: string;
  title: string;
  kind: EntryKind;
}

export interface Tab {
  id: string;
  entries: Entry[];
  /** Which entry is showing. */
  index: number;
  /**
   * The address the tab's iframe was last told to load. `seq` grows with
   * every command, so the same address can be loaded twice.
   */
  load: { url: string; seq: number } | null;
  /**
   * True from a load command until the page reports where it ended up,
   * which may differ from what was asked for (redirects).
   */
  settling: boolean;
  /** The address the iframe last reported: what it is really showing. */
  shown: string | null;
  /** Grows each time the user asks to reload. */
  reloads: number;
}

/** What the bridge script in a page says about it. */
export interface PageReport {
  url: string;
  title: string;
  /** A placeholder from the viewer proxy (e.g. "starting…") that reloads itself. */
  transient: boolean;
  /** The tab navigated to a PDF; the page is the proxy's stand-in for it. */
  pdf: boolean;
}

/** A page by library and path, the form bookmarks and history are stored in. */
export interface PageRef {
  libraryId: string;
  path: string;
}

interface ViewerState {
  /** Origin article URLs are built on; null until the backend has said. */
  origin: string | null;
  dark: boolean;
  tabs: Tab[];
  activeId: string | null;
  bookmarks: Bookmark[];
  history: HistoryEntry[];
  /** Which list the side panel shows; null when closed. */
  panel: "bookmarks" | "history" | null;
  /** A web link waiting for the user to confirm opening it in the browser. */
  externalUrl: string | null;
  error: string | null;

  /** Load the viewer's address, the dark setting and the bookmarks. */
  init: () => Promise<void>;
  /** Restore last session's tabs, or open the active library, once both can be done. */
  ensureInitialTabs: () => Promise<void>;

  openTab: (url: string, options?: { background?: boolean; title?: string }) => void;
  closeTab: (id: string) => void;
  selectTab: (id: string) => void;
  /** Go to `url` in a tab (the active one by default), opening one if there is none. */
  navigate: (url: string, tabId?: string, title?: string) => void;
  back: (tabId: string) => void;
  forward: (tabId: string) => void;
  reload: (tabId: string) => void;
  /** Go to the home page of the tab's library. */
  home: (tabId: string) => void;
  /** Show a library's home page in the active tab. */
  openLibrary: (library: Library) => void;
  /** Open a new tab on the active library's home page. */
  newTab: () => void;
  /** Called when a tab's page reports its address and title. */
  reported: (tabId: string, report: PageReport) => void;
  /** A step opened as a PDF turned out not to be one: show it as a page. */
  showAsPage: (tabId: string) => void;

  toggleBookmark: () => Promise<void>;
  removeBookmark: (id: number) => Promise<void>;
  showPanel: (panel: ViewerState["panel"]) => Promise<void>;
  removeHistoryEntry: (id: number) => Promise<void>;
  clearHistory: () => Promise<void>;
  /** Open a stored page (bookmark or history entry) in the active tab. */
  openPage: (page: PageRef) => void;

  setDark: (dark: boolean) => Promise<void>;
  askExternal: (url: string) => void;
  dismissExternal: () => void;
  confirmExternal: () => Promise<void>;
  clearError: () => void;
}

let nextTabId = 0;
const newId = () => `tab-${++nextTabId}`;

const entryFor = (url: string, title = ""): Entry => ({
  url,
  title,
  kind: isPdfUrl(url) ? "pdf" : "page",
});

function createTab(url: string, title = ""): Tab {
  const entry = entryFor(url, title);
  const isPage = entry.kind === "page";
  return {
    id: newId(),
    entries: [entry],
    index: 0,
    load: isPage ? { url, seq: 1 } : null,
    settling: isPage,
    shown: null,
    reloads: 0,
  };
}

/** Show `entry` in `tab`, telling the iframe to load it if it is not already there. */
function showEntry(tab: Tab, entries: Entry[], index: number): Tab {
  const entry = entries[index];
  const needsLoad = entry.kind === "page" && entry.url !== tab.shown;
  return {
    ...tab,
    entries,
    index,
    load: needsLoad ? { url: entry.url, seq: (tab.load?.seq ?? 0) + 1 } : tab.load,
    settling: needsLoad,
  };
}

/** Add a step after the current one, dropping anything that was ahead of it. */
function pushEntry(tab: Tab, entry: Entry): Tab {
  const entries = [...tab.entries.slice(0, tab.index + 1), entry];
  return showEntry(tab, entries, entries.length - 1);
}

const libraries = () => useLibrariesStore.getState().libraries;

const libraryOfBook = (bookName: string) =>
  libraries().find((library) => library.book_name === bookName);

/** The stored form of a viewer URL, if it is a page in a known library. */
export function pageRefOf(url: string, origin: string | null): PageRef | null {
  if (!origin) return null;
  const parts = contentParts(url, origin);
  if (!parts) return null;
  const library = libraryOfBook(parts.bookName);
  return library ? { libraryId: library.id, path: parts.path } : null;
}

/** The viewer URL of a stored page, if its library is still here and readable. */
export function urlOfPage(page: PageRef, origin: string | null): string | null {
  if (!origin) return null;
  const library = libraries().find((l) => l.id === page.libraryId);
  return library?.book_name ? contentUrl(origin, library.book_name, page.path) : null;
}

export const currentEntry = (tab: Tab | undefined): Entry | null =>
  tab ? (tab.entries[tab.index] ?? null) : null;

export const entryTitle = (entry: Entry): string => entry.title || fallbackTitle(entry.url);

export const useViewerStore = create<ViewerState>()((set, get) => {
  /** True once the starting tabs have been decided; saving waits for it. */
  let initialized = false;
  let restoring = false;
  let saveTimer: number | undefined;

  const fail = (error: unknown) => set({ error: errorMessage(error) });

  const updateTab = (id: string, change: (tab: Tab) => Tab) =>
    set((state) => ({ tabs: state.tabs.map((tab) => (tab.id === id ? change(tab) : tab)) }));

  /** Save the open tabs shortly after they stop changing. */
  const scheduleSave = () => {
    if (!initialized) return;
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      const { tabs, activeId, origin } = get();
      const saved: SavedTab[] = [];
      for (const tab of tabs) {
        // The newest step, at or before the current one, that is a page in
        // a library. Search result pages and the like are not restorable.
        for (let i = tab.index; i >= 0; i--) {
          const entry = tab.entries[i];
          const page = pageRefOf(entry.url, origin);
          if (page) {
            saved.push({
              library_id: page.libraryId,
              path: page.path,
              title: entry.title,
              active: tab.id === activeId,
            });
            break;
          }
        }
      }
      ipc.saveTabs(saved).catch(fail);
    }, 400);
  };

  const recordVisit = (url: string, title: string) => {
    const page = pageRefOf(withoutHash(url), get().origin);
    if (page) ipc.recordVisit(page.libraryId, page.path, title).catch(fail);
  };

  const homeOf = (library: Library | undefined): string | null => {
    const { origin } = get();
    return origin && library?.book_name ? contentUrl(origin, library.book_name) : null;
  };

  const activeLibrary = () => {
    const { activeId } = useLibrariesStore.getState();
    return libraries().find((library) => library.id === activeId);
  };

  return {
    origin: null,
    dark: false,
    tabs: [],
    activeId: null,
    bookmarks: [],
    history: [],
    panel: null,
    externalUrl: null,
    error: null,

    init: async () => {
      if (!hasBackend() || get().origin) return;
      try {
        const [info, bookmarks] = await Promise.all([ipc.viewerInfo(), ipc.listBookmarks()]);
        set({ origin: info.origin, dark: info.dark, bookmarks });
      } catch (error) {
        fail(error);
      }
    },

    ensureInitialTabs: async () => {
      const { origin } = get();
      if (initialized || restoring || !origin || !useLibrariesStore.getState().loaded) return;
      // Before kiwix-serve has reported on any archive there is nothing
      // that can be opened yet; this runs again when the library list changes.
      if (!libraries().some((library) => library.book_name)) return;

      restoring = true;
      try {
        const saved = await ipc.savedTabs();
        const tabs: Tab[] = [];
        let activeId: string | null = null;
        for (const item of saved) {
          const url = urlOfPage({ libraryId: item.library_id, path: item.path }, origin);
          if (!url) continue; // its library is gone
          const tab = createTab(url, item.title);
          tabs.push(tab);
          if (item.active) activeId = tab.id;
        }
        if (tabs.length === 0) {
          const home = homeOf(activeLibrary());
          if (home) tabs.push(createTab(home));
        }
        if (tabs.length > 0) {
          set({ tabs, activeId: activeId ?? tabs[0].id });
        }
        initialized = true;
      } catch (error) {
        fail(error);
      } finally {
        restoring = false;
      }
    },

    openTab: (url, options) => {
      const tab = createTab(url, options?.title);
      set((state) => ({
        tabs: [...state.tabs, tab],
        activeId: options?.background && state.activeId ? state.activeId : tab.id,
      }));
      if (tab.entries[0].kind === "pdf") recordVisit(url, entryTitle(tab.entries[0]));
      scheduleSave();
    },

    closeTab: (id) => {
      set((state) => {
        const at = state.tabs.findIndex((tab) => tab.id === id);
        if (at === -1) return state;
        const tabs = state.tabs.filter((tab) => tab.id !== id);
        const neighbour = tabs[at] ?? tabs[at - 1] ?? null;
        return {
          tabs,
          activeId: state.activeId === id ? (neighbour?.id ?? null) : state.activeId,
        };
      });
      scheduleSave();
    },

    selectTab: (id) => {
      set({ activeId: id });
      scheduleSave();
    },

    navigate: (url, tabId, title) => {
      const id = tabId ?? get().activeId;
      if (!id || !get().tabs.some((tab) => tab.id === id)) {
        get().openTab(url, { title });
        return;
      }
      const entry = entryFor(url, title);
      updateTab(id, (tab) => pushEntry(tab, entry));
      if (entry.kind === "pdf") recordVisit(url, entryTitle(entry));
      scheduleSave();
    },

    back: (tabId) => {
      updateTab(tabId, (tab) => (tab.index > 0 ? showEntry(tab, tab.entries, tab.index - 1) : tab));
      scheduleSave();
    },

    forward: (tabId) => {
      updateTab(tabId, (tab) =>
        tab.index < tab.entries.length - 1 ? showEntry(tab, tab.entries, tab.index + 1) : tab,
      );
      scheduleSave();
    },

    reload: (tabId) => updateTab(tabId, (tab) => ({ ...tab, reloads: tab.reloads + 1 })),

    home: (tabId) => {
      const { origin, tabs } = get();
      const entry = currentEntry(tabs.find((tab) => tab.id === tabId));
      const parts = entry && origin ? contentParts(entry.url, origin) : null;
      const home = homeOf(parts ? libraryOfBook(parts.bookName) : activeLibrary());
      if (home) get().navigate(home, tabId);
    },

    openLibrary: (library) => {
      const home = homeOf(library);
      if (!home) return;
      // Already reading this library in the active tab: leave it be.
      const { origin, tabs, activeId } = get();
      const entry = currentEntry(tabs.find((tab) => tab.id === activeId));
      const parts = entry && origin ? contentParts(entry.url, origin) : null;
      if (parts?.bookName === library.book_name) return;
      get().navigate(home);
    },

    newTab: () => {
      const home = homeOf(activeLibrary());
      if (home) get().openTab(home);
    },

    reported: (tabId, { url, title, transient, pdf }) => {
      const before = get().tabs.find((tab) => tab.id === tabId);
      if (!before) return;
      if (transient) return; // it reloads itself and reports again

      const kind: EntryKind = pdf ? "pdf" : "page";
      updateTab(tabId, (tab) => {
        const current = tab.entries[tab.index];
        const next: Tab = { ...tab, shown: url };
        // The iframe is hidden behind a PDF; whatever it does is not a step.
        if (current.kind === "pdf") return next;

        if (tab.settling) {
          // The answer to a load command. Redirects make it differ from
          // what was asked for; the step becomes where it really ended up.
          const entries = [...tab.entries];
          entries[tab.index] = { url, title, kind };
          return { ...next, entries, settling: false };
        }
        if (url === current.url && !pdf) {
          if (title === current.title) return next;
          const entries = [...tab.entries];
          entries[tab.index] = { ...current, title };
          return { ...next, entries };
        }
        // The user followed a link inside the page.
        const entries = [...tab.entries.slice(0, tab.index + 1), { url, title, kind }];
        return { ...next, entries, index: entries.length - 1 };
      });

      if (currentEntry(before)?.kind !== "pdf") {
        recordVisit(url, title || fallbackTitle(url));
      }
      scheduleSave();
    },

    showAsPage: (tabId) => {
      updateTab(tabId, (tab) => {
        const current = tab.entries[tab.index];
        if (current.kind !== "pdf") return tab;
        const entries = [...tab.entries];
        entries[tab.index] = { ...current, kind: "page" };
        return {
          ...tab,
          entries,
          load: { url: current.url, seq: (tab.load?.seq ?? 0) + 1 },
          settling: true,
        };
      });
    },

    toggleBookmark: async () => {
      const { tabs, activeId, origin, bookmarks } = get();
      const entry = currentEntry(tabs.find((tab) => tab.id === activeId));
      const page = entry ? pageRefOf(withoutHash(entry.url), origin) : null;
      if (!entry || !page) return;
      try {
        const existing = bookmarks.find(
          (b) => b.library_id === page.libraryId && b.path === page.path,
        );
        if (existing) {
          await ipc.removeBookmark(existing.id);
        } else {
          await ipc.addBookmark(page.libraryId, page.path, entryTitle(entry));
        }
        set({ bookmarks: await ipc.listBookmarks(), error: null });
      } catch (error) {
        fail(error);
      }
    },

    removeBookmark: async (id) => {
      try {
        await ipc.removeBookmark(id);
        set({ bookmarks: await ipc.listBookmarks() });
      } catch (error) {
        fail(error);
      }
    },

    showPanel: async (panel) => {
      set({ panel });
      if (panel !== "history") return;
      try {
        set({ history: await ipc.listHistory() });
      } catch (error) {
        fail(error);
      }
    },

    removeHistoryEntry: async (id) => {
      try {
        await ipc.removeHistoryEntry(id);
        set({ history: await ipc.listHistory() });
      } catch (error) {
        fail(error);
      }
    },

    clearHistory: async () => {
      try {
        await ipc.clearHistory();
        set({ history: [] });
      } catch (error) {
        fail(error);
      }
    },

    openPage: (page) => {
      const url = urlOfPage(page, get().origin);
      if (url) get().navigate(url);
    },

    setDark: async (dark) => {
      set({ dark });
      try {
        await ipc.setViewerDark(dark);
      } catch (error) {
        fail(error);
      }
    },

    askExternal: (url) => set({ externalUrl: url }),
    dismissExternal: () => set({ externalUrl: null }),
    confirmExternal: async () => {
      const url = get().externalUrl;
      set({ externalUrl: null });
      if (!url) return;
      try {
        await ipc.openExternal(url);
      } catch (error) {
        fail(error);
      }
    },

    clearError: () => set({ error: null }),
  };
});
