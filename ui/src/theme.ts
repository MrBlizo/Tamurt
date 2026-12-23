import type React from "react";

/** Accent colours: one for the light theme and a brighter one for the dark theme. */
export const ACCENTS: { key: string; name: string; light: string; dark: string }[] = [
  { key: "green", name: "Tamurt green", light: "#13695e", dark: "#4fbfae" },
  { key: "blue", name: "Blue", light: "#1f5fbf", dark: "#7fb0ff" },
  { key: "orange", name: "Dune orange", light: "#a84a0c", dark: "#f0a047" },
  { key: "violet", name: "Violet", light: "#5b3fa8", dark: "#b7a0f5" },
  { key: "rose", name: "Rose", light: "#a92e5c", dark: "#f095b8" },
  { key: "graphite", name: "Graphite", light: "#3b4658", dark: "#b9c2cf" },
];

/** Every tint in the app follows from the accent, so one choice changes all of them together. */
export function accentVars(key: string | undefined, dark: boolean): React.CSSProperties {
  const a = ACCENTS.find((x) => x.key === key);
  if (!a || a.key === "green") return {};
  const c = dark ? a.dark : a.light;
  const mix = (n: number, on: string) => `color-mix(in srgb, ${c} ${n}%, ${on})`;
  return {
    "--accent": c, "--accent2": mix(dark ? 72 : 68, dark ? "#ffffff" : "#05080d"), "--accent-soft": mix(dark ? 24 : 14, "var(--surface)"),
    "--accent-text": dark ? "#0b1015" : "#ffffff", "--sel": mix(dark ? 27 : 18, "var(--surface)"), "--sel-strong": c,
    ...(dark ? {} : { "--bg": mix(5, "#f3f4f6") }),
  } as React.CSSProperties;
}
