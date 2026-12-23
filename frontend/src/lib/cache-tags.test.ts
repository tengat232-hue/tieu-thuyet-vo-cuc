import { expect, it } from "vitest";
import { TAG_PATTERNS, tags } from "./cache-tags";

it("every pattern has a builder that produces it", () => {
  expect([
    tags.story("{uuid}"),
    tags.chapter("{uuid}"),
    tags.storyChapters("{uuid}"),
    tags.genre(5).replace("5", "{id}"),
    tags.tag("{uuid}"),
    tags.home,
    tags.rankings("{kind}"),
    tags.latest,
    tags.announcement,
  ]).toEqual(TAG_PATTERNS);
});
