import { ipcErrorSchema } from './schemas'

export class IpcError extends Error {
    readonly code: string

    constructor(code: string, message: string) {
        super(message)
        this.name = 'IpcError'
        this.code = code
    }
}

/** A rejection that is not `{ code, message }` is a bug; its detail stays off screen. */
export function toIpcError(raw: unknown): IpcError {
    const parsed = ipcErrorSchema.safeParse(raw)
    if (parsed.success) return new IpcError(parsed.data.code, parsed.data.message)
    console.error('[ipc] unrecognised rejection', raw)
    return new IpcError('internal', 'Something went wrong. See Settings, Logs.')
}

export function messageOf(err: unknown): string {
    return err instanceof IpcError ? err.message : 'Something went wrong.'
}
