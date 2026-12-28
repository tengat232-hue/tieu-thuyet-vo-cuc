import { expect, it } from "vitest";
import { errorMessages } from "./vi";

it("a full disk has a text that the reader can act on", () => {
  expect(errorMessages["media.storage_full"]).toBe("Kho lưu tệp đang đầy nên chưa thể tải lên. Vui lòng thử lại sau.");
});
