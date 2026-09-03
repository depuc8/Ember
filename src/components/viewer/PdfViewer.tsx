import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { getDocument, GlobalWorkerOptions, type PDFDocumentProxy } from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { LoaderCircle, Maximize2, ZoomIn, ZoomOut } from "lucide-react";
import { errorMessage } from "../../lib/ipc";
import { IconButton } from "../ui/IconButton";

GlobalWorkerOptions.workerSrc = workerUrl;

// Fonts, character maps and image decoders that PDFs may rely on. They are
// copied into the app at build time (see vite.config.ts), not fetched from
// the internet.
const ASSETS = {
  cMapUrl: "/pdfjs/cmaps/",
  cMapPacked: true,
  standardFontDataUrl: "/pdfjs/standard_fonts/",
  wasmUrl: "/pdfjs/wasm/",
  iccUrl: "/pdfjs/iccs/",
};

const ZOOM_STEPS = [0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];
/** Space around the pages, in CSS pixels. */
const GUTTER = 16;
/** How far outside the visible area pages are drawn ahead of time. */
const RENDER_MARGIN = "800px 0px";

interface PageSize {
  width: number;
  height: number;
}

interface PdfViewerProps {
  url: string;
  /**
   * Called if the address turns out not to hold a PDF at all. Archives
   * contain pages whose name ends in `.pdf` but which are HTML.
   */
  onNotPdf: () => void;
}

