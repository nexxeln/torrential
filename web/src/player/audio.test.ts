import { expect, test } from "bun:test";
import type { AudioTrack } from "../api";
import { spokenAudio } from "./audio";

const track = (stream: number, language: string | null, rest: Partial<AudioTrack> = {}) =>
  ({ stream, language, codec: "aac", channels: 2, title: null, default: false, ...rest }) as AudioTrack;

const dub = track(1, "hin", { default: true });
const original = track(2, "mal");

test("a file that starts with a dub is heard in the first language wanted that it has", () => {
  expect(spokenAudio([dub, original], ["ml"])).toBe(2);
  expect(spokenAudio([dub, original], ["ta", "hi", "ml"])).toBe(1);
  expect(spokenAudio([track(1, "fre", { default: true }), track(2, "fra")], ["fr"])).toBe(1);
});

test("a commentary in the language is not the film", () => {
  const commentary = track(1, "eng", { default: true, title: "Director's Commentary" });
  expect(spokenAudio([commentary, track(2, "eng")], ["en"])).toBe(2);
  expect(spokenAudio([commentary], ["en"])).toBeNull();
});

test("a file whose tracks do not say, or are in other languages, keeps its own choice", () => {
  expect(spokenAudio([dub, track(2, "und"), track(3, null)], ["ml"])).toBeNull();
  expect(spokenAudio([dub, original], [])).toBeNull();
});
