import { expect, test } from "bun:test";
import type { ApiError, Release } from "../api";
import { change, IDLE, type Switching, type SwitchingEvent, underWay, UNSTARTED_MS } from "./switching";

const release = (id: string) => ({ id, name: id }) as Release;
const [old, next] = [release("old"), release("next")];
const refused: ApiError = { code: "media_error_4", message: "The browser cannot play this file." };
const sample = (now: number, time: number, waiting = false, still = false): SwitchingEvent => ({ type: "sample", now, time, waiting, still, from: old });
const after = (...events: SwitchingEvent[]): Switching => events.reduce(change, IDLE);

const choose: SwitchingEvent = { type: "choose", to: next };
const swapped: SwitchingEvent = { type: "swapped", at: 600 };

test("a source that plays on for two seconds stays, with a way back to the one before", () => {
  expect(after(choose, swapped, sample(0, 600), sample(1000, 601)).kind).toBe("starting");
  expect(after(choose, swapped, sample(0, 600), sample(2000, 602))).toEqual({ kind: "switched", to: next, from: old });
  expect(after(choose, swapped, sample(0, 602), { type: "seen" })).toEqual(IDLE);
});

test("a source the person had paused stays once it shows a frame", () => {
  expect(after(choose, swapped, sample(0, 600, false, false)).kind).toBe("starting");
  expect(after(choose, swapped, sample(0, 600, false, true)).kind).toBe("switched");
});

test("a source that cannot play, or sends nothing for half a minute, gives way to the one before", () => {
  const broken = after(choose, swapped, { type: "stuck", error: refused });
  expect(broken).toEqual({ kind: "returning", to: next, error: refused });
  expect(change(broken, { type: "returned" })).toEqual({ kind: "failed", to: next, error: refused });
  const silent = after(choose, swapped, sample(0, 600, true));
  expect(change(silent, sample(UNSTARTED_MS - 1, 600, true)).kind).toBe("starting");
  expect(change(silent, sample(UNSTARTED_MS, 600, true)).kind).toBe("returning");
  expect(change(change(silent, sample(1000, 600.5)), sample(UNSTARTED_MS, 600.5, true)).kind).toBe("starting");
});

test("the source before plays on when the new one is not found or the person gives up", () => {
  expect(after(choose, { type: "failed", error: refused })).toEqual({ kind: "failed", to: next, error: refused });
  expect(after(choose, { type: "cancel" })).toEqual(IDLE);
  expect(after(choose, swapped, { type: "cancel" }, { type: "returned" })).toEqual(IDLE);
});

test("the source before stopping does not end the search for the new one, nor does its own time", () => {
  const finding = after(choose);
  expect(change(finding, { type: "stuck", error: refused })).toBe(finding);
  expect(change(finding, sample(0, 900, true))).toBe(finding);
  expect([finding, after(choose, swapped), IDLE].map(underWay)).toEqual([true, true, false]);
});
