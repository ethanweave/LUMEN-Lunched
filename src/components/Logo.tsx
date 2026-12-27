interface LogoProps {
  className?: string;
  showWordmark?: boolean;
  compact?: boolean;
}

export function LogoMark({ className = "size-8" }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      className={className}
      aria-hidden="true"
      fill="none"
    >
      <rect
        x="2"
        y="2"
        width="28"
        height="28"
        rx="7"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        d="M9.5 11.25 16 7.5l6.5 3.75v8.5L16 23.5l-6.5-3.75v-8.5Z"
        stroke="currentColor"
        strokeLinejoin="round"
        strokeWidth="1.5"
      />
      <path
        d="m9.5 11.25 6.5 3.75 6.5-3.75M16 15v8.5"
        stroke="currentColor"
        strokeLinejoin="round"
        strokeWidth="1.5"
      />
    </svg>
  );
}

export function Logo({
  className = "",
  showWordmark = true,
  compact = false,
}: LogoProps) {
  return (
    <div className={`flex items-center gap-2 text-primary ${className}`}>
      <LogoMark className={compact ? "size-6" : "size-7"} />
      {showWordmark && (
        <span className="text-[14px] font-semibold tracking-[0.08em]">LUMEN</span>
      )}
    </div>
  );
}
