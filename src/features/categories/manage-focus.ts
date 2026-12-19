import { navigate } from "@/app/router";

// One-shot hand-over between the Downloads menu and the Settings page, which mounts only after the route changes.
let focusPending = false;

/** "Керувати категоріями…": Settings → Завантаження, focus lands on the "Розкладати за типом" switch. */
export function openManageCategories(): void {
  focusPending = true;
  navigate("settings");
}

/** True once after `openManageCategories`; the sort-by-type row calls it on mount. */
export function takeManageFocus(): boolean {
  const pending = focusPending;
  focusPending = false;
  return pending;
}
