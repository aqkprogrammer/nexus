import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { TriangleAlert } from "lucide-react";
import { Button, cx } from ".";

/** Draws only the rows on screen, so lists never have to hide items to stay fast. */
export function VirtualList<I>({ items, rowHeight, maxHeight, render, keyOf, label, className }: {
  items: I[]; rowHeight: number; maxHeight: number; render: (item: I, index: number) => ReactNode; keyOf: (item: I, index: number) => string | number;
  label: string; className?: string;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [top, setTop] = useState(0);
  const height = Math.min(maxHeight, items.length * rowHeight);
  const first = Math.max(0, Math.floor(top / rowHeight) - 6);
  const last = Math.min(items.length, Math.ceil((top + height) / rowHeight) + 6);
  useLayoutEffect(() => {
    const max = Math.max(0, items.length * rowHeight - height);
    if (box.current && box.current.scrollTop > max) box.current.scrollTop = max;
  }, [items.length, rowHeight, height]);
  return (
    <div ref={box} role="list" aria-label={label} onScroll={(e) => setTop(e.currentTarget.scrollTop)} style={{ height }} className={cx("overflow-y-auto", className)}>
      <div style={{ height: items.length * rowHeight, position: "relative" }}>
        {items.slice(first, last).map((item, i) => (
          <div key={keyOf(item, first + i)} role="listitem" aria-setsize={items.length} aria-posinset={first + i + 1}
            style={{ position: "absolute", top: (first + i) * rowHeight, height: rowHeight, left: 0, right: 0 }}>
            {render(item, first + i)}
          </div>
        ))}
      </div>
    </div>
  );
}

/** Makes a non-button row reachable and usable from the keyboard. */
export function rowProps(onActivate: () => void, label: string) {
  return {
    role: "button" as const,
    tabIndex: 0,
    "aria-label": label,
    onClick: onActivate,
    onKeyDown: (e: KeyboardEvent) => {
      if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
        e.preventDefault();
        onActivate();
      }
    },
  };
}

const FOCUSABLE = "button:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex='-1'])";

/** Keeps focus inside a dialog while it is open and returns it afterwards. */
export function useFocusTrap(open: boolean, onEscape?: () => void) {
  const ref = useRef<HTMLDivElement>(null);
  const escape = useRef(onEscape);
  escape.current = onEscape;
  useEffect(() => {
    if (!open) return;
    const before = document.activeElement as HTMLElement | null;
    const box = ref.current;
    if (box && !box.contains(document.activeElement)) {
      box.tabIndex = -1;
      box.focus({ preventScroll: true });
    }
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") escape.current?.();
      if (e.key !== "Tab" || !box) return;
      const nodes = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((n) => n.offsetParent !== null);
      if (nodes.length === 0) return;
      const [head, tail] = [nodes[0], nodes[nodes.length - 1]];
      const at = document.activeElement;
      if (e.shiftKey && (at === head || at === box)) { e.preventDefault(); tail.focus(); }
      else if (!e.shiftKey && (at === tail || !box.contains(at))) { e.preventDefault(); head.focus(); }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      before?.focus?.({ preventScroll: true });
    };
  }, [open]);
  return ref;
}

export function ConfirmDialog({ open, title, body, confirmLabel, onConfirm, onCancel }: {
  open: boolean; title: string; body: ReactNode; confirmLabel: string; onConfirm: () => void; onCancel: () => void;
}) {
  const trap = useFocusTrap(open, onCancel);
  if (!open) return null;
  return createPortal(
    <div className="fixed inset-0 z-[60] grid place-items-center bg-black/60" onClick={onCancel}>
      <div ref={trap} role="alertdialog" aria-modal="true" aria-label={title} onClick={(e) => e.stopPropagation()}
        className="glass glass-edge w-[440px] bg-[var(--panel-solid)] p-6 outline-none">
        <div className="flex gap-3">
          <TriangleAlert size={20} className="mt-0.5 shrink-0 text-warn" />
          <div>
            <h2 className="display text-lg text-ink">{title}</h2>
            <div className="mt-1 text-soft">{body}</div>
          </div>
        </div>
        <div className="mt-5 flex justify-end gap-2">
          <Button onClick={onCancel}>Cancel</Button>
          <Button variant="danger" onClick={onConfirm}>{confirmLabel}</Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
