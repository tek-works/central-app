import { describe, expect, it } from 'vitest'

import { append, MAX_TEXT, recall, remember, type Entry } from './transcript'

describe('console transcript', () => {
    it('joins output of one stream and keeps commands apart', () => {
        let entries: Entry[] = []
        entries = append(entries, 'command', 'whoami')
        entries = append(entries, 'command', 'whoami')
        entries = append(entries, 'stdout', 'a\n')
        entries = append(entries, 'stdout', 'b\n')
        entries = append(entries, 'stderr', 'c\n')

        expect(entries.map((e) => e.text)).toEqual(['whoami', 'whoami', 'a\nb\n', 'c\n'])
        expect(new Set(entries.map((e) => e.id)).size).toBe(4)
    })

    it('is bounded', () => {
        let entries = append([], 'command', 'x')
        entries = append(entries, 'stdout', 'y'.repeat(MAX_TEXT + 10))

        expect(entries).toHaveLength(1)
        expect(entries[0]?.text).toHaveLength(MAX_TEXT)
    })

    it('recalls earlier lines', () => {
        const history = remember(remember(remember([], 'a'), 'b'), 'a')
        expect(history).toEqual(['b', 'a'])

        expect(recall(history, -1, 1)).toEqual({ at: 0, line: 'a' })
        expect(recall(history, 0, 1)).toEqual({ at: 1, line: 'b' })
        expect(recall(history, 1, 1)).toEqual({ at: 1, line: 'b' })
        expect(recall(history, 0, -1)).toEqual({ at: -1, line: '' })
    })
})
