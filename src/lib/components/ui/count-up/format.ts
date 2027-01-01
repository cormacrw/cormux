/**
 * Formats the numbers a count passes through. The `Intl.NumberFormat` is built once here, not
 * on every animation frame: building one is far slower than using it.
 */
export function countFormatter(
  decimals: number,
  separator: string,
): (value: number) => string {
  const format = new Intl.NumberFormat('en-US', {
    useGrouping: !!separator,
    minimumFractionDigits: decimals,
    maximumFractionDigits: decimals,
  })
  return (value) => {
    const formatted = format.format(value)
    return separator ? formatted.replace(/,/g, separator) : formatted
  }
}
