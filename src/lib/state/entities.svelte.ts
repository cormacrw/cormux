import { groupBy } from '$lib/group-by'
import type { EntityRow } from '$lib/ipc/bindings'
import { reuseRows } from './reuse-rows'
import { onSnapshot } from '$lib/core/sync'

const NO_ENTITIES: EntityRow[] = []

/** What agents pinned to their threads with `attach_entity`, from the snapshot. */
export class EntitiesStore {
  items = $state.raw<EntityRow[]>([])

  private readonly byThread = $derived(
    groupBy(this.items, (row) => row.threadId),
  )

  hydrate(items: EntityRow[]) {
    this.items = reuseRows(this.items, items, (row) => String(row.id))
  }

  /** The thread's entities, oldest first; the same array until the list changes. */
  forThread(threadId: string): EntityRow[] {
    return this.byThread.get(threadId) ?? NO_ENTITIES
  }
}

export const entities = new EntitiesStore()

onSnapshot((snapshot) => entities.hydrate(snapshot.persisted.entities))
