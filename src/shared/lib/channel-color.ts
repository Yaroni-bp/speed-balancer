// One token per core colorIndex slot (0..7 → --sb-ch-1..8); the modulo only guards an out-of-contract index.
const CHANNEL_COLOURS = 8;

/**
 * Channel data colour (DESIGN §2.1) from the core's persisted `colorIndex`. One mapping for the diagram,
 * channel tiles, share bars, download progress segments and the add-dialog chips.
 */
export function channelColour(colorIndex: number): string {
  return `var(--sb-ch-${(colorIndex % CHANNEL_COLOURS) + 1})`;
}

export const CHANNEL_OFF_COLOUR = "var(--sb-ch-off)";
