/** Is `a` a newer version than `b`? (`1.10.0` > `1.9.3`; what is not numbers is left out.) */
export function newer(a: string, b: string): boolean {
  const n = (v: string) => v.split(/[.+-]/).map((p) => parseInt(p, 10)).filter((x) => Number.isFinite(x));
  const [x, y] = [n(a), n(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const d = (x[i] ?? 0) - (y[i] ?? 0);
    if (d !== 0) return d > 0;
  }
  return false;
}
