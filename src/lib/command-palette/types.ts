export type PaletteIcon =
  | 'findings'
  | 'pull'
  | 'restart'
  | 'run'
  | 'settings'
  | 'stop'
  | 'thread'
  | 'usage'
  | 'workspace'

export type PaletteReference = { name: string; url: string }

export type PaletteCommand = {
  id: string
  group: string
  label: string
  meta?: string
  kbd?: string
  /**
   * What a query can also find this by, without it being shown: a thread's references (the PRs,
   * tickets and docs its agent pinned). The one a query matched shows under the label.
   */
  references?: PaletteReference[]
  icon?: PaletteIcon
  /** Listed before anything is typed, among the core actions. */
  core?: boolean
  /** Listed before anything is typed, as a recent thread: 0 is the latest. */
  recentRank?: number
  run: () => void
}
