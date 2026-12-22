import type { AudioTrack } from "../api";
import { languageCode } from "../lib/language";

/** The track a browser plays when it reads the file itself. */
export function defaultAudio(tracks: AudioTrack[]): AudioTrack | null {
  return tracks.find((track) => track.default) ?? tracks[0] ?? null;
}

/** A track of people talking about the film, or describing it. */
const ABOUT = /comment|descri|\bad\b/i;

/**
 * The track to start with: one in the first of `languages` the file has, the file's own choice where
 * that is in it too. Null when no track says it is in any of them, which leaves the file's choice.
 */
export function spokenAudio(tracks: AudioTrack[], languages: string[]): number | null {
  const own = defaultAudio(tracks);
  for (const language of languages) {
    const matches = tracks.filter((track) => languageCode(track.language) === language && !ABOUT.test(track.title ?? ""));
    const best = matches.find((track) => track === own) ?? matches[0];
    if (best) return best.stream;
  }
  return null;
}
