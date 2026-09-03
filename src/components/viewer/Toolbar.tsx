import { ArrowLeft, ArrowRight, BookMarked, Home, Moon, RotateCw, Star, Sun } from "lucide-react";
import clsx from "clsx";
import { withoutHash } from "../../lib/viewerUrl";
import { currentEntry, pageRefOf, useViewerStore } from "../../store/viewer";
import { IconButton } from "../ui/IconButton";
import { AddressBar } from "./AddressBar";

/** Back, forward, reload, home, the address bar, and the page actions. */
export function Toolbar() {
  const tab = useViewerStore((s) => s.tabs.find((t) => t.id === s.activeId));
  const origin = useViewerStore((s) => s.origin);
  const dark = useViewerStore((s) => s.dark);
  const bookmarks = useViewerStore((s) => s.bookmarks);
  const panel = useViewerStore((s) => s.panel);
  const back = useViewerStore((s) => s.back);
  const forward = useViewerStore((s) => s.forward);
  const reload = useViewerStore((s) => s.reload);
  const home = useViewerStore((s) => s.home);
  const toggleBookmark = useViewerStore((s) => s.toggleBookmark);
  const setDark = useViewerStore((s) => s.setDark);
  const showPanel = useViewerStore((s) => s.showPanel);

  const entry = currentEntry(tab);
  const page = entry ? pageRefOf(withoutHash(entry.url), origin) : null;
  const bookmarked =
    page !== null &&
    bookmarks.some((b) => b.library_id === page.libraryId && b.path === page.path);

  return (
    <div className="flex h-10 flex-shrink-0 items-center gap-1 border-b border-zinc-800 bg-zinc-900/80 px-2">
      <IconButton
        label="Back"
        disabled={!tab || tab.index === 0}
        onClick={() => tab && back(tab.id)}
      >
        <ArrowLeft size={14} />
      </IconButton>
      <IconButton
        label="Forward"
        disabled={!tab || tab.index >= tab.entries.length - 1}
        onClick={() => tab && forward(tab.id)}
      >
        <ArrowRight size={14} />
      </IconButton>
      <IconButton label="Reload" disabled={!tab} onClick={() => tab && reload(tab.id)}>
        <RotateCw size={13} />
      </IconButton>
      <IconButton label="Library home page" disabled={!tab} onClick={() => tab && home(tab.id)}>
        <Home size={13} />
      </IconButton>

      <div className="mx-1 flex min-w-0 flex-1">
        <AddressBar tab={tab} />
      </div>

      <IconButton
        label={bookmarked ? "Remove bookmark" : "Bookmark this page"}
        disabled={!page}
        aria-pressed={bookmarked}
        onClick={() => void toggleBookmark()}
        className={clsx(bookmarked && "text-ember-500 hover:text-ember-400")}
      >
        <Star size={13} fill={bookmarked ? "currentColor" : "none"} />
      </IconButton>
      <IconButton
        label={dark ? "Show articles in their original colours" : "Show articles dark"}
        aria-pressed={dark}
        onClick={() => void setDark(!dark)}
        className={clsx(dark && "text-ember-500 hover:text-ember-400")}
      >
        {dark ? <Sun size={13} /> : <Moon size={13} />}
      </IconButton>
      <IconButton
        label="Bookmarks and history"
        aria-pressed={panel !== null}
        onClick={() => void showPanel(panel ? null : "bookmarks")}
        className={clsx(panel && "bg-zinc-800 text-zinc-200")}
      >
        <BookMarked size={13} />
      </IconButton>
    </div>
  );
}
