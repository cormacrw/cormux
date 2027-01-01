/**
 * The chart colours, as CSS variables `UsageView.svelte` defines for light and dark. Categorical
 * slots go in this order and are never cycled: a split past its slots folds into `Other`.
 */
export const SERIES = [1, 2, 3, 4, 5, 6].map((slot) => `var(--viz-${slot})`)

export const OTHER = 'var(--viz-other)'

/** How a turn ended is a state, so it takes the status colours, with its name beside it. */
export const OUTCOME_COLORS: Record<string, string> = {
  completed: 'var(--viz-good)',
  interrupted: 'var(--viz-warning)',
  engine_exited: 'var(--viz-serious)',
  failed: 'var(--viz-critical)',
}

/** Efforts are ordered, so they step along one hue, lightest for the least. */
export function rampColor(index: number, count: number): string {
  const steps = ['--viz-ramp-1', '--viz-ramp-2', '--viz-ramp-3', '--viz-ramp-4']
  const at =
    count <= 1
      ? steps.length - 1
      : Math.round((index / (count - 1)) * (steps.length - 1))
  return `var(${steps[at]})`
}

export function seriesColor(index: number, name: string): string {
  return name === 'Other' ? OTHER : (SERIES[index] ?? OTHER)
}
