import { XMarkIcon } from "@heroicons/react/16/solid";
import type { ComponentProps } from "react";
import { SourceChoices } from "../titles/SourceChoices";

/** The other sources of the film or episode, to switch to without leaving the player. */
export function SourcesPanel({ onClose, ...choices }: ComponentProps<typeof SourceChoices> & { onClose: () => void }) {
  return (
    <aside
      aria-label="Sources"
      data-overlay=""
      className="absolute inset-y-0 right-0 z-30 flex w-88 max-w-full animate-appear flex-col bg-raised/95 inset-ring inset-ring-white/10 backdrop-blur-md motion-reduce:animate-none"
    >
      <div className="flex items-center justify-between py-3 pr-3 pl-5">
        <h2 className="truncate text-sm font-medium text-ink">Sources</h2>
        <button
          type="button"
          aria-label="Close"
          onClick={onClose}
          className="relative hit-area flex size-8 items-center justify-center rounded-lg hover:bg-white/10"
        >
          <XMarkIcon className="size-4 fill-soft" />
        </button>
      </div>
      <div className="flex-1 overflow-y-auto overscroll-contain px-2 pt-1.5 pb-2">
        <SourceChoices {...choices} />
      </div>
    </aside>
  );
}
