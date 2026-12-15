import { motion } from "motion/react";

type SwitchProps = {
  checked: boolean;
  onChange: (checked: boolean) => void;
  /** id of the element that labels this switch. */
  labelledBy: string;
  /** id of the element that describes this switch (hint text). */
  describedBy?: string;
  disabled?: boolean;
};

/** Accessible on/off switch with a spring-animated thumb. */
export function Switch({
  checked,
  onChange,
  labelledBy,
  describedBy,
  disabled = false,
}: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-labelledby={labelledBy}
      aria-describedby={describedBy}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full p-0.5 transition-colors duration-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#6D5DF5]/50 focus-visible:ring-offset-1 disabled:cursor-not-allowed disabled:opacity-50 ${
        checked ? "justify-end bg-[#6D5DF5]" : "justify-start bg-black/[0.12] dark:bg-white/[0.16]"
      }`}
    >
      <motion.span
        layout
        transition={{ type: "spring", stiffness: 700, damping: 38 }}
        className="block size-4 rounded-full bg-white shadow-[0_1px_2px_rgba(0,0,0,0.25)]"
      />
    </button>
  );
}
