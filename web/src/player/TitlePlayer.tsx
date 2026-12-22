import { type Dispatch, type RefObject, useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import {
  type ApiError,
  artUrl,
  asApiError,
  forgetWatched,
  type MediaInfo,
  type PlayInfo,
  type Release,
  saveWatched,
  sources,
  STREAM_FAILED,
  type TitlePage,
} from "../api";
import { sentence } from "../lib/format";
import { useJob } from "../lib/jobs";
import { sourceName } from "../lib/release";
import { episodeOf, titleOf, videoOf } from "../lib/video";
import { goBack, navigate, playPath, rename, titlePath } from "../router";
import { useSearchStream } from "../search/useSearch";
import { useTitle } from "../titles/useTitle";
import { episodeCode, episodeName, findEpisode, playingOrder } from "../titles/words";
import { Button } from "../ui/Button";
import { Spinner } from "../ui/Spinner";
import { FfmpegReadout, type Heading, PlayingReadout, Readout, TopBar } from "./Chrome";
import { usePlayer } from "./context";
import { readMedia } from "./ffmpeg";
import { type Memory, type Neighbor, Playback, type Shown, type Sources } from "./Playback";
import { usePlayerPage } from "./page";
import { plan, startingAudio, viewer } from "./plan";
import { prime, TooSlow } from "./prime";
import { type Recovery, type RecoveryEvent, recover, WATCHING } from "./recovery";
import { change, IDLE, type Switching, type SwitchingEvent, underWay } from "./switching";
import { type Naming, TitleFailed, TitleStarting } from "./TitleScreens";
import { attempt, type Started, useTitleSession } from "./titleSession";
import { bufferedAround } from "./video";

/** How long the player says it moved to another source by itself. */
const SWITCHED_MS = 6000;
/** How long it says how a switch the person asked for went, with a way back. */
const SEEN_MS = 12_000;

/** The source on screen: the first that played, or one that took over from it. */
interface Current {
  started: Started;
  media: MediaInfo;
  /** Seconds. */
  start: number;
  resumed: boolean;
  poster: string | null;
  /** The person had paused the source before. */
  held: boolean;
}

/** What a list may call the source that plays: the release it was found as, or the download it is now. */
function idsOf({ release, play }: Started): string[] {
  return [release.id, play.id];
}

/** Where the playhead of `from` is, in seconds. A video that ended starts over. */
function placeOf(element: HTMLVideoElement | null, from: Current): number {
  if (element?.ended) return 0;
  return element && element.currentTime > 0 ? element.currentTime : from.start;
}

/** The frame on screen, to keep showing while the next source loads. */
function still(element: HTMLVideoElement | null): string | null {
  if (!element || element.videoWidth === 0) return null;
  const canvas = document.createElement("canvas");
  canvas.width = element.videoWidth;
  canvas.height = element.videoHeight;
  try {
    canvas.getContext("2d")?.drawImage(element, 0, 0);
    return canvas.toDataURL("image/jpeg", 0.85);
  } catch {
    return null;
  }
}

/** The aired episodes on either side of `video`, in playing order. */
function neighbors(page: TitlePage | null, video: string): { previous: Neighbor | null; next: Neighbor | null } {
  const here = page && findEpisode(page, video);
  if (!page || !here) return { previous: null, next: null };
  const order = playingOrder(page, here.season === 0);
  const at = order.findIndex((episode) => episode.season === here.season && episode.episode === here.episode);
  const neighbor = (at: number): Neighbor | null => {
    const episode = order[at];
    if (!episode) return null;
    return {
      name: `${episodeCode(episode)} · ${episodeName(episode)}`,
      go: () => navigate(playPath(videoOf(page.id, episode)), { replace: true }),
    };
  };
  return at === -1 ? { previous: null, next: null } : { previous: neighbor(at - 1), next: neighbor(at + 1) };
}

interface WatchProps {
  started: Started;
  element: RefObject<HTMLVideoElement | null>;
  dispatch: Dispatch<RecoveryEvent>;
  /** Hears instead of the recovery while the person switches sources. Null when they do not. */
  change: Dispatch<SwitchingEvent> | null;
  /** The source before this one. */
  from: Release;
}

/** Says what the player sees, once a second, to a switch under way or to the recovery. */
function StallWatch({ started: { play }, element, dispatch, change, from }: WatchProps) {
  const parts = usePlayer();
  const job = useRef(play.job);
  job.current = useJob(play.id) ?? play.job;

  useEffect(() => {
    element.current = parts.element;
    const timer = setInterval(() => {
      const { progress, state } = job.current;
      const playing = parts.element;
      const waiting = parts.video.snapshot().waiting && !playing.paused;
      if (change) return change({ type: "sample", now: performance.now(), time: playing.currentTime, waiting, still: playing.paused && playing.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA, from });
      const range = bufferedAround(playing);
      dispatch({
        type: "sample",
        now: performance.now(),
        time: playing.currentTime,
        waiting,
        ahead: range ? range[1] - playing.currentTime : 0,
        receiving: progress.down_rate > 0 || state === "done",
        failed: state === "error",
      });
    }, 1000);
    return () => clearInterval(timer);
  }, [parts, element, dispatch, change, from]);
  return null;
}

interface NoticeProps {
  recovery: Recovery;
  switching: Switching;
  /** The player moved to another source by itself a moment ago. */
  moved: boolean;
  onRetry: () => void;
  onCancel: () => void;
  onReturn: (release: Release) => void;
}

/** What a switch or the recovery is doing, over the picture. */
function SourceNotice({ recovery, switching, moved, onRetry, onCancel, onReturn }: NoticeProps) {
  let notice = null;
  if (switching.kind === "finding") {
    notice = (
      <>
        <Spinner className="size-4 shrink-0 text-ink" />
        <p className="py-1.5">Switching to {sourceName(switching.to)}. This one plays until it is ready.</p>
        <Button variant="quiet" size="small" onClick={onCancel}>
          Cancel
        </Button>
      </>
    );
  } else if (switching.kind === "starting" || switching.kind === "returning") {
    notice = (
      <>
        <Spinner className="size-4 shrink-0 text-ink" />
        <p className="py-1.5">{switching.kind === "starting" ? `Starting ${sourceName(switching.to)}.` : "Going back to the source before."}</p>
        {switching.kind === "starting" && (
          <Button variant="quiet" size="small" onClick={onCancel}>
            Go back
          </Button>
        )}
      </>
    );
  } else if (switching.kind === "failed") {
    notice = (
      <div className="py-1.5 pr-3">
        <p>{sourceName(switching.to)} did not play, so this is the source you had.</p>
        <p className="text-ink/65">{sentence(switching.error.message)}</p>
      </div>
    );
  } else if (switching.kind === "switched") {
    notice = (
      <>
        <p className="py-1.5">Switched to {sourceName(switching.to)}.</p>
        <Button variant="quiet" size="small" onClick={() => onReturn(switching.from)}>
          Go back
        </Button>
      </>
    );
  } else if (recovery.kind === "switching") {
    notice = (
      <>
        <Spinner className="size-4 shrink-0 text-ink" />
        <p className="py-1.5 pr-2">This source stopped sending video. Trying another one.</p>
      </>
    );
  } else if (recovery.kind === "exhausted") {
    notice = (
      <>
        <p className="py-1.5">No other source plays right now. Still waiting on this one.</p>
        <Button variant="quiet" size="small" onClick={onRetry}>
          Look again
        </Button>
      </>
    );
  } else if (moved) {
    notice = <p className="py-1.5 pr-2">Switched to another source.</p>;
  }
  return (
    <div role="status" className="pointer-events-none absolute inset-x-0 top-[max(--spacing(18),10vh)] z-20 flex justify-center px-4">
      {notice && (
        <div className="pointer-events-auto flex max-w-full animate-appear items-center gap-3 rounded-xl bg-black/70 py-1 pr-1 pl-4 text-sm text-pretty text-ink backdrop-blur-md motion-reduce:animate-none">
          {notice}
        </div>
      )}
    </div>
  );
}

/** Tells the engine that `current` plays on, and not `left`, which it took over for. */
function keep(current: Current, left: string): void {
  const { video, release } = current.started;
  void attempt({ video, source: release.id, leaving: left }, new AbortController().signal, () => {}).catch(() => {});
}

/** Why a file that arrived cannot play here. */
function blockedError(reason: "ffmpeg" | "browser"): ApiError {
  return {
    code: "media_error_4",
    message: reason === "ffmpeg" ? "This browser reads it only with ffmpeg, which is not there." : "This browser has no decoder for it.",
  };
}

interface Props {
  /** A film, an episode, or a series for its next episode. */
  video: string;
  /** A release to play instead of letting the engine choose. */
  source: string | null;
}

/** The player page for a film or an episode: the engine finds a source that plays, then it plays. */
export function TitlePlayer({ video, source }: Props) {
  const [visit, setVisit] = useState({ round: 0, source });
  const again = useCallback((source: string | null) => setVisit(({ round }) => ({ round: round + 1, source })), []);
  return <Session key={visit.round} video={video} source={visit.source} onAgain={again} />;
}

function Session({ video, source, onAgain }: Props & { onAgain: (source: string | null) => void }) {
  const id = titleOf(video);
  const session = useTitleSession(video, source);
  const [info] = useTitle(id);
  const page = info.kind === "ready" ? info.page : null;
  const back = useCallback(() => goBack(titlePath(id)), [id]);
  const backdrop = page && !page.art.background ? null : artUrl(id, "background");

  const heard = session.progress;
  const playing = session.stage === "reading" || session.stage === "ready" ? session.started.video : heard.video;
  const episode = heard.episode ?? (page && findEpisode(page, playing));
  const name = heard.title?.name ?? page?.name ?? null;
  const year = heard.title?.year ?? page?.year ?? null;
  const naming = useMemo<Naming>(
    () => ({ title: name, detail: episode ? `${episodeCode(episode)} · ${episodeName(episode)}` : year ? String(year) : null }),
    [name, episode, year],
  );
  const kind = episodeOf(playing) || page?.kind === "series" ? "episode" : "film";

  const [recovery, dispatch] = useReducer(recover, WATCHING);
  const [swapped, setSwapped] = useState<Current | null>(null);
  /** The source on screen before the last switch, to go back to. */
  const [before, setBefore] = useState<Current | null>(null);
  const [moved, setMoved] = useState(false);
  const [switching, turn] = useReducer(change, IDLE);
  /** The language of the audio track the person chose. */
  const [language, setLanguage] = useState<string | null>(null);
  /** The source the person chose here, which Try again starts with. */
  const chosen = useRef(source);
  const onRetry = useCallback(() => onAgain(chosen.current), [onAgain]);
  /** This tab, to the engine, which keeps a video's place for the screen that started or resumed it last. */
  const [tab] = useState(() => Math.random().toString(36).slice(2, 10));
  const element = useRef<HTMLVideoElement | null>(null);
  const first = useMemo<Current | null>(
    () =>
      session.stage === "ready"
        ? { started: session.started, media: session.media, start: session.started.resumeAt ?? 0, resumed: (session.started.resumeAt ?? 0) > 0, poster: null, held: false }
        : null,
    [session],
  );
  const current = swapped ?? first;
  const live = useRef(current);
  live.current = current;
  const hears = useMemo(() => [...(language ? [language] : []), ...(current?.started.hears ?? [])], [language, current]);
  const listens = useRef(hears);
  listens.current = hears;

  const recovering = recovery.kind === "switching";
  useEffect(() => {
    const from = live.current;
    if (!recovering || !from) return;
    const stop = new AbortController();
    (async () => {
      const ended = await attempt({ video: from.started.video, replace: from.started.play.id }, stop.signal, () => {});
      if ("error" in ended) return dispatch({ type: "failed", error: ended.error });
      const { play } = ended.started;
      const media = await readMedia(play.id, play.video.index, stop.signal, () => {}, listens.current);
      setSwapped({ started: ended.started, media, start: placeOf(element.current, from), resumed: false, poster: still(element.current), held: false });
      setMoved(true);
      dispatch({ type: "playing" });
    })().catch((thrown) => {
      if (!stop.signal.aborted) dispatch({ type: "failed", error: asApiError(thrown) });
    });
    return () => stop.abort();
  }, [recovering]);
  useEffect(() => {
    if (!moved) return;
    const timer = setTimeout(() => setMoved(false), SWITCHED_MS);
    return () => clearTimeout(timer);
  }, [moved]);

  // A switch the person asked for: the new source starts, and sends the video from the playhead on, while the old one plays.
  const to = switching.kind === "finding" ? switching.to : null;
  useEffect(() => {
    const from = live.current;
    if (!to || !from) return;
    const stop = new AbortController();
    /** The new source while it is not on screen. The engine takes it for the one that plays. */
    let waiting: PlayInfo | null = null;
    (async () => {
      const ended = await attempt({ video: from.started.video, source: to.id, leaving: from.started.play.id }, stop.signal, () => {});
      if ("error" in ended) return turn({ type: "failed", error: ended.error });
      const { play } = ended.started;
      waiting = play;
      const media = await readMedia(play.id, play.video.index, stop.signal, () => {}, listens.current);
      const audio = startingAudio(media, listens.current);
      const how = plan(media, audio, true);
      if (how.kind === "blocked") return turn({ type: "failed", error: blockedError(how.reason) });
      const end = media.duration ? media.duration - 5 : Infinity;
      const at = () => Math.max(0, Math.min(placeOf(element.current, from), end));
      await prime(play, how, audio, media.duration, at, stop.signal);
      if (stop.signal.aborted) return;
      const playing = element.current;
      const held = Boolean(playing && playing.paused && !playing.ended && playing.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA);
      const start = at();
      waiting = null;
      setBefore(from);
      setSwapped({ started: ended.started, media, start, resumed: false, poster: still(playing), held });
      turn({ type: "swapped", at: start });
    })().catch((thrown) => {
      if (stop.signal.aborted) return;
      const error: ApiError = thrown instanceof TooSlow ? { code: STREAM_FAILED, message: "It sends this part of the video too slowly." } : asApiError(thrown);
      turn({ type: "failed", error });
    });
    return () => {
      stop.abort();
      if (waiting) keep(from, waiting.id);
    };
  }, [to]);

  // Back to the source before, from where the new one got to.
  const returning = switching.kind === "returning";
  useEffect(() => {
    const from = live.current;
    if (!returning || !from || !before) return;
    keep(before, from.started.play.id);
    setSwapped({ ...before, start: placeOf(element.current, from), resumed: false, poster: still(element.current) ?? from.poster, held: false });
    turn({ type: "returned" });
  }, [returning, before]);

  const settled = switching.kind === "switched";
  useEffect(() => {
    if (!settled || !live.current) return;
    const { started } = live.current;
    chosen.current = started.release.id;
    rename(playPath(started.video, started.release.id));
  }, [settled]);
  const over = switching.kind === "switched" || switching.kind === "failed";
  useEffect(() => {
    if (!over) return;
    const timer = setTimeout(() => turn({ type: "seen" }), SEEN_MS);
    return () => clearTimeout(timer);
  }, [over, switching]);

  const choose = useCallback((release: Release) => {
    if (live.current && idsOf(live.current.started).includes(release.id)) return turn({ type: "cancel" });
    dispatch({ type: "chosen" });
    turn({ type: "choose", to: release });
  }, []);
  const cancel = useCallback(() => turn({ type: "cancel" }), []);
  const onStuck = useCallback((error: ApiError) => turn({ type: "stuck", error }), []);

  const [listed, setListed] = useState(false);
  const found = useSearchStream(listed && current ? current.started.video : null, (signal) => sources(current!.started.video, viewer(), signal));
  const choices = useMemo<Sources | null>(
    () =>
      current && {
        state: found,
        current: current.started.release,
        playing: idsOf(current.started),
        switching: to?.id ?? null,
        onOpen: () => setListed(true),
        onChoose: choose,
        onLanguage: setLanguage,
      },
    [current, found, to, choose],
  );

  const under = underWay(switching);
  const memory = useMemo<Memory | null>(() => {
    if (!current) return null;
    const { video, release } = current.started;
    return {
      start: current.start,
      resumed: current.resumed,
      save: (time, length, starts) =>
        void saveWatched({ video, position: time, duration: length, release: release.id, tab, starts }).catch(() => {}),
      forget: () => void forgetWatched(video).catch(() => {}),
    };
  }, [current, tab]);
  const shown = useMemo<Shown | null>(() => {
    if (!current || !memory) return null;
    const { started } = current;
    const heading: Heading = { title: naming.title ?? "", detail: naming.detail };
    const nowPlaying = kind === "episode" ? { title: heading.detail ?? heading.title, album: heading.title } : { title: heading.title, album: "" };
    return {
      kind,
      video: started.video,
      heading,
      nowPlaying,
      ...neighbors(page, started.video),
      videos: [],
      memory,
      cover: current.poster ? null : (
        <TitleStarting attempt={heard} naming={naming} backdrop={backdrop} step={3} readout={<PlayingReadout play={started.play} />} />
      ),
      poster: current.poster,
      overlay: (
        <>
          <StallWatch started={started} element={element} dispatch={dispatch} change={under ? turn : null} from={(before ?? current).started.release} />
          <SourceNotice
            recovery={recovery}
            switching={switching}
            moved={moved}
            onRetry={() => dispatch({ type: "retry", now: performance.now() })}
            onCancel={cancel}
            onReturn={choose}
          />
        </>
      ),
      replacing: recovering || under,
      hears,
      held: current.held,
      cancel: under ? cancel : null,
      onStuck,
    };
  }, [current, before, memory, naming, kind, page, heard, backdrop, recovery, recovering, switching, under, moved, hears, cancel, choose, onStuck]);

  usePlayerPage(name && `${name}${episode ? ` ${episodeCode(episode)}` : ""}`, shown !== null, back);

  const reading = session.stage === "reading" ? session.started.play : null;
  const readingJob = useJob(reading?.id ?? null) ?? reading?.job ?? null;

  return (
    <main className="fixed inset-0 bg-black text-soft">
      {current && shown ? (
        <Playback play={current.started.play} media={current.media} onReload={onRetry} onBack={back} shown={shown} sources={choices} />
      ) : (
        <div className="relative size-full">
          {session.stage === "failed" ? (
            <TitleFailed
              naming={naming}
              backdrop={backdrop}
              kind={kind}
              error={session.error}
              // A source that started and then failed, such as on ffmpeg, failed for the reason above, not those of the sources passed over before it.
              tried={session.started ? [] : session.progress.passed}
              sources={titlePath(id, { sources: heard.video })}
              unpinned={source ? playPath(video) : null}
              onRetry={onRetry}
              onBack={back}
            />
          ) : (
            <TitleStarting
              attempt={heard}
              naming={naming}
              backdrop={backdrop}
              step={session.stage === "reading" ? 2 : heard.found === null ? 0 : 1}
              readout={session.stage === "reading" && session.ffmpeg ? <FfmpegReadout fetching={session.ffmpeg} /> : readingJob && <Readout job={readingJob} />}
            />
          )}
          <div className="absolute inset-x-0 top-0 z-10">
            <TopBar heading={null} onBack={back} />
          </div>
        </div>
      )}
    </main>
  );
}
