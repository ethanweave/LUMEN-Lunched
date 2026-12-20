import { useId } from "react";

interface LogoProps {
  className?: string;
  showWordmark?: boolean;
  compact?: boolean;
}

export function LogoMark({ className = "size-10" }: { className?: string }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg
      viewBox="0 0 48 48"
      className={className}
      aria-hidden="true"
      fill="none"
    >
      <defs>
        <linearGradient id={`${id}-shell`} x1="8" y1="4" x2="41" y2="44" gradientUnits="userSpaceOnUse">
          <stop stopColor="#172A24" />
          <stop offset="1" stopColor="#07100E" />
        </linearGradient>
        <linearGradient id={`${id}-light`} x1="11" y1="11" x2="39" y2="36" gradientUnits="userSpaceOnUse">
          <stop stopColor="#D9FF8C" />
          <stop offset="0.48" stopColor="#A8F57A" />
          <stop offset="1" stopColor="#54D5A8" />
        </linearGradient>
        <linearGradient id={`${id}-side`} x1="25" y1="23" x2="38" y2="39" gradientUnits="userSpaceOnUse">
          <stop stopColor="#6BE8B1" />
          <stop offset="1" stopColor="#2D9C78" />
        </linearGradient>
        <filter id={`${id}-glow`} x="-40%" y="-40%" width="180%" height="180%">
          <feGaussianBlur stdDeviation="2.2" />
        </filter>
      </defs>
      <rect x="2" y="2" width="44" height="44" rx="13.5" fill={`url(#${id}-shell)`} />
      <rect x="2.75" y="2.75" width="42.5" height="42.5" rx="12.8" stroke="white" strokeOpacity=".13" strokeWidth="1.5" />
      <circle cx="33.6" cy="13.3" r="3.2" fill="#C7FF7B" fillOpacity=".55" filter={`url(#${id}-glow)`} />
      <circle cx="33.6" cy="13.3" r="2.15" fill="#D7FF94" />
      <path d="M9.5 18.2 24 9.8l14.5 8.4L24 26.6 9.5 18.2Z" fill={`url(#${id}-light)`} />
      <path d="M9.5 18.2 24 26.6v12.1L9.5 30.3V18.2Z" fill="#235D49" />
      <path d="M24 26.6 38.5 18.2v12.1L24 38.7V26.6Z" fill={`url(#${id}-side)`} />
      <path d="m17.1 20.6 6.9 4 7-4v4.6l-7 4-6.9-4v-4.6Z" fill="#0A1A16" fillOpacity=".86" />
      <path d="M9.5 18.2 24 9.8l14.5 8.4M24 26.6v12.1" stroke="white" strokeOpacity=".16" strokeWidth=".7" />
    </svg>
  );
}

export function Logo({ className = "", showWordmark = true, compact = false }: LogoProps) {
  return (
    <div className={`flex items-center gap-2.5 ${className}`}>
      <LogoMark className={compact ? "size-8" : "size-9"} />
      {showWordmark && (
        <div className="flex items-baseline gap-2">
          <span className="font-display text-[15px] font-extrabold tracking-[0.18em] text-white">
            LUMEN
          </span>
          {!compact && (
            <span className="text-[9px] font-semibold tracking-[0.22em] text-white/38">
              LAUNCHER
            </span>
          )}
        </div>
      )}
    </div>
  );
}
