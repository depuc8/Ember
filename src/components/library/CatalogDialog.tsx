import { useEffect, useRef } from "react";
import { Check, Download, FolderOpen, LoaderCircle, Search } from "lucide-react";
import { formatBytes, formatCount, formatMonth, languageList } from "../../lib/format";
import type { CatalogBook, DownloadStatus } from "../../lib/ipc";
import { useCatalogStore } from "../../store/catalog";
import { useDownloadsStore } from "../../store/downloads";
import { useLibrariesStore } from "../../store/libraries";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

const SEARCH_DELAY_MS = 350;

const INPUT =
  "rounded-xl border border-zinc-700 bg-zinc-800 text-xs text-zinc-200 outline-none " +
  "placeholder:text-zinc-600 focus:border-ember-600 focus:ring-1 focus:ring-ember-600/30";

/** Browse and search the online Kiwix catalog, and download from it. */
export function CatalogDialog() {
  const close = useCatalogStore((s) => s.close);
  const text = useCatalogStore((s) => s.text);
  const language = useCatalogStore((s) => s.language);
  const category = useCatalogStore((s) => s.category);
  const books = useCatalogStore((s) => s.books);
  const total = useCatalogStore((s) => s.total);
  const loading = useCatalogStore((s) => s.loading);
  const error = useCatalogStore((s) => s.error);
  const filters = useCatalogStore((s) => s.filters);
  const setText = useCatalogStore((s) => s.setText);
  const setLanguage = useCatalogStore((s) => s.setLanguage);
  const setCategory = useCatalogStore((s) => s.setCategory);
  const search = useCatalogStore((s) => s.search);
  const loadMore = useCatalogStore((s) => s.loadMore);

  const downloadDir = useLibrariesStore((s) => s.downloadDir);
  const chooseDownloadDir = useLibrariesStore((s) => s.chooseDownloadDir);
  const downloadError = useDownloadsStore((s) => s.error);

  // Search a moment after typing stops. Not on mount: opening the dialog
  // loads the first page itself. A search that is already running does not
  // hold this one back; its answer is discarded when the newer one is sent.
  const mounted = useRef(false);
  useEffect(() => {
    if (!mounted.current) {
      mounted.current = true;
      return;
    }
    const timer = window.setTimeout(() => void search(), SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [text, search]);

  return (
    <Modal title="Kiwix catalog" onClose={close} className="h-[80vh] w-[46rem] max-w-full">
      <form
        className="flex flex-shrink-0 flex-wrap items-center gap-2 border-b border-zinc-700/60 px-4 py-3"
        onSubmit={(e) => {
          e.preventDefault();
          void search();
        }}
      >
        <label className="relative min-w-[12rem] flex-1">
          <Search
            size={13}
            className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-zinc-500"
          />
          <input
            type="search"
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Search archives"
            aria-label="Search the catalog"
            autoFocus
            className={`${INPUT} selectable w-full py-1.5 pl-8 pr-3`}
          />
        </label>
        {filters && (
          <>
            <select
              value={language ?? ""}
              onChange={(e) => setLanguage(e.target.value || null)}
              aria-label="Language"
              className={`${INPUT} max-w-[11rem] px-2 py-1.5`}
            >
              <option value="">All languages</option>
              {filters.languages.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.name}
                  {l.count !== null ? ` (${l.count})` : ""}
                </option>
              ))}
            </select>
            <select
              value={category ?? ""}
              onChange={(e) => setCategory(e.target.value || null)}
              aria-label="Category"
              className={`${INPUT} max-w-[11rem] px-2 py-1.5`}
            >
              <option value="">All categories</option>
              {filters.categories.map((c) => (
                <option key={c} value={c}>
                  {c}
                </option>
              ))}
            </select>
          </>
        )}
      </form>

      {(error || downloadError) && (
        <p className="selectable flex-shrink-0 border-b border-red-800 bg-red-950 px-4 py-2 text-xs text-red-300">
          {error ?? downloadError}
        </p>
      )}

      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-2">
        {books.length === 0 ? (
          <p className="flex h-full items-center justify-center gap-2 text-xs text-zinc-500">
            {loading ? (
              <>
                <LoaderCircle size={13} className="animate-spin" /> Searching the catalog…
              </>
            ) : error ? (
              "Nothing to show."
            ) : total === 0 ? (
              "No archives match."
            ) : null}
          </p>
        ) : (
          <ul className="flex flex-col gap-1">
            {books.map((book) => (
              <CatalogRow key={book.id} book={book} />
            ))}
          </ul>
        )}
        {total !== null && books.length > 0 && books.length < total && (
          <div className="flex justify-center py-3">
            <Button onClick={() => void loadMore()} disabled={loading}>
              {loading && <LoaderCircle size={12} className="animate-spin" />}
              Show more
            </Button>
          </div>
        )}
      </div>

      <div className="flex flex-shrink-0 items-center gap-3 border-t border-zinc-700/60 px-4 py-2.5">
        <div className="min-w-0 flex-1">
          <p className="text-[10px] uppercase tracking-wider text-zinc-600">Download folder</p>
          <p
            className="selectable truncate font-mono text-[11px] text-zinc-400"
            title={downloadDir}
          >
            {downloadDir}
          </p>
        </div>
        <Button size="sm" onClick={() => void chooseDownloadDir()}>
          <FolderOpen size={11} /> Change…
        </Button>
        {total !== null && (
          <span className="flex-shrink-0 text-[11px] text-zinc-600">
            {formatCount(books.length)} of {formatCount(total)}
          </span>
        )}
      </div>
    </Modal>
  );
}

