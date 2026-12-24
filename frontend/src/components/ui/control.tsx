import type { ReactNode } from "react";

export type ControlProps = { label: string; name: string; hint?: string; error?: string };

export const controlClass =
  "min-h-11 w-full rounded-md border bg-surface px-3 text-text placeholder:text-text-2 disabled:opacity-60";

/** What links a control to its error or hint. */
export function described(id: string, { hint, error }: Pick<ControlProps, "hint" | "error">) {
  return {
    id,
    "aria-invalid": error ? true : undefined,
    "aria-describedby": error || hint ? `${id}-note` : undefined,
  };
}

export function Labelled({ id, label, hint, error, children }: Omit<ControlProps, "name"> & { id: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <label htmlFor={id} className="text-sm font-semibold">
        {label}
      </label>
      {children}
      {(error || hint) && (
        <p id={`${id}-note`} className={`text-sm ${error ? "text-danger" : "text-text-2"}`}>
          {error || hint}
        </p>
      )}
    </div>
  );
}
