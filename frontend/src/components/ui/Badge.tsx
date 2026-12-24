export function Badge({ count, label }: { count: number; label: string }) {
  return (
    <span className="inline-flex min-w-6 justify-center rounded-full bg-action px-2 text-sm font-semibold text-on-action">
      <span aria-hidden="true">{count > 99 ? "99+" : count}</span>
      <span className="sr-only">{`${count} ${label}`}</span>
    </span>
  );
}
