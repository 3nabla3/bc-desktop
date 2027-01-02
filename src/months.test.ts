import { expect, test } from "bun:test";
import { dayName, monthName, shiftMonth, monthRange } from "./months";

test("shifts months across years", () => {
  expect(shiftMonth("2026-05", 1)).toBe("2026-06");
  expect(shiftMonth("2026-01", -1)).toBe("2025-12");
  expect(shiftMonth("2026-12", 1)).toBe("2027-01");
  expect(shiftMonth("2026-03", -27)).toBe("2023-12");
  expect(shiftMonth("2026-03", 0)).toBe("2026-03");
});

test("names months", () => {
  expect(monthName("2026-01")).toBe("January 2026");
  expect(monthName("2026-12")).toBe("December 2026");
  expect(dayName("2026-12-01")).toBe("December 1, 2026");
});

test("month ranges name the year once", () => {
  expect(monthRange(["2026-01", "2026-02", "2026-03"])).toBe(
    "January to March 2026",
  );
  expect(monthRange(["2025-12", "2026-01"])).toBe(
    "December 2025 to January 2026",
  );
  expect(monthRange(["2026-03"])).toBe("March 2026");
});
