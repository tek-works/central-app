import { describe, expect, it } from 'vitest'

import type { CatalogueTool, InstalledTool } from '../ipc/schemas'
import { frameKey, installBlock } from './describe'

const installed = (id: string, over: Partial<InstalledTool> = {}): InstalledTool => ({
    id,
    name: id,
    version: '1.0.0',
    summary: '',
    author: '',
    icon: null,
    access: 'free',
    enabled: true,
    disabledReason: null,
    permissions: [],
    addonFor: null,
    addons: [],
    updateVersion: null,
    dev: false,
    monitors: 0,
    category: null,
    ...over,
})

describe('installed tools', () => {
    it('replaces a frame when what it would load changes', () => {
        const tool = installed('base')
        const addon = installed('extra', { addonFor: 'base' })
        const plain = frameKey(tool, [tool])
        expect(frameKey(tool, [tool, installed('unrelated')])).toBe(plain)
        expect(frameKey(tool, [tool, { ...addon, enabled: false }])).toBe(plain)
        const extended = frameKey(tool, [tool, addon])
        expect(extended).not.toBe(plain)
        expect(frameKey(tool, [tool, { ...addon, version: '1.1.0' }])).not.toBe(extended)
        expect(frameKey({ ...tool, version: '2.0.0' }, [tool])).not.toBe(plain)
    })

    it('says why something cannot be installed', () => {
        const tool = {
            compatible: true,
            canDownload: false,
            access: 'premium',
            latest: { minAppVersion: '0.9.0' },
        } as CatalogueTool
        expect(installBlock(tool, false)).toContain('Sign in')
        expect(installBlock(tool, true)).toContain('does not include')
        expect(installBlock({ ...tool, canDownload: true }, false)).toBeNull()
        expect(installBlock({ ...tool, compatible: false }, true)).toContain('0.9.0')
    })
})
