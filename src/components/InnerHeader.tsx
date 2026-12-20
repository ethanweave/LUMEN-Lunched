import type { ReactNode } from "react";

interface InnerHeaderProps {
  eyebrow: string;
  title: string;
  description: string;
  action?: ReactNode;
}

export function InnerHeader({ eyebrow, title, description, action }: InnerHeaderProps) {
  return (
    <header className="view-header view-enter flex items-end justify-between gap-8">
      <div>
        <div className="flex items-center gap-2.5 text-[9px] font-bold tracking-[0.19em] text-[#c8fb98]/72">
          <span className="h-px w-6 bg-[#c8fb98]/40" />
          {eyebrow}
        </div>
        <h2 className="mt-3 text-[clamp(2rem,3.2vw,3rem)] leading-[1.08] font-semibold tracking-[-0.045em] text-white">
          {title}
        </h2>
        <p className="mt-3 max-w-[640px] text-[12px] leading-6 text-white/46">
          {description}
        </p>
      </div>
      {action && <div className="shrink-0 pb-1">{action}</div>}
    </header>
  );
}
