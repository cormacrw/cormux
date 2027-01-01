/**
 * Runs `work` once however many times it's asked for while running, then once more if anything
 * asked during it, so the last caller's request always sees fresh data.
 */
export function coalesce(work: () => Promise<void>): () => Promise<void> {
  let running: Promise<void> | null = null
  let again = false

  async function loop() {
    try {
      do {
        again = false
        await work()
      } while (again)
    } finally {
      // In the same tick as the last check of `again`: a `.finally()` a tick later left a
      // window where a caller got the finished run and its request was dropped.
      running = null
    }
  }

  return () => {
    if (running) {
      again = true
      return running
    }
    running = loop()
    return running
  }
}