/** Shows a PDF from the library, page under page, drawn as they scroll into view. */
export default function PdfViewer({ url, onNotPdf }: PdfViewerProps) {
  const [doc, setDoc] = useState<PDFDocumentProxy | null>(null);
  const [firstPage, setFirstPage] = useState<PageSize | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  /** 1 fits the page width to the viewer. */
  const [zoom, setZoom] = useState(1);
  const [width, setWidth] = useState(0);
  const [current, setCurrent] = useState(1);
  const scroller = useRef<HTMLDivElement>(null);
  // The callback is a new function on every render; only its latest
  // version is needed, and it must not restart the load below.
  const notPdf = useRef(onNotPdf);
  notPdf.current = onNotPdf;

  // Open the document. Leaving, or a new address, releases it.
  useEffect(() => {
    let cancelled = false;
    const task = getDocument({ url, ...ASSETS });
    task.onProgress = ({ loaded, total }: { loaded: number; total: number }) => {
      if (!cancelled && total > 0) setProgress(Math.min(loaded / total, 1));
    };
    task.promise
      .then(async (opened) => {
        const page = await opened.getPage(1);
        const { width, height } = page.getViewport({ scale: 1 });
        if (cancelled) return;
        setFirstPage({ width, height });
        setDoc(opened);
      })
      .catch(async (e: unknown) => {
        if (cancelled) return;
        // Before blaming the file, ask the server what it actually is.
        try {
          const head = await fetch(url, { method: "HEAD" });
          const type = head.headers.get("content-type") ?? "";
          if (!cancelled && head.ok && !type.toLowerCase().includes("pdf")) {
            notPdf.current();
            return;
          }
        } catch {
          // The original error is the one worth showing.
        }
        if (!cancelled) setError(errorMessage(e));
      });
    return () => {
      cancelled = true;
      void task.destroy();
    };
  }, [url]);

  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    setWidth(element.clientWidth);
    const observer = new ResizeObserver(() => setWidth(element.clientWidth));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  // Where the reader is, as a page and how far down it (0 to 1). Pages change
  // size when the zoom or the panel width does; this keeps the same spot in view.
  const anchor = useRef({ page: 1, offset: 0 });
  const pageElement = (page: number) =>
    scroller.current?.querySelector<HTMLElement>(`[data-page="${page}"]`) ?? null;

  const scaleForLayout = firstPage && width > 0 ? ((width - GUTTER * 2) / firstPage.width) * zoom : 0;
  useLayoutEffect(() => {
    const element = scroller.current;
    const target = pageElement(anchor.current.page);
    if (!element || !target) return;
    element.scrollTop = target.offsetTop + anchor.current.offset * target.offsetHeight;
    // Only when the page size changes; scrolling itself must not trigger this.
  }, [scaleForLayout]);

  if (error) {
    return (
      <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 bg-zinc-950 px-6 text-center">
        <p className="text-sm text-zinc-300">This PDF could not be opened</p>
        <p className="selectable max-w-md text-xs text-red-300">{error}</p>
      </div>
    );
  }

  // CSS pixels per PDF unit: the first page's width fitted to the viewer, times the zoom.
  const scale = scaleForLayout;
  const zoomIndex = ZOOM_STEPS.indexOf(zoom);

  const goToPage = (page: number) => {
    anchor.current = { page, offset: 0 };
    pageElement(page)?.scrollIntoView({ block: "start" });
  };

  return (
    <div className="absolute inset-0 flex flex-col bg-zinc-950">
      <div className="flex h-8 flex-shrink-0 items-center justify-center gap-1 border-b border-zinc-800 bg-zinc-900/80 text-[11px] text-zinc-400">
        {doc ? (
          <>
            <label className="flex items-center gap-1.5">
              Page
              <input
                type="number"
                min={1}
                max={doc.numPages}
                value={current}
                aria-label="Page number"
                onChange={(e) => {
                  const page = Math.min(Math.max(Number(e.target.value) || 1, 1), doc.numPages);
                  setCurrent(page);
                  goToPage(page);
                }}
                className="selectable h-5 w-12 rounded border border-zinc-700 bg-zinc-800 px-1 text-center font-mono text-[11px] text-zinc-200 outline-none focus:border-ember-600"
              />
              <span className="font-mono">of {doc.numPages}</span>
            </label>
            <span className="mx-2 h-4 w-px bg-zinc-800" />
            <IconButton
              label="Zoom out"
              disabled={zoomIndex <= 0}
              onClick={() => setZoom(ZOOM_STEPS[zoomIndex - 1])}
            >
              <ZoomOut size={13} />
            </IconButton>
            <span className="w-10 text-center font-mono">{Math.round(zoom * 100)}%</span>
            <IconButton
              label="Zoom in"
              disabled={zoomIndex >= ZOOM_STEPS.length - 1}
              onClick={() => setZoom(ZOOM_STEPS[zoomIndex + 1])}
            >
              <ZoomIn size={13} />
            </IconButton>
            <IconButton label="Fit to width" disabled={zoom === 1} onClick={() => setZoom(1)}>
              <Maximize2 size={12} />
            </IconButton>
          </>
        ) : (
          <span className="flex items-center gap-2">
            <LoaderCircle size={12} className="animate-spin" />
            Opening the PDF…
            {progress !== null && <span className="font-mono">{Math.round(progress * 100)}%</span>}
          </span>
        )}
      </div>

      <div
        ref={scroller}
        className="min-h-0 flex-1 overflow-auto"
        onScroll={(e) => {
          const { scrollTop, clientHeight } = e.currentTarget;
          // The page shown in the toolbar is the last one that starts above
          // the middle of the view; the anchor is the one at the very top.
          let middlePage = 1;
          let topPage: HTMLElement | null = null;
          for (const el of e.currentTarget.querySelectorAll<HTMLElement>("[data-page]")) {
            if (el.offsetTop > scrollTop + clientHeight / 2) break;
            middlePage = Number(el.dataset.page);
            if (el.offsetTop <= scrollTop) topPage = el;
          }
          setCurrent(middlePage);
          anchor.current = topPage
            ? {
                page: Number(topPage.dataset.page),
                offset: (scrollTop - topPage.offsetTop) / topPage.offsetHeight,
              }
            : { page: 1, offset: 0 };
        }}
      >
        {doc && firstPage && scale > 0 && (
          <div className="flex min-w-max flex-col items-center gap-3" style={{ padding: GUTTER }}>
            {Array.from({ length: doc.numPages }, (_, i) => (
              <PdfPage
                key={i + 1}
                doc={doc}
                number={i + 1}
                scale={scale}
                assumed={firstPage}
                scroller={scroller}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

interface PdfPageProps {
  doc: PDFDocumentProxy;
  number: number;
  scale: number;
  /** Size to reserve until the page's own size is known. */
  assumed: PageSize;
  scroller: React.RefObject<HTMLDivElement | null>;
}

/** One page. It is drawn only while it is near the visible area. */
function PdfPage({ doc, number, scale, assumed, scroller }: PdfPageProps) {
  const holder = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [near, setNear] = useState(false);
  const [size, setSize] = useState(assumed);

  useEffect(() => {
    const element = holder.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => setNear(entry.isIntersecting), {
      root: scroller.current,
      rootMargin: RENDER_MARGIN,
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [scroller]);

  useEffect(() => {
    const target = canvas.current;
    if (!near || !target) return;
    let cancelled = false;
    let rendering: { cancel: () => void; promise: Promise<unknown> } | null = null;

    void doc.getPage(number).then((page) => {
      if (cancelled) return;
      const base = page.getViewport({ scale: 1 });
      setSize({ width: base.width, height: base.height });

      // Draw at the screen's pixel density so text stays sharp.
      const viewport = page.getViewport({ scale: scale * (window.devicePixelRatio || 1) });
      target.width = Math.floor(viewport.width);
      target.height = Math.floor(viewport.height);
      const context = target.getContext("2d");
      if (!context) return;
      rendering = page.render({ canvas: target, canvasContext: context, viewport });
      rendering.promise.catch(() => {
        // Cancelled because the page scrolled away or the zoom changed.
      });
    });

    return () => {
      cancelled = true;
      rendering?.cancel();
      // Give the pixels back while the page is out of sight.
      target.width = 0;
      target.height = 0;
    };
  }, [doc, number, scale, near]);

  return (
    <div
      ref={holder}
      data-page={number}
      className="flex-shrink-0 bg-white shadow-lg"
      style={{ width: size.width * scale, height: size.height * scale }}
    >
      <canvas ref={canvas} className="block h-full w-full" />
    </div>
  );
}
