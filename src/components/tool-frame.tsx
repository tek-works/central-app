/**
 * A tool's screens: a sandboxed frame with an opaque origin and the bridge to
 * it (docs/contract.md, "What the UI does with a tool frame").
 */
import { Unplug } from 'lucide-react'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'

import { messageOf } from '~/lib/ipc'
import { events, ipc } from '~/lib/ipc/commands'
import type { InstalledTool, ToolSession } from '~/lib/ipc/schemas'
import { createBridge, type Bridge } from '~/lib/tools/bridge'
import { forFrame } from '~/lib/tools/describe'
import { Button, EmptyState, Loading } from './ui'

/** What a frame is told about the look of the app. */
function currentTheme() {
    const root = document.documentElement
    return {
        theme: root.dataset.theme === 'light' ? 'light' : 'dark',
        scale: (parseFloat(root.style.fontSize) || 16) / 16,
    }
}

const currentVisibility = () => ({ visible: document.visibilityState === 'visible' })

function Frame({
    session,
    name,
    onLeft,
}: {
    session: ToolSession
    name: string
    /** The frame loaded a second document. */
    onLeft: () => void
}) {
    const frame = useRef<HTMLIFrameElement>(null)
    const bridge = useRef<Bridge | null>(null)
    const loads = useRef(0)

    useLayoutEffect(() => {
        const peer = frame.current?.contentWindow
        if (!peer) return
        const current = createBridge({
            peer,
            sessionId: session.sessionId,
            call: ipc.toolCall,
        })
        bridge.current = current
        const onMessage = (event: MessageEvent) => current.receive(event)
        window.addEventListener('message', onMessage)

        // The theme is applied to the document element by the settings provider.
        let told = JSON.stringify(currentTheme())
        const observer = new MutationObserver(() => {
            const next = currentTheme()
            if (JSON.stringify(next) === told) return
            told = JSON.stringify(next)
            current.emit('theme', next)
        })
        observer.observe(document.documentElement, {
            attributeFilter: ['data-theme', 'style'],
        })
        const onVisibility = () => current.emit('visibility', currentVisibility())
        document.addEventListener('visibilitychange', onVisibility)
        const stop = events.toolEvent((event) => {
            if (forFrame(event, session)) current.emit(event.event, event.data)
        })

        return () => {
            current.close()
            stop()
            observer.disconnect()
            document.removeEventListener('visibilitychange', onVisibility)
            window.removeEventListener('message', onMessage)
        }
    }, [session])

    return (
        <iframe
            ref={frame}
            title={name}
            // Exactly this: never `allow-same-origin`, no `allow`, never `srcdoc`.
            sandbox="allow-scripts"
            src={session.url}
            referrerPolicy="no-referrer"
            className="size-full border-0"
            onLoad={() => {
                loads.current += 1
                if (loads.current > 1) {
                    // The same window now holds a document nobody opened.
                    bridge.current?.close()
                    onLeft()
                    return
                }
                bridge.current?.emit('theme', currentTheme())
                bridge.current?.emit('visibility', currentVisibility())
            }}
        />
    )
}

type State =
    | { kind: 'opening' }
    | { kind: 'open'; session: ToolSession }
    | { kind: 'left' }
    | { kind: 'failed'; message: string }

/** One session from mount to unmount; remount (by key) for a new one. */
function Session({ tool, onRetry }: { tool: InstalledTool; onRetry: () => void }) {
    const [state, setState] = useState<State>({ kind: 'opening' })
    const sessionId = useRef<string | null>(null)

    const closeSession = () => {
        const id = sessionId.current
        sessionId.current = null
        if (id) ipc.toolClose(id).catch(() => {})
    }

    useEffect(() => {
        let live = true
        ipc.toolOpen(tool.id).then(
            (session) => {
                if (!live) {
                    ipc.toolClose(session.sessionId).catch(() => {})
                    return
                }
                sessionId.current = session.sessionId
                setState({ kind: 'open', session })
            },
            (err: unknown) => {
                if (live) setState({ kind: 'failed', message: messageOf(err) })
            }
        )
        return () => {
            live = false
            closeSession()
        }
    }, [tool.id])

    if (state.kind === 'opening') return <Loading label={`Opening ${tool.name}…`} />
    if (state.kind === 'open') {
        return (
            <Frame
                key={state.session.sessionId}
                session={state.session}
                name={tool.name}
                onLeft={() => {
                    closeSession()
                    setState({ kind: 'left' })
                }}
            />
        )
    }
    return (
        <div role="alert" className="p-4">
            <EmptyState
                icon={Unplug}
                title={
                    state.kind === 'left'
                        ? `${tool.name} left its page`
                        : `${tool.name} could not be opened`
                }
                action={<Button onClick={onRetry}>Reload</Button>}
            >
                {state.kind === 'left'
                    ? 'It was stopped. Reload to start it again.'
                    : state.message}
            </EmptyState>
        </div>
    )
}

export function ToolFrame({ tool }: { tool: InstalledTool }) {
    const [attempt, setAttempt] = useState(0)
    return <Session key={attempt} tool={tool} onRetry={() => setAttempt((n) => n + 1)} />
}
