// BlockDocument types mirroring kernel M0-07 / ADR-008. When M0-32
// lands, these are replaced by the generated OpenAPI types.
export type Mark = { mark: "bold" | "italic"; start: number; end: number };
export type Block =
  | { id: string; type: "paragraph" | "heading" | "quote"; text: string; marks: Mark[] }
  | { id: string; type: "scene_break"; text?: string; marks?: Mark[] }
  | { id: string; type: string; text?: string; marks?: Mark[] };
export type BlockDocument = { version: 1; blocks: Block[] };
export type Segment = { text: string; bold: boolean; italic: boolean };
