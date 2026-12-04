import { afterEach, describe, expect, it, vi } from 'vitest'

import type { UpdateStatus } from '../ipc/schemas'
import {
    bannerFor,
    CHECK_EVERY_MS,
    createUpdateController,
    scheduleChecks,
} from './controller'

const found: UpdateStatus = {
    currentVersion: '0.1.0',
    available: true,
    version: '0.2.0',
    notes: null,
    date: null,
    canInstall: true,
    reason: null,
    dismissed: false,
    auto: 'none',
}

function setup(status: Partial<UpdateStatus> = {}) {
    const answer = { ...found, ...status }
    const deps = {
        check: vi.fn(() => Promise.resolve({ ...answer })),
        install: vi.fn(() => Promise.resolve(null)),
        dismiss: vi.fn(() => Promise.resolve(null)),
        describe: () => 'failed',
    }
    const controller = createUpdateController(deps)
    const banner = () => bannerFor(controller.getState())
    return { deps, controller, banner, answer }
}

describe('updates', () => {
    afterEach(() => void vi.useRealTimers())

    it('offers what it finds and installs only when asked', async () => {
        const { deps, controller, banner } = setup()
        await controller.check()
        expect(banner()).toEqual({ kind: 'available', version: '0.2.0' })
        expect(deps.install).not.toHaveBeenCalled()
        await controller.install()
        await controller.install()
        expect(deps.install).toHaveBeenCalledTimes(1)
        expect(banner()).toEqual({ kind: 'ready', version: '0.2.0' })
    })

    it('keeps a closed notice closed for that version only', async () => {
        const { deps, controller, banner, answer } = setup()
        await controller.check()
        controller.dismiss()
        expect(deps.dismiss).toHaveBeenCalledWith('0.2.0')
        await controller.check()
        expect(banner()).toEqual({ kind: 'none' })
        expect(controller.getState().status?.available).toBe(true)

        answer.version = '0.3.0'
        await controller.check()
        expect(banner()).toEqual({ kind: 'available', version: '0.3.0' })
    })

    it('honours a dismissal remembered from an earlier run', async () => {
        const { banner, controller } = setup({ dismissed: true })
        await controller.check()
        expect(banner()).toEqual({ kind: 'none' })
    })

    it('says an automatic install is running even if dismissed', async () => {
        const { deps, controller, banner } = setup({
            dismissed: true,
            auto: 'installing',
        })
        await controller.check()
        controller.progress({ version: '0.2.0', percent: 40 })
        expect(banner()).toEqual({ kind: 'auto', version: '0.2.0', percent: 40 })
        expect(deps.install).not.toHaveBeenCalled()

        controller.auto({ version: '0.2.0', stage: 'failed', message: 'cancelled' })
        expect(banner()).toMatchObject({ kind: 'failed', message: 'cancelled' })
        controller.dismiss()
        expect(banner()).toEqual({ kind: 'none' })
    })

    it('stops saying it is installing when that is called off', async () => {
        const { controller, banner } = setup({ auto: 'installing' })
        await controller.check()
        controller.auto({ version: '', stage: 'idle', message: null })
        expect(banner()).toEqual({ kind: 'available', version: '0.2.0' })
    })

    it('offers a manual install of a version automatic installing gave up on', async () => {
        const { controller, banner } = setup({ auto: 'blocked' })
        await controller.check()
        expect(banner()).toMatchObject({ kind: 'failed', version: '0.2.0' })
    })

    it('shares a check already in progress', async () => {
        const { deps, controller } = setup()
        await Promise.all([controller.check(), controller.check()])
        expect(deps.check).toHaveBeenCalledTimes(1)
    })

    it('drops the reply for a channel that was reset', async () => {
        const { controller } = setup()
        const first = controller.check()
        controller.reset()
        await first
        expect(controller.getState().status).toBeNull()
    })

    it('records failures', async () => {
        const { deps, controller, banner } = setup()
        deps.install.mockRejectedValueOnce(new Error('disk'))
        await controller.check()
        await controller.install()
        expect(controller.getState()).toMatchObject({
            installed: null,
            installing: false,
            installError: 'failed',
        })
        expect(banner().kind).toBe('failed')
    })

    it('checks on launch and every six hours', async () => {
        vi.useFakeTimers()
        const check = vi.fn(() => Promise.resolve())
        const stop = scheduleChecks({ check })
        expect(check).toHaveBeenCalledTimes(1)
        await vi.advanceTimersByTimeAsync(CHECK_EVERY_MS * 2)
        expect(check).toHaveBeenCalledTimes(3)
        stop()
        await vi.advanceTimersByTimeAsync(CHECK_EVERY_MS)
        expect(check).toHaveBeenCalledTimes(3)
    })
})
