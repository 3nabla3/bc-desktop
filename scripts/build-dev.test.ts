import { expect, test } from "bun:test";
import { devVersion } from "./build-dev";

test("counts the commits towards the next patch", () => {
  expect(devVersion("v0.4.2-15-gf21537f\n")).toBe("0.4.3-dev.15");
  expect(devVersion("v1.10.9-0-gabc1234")).toBe("1.10.10-dev.0");
});

test("rejects anything else", () => {
  expect(() => devVersion("f21537f")).toThrow();
});
