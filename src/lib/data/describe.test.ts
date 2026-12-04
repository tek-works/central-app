import { describe, expect, it } from 'vitest'

import { describeCoverage, formatDuration } from './describe'

describe('coverage', () => {
    it('never calls an unwatched stretch healthy', () => {
        expect(describeCoverage({ since: null, gaps: [] })).toBe(
            'No monitoring recorded.'
        )
        const since = '2026-12-02T10:00:00Z'
        expect(describeCoverage({ since, gaps: [] })).toBe('Monitored without gaps.')
        expect(
            describeCoverage({
                since,
                gaps: [{ from: since, to: '2026-12-02T13:10:00Z' }],
            })
        ).toContain('Not monitored for 3 h 10 min (1 gap)')
    })

    it('formats durations', () => {
        expect(formatDuration(10_000)).toBe('1 min')
        expect(formatDuration(7_200_000)).toBe('2 h')
    })
})
