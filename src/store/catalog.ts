import { create } from "zustand";
import { errorMessage, ipc, type CatalogBook, type CatalogFilters } from "../lib/ipc";

interface CatalogState {
  /** Whether the catalog dialog is showing. */
  open: boolean;
  text: string;
  language: string | null;
  category: string | null;

  books: CatalogBook[];
  /** How many books match in total; null before the first answer. */
  total: number | null;
  loading: boolean;
  error: string | null;
  /** The language and category lists; null until loaded. */
  filters: CatalogFilters | null;

  show: () => void;
  close: () => void;
  setText: (text: string) => void;
  setLanguage: (language: string | null) => void;
  setCategory: (category: string | null) => void;
  /** Run the search from the first result. */
  search: () => Promise<void>;
  /** Fetch the next page of the current search. */
  loadMore: () => Promise<void>;
}

export const useCatalogStore = create<CatalogState>()((set, get) => {
  // Answers can arrive out of order. Only the newest request may apply.
  let latest = 0;

  const fetchPage = async (start: number) => {
    const request = ++latest;
    const { text, language, category } = get();
    set({ loading: true, error: null });
    try {
      const page = await ipc.catalogSearch({ text, language, category, start });
      if (request !== latest) return;
      set((state) => ({
        books: start === 0 ? page.books : [...state.books, ...page.books],
        total: page.total,
        loading: false,
      }));
    } catch (error) {
      if (request !== latest) return;
      set({ error: errorMessage(error), loading: false });
    }
  };

  const loadFilters = async () => {
    if (get().filters) return;
    try {
      set({ filters: await ipc.catalogFilters() });
    } catch {
      // The search itself reports connection problems; without the lists
      // the filters simply stay hidden.
    }
  };

  return {
    open: false,
    text: "",
    language: null,
    category: null,
    books: [],
    total: null,
    loading: false,
    error: null,
    filters: null,

    show: () => {
      set({ open: true });
      void loadFilters();
      if (get().total === null) void fetchPage(0);
    },
    close: () => set({ open: false }),

    setText: (text) => set({ text }),
    setLanguage: (language) => {
      set({ language });
      void fetchPage(0);
    },
    setCategory: (category) => {
      set({ category });
      void fetchPage(0);
    },

    search: () => {
      void loadFilters();
      return fetchPage(0);
    },
    loadMore: async () => {
      const { books, total, loading } = get();
      if (loading || total === null || books.length >= total) return;
      await fetchPage(books.length);
    },
  };
});
