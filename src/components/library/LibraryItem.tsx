import { Trash2 } from "lucide-react";
import clsx from "clsx";
import { formatBytes, formatCount, languageList } from "../../lib/format";
import type { Library } from "../../lib/ipc";
import { IconButton } from "../ui/IconButton";

interface LibraryItemProps {
  library: Library;
  active: boolean;
  onSelect: () => void;
  onRemove: () => void;
}

/** One archive in the sidebar. Clicking it makes it the active library. */
export function LibraryItem({ library, active, onSelect, onRemove }: LibraryItemProps) {
  const { title, error } = library;
  // Until kiwix-serve has reported on the archive there is no title to
  // show, only the file's name.
  const waiting = title === null && error === null;

  return (
    <li className="group relative">
      <button
        type="button"
        onClick={onSelect}
        aria-current={active}
        title={library.description || library.path}
        className={clsx(
          "w-full rounded-lg border px-3 py-2.5 pr-8 text-left transition-colors",
          "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60",
          active
            ? "border-ember-700 bg-ember-900 text-ember-200"
            : "border-transparent text-zinc-300 hover:bg-zinc-800/60",
        )}
      >
        <span className="flex items-center gap-2">
          {title ? (
            <span className="truncate text-[13px] font-medium">{title}</span>
          ) : (
            <span className="truncate font-mono text-xs">{library.file_name}</span>
          )}
          {active && (
            <span className="flex-shrink-0 rounded bg-ember-700 px-1.5 py-px text-[10px] text-ember-100">
              active
            </span>
          )}
        </span>

        <span
          className={clsx(
            "mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[11px]",
            active ? "text-ember-300/70" : "text-zinc-600",
          )}
        >
          {library.size_bytes !== null && <span>{formatBytes(library.size_bytes)}</span>}
          {library.has_fulltext_index !== null && (
            <span className={library.has_fulltext_index ? "text-green-600" : "text-yellow-600"}>
              {library.has_fulltext_index ? "full-text" : "titles only"}
            </span>
          )}
          {library.languages.length > 0 && <span>{languageList(library.languages)}</span>}
          {library.article_count !== null && (
            <span>{formatCount(library.article_count)} articles</span>
          )}
          {waiting && <span>reading details…</span>}
        </span>

        {error && (
          <span className="selectable mt-1 block text-[11px] leading-snug text-yellow-500/90">
            {error}
          </span>
        )}
      </button>

      <IconButton
        label="Remove from library"
        onClick={onRemove}
        className={clsx(
          "absolute right-1.5 top-2 opacity-0 focus-visible:opacity-100 group-hover:opacity-100",
          active && "text-ember-300/70 hover:bg-ember-800 hover:text-ember-100",
        )}
      >
        <Trash2 size={13} />
      </IconButton>
    </li>
  );
}
