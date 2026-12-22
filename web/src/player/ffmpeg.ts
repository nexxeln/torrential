import { EngineError, fetchFfmpeg, type MediaInfo, media } from "../api";
import { spokenAudio } from "./audio";
import { plan } from "./plan";

/** How far the engine's ffmpeg download is, in bytes. */
export interface Fetching {
  done: number;
  size: number;
}

/**
 * A file's tracks. When the browser cannot read the file, or not its audio in `languages`, and the
 * engine has no ffmpeg yet, the engine fetches it first, and `onFetch` hears how far the download is.
 */
export async function readMedia(
  id: string,
  file: number,
  signal: AbortSignal,
  onFetch: (fetching: Fetching) => void,
  languages: string[] = [],
): Promise<MediaInfo> {
  const first = await media(id, file, signal);
  const needs = (audio: number | null) => {
    const how = plan(first, audio, true);
    return how.kind === "blocked" && how.reason === "ffmpeg";
  };
  if (first.ffmpeg !== "fetch" || !needs(spokenAudio(first.audio, languages))) return first;
  try {
    return await converted(id, file, signal, onFetch);
  } catch (error) {
    // Without ffmpeg, a file the browser reads plays with the audio it starts with.
    if (signal.aborted || needs(null)) throw error;
    return first;
  }
}

async function converted(id: string, file: number, signal: AbortSignal, onFetch: (fetching: Fetching) => void): Promise<MediaInfo> {
  let ready = false;
  for await (const message of fetchFfmpeg(signal)) {
    if (message.type === "progress") onFetch({ done: message.done, size: message.size });
    else if (message.type === "error") throw new EngineError(message.error, 200);
    else ready = true;
  }
  // asApiError reads a plain error as an engine that stopped answering, which a stream cut short is.
  if (!ready) throw new Error("the ffmpeg fetch was cut off");
  return media(id, file, signal);
}
