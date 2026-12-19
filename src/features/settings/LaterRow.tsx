import { LaterBadge, LaterItem } from "@/shared/components/InDevelopment";

/** Later settings row (DESIGN §3): the whole row is the LaterItem, badge right, no fake control. */
export function LaterRow({ label, tip }: { label: string; tip: string }) {
  return (
    <LaterItem tooltip={tip} side="top">
      <div className="flex min-h-10 items-center justify-between gap-4 px-4 py-3 text-text-3 outline-offset-[-2px]">
        <span className="min-w-0 font-medium">{label}</span>
        <LaterBadge />
      </div>
    </LaterItem>
  );
}