const DOWNLOAD_WORDS: Record<DownloadStatus, string> = {
  connecting: "Starting…",
  downloading: "Downloading…",
  retrying: "Retrying…",
  verifying: "Checking…",
  paused: "Paused",
  failed: "Failed",
};

function CatalogRow({ book }: { book: CatalogBook }) {
  const inLibrary = useLibrariesStore((s) =>
    s.libraries.some((library) => library.id === book.id && library.file_exists),
  );
  const download = useDownloadsStore((s) => s.downloads.find((d) => d.id === book.id));
  const start = useDownloadsStore((s) => s.start);

  const details = [
    book.languages.length > 0 ? languageList(book.languages, 3) : null,
    book.size_bytes !== null ? formatBytes(book.size_bytes) : null,
    book.article_count !== null ? `${formatCount(book.article_count)} articles` : null,
    book.published_at ? formatMonth(book.published_at) : null,
  ].filter(Boolean);

  return (
    <li className="flex items-start gap-3 rounded-lg px-2 py-2 hover:bg-zinc-800/50">
      <div className="min-w-0 flex-1">
        <p className="flex items-center gap-2">
          <span className="truncate text-[13px] font-medium text-zinc-200">{book.title}</span>
          {book.flavour && (
            <span className="flex-shrink-0 rounded bg-zinc-800 px-1.5 py-px text-[10px] text-zinc-400">
              {book.flavour}
            </span>
          )}
        </p>
        {book.description && (
          <p className="selectable mt-0.5 line-clamp-2 text-xs leading-snug text-zinc-500">
            {book.description}
          </p>
        )}
        <p className="mt-1 flex flex-wrap items-center gap-x-2 text-[11px] text-zinc-600">
          {details.map((detail) => (
            <span key={detail}>{detail}</span>
          ))}
          {book.has_fulltext_index !== null && (
            <span className={book.has_fulltext_index ? "text-green-600" : "text-yellow-600"}>
              {book.has_fulltext_index ? "full-text" : "titles only"}
            </span>
          )}
        </p>
      </div>

      <div className="flex-shrink-0 pt-0.5">
        {inLibrary ? (
          <span className="flex items-center gap-1 px-2 py-1 text-[11px] text-green-500">
            <Check size={12} /> In library
          </span>
        ) : download ? (
          <span className="px-2 py-1 text-[11px] text-zinc-400">
            {DOWNLOAD_WORDS[download.status]}
          </span>
        ) : (
          <Button size="sm" variant="soft" onClick={() => void start(book.id)}>
            <Download size={11} /> Download
          </Button>
        )}
      </div>
    </li>
  );
}
