/** Schedule work after the first paint in both desktop WebViews. */
export function scheduleIdle(work: () => void): () => void {
  if (typeof window.requestIdleCallback === "function") {
    const idle = window.requestIdleCallback(work, { timeout: 1500 });
    return () => window.cancelIdleCallback(idle);
  }
  const timer = window.setTimeout(work, 200);
  return () => window.clearTimeout(timer);
}
