import { useState } from "react";
import { Globe, Library as LibraryIcon, LoaderCircle, Plus, X } from "lucide-react";
import type { Library } from "../../lib/ipc";
import { useCatalogStore } from "../../store/catalog";
import { useDownloadsStore } from "../../store/downloads";
import { useLibrariesStore } from "../../store/libraries";
import { useViewerStore } from "../../store/viewer";
import { PanelHeader } from "../layout/PanelHeader";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { CatalogDialog } from "./CatalogDialog";
import { DownloadRow } from "./DownloadRow";
import { LibraryItem } from "./LibraryItem";
import { RemoveLibraryDialog } from "./RemoveLibraryDialog";

export function LibrarySidebar() {
  const libraries = useLibrariesStore((s) => s.libraries);
  const activeId = useLibrariesStore((s) => s.activeId);
  const loaded = useLibrariesStore((s) => s.loaded);
  const error = useLibrariesStore((s) => s.error);
  const rejected = useLibrariesStore((s) => s.rejected);
  const adding = useLibrariesStore((s) => s.adding);
  const add = useLibrariesStore((s) => s.add);
  const setActive = useLibrariesStore((s) => s.setActive);
  const dismissRejected = useLibrariesStore((s) => s.dismissRejected);
  const clearError = useLibrariesStore((s) => s.clearError);

  const downloads = useDownloadsStore((s) => s.downloads);
  const downloadError = useDownloadsStore((s) => s.error);
  const clearDownloadError = useDownloadsStore((s) => s.clearError);

  const catalogOpen = useCatalogStore((s) => s.open);
  const showCatalog = useCatalogStore((s) => s.show);

  const openLibrary = useViewerStore((s) => s.openLibrary);

  const [removing, setRemoving] = useState<Library | null>(null);

  // While the catalog is open it shows download errors itself.
  const shownError = error ?? (catalogOpen ? null : downloadError);

  return (
    <>
      <PanelHeader title="Library">
        <IconButton label="Add ZIM files from disk" onClick={() => void add()} disabled={adding}>
          {adding ? <LoaderCircle size={14} className="animate-spin" /> : <Plus size={14} />}
        </IconButton>
        <IconButton label="Browse the Kiwix catalog" onClick={showCatalog}>
          <Globe size={14} />
        </IconButton>
      </PanelHeader>

      {shownError && (
        <Notice
          tone="error"
          onDismiss={() => {
            clearError();
            clearDownloadError();
          }}
        >
          {shownError}
        </Notice>
      )}
      {rejected.length > 0 && (
        <Notice tone="warning" onDismiss={dismissRejected}>
          {rejected.map((failure) => (
            <span key={failure.path} className="block">
              {failure.message}
            </span>
          ))}
        </Notice>
      )}

      {libraries.length > 0 ? (
        <ul className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto p-2">
          {libraries.map((library) => (
            <LibraryItem
              key={library.id}
              library={library}
              active={library.id === activeId}
              onSelect={() => {
                // Choosing a library also shows it in the viewer.
                void setActive(library.id);
                openLibrary(library);
              }}
              onRemove={() => setRemoving(library)}
            />
          ))}
        </ul>
      ) : (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 px-6 text-center">
          <LibraryIcon size={22} className="text-zinc-700" />
          {loaded ? (
            <>
              <p className="text-xs text-zinc-400">No libraries yet</p>
              <p className="text-[11px] leading-relaxed text-zinc-600">
                Add a ZIM file you already have, or download one from the Kiwix catalog.
              </p>
              <div className="mt-2 flex flex-wrap justify-center gap-2">
                <Button size="sm" onClick={() => void add()} disabled={adding}>
                  <Plus size={11} /> Add file
                </Button>
                <Button size="sm" variant="soft" onClick={showCatalog}>
                  <Globe size={11} /> Catalog
                </Button>
              </div>
            </>
          ) : (
            <p className="text-xs text-zinc-600">Loading…</p>
          )}
        </div>
      )}

      {downloads.length > 0 && (
        <section
          aria-label="Downloads"
          className="max-h-[45%] flex-shrink-0 overflow-y-auto border-t border-zinc-800 p-2"
        >
          <h3 className="px-1 pb-1.5 text-[10px] font-semibold uppercase tracking-wider text-zinc-600">
            Downloads
          </h3>
          <ul className="flex flex-col gap-1.5">
            {downloads.map((download) => (
              <DownloadRow key={download.id} download={download} />
            ))}
          </ul>
        </section>
      )}

      {removing && <RemoveLibraryDialog library={removing} onClose={() => setRemoving(null)} />}
      {catalogOpen && <CatalogDialog />}
    </>
  );
}

function Notice({
  tone,
  onDismiss,
  children,
}: {
  tone: "error" | "warning";
  onDismiss: () => void;
  children: React.ReactNode;
}) {
  return (
    <div
      className={
        tone === "error"
          ? "flex flex-shrink-0 items-start gap-2 border-b border-red-800 bg-red-950 px-3 py-2 text-[11px] leading-snug text-red-300"
          : "flex flex-shrink-0 items-start gap-2 border-b border-yellow-900/60 bg-yellow-950/40 px-3 py-2 text-[11px] leading-snug text-yellow-200/90"
      }
    >
      <div className="selectable min-w-0 flex-1 break-words">{children}</div>
      <button
        type="button"
        onClick={onDismiss}
        title="Dismiss"
        aria-label="Dismiss"
        className="flex-shrink-0 rounded p-0.5 opacity-70 transition-opacity hover:opacity-100"
      >
        <X size={12} />
      </button>
    </div>
  );
}
