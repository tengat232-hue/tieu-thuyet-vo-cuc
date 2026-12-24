export function Skeleton({ lines = 1, className = "" }: { lines?: number; className?: string }) {
  return (
    <div aria-hidden="true" className={`flex animate-pulse flex-col gap-2 ${className}`}>
      {Array.from({ length: lines }, (_, line) => (
        <div key={line} className="h-4 rounded bg-subtle" />
      ))}
    </div>
  );
}
