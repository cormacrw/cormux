import type { TimelineItem, TimelineRow } from './timeline-types'

type ItemRow = Extract<TimelineRow, { kind: 'item' }>
type SpeakerRow = Extract<TimelineRow, { kind: 'speaker' }>

// An unchanged item keeps its row object, so rebuilding the rows doesn't re-run that row's template.
const itemRows = new WeakMap<TimelineItem, ItemRow>()
const speakerRows = new WeakMap<TimelineItem, SpeakerRow>()

function itemRow(item: TimelineItem): ItemRow {
  let row = itemRows.get(item)
  if (!row) {
    row = { kind: 'item', item }
    itemRows.set(item, row)
  }
  return row
}

function speakerRow(item: TimelineItem, model: string): SpeakerRow {
  const known = speakerRows.get(item)
  if (known?.model === model) return known
  const row: SpeakerRow = {
    kind: 'speaker',
    id: `speaker-${item.id}`,
    model,
    seq: item.seq,
    atMs: 'atMs' in item ? item.atMs : 0,
  }
  speakerRows.set(item, row)
  return row
}

/** The items, with a line naming the model and the time wherever the agent starts speaking. */
export function buildTimelineRows(
  items: TimelineItem[],
  model = '',
): TimelineRow[] {
  const rows: TimelineRow[] = []
  let agentSpeaking = false

  for (const item of items) {
    // App events sit between turns, so they neither start nor break an agent's turn.
    if (item.kind === 'event') {
      rows.push(itemRow(item))
      continue
    }
    // Reports reach the agent as a message from the user does, and it speaks again after them.
    const fromAgent = item.kind !== 'user' && item.kind !== 'reports'
    if (fromAgent && !agentSpeaking) {
      rows.push(speakerRow(item, model))
    }
    agentSpeaking = fromAgent
    rows.push(itemRow(item))
  }

  return rows
}
