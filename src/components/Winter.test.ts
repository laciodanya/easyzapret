import { afterEach, expect, it, vi } from "vitest";
import { readSnowFlag } from "./Winter";

afterEach(() => vi.unstubAllGlobals());

it.each([
  [{ snow: true }, true],
  [{ snow: false }, false],
  [{ snow: "true" }, false],
  [{}, false],
  [null, false],
] as const)("checks the remote snow setting %j", async (json, expected) => {
  vi.stubGlobal("fetch", async () => Response.json(json));
  expect(await readSnowFlag(new AbortController().signal)).toBe(expected);
});

it("ignores an unsuccessful HTTP response", async () => {
  vi.stubGlobal("fetch", async () => Response.json({ snow: true }, { status: 503 }));
  expect(await readSnowFlag(new AbortController().signal)).toBe(false);
});
