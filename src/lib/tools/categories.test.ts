import { describe, expect, it } from 'vitest'

import type { InstalledTool } from '~/lib/ipc/schemas'
import { categoryPath, groupTools } from './categories'

const tool = (name: string, category: string | null) =>
    ({ id: name.toLowerCase(), name, category }) as InstalledTool

describe('tool categories', () => {
    it('files tools by group and sub-group, with Other last', () => {
        const groups = groupTools([
            tool('Zed', null),
            tool('Trace', 'network/diagnostics'),
            tool('Ping', 'network/diagnostics'),
            tool('Scan', 'network'),
            tool('Audit', 'security/certificates'),
            tool('Odd', 'made-up'),
        ])

        expect(groups.map((g) => g.name)).toEqual([
            'Made up',
            'Network',
            'Security',
            'Other',
        ])
        const network = groups[1]!
        expect(network.tools.map((t) => t.name)).toEqual(['Scan'])
        expect(network.subs.map((s) => [s.key, s.tools.map((t) => t.name)])).toEqual([
            ['network/diagnostics', ['Ping', 'Trace']],
        ])
        expect(groups[3]!.tools.map((t) => t.name)).toEqual(['Zed'])
    })

    it('words a path', () => {
        expect(categoryPath('network/dns')).toBe('Network › DNS')
        expect(categoryPath(null)).toBe('Other')
    })
})
