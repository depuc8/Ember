import { lazy, Suspense, useEffect } from "react";
import { BookOpen, LoaderCircle, Plus, X } from "lucide-react";
import { useLibrariesStore } from "../../store/libraries";
import { currentEntry, useViewerStore } from "../../store/viewer";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { ArticleFrame } from "./ArticleFrame";
import { tabOfWindow, tellAllFrames } from "./frames";
import { PagesPanel } from "./PagesPanel";
import { TabStrip } from "./TabStrip";
import { Toolbar } from "./Toolbar";

// pdf.js is large and only needed once a PDF is opened.
const PdfViewer = lazy(() => import("./PdfViewer"));

/** What the bridge script inside a page sends to the app. */
type BridgeMessage =
  | {
      source: "ember-bridge";
      type: "location";
      url: string;
      title: string;
      transient: boolean;
      pdf: boolean;
    }
  | { source: "ember-bridge"; type: "external"; url: string }
  | { source: "ember-bridge"; type: "pdf"; url: string; title: string }
  | { source: "ember-bridge"; type: "open-tab"; url: string; background: boolean };

/** The article viewer: tabs, toolbar and the pages themselves. */
export function Viewer() {
  const origin = useViewerStore((s) => s.origin);
  const dark = useViewerStore((s) => s.dark);
  const tabs = useViewerStore((s) => s.tabs);
  const activeId = useViewerStore((s) => s.activeId);
  const error = useViewerStore((s) => s.error);
  const externalUrl = useViewerStore((s) => s.externalUrl);
  const init = useViewerStore((s) => s.init);
  const ensureInitialTabs = useViewerStore((s) => s.ensureInitialTabs);
  const clearError = useViewerStore((s) => s.clearError);

  const libraries = useLibrariesStore((s) => s.libraries);
  const librariesLoaded = useLibrariesStore((s) => s.loaded);

  useEffect(() => {
    void init();
  }, [init]);

  // The starting tabs can only be decided once the viewer's address and the
  // libraries (with the names kiwix-serve gave them) are both known.
  useEffect(() => {
    void ensureInitialTabs();
  }, [ensureInitialTabs, origin, libraries, librariesLoaded]);

  // Messages from the bridge script in each tab's page.
  useEffect(() => {
    if (!origin) return;
    const onMessage = (event: MessageEvent) => {
      // Only pages served by the viewer proxy, and only into a known tab.
      if (event.origin !== origin) return;
      const message = event.data as BridgeMessage | null;
      if (!message || message.source !== "ember-bridge") return;
      const tabId = tabOfWindow(event.source);
      if (!tabId) return;

      const viewer = useViewerStore.getState();
      switch (message.type) {
        case "location":
          viewer.reported(tabId, {
            url: message.url,
            title: message.title,
            transient: message.transient,
            pdf: message.pdf,
          });
          break;
        case "external":
          viewer.askExternal(message.url);
          break;
        case "pdf":
          viewer.navigate(message.url, tabId, message.title);
          break;
        case "open-tab":
          viewer.openTab(message.url, { background: message.background });
          break;
      }
    };
    window.addEventListener("message", onMessage);
    // Pages that loaded before this listener existed are asked to say
    // where they are again.
    tellAllFrames({ type: "report" }, origin);
    return () => window.removeEventListener("message", onMessage);
  }, [origin]);

  // Switch pages that are already open; new ones get the setting from the proxy.
  useEffect(() => {
    if (origin) tellAllFrames({ type: "theme", dark }, origin);
  }, [dark, origin]);

  const hasReadableLibrary = libraries.some((library) => library.book_name);

  return (
    <div className="flex h-full flex-col">
      <TabStrip />
      <Toolbar />
      {error && (
        <p className="flex flex-shrink-0 items-start gap-2 border-b border-red-800 bg-red-950 px-3 py-1.5 text-[11px] text-red-300">
          <span className="selectable min-w-0 flex-1">{error}</span>
          <button type="button" onClick={clearError} title="Dismiss" aria-label="Dismiss">
            <X size={12} />
          </button>
        </p>
      )}

      <div className="relative min-h-0 flex-1 overflow-hidden">
        {origin &&
          tabs.map((tab) => {
            const entry = currentEntry(tab);
            const front = tab.id === activeId;
            return (
              <div key={tab.id} className={front ? "absolute inset-0" : "hidden"}>
                <ArticleFrame
                  tab={tab}
                  origin={origin}
                  dark={dark}
                  visible={front && entry?.kind === "page"}
                />
                {entry?.kind === "pdf" && (
                  <Suspense fallback={<Loading label="Loading the PDF viewer…" />}>
                    {/* A new key on reload makes the viewer fetch the file again. */}
                    <PdfViewer
                      key={`${entry.url}#${tab.reloads}`}
                      url={entry.url}
                      onNotPdf={() => useViewerStore.getState().showAsPage(tab.id)}
                    />
                  </Suspense>
                )}
              </div>
            );
          })}

        {tabs.length === 0 && (
          <div className="flex h-full flex-col items-center justify-center gap-2 px-6 text-center">
            <BookOpen size={26} className="text-zinc-700" />
            <p className="text-sm text-zinc-400">No article open</p>
            {hasReadableLibrary ? (
              <Button
                size="sm"
                variant="soft"
                className="mt-1"
                onClick={() => useViewerStore.getState().newTab()}
              >
                <Plus size={11} /> New tab
              </Button>
            ) : (
              <p className="text-xs text-zinc-600">
                {libraries.length > 0
                  ? "Waiting for the library server to read your archives…"
                  : "Add a library to start reading."}
              </p>
            )}
          </div>
        )}

        <PagesPanel />
      </div>

      {externalUrl && <ExternalLinkDialog url={externalUrl} />}
    </div>
  );
}

function Loading({ label }: { label: string }) {
  return (
    <p className="absolute inset-0 flex items-center justify-center gap-2 text-xs text-zinc-500">
      <LoaderCircle size={13} className="animate-spin" /> {label}
    </p>
  );
}

/** Asks before a link to the live internet is handed to the system browser. */
function ExternalLinkDialog({ url }: { url: string }) {
  const dismiss = useViewerStore((s) => s.dismissExternal);
  const confirm = useViewerStore((s) => s.confirmExternal);

  return (
    <Modal title="Open in your browser?" onClose={dismiss} className="w-[28rem]">
      <div className="space-y-3 px-4 py-4">
        <p className="text-xs leading-relaxed text-zinc-300">
          This link leads to the internet, outside your offline library. Ember will not load it; it
          can be opened in your web browser instead.
        </p>
        <p className="selectable break-all rounded-lg border border-zinc-700/60 bg-zinc-900/60 px-3 py-2 font-mono text-[11px] text-zinc-300">
          {url}
        </p>
      </div>
      <div className="flex justify-end gap-2 border-t border-zinc-700/60 px-4 py-3">
        <Button onClick={dismiss}>Cancel</Button>
        <Button variant="primary" onClick={() => void confirm()}>
          Open in browser
        </Button>
      </div>
    </Modal>
  );
}
