import { useCallback, useEffect, useRef, useState } from "react";
import clsx from "clsx";

interface ResizeHandleProps {
  /** Accessible name, e.g. "Resize library sidebar". */
  label: string;
  /** Current width of the panel this handle controls. */
  value: number;
  min: number;
  max: number;
  /** 1 if dragging right widens the panel, -1 if dragging right narrows it. */
  direction: 1 | -1;
  onResize: (width: number) => void;
  onReset: () => void;
}

const KEYBOARD_STEP = 16;

export function ResizeHandle({
  label,
  value,
  min,
  max,
  direction,
  onResize,
  onReset,
}: ResizeHandleProps) {
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{ pointerId: number; startX: number; startWidth: number } | null>(null);

  const clamp = useCallback(
    (width: number) => Math.min(Math.max(width, min), Math.max(min, max)),
    [min, max],
  );

  const endDrag = useCallback(() => {
    drag.current = null;
    setDragging(false);
  }, []);

  // The body class keeps the resize cursor everywhere and stops iframes from
  // swallowing the pointer while a drag is in progress.
  useEffect(() => {
    if (!dragging) return;
    document.body.classList.add("is-resizing");
    window.addEventListener("blur", endDrag);
    return () => {
      document.body.classList.remove("is-resizing");
      window.removeEventListener("blur", endDrag);
    };
  }, [dragging, endDrag]);

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={Math.round(value)}
      aria-valuemin={min}
      aria-valuemax={Math.max(min, max)}
      tabIndex={0}
      title="Drag to resize, double-click to reset"
      className={clsx("resize-handle", dragging && "active")}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          // The pointer was already released. The drag still ends cleanly
          // through pointerup or the window losing focus.
        }
        drag.current = { pointerId: e.pointerId, startX: e.clientX, startWidth: value };
        setDragging(true);
      }}
      onPointerMove={(e) => {
        const d = drag.current;
        if (!d || d.pointerId !== e.pointerId) return;
        onResize(clamp(d.startWidth + direction * (e.clientX - d.startX)));
      }}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onLostPointerCapture={endDrag}
      onDoubleClick={onReset}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault();
          const sign = e.key === "ArrowRight" ? 1 : -1;
          onResize(clamp(value + direction * sign * KEYBOARD_STEP));
        } else if (e.key === "Enter") {
          e.preventDefault();
          onReset();
        }
      }}
    />
  );
}
