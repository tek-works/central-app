/**
 * The Console's session, kept outside the page so that output and a running
 * command survive moving to another screen.
 */
import { useSyncExternalStore } from 'react'

import { messageOf } from '~/lib/ipc'
import { events, ipc } from '~/lib/ipc/commands'
import { append, remember, type Entry, type Kind } from './transcript'

type State = { entries: Entry[]; history: string[]; running: boolean }

let state: State = { entries: [], history: [], running: false }
let listening = false
const listeners = new Set<() => void>()

function set(next: Partial<State>) {
    state = { ...state, ...next }
    for (const listener of listeners) listener()
}

const write = (kind: Kind, text: string) =>
    set({ entries: append(state.entries, kind, text) })

function subscribe(listener: () => void) {
    // Once, for the life of the window.
    if (!listening) {
        listening = true
        events.consoleOutput(({ stream, text }) => write(stream, text))
    }
    listeners.add(listener)
    return () => listeners.delete(listener)
}

export const useConsole = () => useSyncExternalStore(subscribe, () => state)

export const clearConsole = () => set({ entries: [] })

export const cancelCommand = () => {
    ipc.consoleCancel().catch((err: unknown) => write('note', messageOf(err)))
}

export async function runCommand(line: string): Promise<void> {
    if (state.running || !line.trim()) return
    if (line.trim() === 'clear') {
        clearConsole()
        return
    }

    set({ history: remember(state.history, line), running: true })
    write('command', line.trim().replace(/^twc(\s+|$)/, ''))

    try {
        const result = await ipc.consoleRun(line)
        if (result.cancelled) write('note', 'Stopped.')
        else if (result.timedOut) write('note', 'Stopped: it ran for too long.')
        else if (result.truncated) write('note', 'Stopped: too much output.')
        else if (result.exitCode !== 0) {
            write('note', `Exit code ${result.exitCode ?? 'unknown'}`)
        }
    } catch (err) {
        write('note', messageOf(err))
    } finally {
        set({ running: false })
    }
}
