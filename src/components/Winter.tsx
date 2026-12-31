import { useEffect, useState } from "react";
import "./winter.css";

const FLAG = "https://raw.githubusercontent.com/laciodanya/easyzapret/refs/heads/seasonal/snow.json";
const REFRESH = 5 * 60_000;

export async function readSnowFlag(signal: AbortSignal): Promise<boolean> {
  const response = await fetch(FLAG, {
    signal,
    cache: "no-store",
    credentials: "omit",
    referrerPolicy: "no-referrer",
    redirect: "error",
  });
  if (!response.ok) return false;
  const config: unknown = await response.json();
  return typeof config === "object" && config !== null && "snow" in config && config.snow === true;
}

export function useWinter() {
  const [enabled, setEnabled] = useState(false);
  useEffect(() => {
    let timer: number;
    let request: AbortController | undefined;
    let nextCheck = 0;
    let disposed = false;
    const refresh = async () => {
      clearTimeout(timer);
      if (document.hidden || request) return;
      if (Date.now() >= nextCheck) {
        request = new AbortController();
        const timeout = window.setTimeout(() => request?.abort(), 8000);
        const snow = await readSnowFlag(request.signal).catch(() => false);
        clearTimeout(timeout);
        request = undefined;
        if (disposed) return;
        setEnabled(snow);
        nextCheck = Date.now() + REFRESH;
      }
      timer = window.setTimeout(refresh, Math.max(0, nextCheck - Date.now()));
    };
    void refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      disposed = true;
      request?.abort();
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, []);
  return enabled;
}

// Keep positions stable across status refreshes and start mid-fall.
const flakes = Array.from({ length: 83 }, (_, i) => {
  const depth = ((i * 47) % 67) / 67;
  const duration = 14 + depth * 20;
  const crystal = i % 13 === 4;
  const size = crystal ? 10 + depth * 4 : 4.6 - depth * 3.2;
  return (
    <span
      key={i}
      className={crystal ? "ez-crystal" : undefined}
      style={{
        left: `${(i * 61.8034) % 100}%`,
        width: size,
        height: size,
        opacity: 0.84 - depth * 0.55,
        animationDuration: `${duration}s`,
        animationDelay: `-${duration * ((i * 0.41421) % 1)}s`,
      }}
    >
      {crystal && (
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
          {[0, 60, 120].map((angle) => (
            <path key={angle} transform={`rotate(${angle} 12 12)`} d="M12 1V23M9 4L12 7L15 4M9 20L12 17L15 20" />
          ))}
        </svg>
      )}
    </span>
  );
});

export function Snowfall() {
  return <div aria-hidden className="ez-snowfall">{flakes}</div>;
}

export function SnowCap({ flat = false, small = false, flip = false }) {
  return flat ? (
    <svg aria-hidden className="ez-snow-cap" viewBox="0 0 256 16">
      <path d="M4 13Q5 6 14 6Q24 1 36 5C51 5 54 8 68 6Q75 3 84 6T107 8C123 8 126 5 137 7Q148 9 166 7Q180 2 192 5C207 6 221 1 234 5Q248 4 252 13Q242 9 236 11L226 11Q221 16 215 11Q192 9 175 11C156 12 149 9 123 11Q94 10 76 11Q55 10 47 12Q42 16 36 12Q31 10 22 11Q11 10 4 13Z"/>
    </svg>
  ) : (
    <svg aria-hidden className="ez-snow-cap" data-small={small} data-flip={flip} viewBox="0 0 128 35">
      <path d="M13 33Q14 23 23 19Q24 13 34 12Q42 3 55 5Q64 0 74 5Q87 3 93 11Q102 11 106 18Q114 21 115 31Q110 26 104 25Q99 26 94 20Q89 16 86 23Q82 29 79 19C76 13 66 16 61 14Q50 12 43 18Q36 22 33 20Q25 23 24 29Q20 36 18 29Z"/>
      <circle cx="27" cy="8" r="1.7" />
      <circle cx="102" cy="6" r="1.2" />
    </svg>
  );
}
