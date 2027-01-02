/** Works without a script; UI-02 replaces it. */
export function SearchField() {
  return (
    <form role="search" action="/tim-kiem" method="get">
      <input
        type="search"
        name="tu-khoa"
        aria-label="Tìm truyện"
        placeholder="Tìm truyện"
        className="min-h-11 w-full border border-line-input bg-surface px-3 text-text placeholder:text-text-2"
      />
    </form>
  );
}
