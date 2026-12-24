import { expect, test } from "bun:test";
import { reportBody } from "./bugReport";

const report = {
  title: "Couldn't receive the music",
  message: "Cannot start direct Wi-Fi.",
  app_version: "1.0.0 (6)",
  platform: "android",
  os_version: "Android 12",
};

test("a report without log consent omits the field", () => {
  expect(JSON.parse(reportBody(report))).toEqual(report);
  expect(JSON.parse(reportBody({ ...report, log: "" }))).toEqual(report);
});

test("a report includes the selected log and preserves the error", () => {
  const withLog = { ...report, log: "Wi-Fi Direct createGroup (auto) failed: 0" };
  expect(JSON.parse(reportBody(withLog))).toEqual(withLog);
});

test("escaped log lines are trimmed from the start to fit the server's UTF-8 limit", () => {
  const message = "音".repeat(18000);
  const log = '"🎵"\n'.repeat(4000) + "last failure\n";
  const body = reportBody({ ...report, message, log });
  expect(new TextEncoder().encode(body).length).toBeLessThanOrEqual(65536);
  expect(JSON.parse(body).message).toBe(message);
  expect(JSON.parse(body).log).toMatch(/^("🎵"\n)+last failure\n$/);
});

test("an oversized message is kept for editing", () => {
  expect(() => reportBody({ ...report, message: "\u0001".repeat(15000) })).toThrow("shorten");
});
