import { Check, Copy, ExternalLink, LoaderCircle } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'

import { useAuth } from '~/lib/auth/context'
import { Mark } from './brand'
import { Button, Notice } from './ui'

function Frame({ children, onEscape }: { children: ReactNode; onEscape: () => void }) {
    const panel = useRef<HTMLDivElement>(null)

    useEffect(() => panel.current?.focus(), [])

    return (
        <div className="absolute inset-0 z-40 flex items-center justify-center overflow-auto bg-black/60 p-4">
            <div
                ref={panel}
                tabIndex={-1}
                role="dialog"
                aria-modal="true"
                aria-label="Sign in to TekWorks"
                onKeyDown={(event) => event.key === 'Escape' && onEscape()}
                className="m-auto flex w-full max-w-sm flex-col items-center gap-3 rounded-xl border border-border-strong bg-surface p-5 text-center shadow-2xl outline-none"
            >
                <Mark className="size-10" />
                <h2 className="text-base">Sign in to TekWorks</h2>
                {children}
            </div>
        </div>
    )
}

function Code({ code }: { code: string }) {
    const [copied, setCopied] = useState(false)

    useEffect(() => {
        if (!copied) return
        const timer = setTimeout(() => setCopied(false), 2000)
        return () => clearTimeout(timer)
    }, [copied])

    return (
        <div className="flex w-full flex-col items-center gap-2 rounded-lg border border-border bg-bg-alt py-3">
            <output
                aria-label="Sign-in code"
                className="selectable font-wordmark text-3xl font-bold tracking-[0.18em] text-brand"
            >
                {code}
            </output>
            <Button
                variant="ghost"
                icon={copied ? Check : Copy}
                onClick={() => {
                    navigator.clipboard.writeText(code).then(
                        () => setCopied(true),
                        () => setCopied(false)
                    )
                }}
            >
                {copied ? 'Copied' : 'Copy code'}
            </Button>
        </div>
    )
}

export function SignInDialog() {
    const { pending, failure, warning, start, cancel, reopenBrowser, dismissFailure } =
        useAuth()

    if (failure && !pending) {
        return (
            <Frame onEscape={dismissFailure}>
                <div className="w-full text-left">
                    <Notice tone="danger">{failure}</Notice>
                </div>
                <div className="flex gap-2">
                    <Button onClick={dismissFailure}>Close</Button>
                    <Button variant="primary" onClick={start}>
                        Try again
                    </Button>
                </div>
            </Frame>
        )
    }

    return (
        <Frame onEscape={cancel}>
            {pending ? (
                <>
                    <p className="text-xs text-fg-muted">
                        Approve this device in your browser. Check that it shows this
                        code.
                    </p>
                    <Code code={pending.userCode} />
                    <p className="text-xs text-fg-dim">
                        Browser did not open? Visit
                        <br />
                        <span className="selectable break-all text-fg-muted">
                            {pending.verificationUri}
                        </span>
                    </p>
                    {warning && (
                        <div className="w-full text-left">
                            <Notice tone="warning">{warning}</Notice>
                        </div>
                    )}
                </>
            ) : null}
            <div role="status" className="flex items-center gap-2 text-xs text-fg-dim">
                <LoaderCircle aria-hidden className="size-3.5 animate-spin" />
                {pending ? 'Waiting for approval…' : 'Starting…'}
            </div>
            <div className="flex gap-2">
                <Button onClick={cancel}>Cancel</Button>
                {pending && (
                    <Button variant="primary" icon={ExternalLink} onClick={reopenBrowser}>
                        Open browser again
                    </Button>
                )}
            </div>
        </Frame>
    )
}
