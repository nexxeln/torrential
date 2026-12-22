import {
  type ApiError,
  asApiError,
  ENGINE_UNREACHABLE,
  type Check,
  type EpisodeInfo,
  type PlayInfo,
  type PlayMessage,
  playTitle,
  type Release,
  type Skip,
  type TitleCard,
} from "../api";
import { viewer } from "./plan";
import { type Session, useVideoSession } from "./session";

/** A source the engine passed over, with its name when the engine had named it. */
export interface Passed {
  release: string;
  name: string | null;
  reason: Skip;
}

/** What the engine has said so far about one title play. */
export interface Attempt {
  /** The film or episode, which the engine chooses for a series. */
  video: string;
  title: TitleCard | null;
  episode: EpisodeInfo | null;
  /** How many sources the search found, once it has. */
  found: number | null;
  /** The source under test, and what is being checked about it. */
  trying: { rank: number; of: number; release: Release; check: Check | null } | null;
  /** Oldest first. */
  passed: Passed[];
  /** Every release the engine has named, by ID. */
  named: Record<string, Release>;
}

/** The source that plays. */
export interface Started {
  video: string;
  release: Release;
  play: PlayInfo;
  /** Seconds to start at, or null for the beginning. */
  resumeAt: number | null;
  /** The languages its audio should be in, best first, by ISO 639 code. Empty when they are not known. */
  hears: string[];
}

/** The steps between asking for a title and having something to play. Once it fails, `progress.passed` holds the sources tried. */
export type TitleSession = Session<Attempt, Started>;

export function beginning(video: string): Attempt {
  return { video, title: null, episode: null, found: null, trying: null, passed: [], named: {} };
}

function passed(attempt: Attempt, release: string, reason: Skip): Passed {
  return { release, name: attempt.named[release]?.name ?? null, reason };
}

/** The attempt after one line of the engine's stream. `playing` and `failed` end it, and change nothing here. */
export function heard(attempt: Attempt, message: PlayMessage): Attempt {
  switch (message.type) {
    case "resolved":
      return { ...attempt, video: message.video, title: message.title, episode: message.episode };
    case "searched":
      return { ...attempt, found: message.found };
    case "trying":
      return {
        ...attempt,
        trying: { rank: message.rank, of: message.of, release: message.release, check: null },
        named: { ...attempt.named, [message.release.id]: message.release },
      };
    case "check":
      return attempt.trying ? { ...attempt, trying: { ...attempt.trying, check: message.check } } : attempt;
    case "skipped":
      return { ...attempt, trying: null, passed: [...attempt.passed, passed(attempt, message.release, message.reason)] };
    case "playing":
    case "failed":
      return attempt;
  }
}

/** A play stream that closed before it said how the play went. */
const CUT_OFF: ApiError = {
  code: ENGINE_UNREACHABLE,
  message: "The engine stopped answering before a source played.",
  hint: "Make sure torrential web is still running, then try again.",
};

/**
 * Asks the engine for one source of `request.video`, reporting each step, until it plays or no source
 * does. Reads the stream to its end, since the engine treats a caller that goes away early as one that
 * no longer wants the source it is trying.
 */
export async function attempt(
  request: { video: string; source?: string; replace?: string; leaving?: string },
  signal: AbortSignal,
  onStep: (attempt: Attempt) => void,
): Promise<{ started: Started; attempt: Attempt } | { error: ApiError; tried: Passed[]; attempt: Attempt }> {
  let now = beginning(request.video);
  let outcome: { started: Started; attempt: Attempt } | { error: ApiError; tried: Passed[]; attempt: Attempt } | null = null;
  try {
    for await (const message of playTitle({ ...request, viewer: await viewer() }, signal)) {
      if (outcome) continue;
      if (message.type === "playing") {
        const started = { video: message.video, release: message.release, play: message.play, resumeAt: message.resume_at, hears: message.hears };
        outcome = { started, attempt: { ...now, named: { ...now.named, [message.release.id]: message.release } } };
      } else if (message.type === "failed") {
        outcome = { error: message.error, tried: message.tried.map((tried) => passed(now, tried.release, tried.reason)), attempt: now };
      } else {
        now = heard(now, message);
        onStep(now);
      }
    }
  } catch (thrown) {
    if (signal.aborted) throw thrown;
    return outcome ?? { error: asApiError(thrown), tried: now.passed, attempt: now };
  }
  return outcome ?? { error: CUT_OFF, tried: now.passed, attempt: now };
}

/** Plays a film or an episode by title and reads its video. */
export function useTitleSession(video: string, source: string | null): TitleSession {
  return useVideoSession<Attempt, Started>(
    beginning(video),
    async (signal, report) => {
      const ended = await attempt({ video, source: source ?? undefined }, signal, report);
      if ("error" in ended) return { error: ended.error, progress: { ...ended.attempt, passed: ended.tried } };
      return { started: ended.started, progress: ended.attempt };
    },
    [video, source],
    (started) => started.hears,
  );
}
