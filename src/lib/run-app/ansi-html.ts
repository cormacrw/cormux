import Anser from 'anser'

// Escaping keeps no state, so one instance serves every line. Colouring does keep state
// (colours carry from one call to the next), so each coloured line gets a fresh one.
const escaper = new Anser()

export function ansiLineToHtml(line: string): string {
  // ansiToHtml does not escape, so escape first or app output becomes markup.
  const escaped = escaper.escapeForHtml(line)
  // Anser only acts on `ESC [`; without an ESC the escaped text is already its output, and
  // most lines have none. This skips building a 256-colour palette per line.
  return line.includes('\u001b') ? Anser.ansiToHtml(escaped) : escaped
}
