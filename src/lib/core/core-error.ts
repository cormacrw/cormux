import type { CoreError } from '$lib/ipc'

/** How many conflicting files a conflict toast names before it sums up the rest. */
const NAMED_CONFLICTS = 3

/** Human-readable text for a core error; GitConflict carries an object, not a string. */
export function coreErrorText(
  error: CoreError,
  fallback = 'Something went wrong',
) {
  if (error.kind === 'GitConflict') return conflictText(error.message.paths)
  return error.message || fallback
}

/** A pull that conflicts is backed out, so the text says what conflicted and that nothing merged. */
function conflictText(paths: string[] = []) {
  const named = paths.slice(0, NAMED_CONFLICTS).join(', ')
  const rest = paths.length - NAMED_CONFLICTS
  const files = rest > 0 ? `${named} and ${rest} more` : named
  return `Pull conflicts in ${files || 'some files'}. Nothing was merged.`
}
