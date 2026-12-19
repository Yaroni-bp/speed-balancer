import type { Channel, ChannelId, Session } from "@contracts";
import { Check } from "lucide-react";
import { useId, useState } from "react";
import { localeOf, type Translator, useT } from "@/shared/i18n";
import { channelColour } from "@/shared/lib/channel-color";
import { cn } from "@/shared/lib/cn";
import { useChannels, useSession } from "@/shared/store";
import { ErrorNote, Field, Help, InfoNote } from "@/shared/ui/field";
import { NoChannels } from "./ErrorBanner";

// ARCHITECTURE §Session: only an on session combines; off = the core uses the default-route channel.
const COMBINING: ReadonlySet<Session["state"]> = new Set(["active", "paused"]);

export interface ChannelChoice {
  candidates: Channel[];
  combining: boolean;
  chosen: ReadonlySet<ChannelId>;
  toggle: (id: ChannelId) => void;
  /** Ids sent with `download_add`: empty when the session is off. */
  channelIds: ChannelId[];
  /** Start is allowed: session off, or at least one usable channel chosen. */
  valid: boolean;
  /** The user toggled a chip: from then on 0 chosen is an error, not the opening helper (R3). */
  touched: boolean;
}

/** Chips start as the session's active channels; metered ones start off. Changes apply to this file only. */
export function useChannelChoice(): ChannelChoice {
  const channels = useChannels();
  const session = useSession();
  const candidates = channels.filter((c) => c.selected && c.health === "ok");
  const [chosen, setChosen] = useState<ReadonlySet<ChannelId>>(() => {
    const metered = new Set(channels.filter((c) => c.metered).map((c) => c.id));
    return new Set(session?.activeChannelIds.filter((id) => !metered.has(id)));
  });
  const [touched, setTouched] = useState(false);
  const combining = session !== null && COMBINING.has(session.state);
  const channelIds = combining ? candidates.filter((c) => chosen.has(c.id)).map((c) => c.id) : [];
  const toggle = (id: ChannelId) => {
    setTouched(true);
    setChosen((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  };
  const valid = !combining || channelIds.length > 0;
  return { candidates, combining, chosen, toggle, channelIds, valid, touched };
}

/** Capped = not metered and the cap is reached or unreadable; metered ones are opt-in, never "capped" (R3). */
const isCapped = (c: Channel) => !c.metered && (c.cap?.reached === true || c.capInvalid);

/** Why nothing was preselected: the capped channels by name, metered ones turned on by hand (R3 key table). */
function noneDefaultText(candidates: Channel[], tr: Translator): string {
  const capped = candidates.filter(isCapped).map((c) => c.name);
  const metered = candidates.some((c) => c.metered);
  const channels = new Intl.ListFormat(localeOf(tr.lang), { type: "conjunction" }).format(capped);
  if (capped.length > 0) {
    return tr.t(metered ? "add.channels.noneDefault" : "add.channels.noneDefault.capped", { channels });
  }
  return tr.t(metered ? "add.channels.noneDefault.metered" : "add.channels.noneDefault.generic");
}

/** Under the chips: helper (or the session-off note), the opening info helper, or the 0-chosen error. */
function ChoiceNote({ choice, id }: { choice: ChannelChoice; id: string }) {
  const tr = useT();
  if (choice.valid)
    return <Help id={id}>{tr.t(choice.combining ? "add.channels.helper" : "add.channels.off")}</Help>;
  if (!choice.touched) return <InfoNote id={id}>{noneDefaultText(choice.candidates, tr)}</InfoNote>;
  return <ErrorNote id={id}>{tr.t("add.channels.none")}</ErrorNote>;
}

function Chip({
  channel,
  on,
  disabled,
  onToggle,
}: {
  channel: Channel;
  on: boolean;
  disabled: boolean;
  onToggle: () => void;
}) {
  const { t } = useT();
  const metered = t("add.channels.metered");
  const label = t("channel.use", { channel: channel.name });
  return (
    <button
      type="button"
      aria-pressed={on}
      aria-label={channel.metered ? `${label} · ${metered}` : label}
      disabled={disabled}
      title={channel.name}
      onClick={onToggle}
      className={cn(
        "inline-flex h-[30px] max-w-full items-center gap-[7px] rounded-full border border-line-strong px-3 font-medium text-[13px] text-text-2 transition-colors duration-150 hover:bg-hover disabled:cursor-not-allowed disabled:opacity-45",
        on && "bg-hover-strong text-text hover:bg-hover-strong",
      )}
    >
      <span
        aria-hidden
        className="size-2 shrink-0 rounded-full"
        style={{ background: channelColour(channel.colorIndex) }}
      />
      <span className="truncate">{channel.name}</span>
      {channel.metered ? <span className="font-normal text-text-2">· {metered}</span> : null}
      {on ? <Check aria-hidden className="size-3.5 shrink-0" strokeWidth={2.2} /> : null}
    </button>
  );
}

/** Channel chips (T003): neutral pressed state, dot in the channel colour, disabled while the session is off. */
export function ChannelChips({
  choice,
  disabled,
  onLeave,
}: {
  choice: ChannelChoice;
  disabled: boolean;
  onLeave: () => void;
}) {
  const { t } = useT();
  const labelId = useId();
  const noteId = useId();
  const { candidates, combining, chosen, toggle } = choice;
  if (combining && candidates.length === 0) return <NoChannels onLeave={onLeave} />;
  return (
    <Field label={t("add.channels.label")} labelId={labelId}>
      <fieldset
        aria-labelledby={labelId}
        aria-describedby={noteId}
        className="m-0 flex min-w-0 flex-wrap gap-2 border-0 p-0"
      >
        {candidates.map((c) => (
          <Chip
            key={c.id}
            channel={c}
            on={combining && chosen.has(c.id)}
            disabled={disabled || !combining}
            onToggle={() => toggle(c.id)}
          />
        ))}
      </fieldset>
      <ChoiceNote choice={choice} id={noteId} />
    </Field>
  );
}
