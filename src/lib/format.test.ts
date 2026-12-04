import { describe, expect, it } from 'vitest'

import { formatCents, formatDate, formatTerm } from './format'

describe('format', () => {
    it('formats cents as dollars', () => {
        expect(formatCents(123456, 'en-US')).toBe('$1,234.56')
        expect(formatCents(-500, 'en-US')).toBe('-$5.00')
    })

    it('handles missing and invalid dates', () => {
        expect(formatDate(null)).toBe('—')
        expect(formatDate('nonsense')).toBe('—')
        expect(formatDate('2026-03-05T12:00:00Z', 'en-US')).toBe('Mar 5, 2026')
    })

    it('names terms', () => {
        expect(formatTerm('MONTH', 1)).toBe('Monthly')
        expect(formatTerm('YEAR', null)).toBe('Yearly')
        expect(formatTerm('MONTH', 3)).toBe('Every 3 months')
        expect(formatTerm(null, null)).toBeNull()
    })
})
