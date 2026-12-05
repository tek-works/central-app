import { describe, expect, it } from 'vitest'

import type { CatalogueTool, InstalledTool } from '../ipc/schemas'
import { forFrame, frameKey, installBlock } from './describe'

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
    engine: false,
    captureSetup: false,
    captureCopy: null,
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

describe('events for frames', () => {
    const session = { sessionId: 's1', toolId: 'a', url: 'twtool://localhost/s1/' }
    const event = (toolId: string, sessionId: string | null) =>
        ({ toolId, sessionId, event: 'scan-progress', data: {} }) as const

    it('reach the tool, or only the session named', () => {
        expect(forFrame(event('a', null), session)).toBe(true)
        expect(forFrame(event('a', 's1'), session)).toBe(true)
        expect(forFrame(event('a', 's2'), session)).toBe(false)
        expect(forFrame(event('b', null), session)).toBe(false)
        expect(forFrame(event('b', 's1'), session)).toBe(false)
    })
})
