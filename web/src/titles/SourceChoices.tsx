import { useEffect, useRef } from "react";
import type { Release } from "../api";
import { bytes, count, list, sentence } from "../lib/format";
import { isVideo, RESOLUTIONS, spokenIn } from "../lib/release";
import type { SearchState } from "../search/useSearch";
import { Spinner } from "../ui/Spinner";
import { skipText } from "./words";

/** The sources to choose from, the one that plays first, then in the order Play tries them. */
function choices(state: SearchState, current: Release | null, playing: string[]): Release[] {
  const found = state.kind === "searching" || state.kind === "done" ? state.result?.releases.filter(isVideo) ?? [] : [];
  const here = found.find((release) => playing.includes(release.id)) ?? current;
  return here ? [here, ...found.filter((release) => release.id !== here.id)] : found;
}

interface Props {
  state: SearchState;
  /** The source that plays, as it was when it started. */
  current: Release | null;
  /** The IDs a list may give it. */
  playing: string[];
  /** The ID of the source being switched to. */
  switching: string | null;
  onChoose: (release: Release) => void;
}

/** A film's or an episode's sources as a list to choose from, in a panel that is open. Focus starts on the one that plays. */
export function SourceChoices({ state, current, playing, switching, onChoose }: Props) {
  const releases = choices(state, current, playing);
  const first = useRef<HTMLButtonElement>(null);
  const some = releases.length > 0;
  useEffect(() => {
    if (some) first.current?.focus({ preventScroll: true });
  }, [some]);
  const others = releases.some((release) => !playing.includes(release.id));

  return (
    <>
      <ul role="list" aria-label="Sources" className="flex flex-col gap-px">
        {releases.map((release, at) => (
          <li key={release.id}>
            <button
              ref={at === 0 ? first : undefined}
              type="button"
              aria-current={playing.includes(release.id) ? "true" : undefined}
              onClick={() => onChoose(release)}
              className="flex w-full items-start gap-2 rounded-lg px-3 py-2 text-left text-sm hover:bg-white/10 focus-visible:bg-white/10 aria-current:bg-white/10 pointer-coarse:py-3"
            >
              <Choice release={release} playing={playing.includes(release.id)} />
              {release.id === switching && <Spinner className="mt-0.5 size-4 shrink-0 text-soft" />}
            </button>
          </li>
        ))}
      </ul>
      <p aria-live="polite" className="px-3 py-2 text-xs text-pretty text-pencil">
        {state.kind === "searching" && (state.pending.length ? `Looking for sources, waiting for ${list(state.pending)}` : "Looking for sources")}
        {state.kind === "done" && !others && "No other source was found."}
        {state.kind === "failed" && sentence(state.error.message)}
      </p>
    </>
  );
}

function Choice({ release, playing }: { release: Release; playing: boolean }) {
  const { quality, size, seeders, failed } = release;
  const spoken = spokenIn(release);
  const picture = [quality.resolution && RESOLUTIONS[quality.resolution], quality.hdr && "HDR", release.flags.includes("cam") && "Cam"].filter(Boolean);
  const facts = [playing && "Playing", size !== null && bytes(size), seeders !== null && count(seeders, "seeder"), failed && skipText(failed)].filter(Boolean);
  return (
    <div className="min-w-0 flex-1">
      <div className="truncate font-medium text-ink">
        {spoken}
        {spoken && picture.length > 0 && " · "}
        {picture.join(" · ")}
        {!spoken && <span className="font-normal text-soft">{picture.length > 0 && " · "}Language not stated</span>}
      </div>
      <div className="text-xs text-pretty text-soft tabular-nums">{facts.join(" · ")}</div>
      <div className="truncate text-xs text-pencil" title={release.name}>
        {release.name}
      </div>
    </div>
  );
}
