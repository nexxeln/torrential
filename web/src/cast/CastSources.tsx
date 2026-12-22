import { Square3Stack3DIcon } from "@heroicons/react/20/solid";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { type Cast, type Release, sources } from "../api";
import { isBack } from "../lib/tv";
import { useSearchStream } from "../search/useSearch";
import { SourceChoices } from "../titles/SourceChoices";
import { ControlButton } from "../ui/ControlButton";

interface Props {
  cast: Cast;
  /** The film or episode it plays. */
  video: string;
  onChoose: (release: Release) => void;
}

/** The other sources of what a TV plays, those it can decode, above the bar that controls it. */
export function CastSources({ cast, video, onChoose }: Props) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = () => root.current?.querySelector<HTMLElement>("[aria-haspopup]");
  const close = () => {
    button()?.focus();
    setOpen(false);
  };
  const keys = (event: KeyboardEvent) => {
    if (!open || !isBack(event.nativeEvent)) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  };
  useEffect(() => {
    if (!open) return;
    const outside = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    addEventListener("click", outside, true);
    return () => removeEventListener("click", outside, true);
  }, [open]);

  return (
    <div ref={root} onKeyDown={keys}>
      <ControlButton label="Switch source" aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Square3Stack3DIcon />
      </ControlButton>
      {open && (
        <div
          role="dialog"
          aria-label="Sources"
          data-overlay=""
          className="absolute right-4 bottom-full z-30 mb-2 max-h-[min(60vh,--spacing(120))] w-88 max-w-[calc(100vw-2rem)] animate-pop overflow-y-auto overscroll-contain rounded-xl bg-raised p-1.5 shadow-xl inset-ring inset-ring-white/10 motion-reduce:animate-none"
        >
          <h2 className="px-3 pt-1.5 pb-1 text-sm font-medium text-ink">Sources</h2>
          <List
            cast={cast}
            video={video}
            onChoose={(release) => {
              close();
              onChoose(release);
            }}
          />
        </div>
      )}
    </div>
  );
}

function List({ cast, video, onChoose }: Props) {
  const state = useSearchStream(`${cast.tv} ${video}`, (signal) => sources(video, undefined, signal, cast.tv));
  return (
    <SourceChoices
      state={state}
      current={null}
      playing={cast.download ? [cast.download] : []}
      switching={cast.switching}
      onChoose={onChoose}
    />
  );
}
