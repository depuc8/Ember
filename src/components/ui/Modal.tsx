import { useEffect, useRef, type ReactNode } from "react";
import { X } from "lucide-react";
import clsx from "clsx";

interface ModalProps {
  title: string;
  onClose: () => void;
  /** Tailwind classes for the panel's size, e.g. `w-[26rem]`. */
  className?: string;
  children: ReactNode;
}

/** A glass dialog over a dimmed app. Escape or a click on the backdrop closes it. */
export function Modal({ title, onClose, className, children }: ModalProps) {
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    panel.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      previous?.focus?.();
    };
  }, [onClose]);

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        className={clsx(
          "glass flex max-h-full flex-col overflow-hidden rounded-xl shadow-2xl outline-none",
          className,
        )}
      >
        <div className="flex h-10 flex-shrink-0 items-center justify-between border-b border-zinc-700/60 px-4">
          <h2 className="text-sm font-semibold text-zinc-200">{title}</h2>
          <button
            type="button"
            onClick={onClose}
            title="Close"
            aria-label="Close"
            className="rounded p-1 text-zinc-500 transition-colors hover:bg-zinc-700/60 hover:text-zinc-300"
          >
            <X size={14} />
          </button>
        </div>
        {children}
      </div>
    </div>
  );
}
