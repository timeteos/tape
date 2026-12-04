import { describe, expect, test } from "bun:test";

import { askLeaveGuard, registerLeaveGuard } from "./guards";

describe("leave guards", () => {
  test("without a guard everything acts at once", () => {
    let left = 0;
    askLeaveGuard(1, () => left++);
    askLeaveGuard(undefined, () => left++);
    expect(left).toBe(2);
  });

  test("a guard that does not leave blocks", () => {
    registerLeaveGuard(10, () => {});
    let left = 0;
    askLeaveGuard(10, () => left++);
    expect(left).toBe(0);
  });

  test("a guard that leaves lets the action through, once", () => {
    registerLeaveGuard(11, (leave) => leave());
    let left = 0;
    askLeaveGuard(11, () => left++);
    expect(left).toBe(1);
  });

  test("a guard answering later lets the action through then", () => {
    let answer = () => {};
    registerLeaveGuard(12, (leave) => {
      answer = leave;
    });
    let left = 0;
    askLeaveGuard(12, () => left++);
    expect(left).toBe(0);
    answer();
    expect(left).toBe(1);
  });

  test("only the entry asked has its guard asked", () => {
    let asked = "";
    registerLeaveGuard(13, () => { asked += "under"; });
    registerLeaveGuard(14, () => { asked += "top"; });
    askLeaveGuard(14, () => {});
    expect(asked).toBe("top");
  });

  test("an unregistered guard asks no more", () => {
    const unregister = registerLeaveGuard(15, () => {});
    unregister();
    let left = 0;
    askLeaveGuard(15, () => left++);
    expect(left).toBe(1);
  });

  test("an old registration does not remove the guard that replaced it", () => {
    const unregister = registerLeaveGuard(16, () => {});
    registerLeaveGuard(16, () => {});
    unregister();
    let left = 0;
    askLeaveGuard(16, () => left++);
    expect(left).toBe(0);
  });
});
