/**
 * Update state, outside React so the scheduling rules can be tested.
 * It checks, and installs when the user presses Install. It never restarts the
 * app: automatic installing, restart included, is Rust's (opted in only).
 */
import type { UpdateAuto, UpdateProgress, UpdateStatus } from '../ipc/schemas'

export const CHECK_EVERY_MS = 6 * 60 * 60 * 1000

export type UpdateState = {
    status: UpdateStatus | null
    checking: boolean
    installing: boolean
    /** Of the download in progress, when its size is known. */
    percent: number | null
    /** Version on disk (or downloaded) waiting for a restart. */
    installed: string | null
    checkError: string | null
    installError: string | null
    checkedAt: string | null
    /** The version whose notice was closed. A newer one shows again. */
    dismissed: string | null
    /** What an automatic update last reported. */
    auto: UpdateAuto | null
}

export type UpdateDeps = {
    check: () => Promise<UpdateStatus>
    install: () => Promise<unknown>
    /** Remember the closed notice across restarts. */
    dismiss: (version: string) => Promise<unknown>
    describe: (error: unknown) => string
}

const INITIAL: UpdateState = {
    status: null,
    checking: false,
    installing: false,
    percent: null,
    installed: null,
    checkError: null,
    installError: null,
    checkedAt: null,
    dismissed: null,
    auto: null,
}

export type Banner =
    | { kind: 'none' }
    /** Installing by itself; the app will restart. Shown even if dismissed. */
    | { kind: 'auto'; version: string; percent: number | null }
    | { kind: 'ready'; version: string }
    | { kind: 'installing'; version: string; percent: number | null }
    | { kind: 'failed'; version: string; message: string | null }
    | { kind: 'available'; version: string }

/** What the notice at the top says. */
export function bannerFor(state: UpdateState): Banner {
    const { status, auto, installed, installing, percent, dismissed } = state
    const offered = status?.available ? status.version : null
    const running =
        auto?.stage === 'installing' || (!auto && status?.auto === 'installing')
    const autoVersion = auto?.version ?? offered
    if (running && autoVersion) return { kind: 'auto', version: autoVersion, percent }

    const failed = auto?.stage === 'failed' ? auto : null
    const version = installed ?? failed?.version ?? offered
    if (!version) return { kind: 'none' }
    if (installing) return { kind: 'installing', version, percent }
    if (dismissed === version) return { kind: 'none' }
    if (installed) return { kind: 'ready', version }
    if (failed) return { kind: 'failed', version, message: failed.message }
    if (state.installError) {
        return { kind: 'failed', version, message: state.installError }
    }
    if (status?.auto === 'blocked') return { kind: 'failed', version, message: null }
    return { kind: 'available', version }
}

export function createUpdateController(deps: UpdateDeps) {
    let state = INITIAL
    // Bumped by `reset`, so a reply for the old channel is dropped.
    let generation = 0
    let running: Promise<void> | null = null
    const listeners = new Set<() => void>()

    const set = (change: Partial<UpdateState>) => {
        state = { ...state, ...change }
        listeners.forEach((listener) => listener())
    }

    const install = async (): Promise<void> => {
        const target = state.status
        if (!target?.available || !target.canInstall || state.installing) return
        const version = target.version ?? ''
        if (state.installed === version) return
        set({ installing: true, percent: null, installError: null, auto: null })
        try {
            await deps.install()
            // Asked for, so the "restart to finish" notice shows.
            set({ installing: false, installed: version, dismissed: null })
        } catch (err) {
            set({
                installing: false,
                installError: deps.describe(err),
                dismissed: null,
            })
        }
    }

    const runCheck = async (mine: number) => {
        set({ checking: true, checkError: null })
        try {
            const status = await deps.check()
            if (mine !== generation) return
            set({
                checking: false,
                status,
                installError: null,
                dismissed: status.dismissed ? status.version : state.dismissed,
                checkedAt: new Date().toISOString(),
            })
        } catch (err) {
            if (mine !== generation) return
            set({ checking: false, checkError: deps.describe(err) })
        }
    }

    const check = (): Promise<void> => {
        if (state.installing) return Promise.resolve()
        if (running) return running
        const current: Promise<void> = runCheck(generation).finally(() => {
            if (running === current) running = null
        })
        running = current
        return current
    }

    return {
        check,
        install,
        dismiss: () => {
            const banner = bannerFor(state)
            if (banner.kind === 'none' || banner.kind === 'auto') return
            set({ dismissed: banner.version })
            deps.dismiss(banner.version).catch((err: unknown) => {
                console.error('[update] could not remember the dismissal', err)
            })
        },
        progress: ({ percent }: UpdateProgress) => set({ percent }),
        auto: (event: UpdateAuto) =>
            set({
                auto: event.stage === 'idle' ? null : event,
                percent: null,
                // Called off: the check's "installing" no longer holds.
                status:
                    event.stage === 'idle' && state.status
                        ? { ...state.status, auto: 'none' }
                        : state.status,
                // A failure is news even if the version's notice was closed.
                dismissed: event.stage === 'failed' ? null : state.dismissed,
            }),
        reset: () => {
            generation += 1
            running = null
            set({
                ...INITIAL,
                installing: state.installing,
                installed: state.installed,
                auto: state.auto,
            })
        },
        getState: () => state,
        subscribe: (listener: () => void) => {
            listeners.add(listener)
            return () => void listeners.delete(listener)
        },
    }
}

export type UpdateController = ReturnType<typeof createUpdateController>

/** On launch and every 6h. Returns the stop function. */
export function scheduleChecks(controller: Pick<UpdateController, 'check'>): () => void {
    void controller.check()
    const timer = setInterval(() => void controller.check(), CHECK_EVERY_MS)
    return () => clearInterval(timer)
}
