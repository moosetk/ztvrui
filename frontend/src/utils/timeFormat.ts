const pad = (value: number) => String(value).padStart(2, '0')

/** Local time as `YYYY-MM-DD HH:mm:ss`. */
export function formatAbsoluteTime(timestamp: number): string {
  const date = new Date(timestamp)
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  )
}

const RELATIVE_UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['year', 365 * 24 * 60 * 60 * 1000],
  ['month', 30 * 24 * 60 * 60 * 1000],
  ['week', 7 * 24 * 60 * 60 * 1000],
  ['day', 24 * 60 * 60 * 1000],
  ['hour', 60 * 60 * 1000],
  ['minute', 60 * 1000],
]

/** Human readable "time ago", e.g. `5 minutes ago` / `5 分钟前`. */
export function formatRelativeTime(timestamp: number, now: number, locale: string): string {
  const elapsed = Math.max(0, now - timestamp)
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: 'always' })
  for (const [unit, size] of RELATIVE_UNITS) {
    if (elapsed >= size) {
      return formatter.format(-Math.floor(elapsed / size), unit)
    }
  }
  return formatter.format(-Math.floor(elapsed / 1000), 'second')
}
