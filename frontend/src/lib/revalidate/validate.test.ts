import { describe, expect, it } from "vitest";
import { tags } from "../cache-tags";
import { constantTimeEqual, validateTags } from "./validate";

const UUID = "0190b5a0-0000-7000-8000-00000000000c";
const invalid = (list: unknown[]) => validateTags(list).bad;

describe("validateTags", () => {
  it("accepts every tag the builders make", () => {
    const list = [
      tags.story(UUID),
      tags.chapter(UUID),
      tags.storyChapters(UUID),
      tags.genre(0),
      tags.genre(7),
      tags.genre(32767),
      tags.tag(UUID),
      tags.home,
      ...["hot", "weekly", "monthly", "all_time", "top_rated", "new"].map(tags.rankings),
      tags.latest,
      tags.announcement,
    ];
    expect(validateTags(list)).toEqual({ ok: true, bad: [] });
  });

  it("rejects every other spelling", () => {
    const list = [
      "",
      "story",
      "story:{uuid}",
      "story:7",
      `story:${UUID.toUpperCase()}`,
      `story:${UUID.replaceAll("-", "")}`,
      `story:${UUID}0`,
      `story:${UUID}\n`,
      ` story:${UUID}`,
      `story:${UUID},home`,
      "genre:07",
      "genre:-1",
      "genre:123456",
      "rankings:",
      "rankings:Hot",
      `rankings:${"a".repeat(33)}`,
      "home:",
      "_N_T_/layout",
    ];
    expect(invalid(list)).toEqual(list);
  });

  it("names values that are not text", () => {
    expect(invalid([null, 1, true, ["home"], {}])).toEqual(["null", "1", "true", "home", "[object Object]"]);
    expect(invalid(JSON.parse('[{"toString":1,"valueOf":1}]'))).toEqual(["object"]);
  });

  it("needs a list", () => {
    for (const value of [undefined, null, "home", { length: 1, 0: "home" }]) {
      expect(validateTags(value)).toEqual({ ok: false, bad: [] });
    }
  });

  it("lists the bad tags of a list that is too long", () => {
    expect(validateTags([...Array(50).fill("home"), "x"])).toEqual({ ok: false, bad: ["x"] });
  });
});

describe("constantTimeEqual", () => {
  it("compares texts of any length and alphabet", () => {
    expect(constantTimeEqual("Bearer khóa", "Bearer khóa")).toBe(true);
    expect(constantTimeEqual("Bearer khóa", "Bearer khoá")).toBe(false);
    expect(constantTimeEqual("a".repeat(100_000), "a")).toBe(false);
  });
});
