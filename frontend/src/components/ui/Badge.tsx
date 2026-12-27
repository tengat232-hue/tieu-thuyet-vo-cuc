/** "99+" to see, "120 bình luận mới" to hear. */
export function Badge({ count, label }: { count: number; label: string }) {
  return (
    <span className="ui-badge">
      <span aria-hidden="true">{count > 99 ? "99+" : count}</span>
      <span className="ui-sr-only">
        {count} {label}
      </span>
    </span>
  );
}
