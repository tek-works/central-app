import { describe, expect, it } from 'vitest'

import { MAX_TEXT, append, fitLine, recall, remember, type Entry } from './transcript'

describe('the command line', () => {
    const bytes = (text: string) => new TextEncoder().encode(text).length

    it('is limited by bytes, not by characters', () => {
        expect(fitLine('a'.repeat(5000))).toHaveLength(4096)
        expect(bytes(fitLine('é'.repeat(4000)))).toBe(4096)
        // Never half of a character.
        const emoji = fitLine('a' + '\u{1F600}'.repeat(2000))
        expect(bytes(emoji)).toBe(4093)
        expect(emoji.endsWith('\u{1F600}')).toBe(true)
        expect(fitLine('short ✓')).toBe('short ✓')
    })
})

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
