import { describe, expect, it } from 'vitest'

import { findTool, tools } from './registry'

describe('tool registry', () => {
    it('has unique, URL-safe ids', () => {
        const ids = tools.map((tool) => tool.id)
        expect(new Set(ids).size).toBe(ids.length)
        for (const id of ids) expect(id).toMatch(/^[a-z0-9-]+$/)
    })

    it('finds nothing for an unknown id', () => {
        expect(findTool('nope')).toBeUndefined()
    })
})
