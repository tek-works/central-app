/**
 * The typed boundary between React and Rust. This is the only module that
 * calls `invoke`, and every reply and event payload is parsed before use.
 */
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { z } from 'zod'

import { IpcError, toIpcError } from './error'

export { IpcError, messageOf } from './error'

export const inTauri = (): boolean => isTauri()

export async function call<S extends z.ZodType>(
    command: string,
    schema: S,
    args?: Record<string, unknown>
): Promise<z.output<S>> {
    let raw: unknown
    try {
        raw = await invoke(command, args)
    } catch (err) {
        throw toIpcError(err)
    }

    const parsed = schema.safeParse(raw)
    if (!parsed.success) {
        // Paths only: the value itself may be account data.
        console.error(
            `[ipc] ${command}: unexpected reply`,
            parsed.error.issues.map((i) => `${i.path.join('.')}: ${i.message}`)
        )
        throw new IpcError(
            'bad_response',
            `The app and its backend disagree about "${command}".`
        )
    }
    return parsed.data
}

/**
 * Listens for a Rust event. A payload that fails to parse is dropped: there is
 * no caller to throw to. Returns the (synchronous) unsubscribe.
 */
export function subscribe<S extends z.ZodType>(
    event: string,
    schema: S,
    onEvent: (payload: z.output<S>) => void
): () => void {
    let live = true
    const unlisten = listen(event, (message) => {
        if (!live) return
        const parsed = schema.safeParse(message.payload)
        if (parsed.success) onEvent(parsed.data)
        else console.error(`[ipc] ${event}: unexpected payload`)
    }).catch((err: unknown) => {
        console.error(`[ipc] could not listen for ${event}`, err)
        return () => {}
    })

    return () => {
        live = false
        void unlisten.then((stop) => stop())
    }
}
