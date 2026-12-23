/** Settings for a short expand; none at all when the person asked for less motion. */
export function motion() {
  return { duration: matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 140 };
}
