import type { AppError, MirrorReject } from "@contracts";
import { useState } from "react";
import type { MessageKey } from "@/shared/i18n";
import type { MessageParams } from "@/shared/i18n/format-message";
import { useSettings } from "@/shared/store";
import type { AddSubmit } from "./use-add-commands";

// Contract `AddSource.http.mirrors`: 0..5 links; the core refuses more.
const MAX_MIRRORS = 5;

const REASON_KEYS: Record<MirrorReject["reason"], MessageKey> = {
  invalid_url: "add.mirrors.err.invalid",
  duplicate: "add.mirrors.err.duplicate",
  too_many: "add.mirrors.err.tooMany",
};

interface MirrorLine {
  link: string;
  /** 1-based line of the field, counting the empty lines that are not sent. */
  line: number;
}

function mirrorLines(text: string): MirrorLine[] {
  return text
    .split("\n")
    .map((raw, i) => ({ link: raw.trim(), line: i + 1 }))
    .filter(({ link }) => link !== "");
}

interface MirrorMessage {
  key: MessageKey;
  params: MessageParams;
}

/** `MirrorReject` as a message about the line the user sees; null = some other error. */
function rejectMessage(error: AppError | null, lines: MirrorLine[]): MirrorMessage | null {
  if (error?.code !== "invalid_input" || error.params?.field !== "mirrors") return null;
  const key = REASON_KEYS[error.params.reason as MirrorReject["reason"]];
  if (!key) return null;
  if (error.params.reason === "too_many") return { key, params: { n: lines.length, max: MAX_MIRRORS } };
  const line = lines[Number(error.params.index)]?.line;
  return line === undefined ? null : { key, params: { line } };
}

/** Дзеркала of the HTTP dialog (FR-077): the typed text lives here, so a new link check never drops it. */
export function useMirrorsField({ error, clearError }: Pick<AddSubmit, "error" | "clearError">) {
  const enabled = useSettings()?.useMirrors === true;
  const [text, setText] = useState("");
  const lines = enabled ? mirrorLines(text) : [];
  const reject = rejectMessage(error, lines);
  // The line number fits only the text that was sent, so an edit drops the message.
  const dropReject = () => {
    if (reject) clearError();
  };
  const onChange = (value: string) => {
    setText(value);
    dropReject();
  };
  return {
    enabled,
    text,
    links: lines.map(({ link }) => link),
    max: MAX_MIRRORS,
    reject,
    dropReject,
    onChange,
  };
}

export type MirrorsState = ReturnType<typeof useMirrorsField>;
