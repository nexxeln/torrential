import type { ApiError, Release } from "../api";

/** A switch to a source the person chose, from the choice until it is over. */
export type Switching =
  | { kind: "idle" }
  /** Finding `to` and its video at the playhead, while the source before plays on. */
  | { kind: "finding"; to: Release }
  /** `to` is on screen since `at` seconds into the video, and has yet to play. It has waited for data since `stuck` (milliseconds). */
  | { kind: "starting"; to: Release; at: number; stuck: number | null }
  /** `to` did not play, or the person takes the switch back, so the source before goes back on. */
  | { kind: "returning"; to: Release; error: ApiError | null }
  | { kind: "switched"; to: Release; from: Release }
  /** `to` did not play. The source before does. */
  | { kind: "failed"; to: Release; error: ApiError };

export type SwitchingEvent =
  | { type: "choose"; to: Release }
  /** `to` takes over the picture, at `at` seconds. */
  | { type: "swapped"; at: number }
  /** What the player sees, about once a second. `still` is a paused video that shows a frame. */
  | { type: "sample"; now: number; time: number; waiting: boolean; still: boolean; from: Release }
  /** `to` was not found, or did not send its video. */
  | { type: "failed"; error: ApiError }
  /** The source on screen cannot go on. */
  | { type: "stuck"; error: ApiError }
  /** The person keeps the source before. */
  | { type: "cancel" }
  /** The source before is back on screen. */
  | { type: "returned" }
  /** The notice of how it went has been up long enough. */
  | { type: "seen" };

/** A source that plays this many seconds stays. One the browser cannot decode may show its first frame. */
const PROVEN_S = 2;
/** A source that waits this long for data before it has played gives way to the one before. */
export const UNSTARTED_MS = 30_000;

export const IDLE: Switching = { kind: "idle" };

const NOTHING: ApiError = { code: "stream_failed", message: "It sent no video." };

/** A switch is under way, so the player's own recovery stands by. */
export function underWay({ kind }: Switching): boolean {
  return kind === "finding" || kind === "starting" || kind === "returning";
}

/** The next state. An event that changes nothing returns `state` itself. */
export function change(state: Switching, event: SwitchingEvent): Switching {
  switch (event.type) {
    case "choose":
      return state.kind === "starting" || state.kind === "returning" ? state : { kind: "finding", to: event.to };
    case "swapped":
      return state.kind === "finding" ? { kind: "starting", to: state.to, at: event.at, stuck: null } : state;
    case "sample": {
      if (state.kind !== "starting") return state;
      if (!event.waiting) {
        if (event.still || Math.abs(event.time - state.at) >= PROVEN_S) return { kind: "switched", to: state.to, from: event.from };
        return state.stuck === null ? state : { ...state, stuck: null };
      }
      if (state.stuck === null) return { ...state, stuck: event.now };
      return event.now - state.stuck >= UNSTARTED_MS ? { kind: "returning", to: state.to, error: NOTHING } : state;
    }
    case "failed":
      return state.kind === "finding" ? { kind: "failed", to: state.to, error: event.error } : state;
    case "stuck":
      return state.kind === "starting" ? { kind: "returning", to: state.to, error: event.error } : state;
    case "cancel":
      if (state.kind === "finding") return IDLE;
      return state.kind === "starting" ? { kind: "returning", to: state.to, error: null } : state;
    case "returned":
      if (state.kind !== "returning") return state;
      return state.error ? { kind: "failed", to: state.to, error: state.error } : IDLE;
    case "seen":
      return state.kind === "switched" || state.kind === "failed" ? IDLE : state;
  }
}
