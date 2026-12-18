import { useId } from "react";

/** Tamurt's mark: an envelope whose top is a snowy mountain ridge, with desert dunes. No background. */
export function Logo({ size = 28 }: { size?: number }) {
  const id = useId().replace(/:/g, "");
  return (
    <svg width={size} height={size} viewBox="24 60 464 340" aria-label="Tamurt" role="img">
      <defs>
      <linearGradient id={`${id}d`} x1="0" y1="1" x2="1" y2="0">
      <stop offset="0" stopColor="#F4A043"/>
      <stop offset="1" stopColor="#E06E1E"/>
      </linearGradient>
      <linearGradient id={`${id}d2`} x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stopColor="#CC5A1C"/>
      <stop offset="1" stopColor="#963512"/>
      </linearGradient>
      <linearGradient id={`${id}s`} x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stopColor="#F7EDDA"/>
      <stop offset="1" stopColor="#EAD2AA"/>
      </linearGradient>
      <clipPath id={`${id}c`}>
      <path d="M40 196 L150 96 L216 154 L330 82 L472 196 V354 Q472 384 442 384 H70 Q40 384 40 354 Z"/>
      </clipPath>
      </defs>
      <g clipPath={`url(#${id}c)`}>
      <rect x="30" y="70" width="452" height="330" fill="#0F3D38"/>
      <path d="M150 96 L216 154 L190 172 L150 124 Z" fill="#17534A"/>
      <path d="M330 82 L472 196 L472 230 L330 112 Z" fill="#17534A"/>
      <path d="M40 196 L150 96 L216 154 L330 82 L472 196 L472 210 L372 126 L352 136 L330 114 L300 138 L282 128 L216 168 L182 142 L166 152 L150 132 L134 148 L120 138 L40 210 Z" fill="#F7EDDA"/>
      <path d="M40 214 L226 302 L40 384 Z" fill={`url(#${id}s)`}/>
      <path d="M76 384 C180 300 300 222 472 204 V384 Z" fill={`url(#${id}d)`}/>
      <path d="M296 384 C352 302 414 254 472 242 V384 Z" fill={`url(#${id}d2)`}/>
      <path d="M96 384 C222 326 338 318 440 384 Z" fill={`url(#${id}s)`}/>
      </g>
    </svg>
  );
}
