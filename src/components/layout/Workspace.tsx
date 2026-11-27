import { useLayoutEffect, useRef, useState } from "react";
import { ChatPanel } from "../chat/ChatPanel";
import { ErrorBoundary } from "../ErrorBoundary";
import { LibrarySidebar } from "../library/LibrarySidebar";
import { Viewer } from "../viewer/Viewer";
import { fitPanels, PANEL_LIMITS, useLayoutStore } from "../../store/layout";
import { ResizeHandle } from "./ResizeHandle";

/** The three resizable panels between the header and the status bar. */
export function Workspace() {
  const containerRef = useRef<HTMLDivElement>(null);
  const [containerWidth, setContainerWidth] = useState(() => window.innerWidth);

  const sidebarWidth = useLayoutStore((s) => s.sidebarWidth);
  const chatWidth = useLayoutStore((s) => s.chatWidth);
  const resize = useLayoutStore((s) => s.resize);
  const resetWidth = useLayoutStore((s) => s.resetWidth);

  useLayoutEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    setContainerWidth(el.clientWidth);
    const observer = new ResizeObserver(([entry]) => setContainerWidth(entry.contentRect.width));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const fitted = fitPanels(containerWidth, sidebarWidth, chatWidth);

  return (
    <div ref={containerRef} className="flex min-h-0 flex-1 overflow-hidden">
      <aside
        aria-label="Library"
        className="flex flex-shrink-0 flex-col overflow-hidden bg-zinc-900/30"
        style={{ width: fitted.sidebar }}
      >
        <ErrorBoundary name="The library">
          <LibrarySidebar />
        </ErrorBoundary>
      </aside>

      <ResizeHandle
        label="Resize library sidebar"
        value={fitted.sidebar}
        min={PANEL_LIMITS.sidebar.min}
        max={fitted.sidebarMax}
        direction={1}
        onResize={(w) => resize("sidebar", w, containerWidth)}
        onReset={() => resetWidth("sidebar")}
      />

      <main className="min-w-0 flex-1 overflow-hidden">
        <ErrorBoundary name="The reader">
          <Viewer />
        </ErrorBoundary>
      </main>

      <ResizeHandle
        label="Resize chat panel"
        value={fitted.chat}
        min={PANEL_LIMITS.chat.min}
        max={fitted.chatMax}
        direction={-1}
        onResize={(w) => resize("chat", w, containerWidth)}
        onReset={() => resetWidth("chat")}
      />

      <aside
        aria-label="Chat"
        className="flex flex-shrink-0 flex-col overflow-hidden"
        style={{ width: fitted.chat }}
      >
        <ErrorBoundary name="The chat panel">
          <ChatPanel />
        </ErrorBoundary>
      </aside>
    </div>
  );
}
