import type { ReactNode } from "react";

export function EmptyState({ title, text, action }: { title: string; text?: string; action?: ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-3 p-8 text-center">
      <p className="text-lg font-semibold">{title}</p>
      {text && <p className="text-text-2">{text}</p>}
      {action}
    </div>
  );
}
