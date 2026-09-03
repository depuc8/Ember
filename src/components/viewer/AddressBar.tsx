import { useEffect, useRef, useState } from "react";
import { FileText, Search } from "lucide-react";
import clsx from "clsx";
import {
  addressToUrl,
  contentParts,
  contentUrl,
  displayAddress,
  searchUrl,
} from "../../lib/viewerUrl";
import { useLibrariesStore } from "../../store/libraries";
import { currentEntry, useViewerStore, type Tab } from "../../store/viewer";

const SUGGEST_DELAY_MS = 150;

/** One line of kiwix-serve's `/suggest` answer. */
interface Suggestion {
  /** Plain text: an article title, or the search text for `pattern`. */
  value: string;
  /** `path` is an article; `pattern` offers a full-text search instead. */
  kind: "path" | "pattern";
  path?: string;
}

const encodePath = (path: string) => path.split("/").map(encodeURIComponent).join("/");

/**
 * Shows where the tab is. Typing offers article titles from the tab's
 * library; Enter without picking one opens `book/Article` if that is what
 * was typed, and otherwise searches the library.
 */
export function AddressBar({ tab }: { tab: Tab | undefined }) {
  const origin = useViewerStore((s) => s.origin);
  const navigate = useViewerStore((s) => s.navigate);
  const libraries = useLibrariesStore((s) => s.libraries);
  const activeLibraryId = useLibrariesStore((s) => s.activeId);

  const entry = currentEntry(tab);
  const address = entry && origin ? displayAddress(entry.url, origin) : "";

  // The library suggestions and searches apply to: the one the tab is in,
  // or the active one when the tab is not on an article.
  const parts = entry && origin ? contentParts(entry.url, origin) : null;
  const book =
    parts?.bookName ?? libraries.find((l) => l.id === activeLibraryId)?.book_name ?? null;

  // `null` while not editing: the bar then shows the page's own address.
  const [text, setText] = useState<string | null>(null);
  const [suggestions, setSuggestions] = useState<Suggestion[]>([]);
  const [selected, setSelected] = useState(-1);
  const input = useRef<HTMLInputElement>(null);

  // Ask kiwix-serve for matching titles a moment after typing stops.
  useEffect(() => {
    const term = text?.trim();
    if (!term || !origin || !book) {
      setSuggestions([]);
      return;
    }
    let stale = false;
    const timer = window.setTimeout(async () => {
      try {
        const query = new URLSearchParams({ content: book, term, count: "8" });
        const response = await fetch(`${origin}/suggest?${query.toString()}`);
        const found = (await response.json()) as Suggestion[];
        if (!stale) {
          setSuggestions(found.filter((s) => s.kind === "pattern" || s.path));
          setSelected(-1);
        }
      } catch {
        // No suggestions is not worth an error; Enter still works.
        if (!stale) setSuggestions([]);
      }
    }, SUGGEST_DELAY_MS);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
  }, [text, origin, book]);

  const stopEditing = () => {
    setText(null);
    setSuggestions([]);
    setSelected(-1);
    input.current?.blur();
  };

  const open = (url: string) => {
    navigate(url, tab?.id);
    stopEditing();
  };

  const choose = (suggestion: Suggestion) => {
    if (!origin || !book) return;
    if (suggestion.kind === "path" && suggestion.path) {
      open(contentUrl(origin, book, encodePath(suggestion.path)));
    } else {
      open(searchUrl(origin, book, suggestion.value.trim()));
    }
  };

  const submit = () => {
    const typed = text?.trim();
    if (!typed || !origin) return stopEditing();
    if (selected >= 0 && suggestions[selected]) return choose(suggestions[selected]);
    const bookNames = libraries.flatMap((l) => (l.book_name ? [l.book_name] : []));
    const url = addressToUrl(typed, origin, bookNames);
    if (url) open(url);
    else if (book) open(searchUrl(origin, book, typed));
  };

  const editing = text !== null;

  return (
    <div className="relative min-w-0 flex-1">
      <input
        ref={input}
        type="text"
        value={editing ? text : address}
        placeholder={book ? "Search or enter an article name" : "Add a library to start reading"}
        aria-label="Address"
        spellCheck={false}
        disabled={!origin}
        onFocus={(e) => {
          setText(address);
          e.currentTarget.select();
        }}
        onBlur={() => {
          setText(null);
          setSuggestions([]);
        }}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            submit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            stopEditing();
          } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            if (suggestions.length === 0) return;
            e.preventDefault();
            const step = e.key === "ArrowDown" ? 1 : -1;
            // -1 is "nothing picked": what was typed.
            setSelected((current) => {
              const next = current + step;
              if (next < -1) return suggestions.length - 1;
              return next >= suggestions.length ? -1 : next;
            });
          }
        }}
        className="selectable h-7 w-full rounded-xl border border-zinc-700 bg-zinc-800 px-3 font-mono text-[11px] text-zinc-300 outline-none placeholder:font-sans placeholder:text-zinc-600 focus:border-ember-600 focus:ring-1 focus:ring-ember-600/30"
      />

      {editing && suggestions.length > 0 && (
        <ul
          role="listbox"
          aria-label="Suggestions"
          className="glass absolute left-0 right-0 top-full z-30 mt-1 overflow-hidden rounded-lg py-1 shadow-xl"
        >
          {suggestions.map((suggestion, i) => (
            <li
              key={`${suggestion.kind}:${suggestion.path ?? suggestion.value}`}
              role="option"
              aria-selected={i === selected}
              // Keep focus in the input so the click is not lost to its blur.
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => choose(suggestion)}
              onMouseEnter={() => setSelected(i)}
              className={clsx(
                "flex cursor-pointer items-center gap-2 px-3 py-1.5 text-xs",
                i === selected ? "bg-ember-600/20 text-ember-200" : "text-zinc-300",
              )}
            >
              {suggestion.kind === "path" ? (
                <FileText size={12} className="flex-shrink-0 text-zinc-500" />
              ) : (
                <Search size={12} className="flex-shrink-0 text-zinc-500" />
              )}
              <span className="truncate">
                {suggestion.kind === "path"
                  ? suggestion.value
                  : `Search for “${suggestion.value.trim()}”`}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
