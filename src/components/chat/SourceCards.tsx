import { BookOpen } from "lucide-react";
import clsx from "clsx";
import type { MessageSource } from "../../lib/ipc";
import { useLibrariesStore } from "../../store/libraries";
import { useViewerStore } from "../../store/viewer";

/** Whether a source's library is still there and served, so it can be opened. */
export function useCanOpen() {
  const libraries = useLibrariesStore((s) => s.libraries);
  return (source: MessageSource) =>
    libraries.some((library) => library.id === source.library_id && library.book_name);
}

/** Open a source's article in the viewer. */
export function openSource(source: MessageSource) {
  useViewerStore.getState().openPage({ libraryId: source.library_id, path: source.path });
}

/** The sources an answer was given, under the answer. */
export function SourceCards({ sources }: { sources: MessageSource[] }) {
  const canOpen = useCanOpen();

  return (
    <div className="mt-3 border-t border-zinc-800 pt-2">
      <p className="mb-1.5 text-[10px] uppercase tracking-widest text-zinc-600">Sources</p>
      <ul className="flex flex-col gap-1.5">
        {sources.map((source) => {
          const available = canOpen(source);
          const firstParagraph = source.excerpt.split("\n\n")[0] ?? "";
          return (
            <li key={source.number}>
              <button
                type="button"
                disabled={!available}
                onClick={() => openSource(source)}
                title={available ? `Open “${source.title}”` : "This library is no longer in your list"}
                className={clsx(
                  "group flex w-full items-start gap-2 rounded-lg border border-zinc-800 bg-zinc-950/60 px-2.5 py-2 text-left transition-colors",
                  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60",
                  available ? "hover:border-ember-700/60 hover:bg-zinc-900" : "cursor-default opacity-60",
                )}
              >
                <span className="mt-px flex h-4 min-w-4 flex-shrink-0 items-center justify-center rounded bg-ember-900/70 px-1 font-mono text-[10px] text-ember-300">
                  {source.number}
                </span>
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-1.5">
                    <span className="truncate text-xs font-medium text-zinc-200 group-hover:text-ember-200">
                      {source.title}
                    </span>
                    {available && (
                      <BookOpen size={10} className="flex-shrink-0 text-zinc-600 group-hover:text-ember-400" />
                    )}
                  </span>
                  <span className="block truncate text-[10px] text-zinc-600">
                    {source.library_title}
                    {!available && " · no longer in your library"}
                  </span>
                  <span className="mt-0.5 line-clamp-2 text-[11px] leading-snug text-zinc-500">
                    {firstParagraph}
                  </span>
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
