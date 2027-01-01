/** A part of one whole, in a `SplitBar`. */
export type Part = {
  name: string
  value: number
  color: string
  /** A light fill (yellow, amber) takes near-black text. */
  darkInk?: boolean
}

/** A row of a `BarList`. */
export type Bar = { name: string; value: number; color?: string }
