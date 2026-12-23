import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";

let dir;
beforeEach(() => {
  dir = mkdtempSync(path.join(tmpdir(), "check-contracts-"));
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

function check({ codes, vi }) {
  const inputs = {
    "cache-tags-file": ["tags.json", '["home"]'],
    "error-codes-file": ["codes.json", JSON.stringify(codes)],
    "tags-file": ["tags.ts", 'export const TAG_PATTERNS: readonly string[] = ["home"];'],
    "vi-file": ["vi.ts", vi],
  };
  const args = Object.entries(inputs).flatMap(([flag, [name, content]]) => {
    writeFileSync(path.join(dir, name), content);
    return [`--${flag}`, path.join(dir, name)];
  });
  const script = path.resolve("scripts/check-contracts.mjs");
  const { status, stdout, stderr } = spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });
  return { status, output: stdout + stderr };
}

it("rejects an error code that only the frontend knows", () => {
  const { status, output } = check({
    codes: ["a.known"],
    vi: 'export const errorMessages = { "a.known": "Lỗi.", "a.typo": "Lỗi." };',
  });
  expect(status).toBe(1);
  expect(output).toContain("a.typo");
  expect(output).not.toContain("a.known");
});

it("accepts a frontend code that is declared as outside the registry", () => {
  const { status, output } = check({
    codes: ["a.known"],
    vi: 'export const errorMessages = { "a.known": "Lỗi.", "b.own": "Lỗi." };\nexport const codesOutsideRegistry: string[] = ["b.own"];',
  });
  expect(output).toContain("contracts ok");
  expect(status).toBe(0);
});

it("rejects a blank text", () => {
  const { status, output } = check({ codes: ["a.known"], vi: 'export const errorMessages = { "a.known": " " };' });
  expect(status).toBe(1);
  expect(output).toContain("a.known");
});
