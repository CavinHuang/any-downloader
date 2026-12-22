// Virtual positioning and rendered rows must use the same height.
export function taskRowHeight(compact: boolean, narrow: boolean) {
  if (narrow) return compact ? 88 : 104;
  return compact ? 68 : 86;
}
