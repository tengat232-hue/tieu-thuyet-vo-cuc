import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/** Contrast computed from the tokens, all pairs in all themes (FE-01 criterion 6). */
function themes(): Record<string, Record<string, string>> {
  const css = fs.readFileSync(path.join(process.cwd(), "src/styles/tokens.css"), "utf8");
  const out: Record<string, Record<string, string>> = {};
  for (const block of css.matchAll(/:root(?:\[data-theme="(\w+)"\])?\s*\{([^}]+)\}/g)) {
    const vars: Record<string, string> = {};
    for (const decl of block[2].matchAll(/--c-([\w-]+):\s*(#[0-9a-f]{6})/gi)) {
      vars[decl[1]] = decl[2];
    }
    out[block[1] ?? "paper"] = vars;
  }
  return out;
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((index) => parseInt(hex.slice(index, index + 2), 16) / 255);
  const [r, g, b] = channels.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

describe("tokens", () => {
  it("every theme defines every variable, opaque hex", () => {
    const names = [
      "page", "surface", "subtle", "inverse", "text", "text-2", "link", "accent", "action",
      "action-strong", "on-action", "on-inverse", "line", "line-input", "danger", "success",
    ];
    const all = themes();
    expect(Object.keys(all).sort()).toEqual(["night", "paper", "sepia"]);
    for (const vars of Object.values(all)) {
      expect(Object.keys(vars).sort()).toEqual([...names].sort());
    }
  });

  it("text at least 4.5:1, control borders and focus at least 3:1, all themes", () => {
    for (const [theme, vars] of Object.entries(themes())) {
      for (const bg of ["page", "surface", "subtle"]) {
        for (const fg of ["text", "text-2", "link", "accent", "danger", "success"]) {
          expect(contrast(vars[fg], vars[bg]), `${theme} ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
        }
        for (const fg of ["line-input", "action"]) {
          expect(contrast(vars[fg], vars[bg]), `${theme} ${fg} on ${bg}`).toBeGreaterThanOrEqual(3);
        }
      }
      expect(contrast(vars["on-action"], vars.action), `${theme} on-action`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(vars["on-action"], vars["action-strong"]), `${theme} on-action strong`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(vars["on-inverse"], vars.inverse), `${theme} on-inverse`).toBeGreaterThanOrEqual(4.5);
    }
  });
});
