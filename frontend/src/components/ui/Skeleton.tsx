/** Loading placeholder; the shimmer stops under reduced motion. */
export function Skeleton({ lines = 1, className }: { lines?: number; className?: string }) {
  return (
    <div className={`ui-skeleton${className ? ` ${className}` : ""}`} aria-hidden="true">
      {Array.from({ length: lines }, (_, index) => (
        <div key={index} className="ui-skeleton-line" />
      ))}
    </div>
  );
}
