import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Download, Eraser, RefreshCw, Square, SquareTerminal } from 'lucide-react'
import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react'

import { Button, EmptyState, Loading, Notice, Page } from '~/components/ui'
import { cancelCommand, clearConsole, runCommand, useConsole } from '~/lib/console/store'
import { recall } from '~/lib/console/transcript'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { ConsoleStatus } from '~/lib/ipc/schemas'

const KEY = ['console']

export function Console() {
    const client = useQueryClient()
    const status = useQuery({ queryKey: KEY, queryFn: ipc.consoleStatus })
    const install = useMutation({
        mutationKey: KEY,
        mutationFn: ipc.consoleInstall,
        onSuccess: (next) => client.setQueryData(KEY, next),
    })

    if (status.data?.installed) {
        return <Terminal status={status.data} install={install} />
    }

    return (
        <Page title="Console">
            {status.isPending ? (
                <Loading />
            ) : status.error ? (
                <Notice tone="danger">{messageOf(status.error)}</Notice>
            ) : !status.data.supported ? (
                <EmptyState icon={SquareTerminal} title="Not available here">
                    There is no central-cli build for this computer.
                </EmptyState>
            ) : (
                <>
                    {install.error && (
                        <Notice tone="danger">{messageOf(install.error)}</Notice>
                    )}
                    <EmptyState
                        icon={SquareTerminal}
                        title="Install central-cli to use the Console"
                        action={
                            <Button
                                variant="primary"
                                icon={Download}
                                busy={install.isPending}
                                onClick={() => install.mutate()}
                            >
                                Install central-cli
                            </Button>
                        }
                    >
                        Downloads the latest stable release of <code>twc</code> from
                        GitHub and checks that TekWorks signed it. The Console runs only
                        that program.
                    </EmptyState>
                </>
            )}
        </Page>
    )
}

const TONES = {
    command: 'mt-2 font-semibold text-brand first:mt-0',
    stdout: '',
    stderr: 'text-danger',
    note: 'text-fg-dim italic',
}

function Terminal({
    status,
    install,
}: {
    status: ConsoleStatus
    install: ReturnType<typeof useMutation<ConsoleStatus, Error, void>>
}) {
    const { entries, history, running } = useConsole()
    const [line, setLine] = useState('')
    const at = useRef(-1)
    const output = useRef<HTMLDivElement>(null)
    const input = useRef<HTMLInputElement>(null)

    useEffect(() => {
        const box = output.current
        if (box) box.scrollTop = box.scrollHeight
    }, [entries])
    useEffect(() => input.current?.focus(), [])

    const submit = (event: FormEvent) => {
        event.preventDefault()
        if (running || !line.trim()) return
        at.current = -1
        setLine('')
        void runCommand(line)
    }

    const keys = (event: KeyboardEvent) => {
        if (event.key !== 'ArrowUp' && event.key !== 'ArrowDown') return
        event.preventDefault()
        const found = recall(history, at.current, event.key === 'ArrowUp' ? 1 : -1)
        at.current = found.at
        setLine(found.line)
    }

    return (
        <div className="flex h-full min-h-0 flex-col">
            <header className="flex h-11 shrink-0 items-center gap-2 border-b border-border px-4">
                <h1 className="truncate text-[0.9375rem]">Console</h1>
                <span className="mr-auto text-xs text-fg-dim">twc {status.version}</span>
                <Button
                    variant="ghost"
                    icon={RefreshCw}
                    busy={install.isPending}
                    disabled={running}
                    onClick={() => install.mutate()}
                >
                    Check for update
                </Button>
                <Button
                    variant="ghost"
                    icon={Eraser}
                    disabled={entries.length === 0}
                    onClick={clearConsole}
                >
                    Clear
                </Button>
            </header>

            {install.error && (
                <div className="px-4 pt-3">
                    <Notice tone="danger">{messageOf(install.error)}</Notice>
                </div>
            )}

            <div
                ref={output}
                role="log"
                aria-label="Output"
                tabIndex={0}
                className="selectable min-h-0 flex-1 overflow-auto px-4 py-3 font-mono text-xs leading-relaxed"
            >
                {entries.length === 0 && (
                    <p className="text-fg-dim">
                        This runs twc only; it is not a shell. twc signs in on its own,
                        apart from the app: type login. Type help to see every command.
                    </p>
                )}
                {entries.map((entry) => (
                    <pre
                        key={entry.id}
                        className={`font-mono break-words whitespace-pre-wrap ${TONES[entry.kind]}`}
                    >
                        {entry.kind === 'command' ? `twc ${entry.text}` : entry.text}
                    </pre>
                ))}
            </div>

            <form
                onSubmit={submit}
                className="flex shrink-0 items-center gap-2 border-t border-border px-4 py-2"
            >
                <span aria-hidden className="font-mono text-xs font-semibold text-brand">
                    twc
                </span>
                <input
                    ref={input}
                    value={line}
                    onChange={(event) => setLine(event.target.value)}
                    onKeyDown={keys}
                    aria-label="twc command"
                    placeholder={running ? 'Running…' : 'help'}
                    maxLength={4096}
                    autoComplete="off"
                    autoCapitalize="off"
                    autoCorrect="off"
                    spellCheck={false}
                    className="h-7 min-w-0 flex-1 rounded-md border border-border bg-surface px-2 font-mono text-xs"
                />
                {running ? (
                    <Button variant="danger" icon={Square} onClick={cancelCommand}>
                        Stop
                    </Button>
                ) : (
                    <Button type="submit" disabled={!line.trim()}>
                        Run
                    </Button>
                )}
            </form>
        </div>
    )
}
