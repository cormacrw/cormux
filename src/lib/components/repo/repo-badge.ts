/**
 * The letter badge a repo shows until it has a thumbnail. Its colour comes from the name the
 * same way as the iPhone app's `RepoBadge`, so a repo looks the same on both: keep the hash
 * and the palette's order in step with `ios/Cormux/Views/ThreadListView.swift`.
 */
const PALETTE = [
  '#30b0c7', // teal
  '#5856d6', // indigo
  '#ff2d55', // pink
  '#ff9500', // orange
  '#34c759', // green
  '#007aff', // blue
  '#af52de', // purple
  '#a2845e', // brown
] as const

export function badgeColor(name: string): string {
  let sum = 0
  for (const char of name)
    sum = (sum * 31 + (char.codePointAt(0) ?? 0)) & 0xffff
  return PALETTE[sum % PALETTE.length] ?? PALETTE[0]
}

/** The name's first character, upper-cased; '' for no name. */
export function badgeLetter(name: string): string {
  const [first] = name
  return first ? first.toUpperCase() : ''
}
