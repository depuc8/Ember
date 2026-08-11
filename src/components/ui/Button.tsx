import type { ButtonHTMLAttributes } from "react";
import clsx from "clsx";

type Variant = "primary" | "secondary" | "soft";
type Size = "sm" | "md";

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

const VARIANTS: Record<Variant, string> = {
  primary: "bg-ember-600 text-white hover:bg-ember-500",
  secondary: "bg-zinc-800 text-zinc-300 hover:bg-zinc-700",
  soft: "border border-ember-600/40 bg-ember-600/20 text-ember-300 hover:border-ember-600 hover:bg-ember-600 hover:text-white",
};

const SIZES: Record<Size, string> = {
  sm: "gap-1 rounded-md px-2 py-1 text-[11px]",
  md: "gap-1.5 rounded-lg px-3 py-1.5 text-xs",
};

export function Button({
  variant = "secondary",
  size = "md",
  className,
  type = "button",
  ...props
}: ButtonProps) {
  return (
    <button
      type={type}
      className={clsx(
        "inline-flex flex-shrink-0 items-center justify-center font-medium transition-colors",
        "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-ember-600/60",
        "disabled:pointer-events-none disabled:opacity-50",
        VARIANTS[variant],
        SIZES[size],
        className,
      )}
      {...props}
    />
  );
}
