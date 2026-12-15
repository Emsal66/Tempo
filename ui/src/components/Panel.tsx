import type { ReactNode } from "react";

type PanelProps = {
  title?: string;
  children: ReactNode;
  className?: string;
};

/** Soft translucent surface that sits on the Mica backdrop. */
export function Panel({ title, children, className = "" }: PanelProps) {
  return (
    <section
      className={`rounded-xl border border-black/[0.06] bg-white/50 p-5 backdrop-blur-xl dark:border-white/[0.06] dark:bg-white/[0.04] ${className}`}
    >
      {title ? (
        <h2 className="mb-4 text-[15px] font-semibold tracking-tight text-neutral-900 dark:text-neutral-100">
          {title}
        </h2>
      ) : null}
      {children}
    </section>
  );
}
