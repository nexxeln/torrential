import { errorOf, type PlayInfo, streamUrl } from "../api";
import type { Plan } from "./plan";

/** Bytes that a source sends from the playhead before it takes over, several seconds of most films. */
const ENOUGH = 4 << 20;
/** A playhead that moved on this many seconds while they came is asked for again. */
const NEAR_S = 10;
const ROUNDS = 3;
/** A source that cannot send them within this is not ready to play from there. */
const WITHIN_MS = 60_000;

/**
 * Has the engine fetch the video from the playhead on, so that a source which takes over from
 * another does not start with a wait. `at` says where the playhead is, in seconds.
 */
export async function prime(play: PlayInfo, how: Plan, audio: number | null, duration: number | null, at: () => number, signal: AbortSignal): Promise<void> {
  const within = AbortSignal.any([signal, AbortSignal.timeout(WITHIN_MS)]);
  for (let round = 0; round < ROUNDS; round++) {
    const from = at();
    try {
      await read(play, how, audio, duration, from, within);
    } catch (error) {
      if (signal.aborted || !within.aborted) throw error;
      throw new TooSlow();
    }
    if (Math.abs(at() - from) < NEAR_S) return;
  }
}

/** The source plays, but sent too little of the part at the playhead in time. */
export class TooSlow extends Error {}

async function read(play: PlayInfo, how: Plan, audio: number | null, duration: number | null, from: number, signal: AbortSignal): Promise<void> {
  const { id, video } = play;
  const request = new AbortController();
  const both = AbortSignal.any([signal, request.signal]);
  let response: Response;
  if (how.kind === "remux") {
    response = await fetch(streamUrl(id, video.index, { t: from, video: how.video, audio: audio ?? undefined }), { signal: both });
  } else {
    const start = duration ? Math.min(Math.floor((from / duration) * video.size), Math.max(0, video.size - ENOUGH)) : 0;
    const end = Math.min(start + ENOUGH, video.size) - 1;
    response = await fetch(video.url, { headers: { range: `bytes=${start}-${end}` }, signal: both });
  }
  if (!response.ok || !response.body) throw await errorOf(response);
  const reader = response.body.getReader();
  let got = 0;
  try {
    while (got < ENOUGH) {
      const { done, value } = await reader.read();
      if (done) break;
      got += value.length;
    }
  } finally {
    // The rest of a film converted from here is the player's to ask for.
    request.abort();
    reader.cancel().catch(() => {});
  }
}
