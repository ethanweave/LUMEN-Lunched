import type { ReactNode } from "react";

interface InnerHeaderProps {
  eyebrow?: string;
  title: string;
  description?: string;
  action?: ReactNode;
}

export function InnerHeader({ title, description, action }: InnerHeaderProps) {
  return (
    <header className="view-enter flex items-start justify-between gap-8">
      <div className="min-w-0">
        <h1 className="text-[30px] leading-[1.15] font-semibold tracking-[-0.02em] text-primary">
          {title}
        </h1>
        {description && (
          <p className="mt-2 max-w-[680px] text-[13px] leading-5 text-secondary">
            {description}
          </p>
        )}
      </div>
      {action && <div className="shrink-0">{action}</div>}
    </header>
  );
}
