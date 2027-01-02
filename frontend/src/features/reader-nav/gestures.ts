export type Turn = "next" | "prev";

export type Stroke = {
  startX: number;
  width: number;
  dx: number;
  dy: number;
  ms: number;
  touches: number;
  selected: boolean;
};

/** The phone's own "back" begins here. */
const EDGE = 24;

export function swipeTurn({ startX, width, dx, dy, ms, touches, selected }: Stroke): Turn | null {
  const far = Math.abs(dx) >= 80 && Math.abs(dx) > 2 * Math.abs(dy);
  const inside = startX >= EDGE && startX <= width - EDGE;
  if (!far || !inside || ms >= 600 || touches !== 1 || selected) return null;
  return dx < 0 ? "next" : "prev";
}

export function tapAction({ x, width, edgeTap }: { x: number; width: number; edgeTap: boolean }): "bars" | Turn | null {
  const side = x < width / 3 ? "prev" : x > (width * 2) / 3 ? "next" : null;
  if (!side) return "bars";
  return edgeTap ? side : null;
}

export function keyTurn(event: KeyboardEvent): Turn | null {
  const turn = event.key === "ArrowRight" ? "next" : event.key === "ArrowLeft" ? "prev" : null;
  if (!turn || event.defaultPrevented || event.repeat) return null;
  if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return null;
  const { target } = event;
  if (target instanceof Element && target.closest("input,textarea,select,[contenteditable]")) return null;
  return document.querySelector("dialog[open]") ? null : turn;
}
