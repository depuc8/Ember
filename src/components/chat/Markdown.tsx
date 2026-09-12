import { memo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { useViewerStore } from "../../store/viewer";

const components: Components = {
  // A link in an answer can only lead to the internet. It is never loaded
  // inside Ember; the usual confirmation offers to open it in the browser.
  a: ({ href, children }) => (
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
  ),
  // Wide tables scroll inside the bubble instead of stretching it.
  table: ({ children }) => (
    <div className="overflow-x-auto">
      <table>{children}</table>
    </div>
  ),
};

/**
 * An answer rendered as Markdown. Raw HTML in the text is shown as text,
 * never interpreted, so what the model writes cannot inject markup.
 */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
      {text}
    </ReactMarkdown>
  );
});
