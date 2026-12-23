import { describe, expect, test } from "bun:test";

import { formatShareCode, isShareCodeComplete, isShareCodeFromApple, shareCodeFromQr } from "./shareCode";

describe("share codes", () => {
  test("are grouped by four as they are typed", () => {
    expect(formatShareCode("abcd")).toBe("ABCD");
    expect(formatShareCode("ABCDe")).toBe("ABCD-E");
    expect(formatShareCode(" abcd efgh-jkmn99")).toBe("ABCD-EFGH-JKMN");
    expect(formatShareCode("")).toBe("");
  });

  test("a hyphen can be deleted", () => {
    expect(formatShareCode("ABCD-")).toBe("ABCD");
  });

  test("are complete at 12 characters", () => {
    expect(isShareCodeComplete("ABCD-EFGH-JKMN")).toBe(true);
    expect(isShareCodeComplete("ABCD-EFGH-JKM")).toBe(false);
  });

  test("tell whether an iPhone or iPad made them", () => {
    for (const second of "89ABCDEF") expect(isShareCodeFromApple(`Z${second}00-0000-0000`)).toBe(true);
    for (const second of "0167GHQRYZ") expect(isShareCodeFromApple(`Z${second}00-0000-0000`)).toBe(false);
  });

  test("come from Tape's QR codes only", () => {
    expect(shareCodeFromQr("ABCDEFGHJKMN")).toBe("ABCDEFGHJKMN");
    expect(shareCodeFromQr("abcd-efgh-jkmn\n")).toBe("ABCDEFGHJKMN");
    expect(shareCodeFromQr("https://example.com")).toBeNull();
    expect(shareCodeFromQr("ABCDEFGHJKMNP")).toBeNull();
  });
});
