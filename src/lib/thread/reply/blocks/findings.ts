import { tag, type HiddenBlockDef } from '../block'

/** The tag Reviewers from older builds ended their replies with. */
export const FINDINGS_BLOCK_TAG = 'cormux-findings'

/**
 * Code review is gone, but threads from older builds still hold Reviewer replies ending in their
 * findings as JSON in this block, which the conversation never showed.
 */
export const findingsBlock: HiddenBlockDef<'findings'> = {
  kind: 'findings',
  match: tag(FINDINGS_BLOCK_TAG),
  hidden: true,
}
