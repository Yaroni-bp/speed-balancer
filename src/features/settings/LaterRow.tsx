import { LaterBadge, LaterItem } from "@/shared/components/InDevelopment";

interface LaterRowProps {
  label: string;
  help?: string;
  tip: string;
}

/** Later settings row (DESIGN §3): the whole row is the LaterItem, badge right, no fake control. */
export function LaterRow({ label, help, tip }: LaterRowProps) {
  return (
    <LaterItem tooltip={tip} side="top">
      <div className="flex min-h-10 items-center justify-between gap-4 px-4 py-3 text-text-3 outline-offset-[-2px]">
        <span className="min-w-0">
          <span className="block font-medium">{label}</span>
          {help ? <span className="mt-0.5 block text-sm">{help}</span> : null}
        </span>
        <LaterBadge />
      </div>
    </LaterItem>
  );
}
