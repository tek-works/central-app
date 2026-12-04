import { describe, expect, it } from 'vitest'

import { clampScale, resolveTheme } from './theme'

describe('appearance', () => {
    it('follows the OS only for the system theme', () => {
        expect(resolveTheme('system', true)).toBe('dark')
        expect(resolveTheme('system', false)).toBe('light')
        expect(resolveTheme('dark', false)).toBe('dark')
        expect(resolveTheme('light', true)).toBe('light')
    })

    it('keeps the scale within the contract', () => {
        expect(clampScale(0.1)).toBe(0.8)
        expect(clampScale(9)).toBe(1.5)
        expect(clampScale(1.1500000001)).toBe(1.15)
    })
})
