import { useEffect, useRef } from "react";
import clsx from "clsx";
import type { Tab } from "../../store/viewer";
import { registerFrame, tellFrame } from "./frames";

interface ArticleFrameProps {
  tab: Tab;
  origin: string;
  dark: boolean;
  /** False while another tab, or a PDF in this tab, is in front. */
  visible: boolean;
}

/**
 * The iframe of one tab. It stays mounted while the tab exists, hidden when
 * not in front, so switching tabs keeps each page and its scroll position.
 */
export function ArticleFrame({ tab, origin, dark, visible }: ArticleFrameProps) {
  const frame = useRef<HTMLIFrameElement>(null);
  // The `src` attribute is only used for the very first page. Setting it
  // again from a render would reload the page; later loads are commands.
  const firstUrl = useRef(tab.load?.url);
  const loadedSeq = useRef(tab.load?.seq ?? 0);
  const reloads = useRef(tab.reloads);

  useEffect(() => {
    registerFrame(tab.id, frame.current);
    return () => registerFrame(tab.id, null);
  }, [tab.id]);

  // Load commands from the store: back, forward, address bar, bookmarks.
  useEffect(() => {
    const load = tab.load;
    if (!load || load.seq === loadedSeq.current) return;
    loadedSeq.current = load.seq;
    const element = frame.current;
    if (!element) return;
    try {
      // `replace` keeps these moves out of the webview's own history; the
      // tab keeps its own back/forward list.
      element.contentWindow!.location.replace(load.url);
    } catch {
      element.src = load.url;
    }
  }, [tab.load]);

  useEffect(() => {
    if (tab.reloads === reloads.current) return;
    reloads.current = tab.reloads;
    tellFrame(tab.id, { type: "reload" }, origin);
  }, [tab.reloads, tab.id, origin]);

  return (
    <iframe
      ref={frame}
      title={`Article tab ${tab.id}`}
      src={firstUrl.current}
      // Scripts run with the archive server's origin, never the app's, and
      // a page cannot navigate the Ember window itself or open pop-ups.
      sandbox="allow-scripts allow-same-origin allow-forms"
      className={clsx(
        "absolute inset-0 h-full w-full border-0",
        // The iframe's colour scheme is what the page sees as the preferred
        // one. Light shows pages as designed; dark lets pages that have a
        // dark design use it (the rest are inverted by the bridge script).
        dark ? "bg-zinc-950 [color-scheme:dark]" : "bg-white [color-scheme:light]",
        !visible && "hidden",
      )}
    />
  );
}
