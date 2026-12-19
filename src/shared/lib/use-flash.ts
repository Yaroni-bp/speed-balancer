import { useEffect, useRef, useState } from "react";

// DESIGN §3: "Збережено" and "Скопійовано" stay for 2 s.
const FLASH_MS = 2000;

/** A flag that goes off FLASH_MS after `flash()`; `hold()` stops the countdown, `hide()` turns it off now. */
export function useFlash() {
  const [on, setOn] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const hold = () => window.clearTimeout(timer.current);
  const flash = () => {
    setOn(true);
    hold();
    timer.current = window.setTimeout(() => setOn(false), FLASH_MS);
  };
  const hide = () => setOn(false);
  return { on, flash, hold, hide };
}
