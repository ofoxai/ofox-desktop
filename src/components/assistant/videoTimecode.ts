/** Milliseconds on the script and reference tracks, whole seconds on shot cards. */
export function videoTimecode(ms: number, precise = true) {
  const minutes = String(Math.floor(ms / 60000)).padStart(2, "0");
  const seconds = String(Math.floor(ms / 1000) % 60).padStart(2, "0");
  const fraction = precise ? "." + String(ms % 1000).padStart(3, "0") : "";
  return minutes + ":" + seconds + fraction;
}
