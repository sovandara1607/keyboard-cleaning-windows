import { useEffect, useRef } from "react";
import type { WipePulse } from "../types";

interface Ripple {
  x: number;
  y: number;
  createdAt: number;
  maxRadius: number;
}

interface WipeRippleCanvasProps {
  enabled: boolean;
  dustCheck: boolean;
  lastWipe: WipePulse | null;
}

/**
 * Renders soft radial ripples across a 4x4 anonymous spatial grid whenever blocked
 * keyboard/mouse wipe events arrive. Never receives or displays key identities.
 */
export function WipeRippleCanvas({ enabled, dustCheck, lastWipe }: WipeRippleCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const ripplesRef = useRef<Ripple[]>([]);
  const lastSeqRef = useRef<number>(0);

  useEffect(() => {
    if (!enabled || !lastWipe || lastWipe.seq === lastSeqRef.current) return;
    lastSeqRef.current = lastWipe.seq;

    const zone = Math.abs(lastWipe.zone) % 16;
    const col = zone % 4;
    const row = Math.floor(zone / 4);
    const jitterX = (((lastWipe.seq * 37) % 100) / 100 - 0.5) * 0.14;
    const jitterY = (((lastWipe.seq * 53) % 100) / 100 - 0.5) * 0.14;

    ripplesRef.current.push({
      x: (col + 0.5) / 4 + jitterX,
      y: (row + 0.5) / 4 + jitterY,
      createdAt: performance.now(),
      maxRadius: 150 + ((lastWipe.seq * 19) % 70),
    });

    if (ripplesRef.current.length > 24) {
      ripplesRef.current.shift();
    }
  }, [enabled, lastWipe]);

  useEffect(() => {
    if (!enabled) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    let rafId = 0;
    const durationMs = 780;

    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      canvas.width = Math.floor(window.innerWidth * dpr);
      canvas.height = Math.floor(window.innerHeight * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };

    resize();
    window.addEventListener("resize", resize);

    const draw = (now: number) => {
      ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);

      ripplesRef.current = ripplesRef.current.filter((r) => now - r.createdAt < durationMs);

      for (const r of ripplesRef.current) {
        const t = (now - r.createdAt) / durationMs;
        const eased = 1 - Math.pow(1 - t, 3);
        const radius = 16 + eased * r.maxRadius;
        const alpha = (1 - t) * (dustCheck ? 0.18 : 0.28);

        ctx.beginPath();
        ctx.arc(r.x * window.innerWidth, r.y * window.innerHeight, radius, 0, Math.PI * 2);
        ctx.strokeStyle = `rgba(96, 205, 255, ${alpha.toFixed(3)})`;
        ctx.lineWidth = 1.5;
        ctx.stroke();
      }

      rafId = requestAnimationFrame(draw);
    };

    rafId = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(rafId);
      window.removeEventListener("resize", resize);
    };
  }, [enabled, dustCheck]);

  if (!enabled) return null;
  return <canvas ref={canvasRef} className="ripple-canvas" aria-hidden="true" />;
}
