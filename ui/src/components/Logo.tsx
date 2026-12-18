import { useId } from "react";

/** Postwell's mark: a "P" whose bowl is an envelope. The envelope flap is cut out, so it sits on any background. */
export function Logo({ size = 28 }: { size?: number }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg width={size} height={size} viewBox="112 116 296 300" aria-label="Postwell" role="img">
      <defs>
        <linearGradient id={`${id}g`} gradientUnits="userSpaceOnUse" x1="128" y1="132" x2="392" y2="400">
          <stop offset="0" stopColor="#2B5BF0" />
          <stop offset="1" stopColor="#0B9E9A" />
        </linearGradient>
        <mask id={`${id}m`} maskUnits="userSpaceOnUse" x="112" y="116" width="296" height="300">
          <rect x="112" y="116" width="296" height="300" fill="#fff" />
          <path d="M166 170 L260 240 L354 170" fill="none" stroke="#000" strokeWidth="24" strokeLinecap="round" strokeLinejoin="round" />
        </mask>
      </defs>
      <path
        fill={`url(#${id}g)`}
        mask={`url(#${id}m)`}
        d="M172 132 H348 A44 44 0 0 1 392 176 V270 A44 44 0 0 1 348 314 H194 V367 A33 33 0 0 1 128 367 V176 A44 44 0 0 1 172 132 Z"
      />
    </svg>
  );
}
