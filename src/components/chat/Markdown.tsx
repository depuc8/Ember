import { memo, useMemo } from "react";
import ReactMarkdown, { type Components, type Options } from "react-markdown";
import remarkGfm from "remark-gfm";
import { citedNumber, remarkCitations } from "../../lib/citations";
import type { MessageSource } from "../../lib/ipc";
import { useViewerStore } from "../../store/viewer";

interface MarkdownProps {
  text: string;
  /** The answer's sources; `[n]` markers that match one become citations. */
  sources?: MessageSource[];
  onCite?: (source: MessageSource) => void;
}

const NO_SOURCES: MessageSource[] = [];

type PluggableList = NonNullable<Options["remarkPlugins"]>;

/**
 * An answer rendered as Markdown. Raw HTML in the text is shown as text,
 * never interpreted, so what the model writes cannot inject markup.
 */
export const Markdown = memo(function Markdown({ text, sources = NO_SOURCES, onCite }: MarkdownProps) {
  const plugins = useMemo<PluggableList>(
    () => [remarkGfm, [remarkCitations, { numbers: new Set(sources.map((s) => s.number)) }]],
    [sources],
  );

  const components = useMemo<Components>(
    () => ({
      a: ({ href, children }) => {
        const number = citedNumber(href);
        const source = number === null ? undefined : sources.find((s) => s.number === number);
        if (source) {
          return (
            <button
              type="button"
              className="citation"
              title={`${source.title} (${source.library_title})`}
              aria-label={`Source ${source.number}: ${source.title}`}
              onClick={() => onCite?.(source)}
            >
              {source.number}
            </button>
          );
        }
        // Any other link leads to the internet. It is never loaded inside
        // Ember; the usual confirmation offers to open it in the browser.
        return (
          <a
            href={href}
            onClick={(event) => {
              event.preventDefault();
              if (href && /^(https?:|mailto:)/i.test(href)) {
                useViewerStore.getState().askExternal(href);
              }
            }}
          >
            {children}
          </a>
        );
      },
      // Wide tables scroll inside the bubble instead of stretching it.
      table: ({ children }) => (
        <div className="overflow-x-auto">
          <table>{children}</table>
        </div>
      ),
    }),
    [sources, onCite],
  );

  return (
    <ReactMarkdown remarkPlugins={plugins} components={components}>
      {text}
    </ReactMarkdown>
  );
});
