import { useState } from "react";
import { Trash2, X } from "lucide-react";
import clsx from "clsx";
import { readablePath } from "../../lib/viewerUrl";
import { useLibrariesStore } from "../../store/libraries";
import { useViewerStore, type PageRef } from "../../store/viewer";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";

interface Row extends PageRef {
  id: number;
  title: string;
  /** When it was bookmarked or visited (RFC 3339). */
  at: string;
}

/** `Today 14:05`, `Yesterday 09:12` or `12 Nov 2026`, in local time. */
function when(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((startOfDay(new Date()) - startOfDay(date)) / 86_400_000);
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  if (days === 0) return `Today ${time}`;
  if (days === 1) return `Yesterday ${time}`;
  return date.toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" });
}

/** The bookmarks and history lists, over the right edge of the viewer. */
export function PagesPanel() {
  const panel = useViewerStore((s) => s.panel);
  const bookmarks = useViewerStore((s) => s.bookmarks);
  const history = useViewerStore((s) => s.history);
  const showPanel = useViewerStore((s) => s.showPanel);
  const openPage = useViewerStore((s) => s.openPage);
  const removeBookmark = useViewerStore((s) => s.removeBookmark);
  const removeHistoryEntry = useViewerStore((s) => s.removeHistoryEntry);
  const clearHistory = useViewerStore((s) => s.clearHistory);
  const libraries = useLibrariesStore((s) => s.libraries);
  const [filter, setFilter] = useState("");

  if (!panel) return null;

  const libraryTitle = (id: string) => {
    const library = libraries.find((l) => l.id === id);
    return library?.book_name ? (library.title ?? library.file_name) : null;
  };

  const all: Row[] =
    panel === "bookmarks"
      ? bookmarks.map((b) => ({ id: b.id, libraryId: b.library_id, path: b.path, title: b.title, at: b.created_at }))
      : history.map((h) => ({ id: h.id, libraryId: h.library_id, path: h.path, title: h.title, at: h.visited_at }));

  // Pages of a library that has been removed cannot be opened; they come
  // back if the library does.
  const needle = filter.trim().toLowerCase();
  const rows = all.filter(
    (row) =>
      libraryTitle(row.libraryId) !== null &&
      (needle === "" || `${row.title} ${row.path}`.toLowerCase().includes(needle)),
  );
  const remove = panel === "bookmarks" ? removeBookmark : removeHistoryEntry;

  return (
    <aside
      aria-label="Bookmarks and history"
      className="glass absolute bottom-0 right-0 top-0 z-20 flex w-80 max-w-full flex-col border-y-0 border-r-0 shadow-2xl"
    >
      <div className="flex h-9 flex-shrink-0 items-center gap-1 border-b border-zinc-700/60 px-2">
        <div role="tablist" className="flex items-center gap-1">
          {(["bookmarks", "history"] as const).map((name) => (
            <button
              key={name}
              type="button"
              role="tab"
              aria-selected={panel === name}
              onClick={() => void showPanel(name)}
              className={clsx(
                "rounded-md px-2 py-0.5 text-[11px] font-medium capitalize transition-colors",
                panel === name
                  ? "bg-zinc-700/70 text-zinc-100"
                  : "text-zinc-400 hover:bg-zinc-700/40 hover:text-zinc-200",
              )}
            >
              {name}
            </button>
          ))}
        </div>
        <div className="ml-auto flex items-center gap-1">
          {panel === "history" && history.length > 0 && (
            <Button size="sm" onClick={() => void clearHistory()}>
              Clear history
            </Button>
          )}
          <IconButton label="Close" onClick={() => void showPanel(null)}>
            <X size={13} />
          </IconButton>
        </div>
      </div>

      <div className="flex-shrink-0 border-b border-zinc-700/60 p-2">
        <input
          type="search"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          placeholder={panel === "bookmarks" ? "Filter bookmarks" : "Filter history"}
          aria-label="Filter"
          className="selectable h-7 w-full rounded-xl border border-zinc-700 bg-zinc-800 px-3 text-xs text-zinc-200 outline-none placeholder:text-zinc-600 focus:border-ember-600 focus:ring-1 focus:ring-ember-600/30"
        />
      </div>

      {rows.length === 0 ? (
        <p className="px-4 py-6 text-center text-xs text-zinc-500">
          {needle
            ? "Nothing matches."
            : panel === "bookmarks"
              ? "No bookmarks yet. Use the star in the toolbar to keep a page."
              : "No pages visited yet."}
        </p>
      ) : (
        <ul className="min-h-0 flex-1 overflow-y-auto p-1">
          {rows.map((row) => (
            <li key={row.id} className="group flex items-center gap-1 rounded-lg hover:bg-zinc-700/40">
              <button
                type="button"
                onClick={() => {
                  openPage(row);
                  void showPanel(null);
                }}
                className="min-w-0 flex-1 px-2 py-1.5 text-left focus-visible:outline-none"
              >
                <span className="block truncate text-xs text-zinc-200">
                  {row.title || readablePath(row.path)}
                </span>
                <span className="block truncate text-[10px] text-zinc-500">
                  {libraryTitle(row.libraryId)} · {when(row.at)}
                </span>
              </button>
              <IconButton
                label={panel === "bookmarks" ? "Remove bookmark" : "Remove from history"}
                onClick={() => void remove(row.id)}
                className="mr-1 opacity-0 focus-visible:opacity-100 group-hover:opacity-100"
              >
                <Trash2 size={12} />
              </IconButton>
            </li>
          ))}
        </ul>
      )}
    </aside>
  );
}
