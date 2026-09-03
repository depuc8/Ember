import { FileText, LoaderCircle, Plus, X } from "lucide-react";
import clsx from "clsx";
import { currentEntry, entryTitle, useViewerStore, type Tab } from "../../store/viewer";
import { IconButton } from "../ui/IconButton";

/** The row of open tabs above the toolbar. */
export function TabStrip() {
  const tabs = useViewerStore((s) => s.tabs);
  const activeId = useViewerStore((s) => s.activeId);
  const newTab = useViewerStore((s) => s.newTab);

  return (
    <div className="flex h-8 flex-shrink-0 items-stretch border-b border-zinc-800 bg-zinc-900/80">
      <div role="tablist" className="flex min-w-0 items-stretch overflow-x-auto">
        {tabs.map((tab) => (
          <TabButton key={tab.id} tab={tab} active={tab.id === activeId} />
        ))}
      </div>
      <div className="flex items-center px-1">
        <IconButton label="New tab" onClick={newTab}>
          <Plus size={13} />
        </IconButton>
      </div>
    </div>
  );
}

function TabButton({ tab, active }: { tab: Tab; active: boolean }) {
  const selectTab = useViewerStore((s) => s.selectTab);
  const closeTab = useViewerStore((s) => s.closeTab);
  const entry = currentEntry(tab);
  if (!entry) return null;
  const title = entryTitle(entry);

  return (
    <div
      className={clsx(
        "group flex min-w-[7rem] max-w-[13rem] flex-shrink-0 items-center border-r border-zinc-800",
        active ? "bg-zinc-950 text-zinc-200" : "text-zinc-500 hover:bg-zinc-800/50 hover:text-zinc-300",
      )}
      onAuxClick={(e) => {
        // Middle click closes, as in a browser.
        if (e.button === 1) closeTab(tab.id);
      }}
    >
      <button
        type="button"
        role="tab"
        aria-selected={active}
        title={title}
        onClick={() => selectTab(tab.id)}
        className="flex min-w-0 flex-1 items-center gap-1.5 py-1 pl-2.5 text-left text-[11px] focus-visible:outline-none"
      >
        {tab.settling ? (
          <LoaderCircle size={11} className="flex-shrink-0 animate-spin text-ember-500" />
        ) : (
          entry.kind === "pdf" && <FileText size={11} className="flex-shrink-0 text-ember-500" />
        )}
        <span className="truncate">{title}</span>
      </button>
      <button
        type="button"
        onClick={() => closeTab(tab.id)}
        title="Close tab"
        aria-label={`Close tab ${title}`}
        className={clsx(
          "mx-1 flex-shrink-0 rounded p-0.5 transition-colors hover:bg-zinc-700 hover:text-zinc-200",
          !active && "opacity-0 focus-visible:opacity-100 group-hover:opacity-100",
        )}
      >
        <X size={11} />
      </button>
    </div>
  );
}
