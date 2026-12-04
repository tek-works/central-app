/** What the Console shows and remembers, as plain functions. */

export type Kind = 'command' | 'stdout' | 'stderr' | 'note'

export type Entry = { id: number; kind: Kind; text: string }

export const MAX_TEXT = 200_000
export const MAX_HISTORY = 100
/** Of a command line, in bytes of UTF-8, as Rust counts them. */
export const MAX_LINE_BYTES = 4096

/** The longest start of `line` that is within the limit, whole characters only. */
export function fitLine(line: string): string {
    // Every UTF-16 unit is at most 3 bytes.
    if (line.length * 3 <= MAX_LINE_BYTES) return line
    const into = new Uint8Array(MAX_LINE_BYTES)
    const { read } = new TextEncoder().encodeInto(line, into)
    return line.slice(0, read)
}

/**
 * Add text to the end. Output of the same stream joins the entry before it;
 * the oldest entries go once there is too much.
 */
export function append(entries: Entry[], kind: Kind, text: string): Entry[] {
    const last = entries.at(-1)
    const joins = last?.kind === kind && (kind === 'stdout' || kind === 'stderr')
    const next = joins
        ? [...entries.slice(0, -1), { ...last, text: last.text + text }]
        : [...entries, { id: (last?.id ?? 0) + 1, kind, text }]

    let size = next.reduce((sum, e) => sum + e.text.length, 0)
    while (size > MAX_TEXT && next.length > 1) size -= next.shift()?.text.length ?? 0

    return size > MAX_TEXT
        ? next.map((e) => ({ ...e, text: e.text.slice(-MAX_TEXT) }))
        : next
}

export function remember(history: string[], line: string): string[] {
    return [...history.filter((other) => other !== line), line].slice(-MAX_HISTORY)
}

/**
 * Step through earlier lines. `at` counts back from the newest; -1 is the line
 * being typed.
 */
export function recall(
    history: string[],
    at: number,
    by: 1 | -1
): { at: number; line: string } {
    const next = Math.max(-1, Math.min(history.length - 1, at + by))
    const line = next < 0 ? undefined : history[history.length - 1 - next]
    return { at: next, line: line ?? '' }
}
